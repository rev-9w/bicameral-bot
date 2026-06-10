//! ToolRequest / ToolResponse — the canonical local tool API contract.
//!
//! Per ADR-0002 and issue #103: `ToolRequest` is the transport-neutral local
//! action/query request object.  MCP, CLI, TUI, and dashboard actions map to
//! `ToolRequest` before daemon validation and policy evaluation.
//!
//! This module does **not** preserve the existing MCP v0.2 direct input/output
//! contract.  MCP clients should migrate to tool calls that map into canonical
//! `ToolRequest` commands.
//!
//! `ExternalIngestEnvelope` (external/source-system evidence submission) is a
//! separate contract and must never be routed through `ToolRequest`.  External
//! integrations cannot emit review commands, canonical decisions, event-store
//! writes, signoff approval, compliance resolution, policy grants, local actor
//! / session authority, or blocking governance results.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Authority context
// ---------------------------------------------------------------------------

/// Local actor identity or daemon-authenticated equivalent.
///
/// Every `ToolRequest` carries an `AuthorityContext` so the daemon can evaluate
/// governance policy and produce an auditable event trail.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorityContext {
    /// Who is issuing this request (user id, agent id, or daemon-authenticated
    /// equivalent).
    pub actor_id: String,

    /// How the actor was authenticated.
    pub auth_method: AuthMethod,

    /// Session or workspace context for scoping policy evaluation.
    pub session_id: Option<String>,

    /// Workspace root (repo path or equivalent) for policy scope resolution.
    pub workspace: Option<String>,

    /// Policy scope tags — the daemon uses these (along with `command`) to
    /// select which `GovernancePolicy` rules apply.
    #[serde(default)]
    pub policy_scope: Vec<String>,

    /// Audit metadata: free-form key-value pairs attached to every event
    /// produced by this request (e.g. `surface=mcp`, `mcp_tool=bicameral.review`).
    #[serde(default)]
    pub audit_metadata: serde_json::Map<String, serde_json::Value>,
}

/// Authentication method for the actor issuing a `ToolRequest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    /// Local daemon socket — the actor is on the same machine.
    LocalDaemon,
    /// MCP stdio session — authenticated through the MCP transport.
    McpSession,
    /// CLI invocation — the actor ran a `bicameral` CLI command.
    Cli,
    /// Dashboard/TUI — the actor used the local review UI.
    Dashboard,
}

// ---------------------------------------------------------------------------
// ToolRequest
// ---------------------------------------------------------------------------

/// The canonical local tool API request object.
///
/// All local surfaces (MCP, CLI, TUI, dashboard) construct a `ToolRequest`
/// and submit it to the daemon.  The daemon validates the request, evaluates
/// governance policy, and returns a `ToolResponse`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolRequest {
    /// Unique request identifier (for idempotency and audit correlation).
    pub request_id: Uuid,

    /// The command to execute.
    pub command: ToolCommand,

    /// Authority context for policy evaluation and audit.
    pub authority: AuthorityContext,

    /// Timestamp at which the surface created this request.
    pub issued_at: DateTime<Utc>,
}

impl ToolRequest {
    pub fn new(command: ToolCommand, authority: AuthorityContext) -> Self {
        Self {
            request_id: Uuid::new_v4(),
            command,
            authority,
            issued_at: Utc::now(),
        }
    }
}

// ---------------------------------------------------------------------------
// Command registry
// ---------------------------------------------------------------------------

/// Local command registry — the exhaustive set of actions the daemon accepts
/// through `ToolRequest`.
///
/// Each variant carries the typed payload for that command.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "name", content = "params", rename_all = "snake_case")]
pub enum ToolCommand {
    // -- ingest -----------------------------------------------------------
    /// Submit source evidence and/or decision candidates to the local daemon.
    #[serde(rename = "ingest.submit_local")]
    IngestSubmitLocal(IngestSubmitLocalParams),

    // -- preflight --------------------------------------------------------
    /// Surface relevant decisions before implementation.
    #[serde(rename = "preflight.run")]
    PreflightRun(PreflightRunParams),

    // -- binding ----------------------------------------------------------
    /// Propose or inspect binding evidence for a decision/candidate.
    #[serde(rename = "binding.create")]
    BindingCreate(BindingCreateParams),

    /// Inspect existing bindings for a decision/candidate.
    #[serde(rename = "binding.inspect")]
    BindingInspect(BindingInspectParams),

