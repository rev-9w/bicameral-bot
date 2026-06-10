//! Event-store adapter trait and types.
//!
//! The event store is the substrate-neutral materialization boundary.
//! Accepted governance results are materialized here — and only here.
//! No ingest handler, mod, or gateway route may write canonical decisions
//! directly; they must go through governance and then the event-store adapter.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Substrate-neutral event store adapter trait.
///
/// Implementations may back onto git (JSONL event log in a repo), a local
/// folder compatible with Google Drive sync, or future cloud substrates.
/// The interface must not hardcode git assumptions.
pub trait EventStoreAdapter: Send + Sync {
    /// Append an accepted event to the store.
    fn append(&self, entry: EventStoreEntry) -> Result<(), EventStoreError>;

    /// Replay all events in order.
    fn replay(&self) -> Result<Vec<EventStoreEntry>, EventStoreError>;

    /// Get the current substrate kind.
    fn substrate_kind(&self) -> SubstrateKind;

    /// Check connectivity/freshness of the substrate.
    fn health_check(&self) -> Result<SubstrateHealth, EventStoreError>;

    /// Declare the optional capabilities this substrate supports beyond
    /// the baseline append/replay/health contract.
    fn capabilities(&self) -> BTreeSet<SubstrateCapability>;
}

/// A single entry in the event store.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventStoreEntry {
    pub id: Uuid,
    pub event_type: EventType,
    pub payload: serde_json::Value,
    pub timestamp: DateTime<Utc>,
    pub actor: String,
    pub governance_result_id: Option<Uuid>,
}

impl EventStoreEntry {
    pub fn new(event_type: EventType, payload: serde_json::Value, actor: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            event_type,
            payload,
            timestamp: Utc::now(),
            actor,
            governance_result_id: None,
        }
    }
}

/// Event types aligned with MCP v0.2 spec §4.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    /// Candidate ingested with source evidence.
    Ingest,
    /// Candidate accepted → promoted to Decision(proposed).
    AcceptCandidate,
    /// Candidate rejected by governance or human.
    RejectCandidate,
    /// Decision signoff approved → Decision(approved).
    ///
    /// Ownership approval only — does not imply compliance, enforcement,
    /// or code readiness (ADR-0022).
    ApproveSignoff,
    /// Decision signoff rejected (ownership rejection only).
    RejectSignoff,
    /// Compliance state resolved (reflected/partial/drifted).
    ResolveCompliance,
    /// Decision bound to code region.
    BindToCode,
    /// Decision superseded by a newer decision.
    SupersedeDecision,
    /// Binding revalidated or replaced at a later snapshot.
    RevalidateBinding,
    /// Candidate edited (title/body changed).
    EditCandidate,
    /// Decision tracking stopped — automatic refresh ceases for this Decision.
    ///
    /// Emitted by `reject_signoff`, `supersede_decision`, explicit user
    /// untrack, or a future demotion policy. Evidence may go stale without
    /// creating a governance failure.
    UntrackSource,
    // Legacy variants kept for backward-compatible replay.
    DecisionAccepted,
    DecisionRejected,
    EvidenceAttached,
    ReviewCompleted,
    PolicyUpdated,
}

/// Which substrate backs the event store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubstrateKind {
    /// Git-backed JSONL event log in a repository.
    Git,
    /// Local folder compatible with Google Drive sync.
    DriveFolder,
    /// In-memory (testing only).
    Memory,
}

impl std::fmt::Display for SubstrateKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Git => write!(f, "git"),
            Self::DriveFolder => write!(f, "drive_folder"),
            Self::Memory => write!(f, "memory"),
        }
    }
}

impl std::fmt::Display for SubstrateCapability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DurableReplay => write!(f, "durable_replay"),
            Self::BranchLocalProposals => write!(f, "branch_local_proposals"),
            Self::PrNativeReview => write!(f, "pr_native_review"),
            Self::NativeMergeConflictResolution => {
                write!(f, "native_merge_conflict_resolution")
            }
            Self::CiMergeGateEnforcement => write!(f, "ci_merge_gate_enforcement"),
        }
    }
}

