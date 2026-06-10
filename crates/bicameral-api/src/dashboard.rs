//! Dashboard API contract types — typed payloads for the two-page dashboard.
//!
//! These types match the ADR-0006 data contracts and the Svelte dashboard's
//! TypeScript definitions. The gateway serves these as JSON from
//! `/api/v1/dashboard/*` endpoints.

use crate::candidate::{ReviewLifecycleState, TrackingState};
use crate::evidence::{GraphEvidenceState, GraphReadinessView};
use crate::source::{Source, SourceEvidenceRef, SourceFreshness, SourceSnapshot};
use serde::{Deserialize, Serialize};

// ── Ingestion Gate ───────────────────────────────────────────────

/// A single row in the Ingestion Gate page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestionGateItem {
    pub source: Source,
    pub snapshot: SourceSnapshot,
    pub source_title: String,
    pub source_freshness: SourceFreshness,
    pub evidence: Vec<SourceEvidenceRef>,
    pub candidates: Vec<CandidatePreview>,
    pub tracked: bool,
    /// What kind of context this row represents in the ingestion gate.
    ///
    /// Raw source/candidate context is advisory. Only promoted Decisions
    /// carry governance freshness obligations. Stale untracked context
    /// does not appear as a governance failure (ADR-0022).
    #[serde(default)]
    pub context_disposition: ContextDisposition,
    /// When `true`, this row's freshness warning is informational only —
    /// the source or candidate is stale but untracked, so staleness is
    /// not a governance failure.
    #[serde(default)]
    pub stale_is_advisory: bool,
}

/// Classification of an Ingestion Gate row for UI rendering.
///
/// Per ADR-0022 and the codegraph-ledger-ui-protocol-boundary spec:
/// - `RawSource`: raw source context that has not been extracted into candidates.
/// - `CandidateContext`: extracted candidate claims awaiting review.
/// - `TrackedDecision`: promoted and tracked Decision whose evidence is
///   within governance freshness scope.
///
/// The UI uses this to distinguish advisory context from governed context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ContextDisposition {
    #[default]
    RawSource,
    CandidateContext,
    TrackedDecision,
}

/// Lightweight candidate preview shown in the Ingestion Gate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidatePreview {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_hint: Option<String>,
    pub evidence_refs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extraction_confidence: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict_hint: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_state: Option<ReviewLifecycleState>,
}

// ── Ledger View ──────────────────────────────────────────────────

/// An item in the Ledger View — either a promoted Decision or a queued candidate.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LedgerReviewItem {
    Decision(Box<LedgerDecision>),
    Candidate(LedgerCandidate),
}

/// A promoted Decision in the Ledger View.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerDecision {
    pub id: String,
    pub summary: String,
    pub feature: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub signoff: SignoffState,
    pub compliance: ComplianceState,
    pub review_state: ReviewLifecycleState,
    pub sources: Vec<SourceEvidenceRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regions: Option<Vec<CodeRegion>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflicts_with: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovered: Option<bool>,
    pub allowed_commands: Vec<DecisionCommandKind>,
    /// Graph readiness for this Decision's workspace scope.
    ///
    /// This is view state — it surfaces graph availability honestly
    /// (stale, not_configured, indexing, failed) without being part of the
    /// Decision lifecycle. Per ADR-0010/0011/0015: non-verified graph
    /// states never directly mutate signoff, compliance, or review state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_readiness: Option<GraphReadinessView>,
    /// Tracking lifecycle state per ADR-0022.
    ///
    /// Tracked Decisions are within governance freshness scope; untracked
    /// Decisions may go stale without governance failure.
    pub tracking_state: TrackingState,
    /// Source freshness for this Decision's cited evidence.
    ///
    /// This surfaces whether the source evidence behind the Decision is
    /// current, stale, or unknown. Stale tracked Decisions surface
    /// warnings and refresh actions; stale untracked Decisions do not.
    pub source_freshness: SourceFreshness,
    /// Code evidence section for the selected Decision view.
    ///
    /// Contains accepted bindings, advisory proposals, graph snapshot
    /// provenance, and graph evidence state. Per the codegraph-ledger-ui
    /// spec, code evidence appears under the selected Decision, not as
    /// a top-level ledger entity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_evidence: Option<CodeEvidenceSection>,
    /// Freshness warning for stale tracked Decisions.
    ///
    /// Only set when `tracking_state == Tracked` and source evidence is
    /// stale. Untracked Decisions with stale evidence do not receive
    /// this warning because staleness is not a governance failure for
    /// untracked context (ADR-0022).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freshness_warning: Option<FreshnessWarning>,
}

