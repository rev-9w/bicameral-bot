//! ToolRequest dispatch policy — authority enforcement, capability checks,
//! command scope classification, and review state-transition validation.
//!
//! This module is the **pure** half of the daemon's `ToolRequest` dispatch
//! path (issue #114). It holds no I/O and no mutable state, so the gateway can
//! reuse it and these rules can be unit-tested in isolation.
//!
//! Design constraints come straight from the #114 owner decision:
//!
//! - `AuthorityContext` is *enforced*, not merely carried. Canonical mutations
//!   (accept / reject / signoff / resolve_compliance) require an authenticated,
//!   capability-bearing actor. The actor identity is taken from the
//!   authenticated context — never a client-supplied free string or a hardcoded
//!   value such as `"dashboard"`.
//! - Response cases are distinct: accepted, malformed, missing/invalid
//!   authority, policy rejection, unknown command, known-but-unsupported
//!   capability, and daemon/runtime unavailable.
//! - Old MCP names never become bot protocol authority; only canonical
//!   commands route here.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::dashboard::{ComplianceState, SignoffState};
use crate::tool_request::{AuthorityContext, ToolCommand, ToolResponse, ToolResponseStatus};

// ---------------------------------------------------------------------------
// Response taxonomy — the seven distinct dispatch outcomes
// ---------------------------------------------------------------------------

/// The distinct outcome classes the daemon must keep separate when answering a
/// `ToolRequest`. Collapsing these into a single generic failure is exactly
/// what the #114 review forbids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchCase {
    /// Command executed successfully.
    Accepted,
    /// The request could not be interpreted (bad JSON shape, forbidden
    /// canonical fields, unparseable parameters).
    Malformed,
    /// No authenticated actor, or an authority context that fails validation.
    MissingAuthority,
    /// The request was understood but governance policy declined it (illegal
    /// state transition, missing capability, unknown target).
    PolicyRejection,
    /// The `command.name` is not part of the canonical command registry.
    UnknownCommand,
    /// A canonical command that this daemon build does not yet serve (handled by
    /// a separate RFQ, or an unsupported sub-scope).
    UnsupportedCapability,
    /// A required substrate or read model is unavailable.
    Unavailable,
}

impl DispatchCase {
    /// Stable machine-readable code, surfaced in the response for clients and
    /// conformance fixtures.
    pub fn code(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Malformed => "malformed",
            Self::MissingAuthority => "missing_authority",
            Self::PolicyRejection => "policy_rejection",
            Self::UnknownCommand => "unknown_command",
            Self::UnsupportedCapability => "unsupported_capability",
            Self::Unavailable => "unavailable",
        }
    }

    /// Coarse `ToolResponseStatus` for this case.
    ///
    /// `Rejected` means "understood, deliberately not executed" (policy worked
    /// as designed). `Error` means "could not interpret or could not serve".
    pub fn status(self) -> ToolResponseStatus {
        match self {
            Self::Accepted => ToolResponseStatus::Ok,
            Self::MissingAuthority | Self::PolicyRejection | Self::UnsupportedCapability => {
                ToolResponseStatus::Rejected
            }
            Self::Malformed | Self::UnknownCommand | Self::Unavailable => ToolResponseStatus::Error,
        }
    }
}

/// Build a `ToolResponse` for a dispatch case.
///
/// The case `code` is always echoed in `result.case` so clients and fixtures
/// can assert the precise outcome without parsing prose.
pub fn dispatch_response(
    request_id: Uuid,
    case: DispatchCase,
    detail: impl Into<String>,
    payload: Option<serde_json::Value>,
) -> ToolResponse {
    let detail = detail.into();
    let mut result = serde_json::Map::new();
    result.insert(
        "case".to_string(),
        serde_json::Value::String(case.code().to_string()),
    );
    if let Some(payload) = payload {
        result.insert("data".to_string(), payload);
    }
    ToolResponse {
        request_id,
        status: case.status(),
        result: Some(serde_json::Value::Object(result)),
        message: if detail.is_empty() {
            None
        } else {
            Some(detail)
        },
        governance_result: None,
        responded_at: chrono::Utc::now(),
    }
}

// ---------------------------------------------------------------------------
// Authority + capabilities
// ---------------------------------------------------------------------------

/// Capabilities a `ToolRequest` actor may hold. Kept deliberately small for the
/// first-pass dispatch surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Read materialized/replayed bot state (`history.list`, `search.query`).
    ReadState,
    /// Mutate governance state (`review.*`, `review.resolve_compliance`).
    ReviewWrite,
}

