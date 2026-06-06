//! Protocol types for the Bicameral governance runtime.
//!
//! This crate defines the typed objects that flow through the Bicameral system:
//! decision candidates, source/binding evidence, review commands, governance
//! results, and audit receipts.
//!
//! Derived from ZeroClaw's API layer, narrowed to Bicameral's governance domain.
//! See NOTICE and runtime/UPSTREAM-ZEROCLAW.md for attribution.

pub mod candidate;
pub mod dashboard;
pub mod dispatch;
pub mod event_store;
pub mod evidence;
pub mod governance;
pub mod review;
pub mod source;
pub mod tool_request;

pub use candidate::{
    CandidateState, Decision, DecisionCandidate, DecisionLevel, ExtractionConfidence,
    ReviewLifecycleState,
};
pub use dispatch::{
    authenticate, command_scope, dispatch_response, granted_capabilities, required_capability,
    Capability, CommandScope, DispatchCase, TransitionCheck,
};
pub use event_store::{
    BindToCodePayload, EventStoreAdapter, EventStoreEntry, EventStoreError, IngestPayload,
    IngestRejection, IngestRejectionReason, RevalidateBindingPayload, RevalidationOutcome,
    SubstrateCapability, SubstrateKind, SymbolIdentity,
};
pub use evidence::{
    BindingEvidence, FileInspectionResult, GraphEvidenceState, GraphReadiness, GraphReadinessView,
    GraphSnapshot, IndexSource, RustCaptureKind, SnapshotResolution, SourceEvidence, SymbolKind,
    SymbolLanguage, SymbolOccurrence, SymbolResolutionResult,
};
pub use governance::{GovernancePolicy, GovernanceResult, GovernanceVerdict};
pub use review::{ReviewCommand, ReviewCommandKind, ReviewState};
pub use tool_request::{
    AuthMethod, AuthorityContext, ExternalIngestEnvelope, ToolCommand, ToolRequest, ToolResponse,
    ToolResponseStatus,
};