/// Code evidence section under a selected Decision in the Ledger View.
///
/// Per the codegraph-ledger-ui-protocol-boundary spec:
/// - Accepted `BindingEvidence` from the event store.
/// - Advisory `BindingProposal` or code hints, labeled as not accepted.
/// - Graph snapshot provenance.
/// - Graph evidence state and scope sufficiency.
/// - Reviewer actions allowed by policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeEvidenceSection {
    /// Graph evidence state for the binding scope.
    pub evidence_state: GraphEvidenceState,
    /// User-facing label for the evidence state.
    pub evidence_label: String,
    /// Explanatory copy for the evidence state — posture-correct per spec.
    pub evidence_copy: String,
    /// Graph snapshot identity when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_snapshot_id: Option<String>,
    /// Commit SHA the evidence was validated against.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub validated_sha: Option<String>,
    /// Scope sufficiency status (e.g. "sufficient", "insufficient").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope_sufficiency: Option<String>,
    /// Actions available for this code evidence state.
    pub allowed_actions: Vec<CodeEvidenceAction>,
}

/// Actions available in the code evidence section per the spec's
/// Failure State Div.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeEvidenceAction {
    ViewProvenance,
    AcceptBinding,
    RefineTarget,
    Revalidate,
    MarkReviewNeeded,
    KeepSourceOnly,
    BuildIndex,
    ExpandIndex,
    RebuildGraph,
    ChooseTarget,
    RefineHint,
    RequestHostedCheck,
    ValidateExactly,
    DismissSuggestion,
    KeepAsAdvisory,
}

/// Freshness warning for a tracked Decision whose source evidence is stale.
///
/// Only appears on tracked Decisions. Per ADR-0022, stale untracked context
/// does not create a governance failure.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FreshnessWarning {
    /// User-facing warning message.
    pub message: String,
    /// Available refresh actions.
    pub actions: Vec<FreshnessAction>,
}

/// Actions available for stale tracked Decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreshnessAction {
    RefreshSource,
    RevalidateBinding,
    MarkReviewed,
    Untrack,
}

/// A queued candidate in the Ledger View.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerCandidate {
    pub id: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_hint: Option<String>,
    pub sources: Vec<SourceEvidenceRef>,
    pub review_state: ReviewLifecycleState,
    pub allowed_commands: Vec<CandidateCommandKind>,
}

/// Signoff lifecycle on a Decision (ownership authority axis).
///
/// Signoff is exclusively ownership approval of Decision *meaning* in V1.
/// It does not imply, prove, or create enforcement, compliance state,
/// implementation correctness, code readiness, or blocking behavior.
/// Future enforcement workflows may consult signoff as one input, but
/// signoff alone is never sufficient proof of compliance or readiness
/// (see ADR-0022, ADR-0015).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignoffState {
    Proposed,
    Approved,
    Rejected,
    CollisionPending,
    Superseded,
}

/// Compliance/grounding state (technical reality axis).
///
/// Compliance is independent from signoff. A Decision may be `Approved`
/// on the signoff axis while simultaneously `Drifted` on the compliance
/// axis. Signoff alone must never be used as proof of compliance,
/// readiness, or implementation correctness (see ADR-0022).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComplianceState {
    Reflected,
    Partial,
    Drifted,
    Pending,
    Ungrounded,
}

/// Code region binding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeRegion {
    pub file: String,
    pub start_line: u32,
    pub end_line: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

/// Commands available for Decisions in the Ledger View.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionCommandKind {
    ApproveSignoff,
    RejectSignoff,
    RequestContext,
    AssignReviewer,
    BindToCode,
    ResolveCompliance,
    SupersedeDecision,
    MarkDifferentScopes,
    RefreshSource,
    UntrackDecision,
}

/// Commands available for Candidates in the Ledger View.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateCommandKind {
    AcceptCandidate,
    RejectCandidate,
    EditCandidate,
    RequestContext,
    AssignReviewer,
}