impl Capability {
    /// Canonical `policy_scope` token that explicitly grants this capability.
    #[cfg(test)]
    fn token(self) -> &'static str {
        match self {
            Self::ReadState => "state:read",
            Self::ReviewWrite => "review:write",
        }
    }

    fn from_token(token: &str) -> Option<Self> {
        match token {
            "state:read" => Some(Self::ReadState),
            "review:write" => Some(Self::ReviewWrite),
            _ => None,
        }
    }
}

/// Actor identifiers that must never be accepted as an authenticated identity.
///
/// These are the spoofable placeholders the old gateway path stamped onto
/// events (`"dashboard"`, `"gateway"`). An authenticated actor must be a real,
/// caller-specific identity.
pub const RESERVED_ACTOR_IDS: &[&str] = &[
    "",
    "dashboard",
    "gateway",
    "system",
    "anonymous",
    "unknown",
    "none",
    "null",
];

/// Validate that an `AuthorityContext` carries an authenticated actor.
///
/// First-pass enforcement: the actor id must be present and must not be one of
/// the reserved spoofable placeholders. This is the gate that makes the
/// dispatch boundary real rather than decorative — without it, the daemon would
/// be back to trusting a client-supplied or hardcoded actor string.
pub fn authenticate(authority: &AuthorityContext) -> Result<(), String> {
    let actor = authority.actor_id.trim();
    if actor.is_empty() {
        return Err("authority context has no actor_id".to_string());
    }
    if RESERVED_ACTOR_IDS.contains(&actor.to_ascii_lowercase().as_str()) {
        return Err(format!(
            "actor_id '{actor}' is a reserved placeholder and cannot be treated as an authenticated identity"
        ));
    }
    Ok(())
}

/// Capabilities granted to an authenticated authority context.
///
/// If `policy_scope` carries explicit capability tokens (`state:read`,
/// `review:write`) the grant is exactly that allowlist — this is the
/// least-privilege path a constrained client can opt into. Otherwise local
/// trusted surfaces receive the default read+write grant. The grant is derived
/// from the authenticated context, not from the command or any client claim.
pub fn granted_capabilities(authority: &AuthorityContext) -> BTreeSet<Capability> {
    let explicit: BTreeSet<Capability> = authority
        .policy_scope
        .iter()
        .filter_map(|tok| Capability::from_token(tok))
        .collect();
    if !explicit.is_empty() {
        return explicit;
    }
    // Default grant for local trusted surfaces. All current `AuthMethod`s are
    // local (loopback daemon, CLI, dashboard, MCP stdio), so they receive the
    // full first-pass grant unless they opt into a narrower scope.
    let mut caps = BTreeSet::new();
    caps.insert(Capability::ReadState);
    caps.insert(Capability::ReviewWrite);
    caps
}

/// The capability a command requires, if it is an in-scope first-pass command.
pub fn required_capability(command: &ToolCommand) -> Option<Capability> {
    match command {
        ToolCommand::HistoryList(_) | ToolCommand::SearchQuery(_) => Some(Capability::ReadState),
        ToolCommand::ReviewAcceptCandidate(_)
        | ToolCommand::ReviewRejectCandidate(_)
        | ToolCommand::ReviewApproveSignoff(_)
        | ToolCommand::ReviewRejectSignoff(_)
        | ToolCommand::ReviewResolveCompliance(_) => Some(Capability::ReviewWrite),
        // Out-of-scope commands never reach the capability check.
        ToolCommand::IngestSubmitLocal(_)
        | ToolCommand::PreflightRun(_)
        | ToolCommand::BindingCreate(_)
        | ToolCommand::BindingInspect(_) => None,
    }
}

/// Whether a command is part of the #114 first-pass dispatch surface.
///
/// Out-of-scope commands return a typed `unsupported_capability` so MCP clients
/// can distinguish "this daemon build does not serve this yet" from a policy
/// rejection. The associated RFQ is named for traceability.
pub fn command_scope(command: &ToolCommand) -> CommandScope {
    match command {
        ToolCommand::HistoryList(_)
        | ToolCommand::SearchQuery(_)
        | ToolCommand::ReviewAcceptCandidate(_)
        | ToolCommand::ReviewRejectCandidate(_)
        | ToolCommand::ReviewApproveSignoff(_)
        | ToolCommand::ReviewRejectSignoff(_)
        | ToolCommand::ReviewResolveCompliance(_) => CommandScope::FirstPass,
        ToolCommand::IngestSubmitLocal(_) => {
            CommandScope::OutOfScope("ingest.submit_local is served by a separate RFQ (#115)")
        }
        ToolCommand::BindingCreate(_) | ToolCommand::BindingInspect(_) => {
            CommandScope::OutOfScope("binding evidence ToolRequest wiring is a separate RFQ (#116)")
        }
        ToolCommand::PreflightRun(_) => {
            CommandScope::OutOfScope("grounded preflight is a separate RFQ (#117)")
        }
    }
}

