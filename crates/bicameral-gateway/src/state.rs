//! Shared application state for the gateway.

use bicameral_api::candidate::{Decision, DecisionCandidate};
use bicameral_api::event_store::{
    EventStoreAdapter, EventStoreEntry, EventStoreError, SubstrateCapability, SubstrateHealth,
    SubstrateKind,
};
use bicameral_api::evidence::{BindingEvidence, SourceEvidence};
use bicameral_api::review::ReviewState;
use bicameral_api::source::{Source as SourceRecord, SourceSnapshot as SnapshotRecord};
use bicameral_audit::AuditStore;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;
use uuid::Uuid;

/// In-memory event store for the gateway process.
///
/// Uses a sync Mutex (not tokio RwLock) because EventStoreAdapter is not async
/// and the critical section is tiny (Vec push / clone).
pub struct GatewayEventStore {
    entries: Mutex<Vec<EventStoreEntry>>,
}

impl Default for GatewayEventStore {
    fn default() -> Self {
        Self::new()
    }
}

impl GatewayEventStore {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(Vec::new()),
        }
    }
}

impl EventStoreAdapter for GatewayEventStore {
    fn append(&self, entry: EventStoreEntry) -> Result<(), EventStoreError> {
        self.entries
            .lock()
            .map_err(|e| EventStoreError::Io {
                reason: e.to_string(),
            })?
            .push(entry);
        Ok(())
    }

    fn replay(&self) -> Result<Vec<EventStoreEntry>, EventStoreError> {
        Ok(self
            .entries
            .lock()
            .map_err(|e| EventStoreError::Io {
                reason: e.to_string(),
            })?
            .clone())
    }

    fn substrate_kind(&self) -> SubstrateKind {
        SubstrateKind::Memory
    }

    fn health_check(&self) -> Result<SubstrateHealth, EventStoreError> {
        let count = self.entries.lock().map(|e| e.len()).unwrap_or(0);
        Ok(SubstrateHealth {
            kind: SubstrateKind::Memory,
            reachable: true,
            last_synced: None,
            entry_count: count,
            freshness: None,
            warnings: Vec::new(),
            capabilities: self.capabilities(),
        })
    }

    fn capabilities(&self) -> BTreeSet<SubstrateCapability> {
        BTreeSet::new()
    }
}

/// Shared state accessible by all gateway route handlers.
#[derive(Clone)]
pub struct AppState {
    pub candidates: Arc<RwLock<HashMap<Uuid, DecisionCandidate>>>,
    pub decisions: Arc<RwLock<HashMap<Uuid, Decision>>>,
    pub reviews: Arc<RwLock<HashMap<Uuid, ReviewState>>>,
    pub sources: Arc<RwLock<HashMap<String, SourceRecord>>>,
    pub snapshots: Arc<RwLock<HashMap<String, SnapshotRecord>>>,
    pub evidence: Arc<RwLock<HashMap<Uuid, SourceEvidence>>>,
    /// Binding evidence grouped by decision ID.
    pub bindings: Arc<RwLock<HashMap<Uuid, Vec<BindingEvidence>>>>,
    /// Content hashes recorded at bind time, keyed by `BindingEvidence.id`.
    pub binding_content_hashes: Arc<RwLock<HashMap<Uuid, Option<String>>>>,
    pub event_store: Arc<GatewayEventStore>,
    pub audit: Arc<RwLock<AuditStore>>,
}

impl AppState {
    pub fn new(audit: AuditStore) -> Self {
        Self {
            candidates: Arc::new(RwLock::new(HashMap::new())),
            decisions: Arc::new(RwLock::new(HashMap::new())),
            reviews: Arc::new(RwLock::new(HashMap::new())),
            sources: Arc::new(RwLock::new(HashMap::new())),
            snapshots: Arc::new(RwLock::new(HashMap::new())),
            evidence: Arc::new(RwLock::new(HashMap::new())),
            bindings: Arc::new(RwLock::new(HashMap::new())),
            binding_content_hashes: Arc::new(RwLock::new(HashMap::new())),
            event_store: Arc::new(GatewayEventStore::new()),
            audit: Arc::new(RwLock::new(audit)),
        }
    }

    /// Hydrate in-memory maps from replayed event-store state.
    ///
    /// Called on daemon startup so the dashboard reflects previously
    /// persisted events after a restart/replay cycle.
    #[allow(clippy::too_many_arguments)]
    pub async fn hydrate(
        &self,
        replayed_sources: HashMap<String, SourceRecord>,
        replayed_snapshots: HashMap<String, SnapshotRecord>,
        replayed_evidence: HashMap<Uuid, SourceEvidence>,
        replayed_candidates: HashMap<Uuid, DecisionCandidate>,
        replayed_decisions: HashMap<Uuid, Decision>,
        replayed_bindings: HashMap<Uuid, Vec<BindingEvidence>>,
        replayed_content_hashes: HashMap<Uuid, Option<String>>,
    ) {
        let mut sources = self.sources.write().await;
        for (k, v) in replayed_sources {
            sources.insert(k, v);
        }

        let mut snapshots = self.snapshots.write().await;
        for (k, v) in replayed_snapshots {
            snapshots.insert(k, v);
        }

        let mut evidence = self.evidence.write().await;
        for (k, v) in replayed_evidence {
            evidence.insert(k, v);
        }

        let mut candidates = self.candidates.write().await;
        for (k, v) in replayed_candidates {
            candidates.insert(k, v);
        }

        let mut decisions = self.decisions.write().await;
        for (k, v) in replayed_decisions {
            decisions.insert(k, v);
        }

        let mut bindings = self.bindings.write().await;
        for (k, v) in replayed_bindings {
            bindings.insert(k, v);
        }

        let mut content_hashes = self.binding_content_hashes.write().await;
        for (k, v) in replayed_content_hashes {
            content_hashes.insert(k, v);
        }
    }
}
