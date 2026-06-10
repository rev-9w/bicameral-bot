//! Local daemon, service lifecycle, and governance engine for Bicameral.
//!
//! The runtime provides the "boring middle": daemon lifecycle, signal handling,
//! governance policy evaluation, event-store substrate management, and the
//! coordination that ties gateway, mods, and audit together.
//!
//! Derived from ZeroClaw's runtime layer (daemon, service, approval, SOP).
//! See NOTICE and runtime/UPSTREAM-ZEROCLAW.md for attribution.

pub mod bind_to_code;
pub mod code_source_refresh;
pub mod compliance;
pub mod daemon;
pub mod event_store_adapters;
pub mod governance;
pub mod graph_readiness_view;
pub mod grounding;
pub mod history;
pub mod preflight;
pub mod refresh;
pub mod replay;
pub mod search;
pub mod service;
pub mod symbol_resolver;
pub mod update;

pub use bind_to_code::{
    bind_symbol_to_code, bind_to_code as bind_to_code_fn, BindToCodeRequest, BindToCodeResult,
};
pub use compliance::{
    evaluate_without_inspector, signoff_is_not_compliance_proof, BindingVerdict,
    ComplianceEvaluator, ComplianceVerdict,
};
pub use daemon::{DaemonConfig, DaemonExit};
pub use governance::GovernanceEngine;
pub use graph_readiness_view::{
    build_readiness_view, compliance_for_readiness, is_non_verified_graph_state,
    is_verified_evidence, lifecycle_gate, validate_signoff_not_from_graph_grounding,
};
pub use grounding::{FileInspector, GroundingError, SnapshotResolver};
// Re-export snapshot resolution types from the API crate for convenience.
pub use bicameral_api::evidence::{
    CodeSourceCurrentness, CodeSourceRefreshResult, GraphReadiness, SnapshotResolution,
};
pub use code_source_refresh::{
    currentness_for_readiness, evaluate_binding_currentness, evaluate_decision_bindings,
};
pub use history::{query_history, HistoryQuery, HistoryResponse};
pub use preflight::{
    query_preflight, query_preflight_progressive, PreflightGraphContext, PreflightQuery,
    PreflightReadiness, PreflightRelevance, PreflightResponse, SnapshotScopeEntry,
    UnknownScopeEntry,
};
pub use refresh::{is_auto_eligible, query_refresh_eligible, RefreshEntry, RefreshMode};
pub use replay::{replay_from_adapter, ReplayedState};
pub use search::{query_search, SearchQuery, SearchResponse};
pub use symbol_resolver::RustSymbolResolver;