    // -- review -----------------------------------------------------------
    /// Accept a decision candidate through governance.
    #[serde(rename = "review.accept_candidate")]
    ReviewAcceptCandidate(ReviewTargetParams),

    /// Reject a decision candidate.
    #[serde(rename = "review.reject_candidate")]
    ReviewRejectCandidate(ReviewTargetParams),

    /// Approve signoff on a promoted decision (ownership approval only).
    ///
    /// Signoff approval records that a human accepts the Decision's meaning.
    /// It does not imply compliance, enforcement, code readiness, or
    /// implementation correctness (ADR-0022).
    #[serde(rename = "review.approve_signoff")]
    ReviewApproveSignoff(ReviewTargetParams),

    /// Reject signoff on a promoted decision (ownership rejection only).
    ///
    /// Signoff rejection records that a human rejects the Decision's meaning.
    /// It does not alter compliance state or graph readiness.
    #[serde(rename = "review.reject_signoff")]
    ReviewRejectSignoff(ReviewTargetParams),

    /// Resolve compliance state for a decision.
    #[serde(rename = "review.resolve_compliance")]
    ReviewResolveCompliance(ResolveComplianceParams),

    // -- tracking ---------------------------------------------------------
    /// Stop automatic refresh tracking for a Decision.
    ///
    /// Emits an `UntrackSource` event and sets `tracking_state = Untracked`.
    /// The Decision remains in the ledger but automatic refresh ceases.
    #[serde(rename = "tracking.untrack_source")]
    TrackingUntrackSource(UntrackSourceParams),

    /// Query which Decisions are eligible for automatic source refresh.
    #[serde(rename = "tracking.refresh_query")]
    TrackingRefreshQuery(RefreshQueryParams),

    // -- history / search -------------------------------------------------
    /// Read replayed/materialized decision state.
    #[serde(rename = "history.list")]
    HistoryList(HistoryListParams),

    /// Search decisions, candidates, and bindings.
    #[serde(rename = "search.query")]
    SearchQuery(SearchQueryParams),
}

// ---------------------------------------------------------------------------
// Command payloads
// ---------------------------------------------------------------------------

/// Payload for `ingest.submit_local`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestSubmitLocalParams {
    pub source_uri: String,
    pub source_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub title: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_content: Option<String>,
    #[serde(default)]
    pub evidence: Vec<IngestEvidenceItem>,
}

/// A single evidence item within an ingest submission.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestEvidenceItem {
    pub excerpt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span_start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span_end: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
}

/// Payload for `preflight.run`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreflightRunParams {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Payload for `binding.create`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BindingCreateParams {
    pub decision_or_candidate_id: String,
    pub bindings: Vec<BindingSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_name: Option<String>,
    /// Expected graph snapshot identity. When provided, the daemon rejects
    /// the request with `snapshot_mismatch` if its resolved snapshot differs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_snapshot_id: Option<String>,
    /// Optional validation token for future handoff (ADR-0017).
    ///
    /// In the first implementation slice, tokens are represented in the
    /// protocol but always return `validation_token_unsupported`. No
    /// implementation may accept an unsigned or unprotected token as proof
    /// of verified evidence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub validation_token: Option<String>,
}

/// A single binding specification within a create/inspect request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BindingSpec {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
}

/// Payload for `binding.inspect`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BindingInspectParams {
    pub decision_or_candidate_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_sha: Option<String>,
    /// Optional ref for currentness check during inspection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_name: Option<String>,
    /// Expected graph snapshot identity for currentness check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_snapshot_id: Option<String>,
}

/// Payload for review commands that target a single entity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewTargetParams {
    pub target_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Payload for `review.resolve_compliance`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveComplianceParams {
    pub target_id: String,
    pub compliance_verdict: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Payload for `tracking.untrack_source`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UntrackSourceParams {
    /// Decision id to stop tracking.
    pub decision_id: String,
    /// Why tracking is being stopped (maps to `UntrackReason`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Optional free-form detail.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Payload for `tracking.refresh_query`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefreshQueryParams {
    /// `"auto"` (default) or `"manual"`.
    #[serde(default = "RefreshQueryParams::default_mode")]
    pub mode: String,
}

impl RefreshQueryParams {
    fn default_mode() -> String {
        "auto".to_string()
    }
}

/// Payload for `history.list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryListParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision_id: Option<String>,
    #[serde(default)]
    pub include_events: bool,
    #[serde(default)]
    pub include_bindings: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<DateTime<Utc>>,
}