// ── Review command payload (emitted by dashboard) ────────────────

/// A review command submitted by the dashboard UI.
///
/// The dashboard emits substrate-neutral commands — it does not write
/// event-store internals directly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardReviewCommand {
    pub target_id: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signoff_state_serializes_to_snake_case() {
        let cases = vec![
            (SignoffState::Proposed, "\"proposed\""),
            (SignoffState::Approved, "\"approved\""),
            (SignoffState::Rejected, "\"rejected\""),
            (SignoffState::CollisionPending, "\"collision_pending\""),
            (SignoffState::Superseded, "\"superseded\""),
        ];
        for (variant, expected) in cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }
    }

    #[test]
    fn signoff_state_deserializes_from_snake_case() {
        let cases = vec![
            ("\"proposed\"", SignoffState::Proposed),
            ("\"approved\"", SignoffState::Approved),
            ("\"rejected\"", SignoffState::Rejected),
            ("\"collision_pending\"", SignoffState::CollisionPending),
            ("\"superseded\"", SignoffState::Superseded),
        ];
        for (json, expected) in cases {
            assert_eq!(
                serde_json::from_str::<SignoffState>(json).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn signoff_state_rejects_stale_ratified_variant() {
        assert!(serde_json::from_str::<SignoffState>("\"ratified\"").is_err());
    }

    #[test]
    fn compliance_state_serializes_to_snake_case() {
        let cases = vec![
            (ComplianceState::Reflected, "\"reflected\""),
            (ComplianceState::Partial, "\"partial\""),
            (ComplianceState::Drifted, "\"drifted\""),
            (ComplianceState::Pending, "\"pending\""),
            (ComplianceState::Ungrounded, "\"ungrounded\""),
        ];
        for (variant, expected) in cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }
    }

    #[test]
    fn compliance_state_deserializes_from_snake_case() {
        let cases = vec![
            ("\"reflected\"", ComplianceState::Reflected),
            ("\"partial\"", ComplianceState::Partial),
            ("\"drifted\"", ComplianceState::Drifted),
            ("\"pending\"", ComplianceState::Pending),
            ("\"ungrounded\"", ComplianceState::Ungrounded),
        ];
        for (json, expected) in cases {
            assert_eq!(
                serde_json::from_str::<ComplianceState>(json).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn context_disposition_serializes_to_snake_case() {
        let cases = vec![
            (ContextDisposition::RawSource, "\"raw_source\""),
            (
                ContextDisposition::CandidateContext,
                "\"candidate_context\"",
            ),
            (ContextDisposition::TrackedDecision, "\"tracked_decision\""),
        ];
        for (variant, expected) in cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }
    }

    #[test]
    fn context_disposition_default_is_raw_source() {
        assert_eq!(ContextDisposition::default(), ContextDisposition::RawSource);
    }

    #[test]
    fn freshness_action_serializes_to_snake_case() {
        let cases = vec![
            (FreshnessAction::RefreshSource, "\"refresh_source\""),
            (FreshnessAction::RevalidateBinding, "\"revalidate_binding\""),
            (FreshnessAction::MarkReviewed, "\"mark_reviewed\""),
            (FreshnessAction::Untrack, "\"untrack\""),
        ];
        for (variant, expected) in cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }
    }

    #[test]
    fn code_evidence_action_serializes_to_snake_case() {
        let cases = vec![
            (CodeEvidenceAction::ViewProvenance, "\"view_provenance\""),
            (CodeEvidenceAction::Revalidate, "\"revalidate\""),
            (CodeEvidenceAction::KeepSourceOnly, "\"keep_source_only\""),
            (CodeEvidenceAction::RebuildGraph, "\"rebuild_graph\""),
            (CodeEvidenceAction::ChooseTarget, "\"choose_target\""),
            (CodeEvidenceAction::ValidateExactly, "\"validate_exactly\""),
        ];
        for (variant, expected) in cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }
    }

    #[test]
    fn decision_command_kind_includes_refresh_and_untrack() {
        let refresh = serde_json::to_string(&DecisionCommandKind::RefreshSource).unwrap();
        assert_eq!(refresh, "\"refresh_source\"");
        let untrack = serde_json::to_string(&DecisionCommandKind::UntrackDecision).unwrap();
        assert_eq!(untrack, "\"untrack_decision\"");
    }
}
