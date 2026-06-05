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
    ApproveSignoff,
    /// Decision signoff rejected.
    RejectSignoff,
    /// Compliance state resolved (reflected/partial/drifted).
    ResolveCompliance,
    /// Decision bound to code region.
    BindToCode,
    /// Decision superseded by a newer decision.
    SupersedeDecision,
    /// Candidate edited (title/body changed).
    EditCandidate,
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