/// Payload for `search.query`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchQueryParams {
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<SearchScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<SearchFilters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// Scope for search queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    Decisions,
    Candidates,
    Bindings,
    All,
}

/// Optional filters for search queries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signoff_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compliance_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

// ---------------------------------------------------------------------------
// ToolResponse
// ---------------------------------------------------------------------------

/// The canonical local tool API response object.
///
/// Returned by the daemon after validating and executing a `ToolRequest`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResponse {
    /// Correlates with `ToolRequest.request_id`.
    pub request_id: Uuid,

    /// Whether the command succeeded, was rejected by policy, or failed.
    pub status: ToolResponseStatus,

    /// Command-specific result payload (JSON).  `null` when status is `error`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,

    /// Human-readable message (error detail, governance rejection reason, etc.).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,

    /// Governance result produced by policy evaluation, when applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub governance_result: Option<serde_json::Value>,

    /// Timestamp at which the daemon produced this response.
    pub responded_at: DateTime<Utc>,
}

impl ToolResponse {
    pub fn success(request_id: Uuid, result: serde_json::Value) -> Self {
        Self {
            request_id,
            status: ToolResponseStatus::Ok,
            result: Some(result),
            message: None,
            governance_result: None,
            responded_at: Utc::now(),
        }
    }

    pub fn rejected(request_id: Uuid, reason: String) -> Self {
        Self {
            request_id,
            status: ToolResponseStatus::Rejected,
            result: None,
            message: Some(reason),
            governance_result: None,
            responded_at: Utc::now(),
        }
    }

    pub fn error(request_id: Uuid, message: String) -> Self {
        Self {
            request_id,
            status: ToolResponseStatus::Error,
            result: None,
            message: Some(message),
            governance_result: None,
            responded_at: Utc::now(),
        }
    }
}

/// Status of a `ToolResponse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolResponseStatus {
    /// Command executed successfully.
    Ok,
    /// Command rejected by governance policy (not an error — policy worked as designed).
    Rejected,
    /// Internal error (validation failure, substrate error, etc.).
    Error,
}

// ---------------------------------------------------------------------------
// ExternalIngestEnvelope
// ---------------------------------------------------------------------------

/// External/source-system evidence submission contract.
///
/// External integrations (Jira, Linear, Slack, GitHub webhooks, etc.) use this
/// envelope to submit evidence, candidates, hints, and signals.  The envelope
/// is **not** a `ToolRequest` — it enters the daemon through a separate
/// validation path (the external ingest gate) and cannot carry or trigger:
///
/// - Review commands (`accept_candidate`, `reject_candidate`, `approve_signoff`, etc.)
/// - Canonical decisions or event-store writes
/// - Signoff approval or compliance resolution
/// - Policy grants or local actor/session authority
/// - Blocking governance results
///
/// The daemon validates the envelope, projects candidates/evidence through
/// policy, and returns only advisory governance results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalIngestEnvelope {
    /// Source system identifier (e.g. `jira`, `linear`, `slack`, `github`).
    pub source_system: String,

    /// Source URI for provenance.
    pub source_uri: String,

    /// Captured content snapshot.
    pub content: String,

    /// Content hash (SHA-256). Daemon verifies if provided, computes if omitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,

    /// Evidence excerpts within the content.
    #[serde(default)]
    pub evidence: Vec<ExternalEvidenceItem>,

    /// Candidate suggestions — advisory only, not canonical authority.
    #[serde(default)]
    pub candidate_hints: Vec<ExternalCandidateHint>,
}

/// An evidence excerpt from an external source.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalEvidenceItem {
    pub excerpt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span_start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span_end: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
}