/// First-pass scope classification for a canonical command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandScope {
    /// In scope for #114 daemon dispatch.
    FirstPass,
    /// A canonical command not served by this build; the message names the RFQ.
    OutOfScope(&'static str),
}

// ---------------------------------------------------------------------------
// Forbidden canonical fields on ingress
// ---------------------------------------------------------------------------

/// Canonical/authority fields a caller must never set on command parameters.
///
/// Per the #93 forbidden-field precedent and the #114 review: reject — do not
/// silently drop — any ingress payload that tries to author canonical state
/// (e.g. `candidate_state: promoted`, `signoff_state`). These are daemon-owned
/// outputs, never caller inputs.
pub const FORBIDDEN_PARAM_FIELDS: &[&str] = &[
    "candidate_state",
    "signoff_state",
    "compliance_state",
    "review_state",
    "promoted_by",
    "promoted_at",
    "decision_id",
    "governance_result",
];

/// Returns the first forbidden canonical field found in a raw `params` object,
/// if any. Operates on the raw JSON so it catches fields the typed structs
/// would otherwise silently ignore.
pub fn first_forbidden_param_field(params: &serde_json::Value) -> Option<String> {
    let obj = params.as_object()?;
    FORBIDDEN_PARAM_FIELDS
        .iter()
        .find(|f| obj.contains_key(**f))
        .map(|f| (*f).to_string())
}

// ---------------------------------------------------------------------------
// State-transition validation
// ---------------------------------------------------------------------------

/// Outcome of validating a requested review transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionCheck {
    /// The transition is legal and should be applied.
    Apply,
    /// The entity is already in the requested terminal state; applying again is
    /// a safe no-op (idempotent replay / re-delivery).
    Idempotent,
    /// The transition is illegal from the current state.
    Illegal,
}

/// Validate `accept_candidate` against a candidate's current promotion state.
pub fn check_accept_candidate(current: crate::candidate::CandidateState) -> TransitionCheck {
    use crate::candidate::CandidateState::*;
    match current {
        Proposed => TransitionCheck::Apply,
        Promoted => TransitionCheck::Idempotent,
        Rejected => TransitionCheck::Illegal,
    }
}

/// Validate `reject_candidate` against a candidate's current promotion state.
pub fn check_reject_candidate(current: crate::candidate::CandidateState) -> TransitionCheck {
    use crate::candidate::CandidateState::*;
    match current {
        Proposed => TransitionCheck::Apply,
        Rejected => TransitionCheck::Idempotent,
        Promoted => TransitionCheck::Illegal,
    }
}

/// Validate a signoff transition. Only the legal forward edges are allowed;
/// re-requesting the current terminal state is idempotent.
pub fn check_signoff_transition(current: SignoffState, target: SignoffState) -> TransitionCheck {
    use SignoffState::*;
    match (current, target) {
        (Proposed, Approved) => TransitionCheck::Apply,
        (Proposed, Rejected) => TransitionCheck::Apply,
        (Approved, Approved) => TransitionCheck::Idempotent,
        (Rejected, Rejected) => TransitionCheck::Idempotent,
        // Everything else — including Approved -> Proposed, Approved -> Rejected,
        // or acting on a Superseded/CollisionPending decision — is illegal here.
        _ => TransitionCheck::Illegal,
    }
}

/// Validate a compliance resolution. Compliance may be re-resolved to a new
/// state; resolving to the current state is idempotent.
pub fn check_compliance_transition(
    current: ComplianceState,
    target: ComplianceState,
) -> TransitionCheck {
    if current == target {
        TransitionCheck::Idempotent
    } else {
        TransitionCheck::Apply
    }
}