/// Optional capabilities a substrate may advertise beyond the baseline
/// append/replay/health contract.
///
/// The baseline contract (append, replay, health_check) is always present on
/// every `EventStoreAdapter`. Capabilities declared here represent additional
/// substrate-specific behaviors that higher layers can query at runtime to
/// decide which governance or resolution workflows are available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubstrateCapability {
    /// Events survive process restarts and are recoverable from durable storage.
    DurableReplay,
    /// The substrate supports branch-local proposal isolation (e.g. git branches).
    BranchLocalProposals,
    /// Review discussion is native to the substrate (e.g. GitHub PR reviews).
    PrNativeReview,
    /// The substrate can detect and surface merge conflicts natively.
    NativeMergeConflictResolution,
    /// CI or merge-gate enforcement is available on the substrate.
    CiMergeGateEnforcement,
}

/// Freshness assessment of the substrate's local state.
///
/// Used by shared-store substrates (Drive, future cloud adapters) to surface
/// staleness, offline state, and sync-unknown conditions. Git substrates
/// typically report `Fresh` because the working copy is the authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreshnessState {
    /// Local data is current (sync marker within threshold).
    Fresh,
    /// Sync marker exists but is older than the configured threshold.
    Stale,
    /// Folder exists but no sync marker — freshness cannot be determined.
    Unknown,
    /// Folder is not reachable or does not exist.
    Offline,
}

/// Health/freshness status of the event-store substrate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubstrateHealth {
    pub kind: SubstrateKind,
    pub reachable: bool,
    pub last_synced: Option<DateTime<Utc>>,
    pub entry_count: usize,
    #[serde(default)]
    pub freshness: Option<FreshnessState>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub capabilities: BTreeSet<SubstrateCapability>,
}

/// Portable ingest event payload — the domain data recorded in an `Ingest` event.
///
/// Uses portable identifiers (source URI, snapshot content-address, evidence UUID)
/// rather than substrate-specific paths. Each adapter decides how and where to
/// materialize retained content.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestPayload {
    pub source: crate::source::Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<crate::source::SourceSnapshot>,
    pub evidence: Vec<crate::evidence::SourceEvidence>,
    pub candidate: crate::candidate::DecisionCandidate,
    /// Typed evidence references (MCP sessions, tool calls, command output,
    /// transcript segments, etc.). These carry `SourceKind` and optional
    /// kind-specific pointer/metadata, preserving the evidence chain from
    /// source capture through to promoted Decisions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_references: Vec<crate::evidence::EvidenceReference>,
}

/// Payload for a `BindToCode` event — verified file/range binding evidence.
///
/// Only verified `GraphEvidenceState` may produce a materialized binding.
/// The payload preserves the snapshot identity used during validation so
/// replay and audit can detect stale or mismatched evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BindToCodePayload {
    pub decision_id: uuid::Uuid,
    pub binding: crate::evidence::BindingEvidence,
    pub graph_snapshot_id: String,
    pub validated_sha: String,
    pub evidence_state: crate::evidence::GraphEvidenceState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_start: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_end: Option<u32>,
}

/// Payload for a `ResolveCompliance` event — records the evaluated compliance
/// state for a decision based on its bindings and current grounding evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveCompliancePayload {
    pub decision_id: uuid::Uuid,
    pub compliance_state: crate::dashboard::ComplianceState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Payload for a `RevalidateBinding` event — binding revalidation or replacement.
