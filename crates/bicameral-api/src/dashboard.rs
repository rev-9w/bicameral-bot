//! Dashboard API contract types — typed payloads for the two-page dashboard.
//!
//! These types match the ADR-0006 data contracts and the Svelte dashboard's
//! TypeScript definitions. The gateway serves these as JSON from
//! `/api/v1/dashboard/*` endpoints.

use crate::candidate::ReviewLifecycleState;
use crate::evidence::GraphReadinessView;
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
    Decision(LedgerDecision),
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
}
