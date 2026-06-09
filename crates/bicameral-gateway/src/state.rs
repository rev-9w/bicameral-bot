//! Shared application state for the gateway.

use bicameral_api::candidate::{Decision, DecisionCandidate};
use bicameral_api::event_store::{
    EventStoreAdapter, EventStoreEntry, EventStoreError, SubstrateCapability, SubstrateHealth,
    SubstrateKind,
};
use bicameral_api::evidence::{BindingEvidence, EvidenceReference, SourceEvidence};
use bicameral_api::review::ReviewState;
use bicameral_api::source::{Source as SourceRecord, SourceSnapshot as SnapshotRecord};
use bicameral_audit::AuditStore;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;
use uuid::Uuid;

/// Simple token-bucket rate limiter for the ingest endpoint.
///
/// Uses atomic operations for lock-free check-and-refill.
/// Tokens refill at `refill_per_sec` per second up to `burst`.
pub struct TokenBucket {
    /// Available tokens × 1000 (fixed-point to avoid floats in atomics).
    tokens_milli: AtomicU64,
    last_refill_ms: AtomicU64,
    burst_milli: u64,
    refill_per_ms: u64,
}

impl TokenBucket {
    pub fn new(burst: u32, refill_per_sec: u32) -> Self {
        let burst_milli = u64::from(burst) * 1000;
        Self {
            tokens_milli: AtomicU64::new(burst_milli),
            last_refill_ms: AtomicU64::new(Self::now_ms()),
            burst_milli,
            refill_per_ms: u64::from(refill_per_sec),
        }
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    /// Try to consume one token. Returns `true` if allowed, `false` if rate-limited.
    pub fn check(&self) -> bool {
        let now = Self::now_ms();
        let last = self.last_refill_ms.load(Ordering::Relaxed);
        let elapsed = now.saturating_sub(last);

        if elapsed > 0 {
            let refill = elapsed * self.refill_per_ms;
            let current = self.tokens_milli.load(Ordering::Relaxed);
            let new_tokens = (current + refill).min(self.burst_milli);
            self.tokens_milli.store(new_tokens, Ordering::Relaxed);
            self.last_refill_ms.store(now, Ordering::Relaxed);
        }

        let current = self.tokens_milli.load(Ordering::Relaxed);
        if current >= 1000 {
            self.tokens_milli.fetch_sub(1000, Ordering::Relaxed);
            true
        } else {
            false
        }
    }
}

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

/// Ingest rate limit: requests per second.
const INGEST_RATE_PER_SECOND: u32 = 10;

/// Ingest rate limit: burst capacity.
const INGEST_BURST_SIZE: u32 = 20;

/// Shared state accessible by all gateway route handlers.
#[derive(Clone)]
pub struct AppState {
    pub candidates: Arc<RwLock<HashMap<Uuid, DecisionCandidate>>>,
    pub decisions: Arc<RwLock<HashMap<Uuid, Decision>>>,
    pub reviews: Arc<RwLock<HashMap<Uuid, ReviewState>>>,
    pub sources: Arc<RwLock<HashMap<String, SourceRecord>>>,
    pub snapshots: Arc<RwLock<HashMap<String, SnapshotRecord>>>,
    pub evidence: Arc<RwLock<HashMap<Uuid, SourceEvidence>>>,
    /// Typed evidence references (MCP sessions, tool calls, command output, etc.).
    pub evidence_references: Arc<RwLock<HashMap<Uuid, EvidenceReference>>>,
    /// Binding evidence grouped by decision ID.
    pub bindings: Arc<RwLock<HashMap<Uuid, Vec<BindingEvidence>>>>,
    /// Content hashes recorded at bind time, keyed by `BindingEvidence.id`.
    pub binding_content_hashes: Arc<RwLock<HashMap<Uuid, Option<String>>>>,
    pub event_store: Arc<GatewayEventStore>,
    pub audit: Arc<RwLock<AuditStore>>,
    /// Token-bucket rate limiter for the ingest endpoint.
    pub ingest_rate_limiter: Arc<TokenBucket>,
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
            evidence_references: Arc::new(RwLock::new(HashMap::new())),
            bindings: Arc::new(RwLock::new(HashMap::new())),
            binding_content_hashes: Arc::new(RwLock::new(HashMap::new())),
            event_store: Arc::new(GatewayEventStore::new()),
            audit: Arc::new(RwLock::new(audit)),
            ingest_rate_limiter: Arc::new(TokenBucket::new(
                INGEST_BURST_SIZE,
                INGEST_RATE_PER_SECOND,
            )),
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