///
/// Preserves old `BindingEvidence` records immutably. Replay accumulates
/// lineage/revalidation history rather than mutating prior events. A
/// revalidation at a later verified snapshot does not create a duplicate
/// initial binding; it extends the binding's audit trail.
///
/// Failed or non-verified revalidation remains distinguishable from a durable
/// accepted revalidation via `RevalidationOutcome`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevalidateBindingPayload {
    /// The decision this binding belongs to.
    pub decision_id: uuid::Uuid,
    /// The binding being revalidated (the original/prior binding id).
    pub binding_id: uuid::Uuid,
    /// Root binding id in a lineage chain (equals `binding_id` for first revalidation).
    pub root_binding_id: uuid::Uuid,
    /// Binding type/target kind from the original binding.
    pub binding_type: crate::evidence::BindingType,
    /// Target string from the binding (file path, symbol, etc.).
    pub target: String,
    /// Graph snapshot id at which the original binding was created.
    pub original_graph_snapshot_id: String,
    /// Git SHA at which the original binding was validated.
    pub original_validated_sha: String,
    /// Graph snapshot id at which this revalidation was performed.
    pub current_graph_snapshot_id: String,
    /// Git SHA at which this revalidation was performed.
    pub current_validated_sha: String,
    /// Evidence state from the revalidation inspection.
    pub evidence_state: crate::evidence::GraphEvidenceState,
    /// Content hash of the file/range at revalidation time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    /// Line range start at revalidation time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_start: Option<u32>,
    /// Line range end at revalidation time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_end: Option<u32>,
    /// Outcome of the revalidation attempt.
    pub outcome: RevalidationOutcome,
    /// Symbol identity fields for symbol bindings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol_identity: Option<SymbolIdentity>,
    /// If this revalidation produces a replacement binding, its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replacement_binding_id: Option<uuid::Uuid>,
    /// Governance result that authorized this revalidation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub governance_id: Option<uuid::Uuid>,
}

/// Outcome of a binding revalidation attempt.
///
/// Distinguishes durable accepted revalidation from failed/non-verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevalidationOutcome {
    /// Binding confirmed valid at the new snapshot (durable accepted).
    Confirmed,
    /// Binding replaced — a new binding supersedes at the new snapshot.
    Replaced,
    /// Revalidation failed — evidence not verified at the new snapshot.
    Failed,
    /// Revalidation could not be performed (stale index, unsupported, etc.).
    Inconclusive,
}

/// Symbol identity fields carried when symbol bindings are involved.
///
/// Provides stable identity for tracking symbol renames and structural changes
/// across snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolIdentity {
    /// Symbol name (unqualified).
    pub symbol_name: String,
    /// Fully qualified name when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qualified_name: Option<String>,
    /// Structural hash for rename-resilient identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structural_hash: Option<String>,
    /// Resolver identity (e.g. tree-sitter parser version + query).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolver_identity: Option<String>,
    /// Parser metadata (language, version).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parser_metadata: Option<String>,
}

/// Payload for an `UntrackSource` event — stops automatic refresh for a Decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UntrackSourcePayload {
    pub decision_id: uuid::Uuid,
    /// Why tracking was stopped. Informational for audit trail.
    pub reason: UntrackReason,
    /// Optional free-form detail for the audit log.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Why automatic refresh tracking was stopped for a Decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UntrackReason {
    /// Signoff was rejected by a reviewer.
    SignoffRejected,
    /// Decision was superseded by a newer Decision.
    Superseded,
    /// Explicit user or policy request to stop tracking.
    ExplicitUntrack,
    /// Future demotion policy (placeholder).
    DemotionPolicy,
}

/// Typed reason for rejecting an ingest request at the governance gate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestRejection {
    pub reason: IngestRejectionReason,
    pub message: String,
}

/// Why an ingest request was rejected before it could become a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IngestRejectionReason {
    EmptyEvidence,
    InvalidPayload,
    GovernanceRejected,
    /// Payload contains sensitive data (secret/PHI/PAN). HARD gate — non-bypassable.
    SensitiveData,
    /// Payload contains prompt-injection canary markers. HARD gate.
    InjectionCanary,
    /// Rate limit exceeded — token bucket exhausted.
    RateLimitExceeded,
}

/// Errors from event-store operations.
#[derive(Debug, Clone, thiserror::Error)]
pub enum EventStoreError {
    #[error("substrate not reachable: {reason}")]
    Unreachable { reason: String },
    #[error("serialization error: {reason}")]
    Serialization { reason: String },
    #[error("io error: {reason}")]
    Io { reason: String },
    #[error("conflict: {reason}")]
    Conflict { reason: String },
}