/// Parse a caller-supplied `compliance_verdict` string into a `ComplianceState`.
pub fn parse_compliance_verdict(verdict: &str) -> Option<ComplianceState> {
    match verdict.trim().to_ascii_lowercase().as_str() {
        "reflected" => Some(ComplianceState::Reflected),
        "partial" => Some(ComplianceState::Partial),
        "drifted" => Some(ComplianceState::Drifted),
        "pending" => Some(ComplianceState::Pending),
        "ungrounded" => Some(ComplianceState::Ungrounded),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::candidate::CandidateState;
    use crate::tool_request::{AuthMethod, HistoryListParams, ReviewTargetParams};

    fn authority(actor: &str, scope: Vec<String>) -> AuthorityContext {
        AuthorityContext {
            actor_id: actor.to_string(),
            auth_method: AuthMethod::McpSession,
            session_id: None,
            workspace: None,
            policy_scope: scope,
            audit_metadata: serde_json::Map::new(),
        }
    }

    #[test]
    fn authenticate_rejects_empty_and_reserved_actors() {
        assert!(authenticate(&authority("", vec![])).is_err());
        assert!(authenticate(&authority("dashboard", vec![])).is_err());
        assert!(authenticate(&authority("DASHBOARD", vec![])).is_err());
        assert!(authenticate(&authority("gateway", vec![])).is_err());
        assert!(authenticate(&authority("user-reviewer-01", vec![])).is_ok());
    }

    #[test]
    fn default_grant_is_read_and_write_for_local_surfaces() {
        let caps = granted_capabilities(&authority("u1", vec![]));
        assert!(caps.contains(&Capability::ReadState));
        assert!(caps.contains(&Capability::ReviewWrite));
    }

    #[test]
    fn explicit_scope_is_least_privilege() {
        let caps = granted_capabilities(&authority("u1", vec!["state:read".into()]));
        assert!(caps.contains(&Capability::ReadState));
        assert!(
            !caps.contains(&Capability::ReviewWrite),
            "explicit read-only scope must not grant write"
        );
    }

    #[test]
    fn required_capability_matches_command_class() {
        assert_eq!(
            required_capability(&ToolCommand::HistoryList(HistoryListParams {
                decision_id: None,
                include_events: false,
                include_bindings: false,
                since: None,
            })),
            Some(Capability::ReadState)
        );
        assert_eq!(
            required_capability(&ToolCommand::ReviewAcceptCandidate(ReviewTargetParams {
                target_id: "x".into(),
                reason: None,
            })),
            Some(Capability::ReviewWrite)
        );
    }

    #[test]
    fn out_of_scope_commands_are_named() {
        let scope = command_scope(&ToolCommand::PreflightRun(
            crate::tool_request::PreflightRunParams {
                files: vec![],
                symbols: vec![],
                diff_context: None,
                branch: None,
            },
        ));
        match scope {
            CommandScope::OutOfScope(msg) => assert!(msg.contains("#117")),
            CommandScope::FirstPass => panic!("preflight should be out of scope for #114"),
        }
    }

    #[test]
    fn signoff_transitions_enforced() {
        assert_eq!(
            check_signoff_transition(SignoffState::Proposed, SignoffState::Approved),
            TransitionCheck::Apply
        );
        assert_eq!(
            check_signoff_transition(SignoffState::Approved, SignoffState::Approved),
            TransitionCheck::Idempotent
        );
        // The canonical illegal example from the review.
        assert_eq!(
            check_signoff_transition(SignoffState::Approved, SignoffState::Proposed),
            TransitionCheck::Illegal
        );
        assert_eq!(
            check_signoff_transition(SignoffState::Superseded, SignoffState::Approved),
            TransitionCheck::Illegal
        );
    }

    #[test]
    fn candidate_transitions_enforced() {
        assert_eq!(
            check_accept_candidate(CandidateState::Proposed),
            TransitionCheck::Apply
        );
        assert_eq!(
            check_accept_candidate(CandidateState::Promoted),
            TransitionCheck::Idempotent
        );
        assert_eq!(
            check_accept_candidate(CandidateState::Rejected),
            TransitionCheck::Illegal
        );
    }

    #[test]
    fn forbidden_canonical_fields_detected() {
        let params = serde_json::json!({"target_id": "x", "signoff_state": "approved"});
        assert_eq!(
            first_forbidden_param_field(&params).as_deref(),
            Some("signoff_state")
        );
        let clean = serde_json::json!({"target_id": "x", "reason": "ok"});
        assert!(first_forbidden_param_field(&clean).is_none());
    }

    #[test]
    fn dispatch_response_echoes_case_code() {
        let resp = dispatch_response(Uuid::nil(), DispatchCase::PolicyRejection, "nope", None);
        assert_eq!(resp.status, ToolResponseStatus::Rejected);
        assert_eq!(resp.result.unwrap()["case"], "policy_rejection");
    }

    #[test]
    fn capability_token_roundtrip() {
        for cap in [Capability::ReadState, Capability::ReviewWrite] {
            assert_eq!(Capability::from_token(cap.token()), Some(cap));
        }
        assert_eq!(Capability::from_token("nonsense"), None);
    }

    #[test]
    fn verdict_parsing() {
        assert_eq!(
            parse_compliance_verdict("Reflected"),
            Some(ComplianceState::Reflected)
        );
        assert!(parse_compliance_verdict("bogus").is_none());
    }
}