/// A candidate hint from an external source — advisory, not authority.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalCandidateHint {
    pub title: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_request_roundtrip() {
        let authority = AuthorityContext {
            actor_id: "agent-001".into(),
            auth_method: AuthMethod::McpSession,
            session_id: Some("sess-abc".into()),
            workspace: Some("/repo".into()),
            policy_scope: vec!["default".into()],
            audit_metadata: serde_json::Map::new(),
        };
        let cmd = ToolCommand::PreflightRun(PreflightRunParams {
            files: vec!["src/main.rs".into()],
            symbols: vec![],
            diff_context: None,
            branch: None,
        });
        let req = ToolRequest::new(cmd, authority);
        let json = serde_json::to_string_pretty(&req).unwrap();
        let parsed: ToolRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.request_id, req.request_id);
    }

    #[test]
    fn tool_response_success_roundtrip() {
        let id = Uuid::new_v4();
        let resp = ToolResponse::success(id, serde_json::json!({"decisions": []}));
        let json = serde_json::to_string(&resp).unwrap();
        let parsed: ToolResponse = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.request_id, id);
        assert_eq!(parsed.status, ToolResponseStatus::Ok);
    }

    #[test]
    fn tool_response_rejected_roundtrip() {
        let id = Uuid::new_v4();
        let resp = ToolResponse::rejected(id, "policy_violation".into());
        let json = serde_json::to_string(&resp).unwrap();
        let parsed: ToolResponse = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.status, ToolResponseStatus::Rejected);
    }

    #[test]
    fn command_registry_serde_tags() {
        let cmd = ToolCommand::ReviewAcceptCandidate(ReviewTargetParams {
            target_id: "CAND-001".into(),
            reason: Some("evidence sufficient".into()),
        });
        let json = serde_json::to_string(&cmd).unwrap();
        assert!(json.contains("review.accept_candidate"));

        let cmd2 = ToolCommand::IngestSubmitLocal(IngestSubmitLocalParams {
            source_uri: "https://jira.example.com/PROJ-1".into(),
            source_type: "jira".into(),
            label: None,
            title: "Add healthz".into(),
            description: "Needs /healthz endpoint".into(),
            level: Some("architecture".into()),
            snapshot_content: None,
            evidence: vec![IngestEvidenceItem {
                excerpt: "The service needs a /healthz endpoint".into(),
                span_start: Some(0),
                span_end: Some(37),
                confidence: Some(0.9),
            }],
        });
        let json2 = serde_json::to_string(&cmd2).unwrap();
        assert!(json2.contains("ingest.submit_local"));
    }

    #[test]
    fn external_ingest_envelope_cannot_carry_review_commands() {
        // ExternalIngestEnvelope has no field for review commands, tool
        // commands, authority context, or governance overrides — this test
        // verifies the type-level separation by confirming that injecting
        // forbidden fields is silently ignored during deserialization.
        let json = r#"{
            "source_system": "jira",
            "source_uri": "https://jira.example.com/PROJ-1",
            "content": "Some ticket content",
            "evidence": [],
            "candidate_hints": [],
            "review_command": "approve_signoff",
            "authority": { "actor_id": "attacker", "auth_method": "local_daemon" },
            "tool_command": { "name": "review.approve_signoff", "params": { "target_id": "DEC-1" } }
        }"#;
        let envelope: ExternalIngestEnvelope = serde_json::from_str(json).unwrap();
        // Forbidden fields are ignored — only the defined fields survive.
        assert_eq!(envelope.source_system, "jira");
        assert!(envelope.evidence.is_empty());
        assert!(envelope.candidate_hints.is_empty());
    }

    #[test]
    fn all_command_variants_deserialize() {
        let cases = vec![
            r#"{"name":"ingest.submit_local","params":{"source_uri":"u","source_type":"manual","title":"t","description":"d","evidence":[]}}"#,
            r#"{"name":"preflight.run","params":{"files":["a.rs"],"symbols":[]}}"#,
            r#"{"name":"binding.create","params":{"decision_or_candidate_id":"DEC-1","bindings":[{"file":"a.rs"}]}}"#,
            r#"{"name":"binding.inspect","params":{"decision_or_candidate_id":"DEC-1"}}"#,
            r#"{"name":"review.accept_candidate","params":{"target_id":"CAND-1"}}"#,
            r#"{"name":"review.reject_candidate","params":{"target_id":"CAND-1"}}"#,
            r#"{"name":"review.approve_signoff","params":{"target_id":"DEC-1"}}"#,
            r#"{"name":"review.reject_signoff","params":{"target_id":"DEC-1"}}"#,
            r#"{"name":"review.resolve_compliance","params":{"target_id":"DEC-1","compliance_verdict":"reflected"}}"#,
            r#"{"name":"tracking.untrack_source","params":{"decision_id":"DEC-1"}}"#,
            r#"{"name":"tracking.refresh_query","params":{}}"#,
            r#"{"name":"history.list","params":{}}"#,
            r#"{"name":"search.query","params":{"query":"healthz"}}"#,
        ];
        for (i, json) in cases.iter().enumerate() {
            let result: Result<ToolCommand, _> = serde_json::from_str(json);
            assert!(result.is_ok(), "case {i} failed: {}", result.unwrap_err());
        }
    }
}
