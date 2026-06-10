//! Gateway route definitions.
//!
//! Implements the v0.2 spec contracts: evidence-based ingest, promotion path
//! (accept_candidate → Decision), dashboard wiring to materialized state.

use crate::canary_patterns;
use crate::sensitive_patterns;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use bicameral_api::candidate::{CandidateState, Decision, DecisionCandidate, ReviewLifecycleState};
use bicameral_api::dashboard::{
    CandidateCommandKind, CandidatePreview, DashboardReviewCommand, DecisionCommandKind,
    IngestionGateItem, LedgerCandidate, LedgerDecision, LedgerReviewItem, SignoffState,
};
use bicameral_api::event_store::{
    BindToCodePayload, EventStoreAdapter, EventStoreEntry, EventType, IngestPayload,
    IngestRejection, IngestRejectionReason,
};
use bicameral_api::evidence::{GraphEvidenceState, SourceEvidence};
use bicameral_api::review::{ReviewCommand, ReviewState, ReviewStatus};
use bicameral_api::source::{Source, SourceEvidenceRef, SourceFreshness, SourceSnapshot};
use bicameral_audit::receipt::AuditAction;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

// ── Health routes ────────────────────────────────────────────────

pub fn health_routes() -> Router<AppState> {
    Router::new().route("/health", get(health_check))
}

async fn health_check() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

#[derive(Serialize)]
struct HealthResponse {
    status: String,
    version: String,
}

// ── Ingest routes ────────────────────────────────────────────────

pub fn ingest_routes() -> Router<AppState> {
    Router::new().route("/api/v1/ingest", post(ingest_candidate))
}

/// Ingest request aligned with MCP v0.2 spec §2.2 `bicameral.ingest`.
///
/// Accepts source + snapshot + evidence + candidate fields. Source/snapshot/evidence
/// are optional for backward compatibility — plain title+description ingest still works.
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub struct IngestRequest {
    title: String,
    description: String,
    #[serde(default)]
    level: Option<bicameral_api::candidate::DecisionLevel>,
    source: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    source_type: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    snapshot_content: Option<String>,
    #[serde(default)]
    evidence: Vec<IngestEvidenceItem>,
    /// Typed source surface classification (e.g. `mcp_session`, `command_run`).
    ///
    /// When provided, the resulting `Source` carries a `SourceKind` so
    /// downstream consumers can distinguish MCP sessions, command runs,
    /// tracker issues, etc. without relying on the free-form `source_type`.
    #[serde(default)]
    source_kind: Option<bicameral_api::source::SourceKind>,
    /// Typed evidence references into the source snapshot.
    ///
    /// These carry `source_kind`, optional `pointer` (kind-specific locator),
    /// and optional `metadata` for MCP session turns, tool call output,
    /// command output, transcript segments, etc. They complement the legacy
    /// span-based `evidence` field.
    #[serde(default)]
    evidence_references: Vec<IngestEvidenceReferenceItem>,
}

/// A typed evidence reference item within an ingest submission.
///
/// Represents a citation into a `SourceSnapshot` with `SourceKind`-specific
/// pointer and metadata (e.g. MCP tool call ID, command exit code).
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub struct IngestEvidenceReferenceItem {
    /// Classification of the source surface this reference cites.
    pub source_kind: bicameral_api::source::SourceKind,
    /// Canonical excerpt of the cited content.
    pub excerpt: String,
    /// Kind-specific locator into the snapshot (e.g. JSON path, tool-call
    /// ID, byte offset, line range).
    #[serde(default)]
    pub pointer: Option<String>,
    /// Optional metadata for kind-specific details (e.g. MCP session turn
    /// index, command exit code, diff hunk header).
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub struct IngestEvidenceItem {
    #[serde(default)]
    span_start: Option<usize>,
    #[serde(default)]
    span_end: Option<usize>,
    excerpt: String,
    #[serde(default = "default_confidence")]
    confidence: f64,
}

fn default_confidence() -> f64 {
    0.5
}

/// Deterministic heuristic for decision level when the caller omits it.
///
/// Ports MCP #340 `_classify_decision_level` rules:
/// 1. Product source (transcript, notion, slack, document) → Product (L1).
/// 2. Implementation source (implementation_choice, agent_session) → Implementation (L3).
/// 3. Fallback → Architecture (L2).
fn classify_decision_level(source_type: &str) -> bicameral_api::candidate::DecisionLevel {
    use bicameral_api::candidate::DecisionLevel;
    match source_type {
        "transcript" | "notion" | "slack" | "document" => DecisionLevel::Product,
        "implementation_choice" | "agent_session" => DecisionLevel::Implementation,
        _ => DecisionLevel::Architecture,
    }
}

/// Ingest response aligned with MCP v0.2 spec §2.2.
#[derive(Serialize, schemars::JsonSchema)]
pub struct IngestResponse {
    source_id: String,
    snapshot_id: Option<String>,
    evidence_ids: Vec<String>,
    /// IDs of typed `EvidenceReference` items created from `evidence_references`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    evidence_reference_ids: Vec<String>,
    candidate_ids: Vec<String>,
    governance_results: Vec<IngestGovernanceResult>,
}

#[derive(Serialize, schemars::JsonSchema)]
pub struct IngestGovernanceResult {
    candidate_id: String,
    action: String,
    reason: String,
    review_state: ReviewLifecycleState,
    candidate_state: CandidateState,
}

async fn ingest_candidate(
    State(state): State<AppState>,
    Json(req): Json<IngestRequest>,
) -> Result<(StatusCode, Json<IngestResponse>), (StatusCode, Json<IngestRejection>)> {
    // Gate: rate limit (token bucket — fail-fast before any materialization).
    if !state.ingest_rate_limiter.check() {
        tracing::warn!("Ingest rate limit exceeded");
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(IngestRejection {
                reason: IngestRejectionReason::RateLimitExceeded,
                message: "Rate limit exceeded — try again later".to_string(),
            }),
        ));
    }

    // Gate: reject empty evidence with a typed governance reason.
    if req.evidence.is_empty() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(IngestRejection {
                reason: IngestRejectionReason::EmptyEvidence,
                message: "At least one evidence item is required for ingest".to_string(),
            }),
        ));
    }

    // Gate: injection canary detection (HARD — fail-fast, non-bypassable).
    let serialized = serde_json::to_string(&req).unwrap_or_default();
    let canary_hits = canary_patterns::detect_canaries(&serialized);
    if !canary_hits.is_empty() {
        let first = &canary_hits[0];
        tracing::warn!(
            category = first.category,
            total_hits = canary_hits.len(),
            "Injection canary triggered on ingest payload"
        );
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(IngestRejection {
                reason: IngestRejectionReason::InjectionCanary,
                message: format!(
                    "Injection canary match: category={}, hits={}, catalog={}",
                    first.category,
                    canary_hits.len(),
                    canary_patterns::CATALOG_VERSION,
                ),
            }),
        ));
    }

    // Gate: sensitive-data detection (HARD — fail-fast, non-bypassable).
    let sensitive_hits = sensitive_patterns::detect_sensitive(&serialized);
    if !sensitive_hits.is_empty() {
        let first = &sensitive_hits[0];
        tracing::warn!(
            cls = first.cls,
            total_hits = sensitive_hits.len(),
            "Sensitive data detected in ingest payload"
        );
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(IngestRejection {
                reason: IngestRejectionReason::SensitiveData,
                message: format!(
                    "Sensitive data detected: class={}, excerpt={}, catalog={}",
                    first.cls,
                    first.match_excerpt,
                    sensitive_patterns::CATALOG_VERSION,
                ),
            }),
        ));
    }

    let source_uri = req.source.clone();
    let source_type = req
        .source_type
        .clone()
        .unwrap_or_else(|| "manual".to_string());

    // Infer decision level when omitted (ports MCP #340 heuristic).
    let level = req
        .level
        .unwrap_or_else(|| classify_decision_level(&source_type));

    // 1. Build Source (portable identifier — URI, not path)
    let source_record = Source {
        uri: source_uri.clone(),
        source_type: source_type.clone(),
        label: req.label.clone(),
        source_kind: req.source_kind,
    };

    // 2. Build SourceSnapshot if content provided (content-addressed)
    let snapshot = req.snapshot_content.as_ref().map(|content| {
        let hash = sha256_hex(content);
        let snap_addr = format!("sha256:{}", hash);
        SourceSnapshot {
            snapshot_addr: snap_addr,
            snapshot_ref: source_uri.clone(),
            captured_at: chrono::Utc::now(),
            content: Some(content.clone()),
            content_hash: Some(hash),
            capture_method: None,
        }
    });
    let snapshot_addr = snapshot.as_ref().map(|s| s.snapshot_addr.clone());

    // 3. Build SourceEvidence items (span defaults: 0..excerpt.len())
    let mut evidence_records: Vec<SourceEvidence> = Vec::new();
    for ev_item in &req.evidence {
        let snap_id = snapshot_addr
            .clone()
            .unwrap_or_else(|| format!("inline:{}", source_uri));
        let span_start = ev_item.span_start.unwrap_or(0);
        let span_end = ev_item.span_end.unwrap_or(ev_item.excerpt.len());
        let ev = SourceEvidence::new(
            snap_id,
            span_start,
            span_end,
            ev_item.excerpt.clone(),
            ev_item.confidence,
        );
        evidence_records.push(ev);
    }

    // 3b. Build typed EvidenceReference items from evidence_references
    let mut evidence_ref_records: Vec<bicameral_api::evidence::EvidenceReference> = Vec::new();
    for ref_item in &req.evidence_references {
        let snap_id = snapshot_addr
            .clone()
            .unwrap_or_else(|| format!("inline:{}", source_uri));
        let mut ev_ref = bicameral_api::evidence::EvidenceReference::new(
            snap_id,
            ref_item.source_kind,
            ref_item.excerpt.clone(),
        );
        ev_ref.pointer = ref_item.pointer.clone();
        ev_ref.metadata = ref_item.metadata.clone();
        evidence_ref_records.push(ev_ref);
    }

    // 4. Build DecisionCandidate with evidence refs
    let mut candidate =
        DecisionCandidate::new(req.title, req.description, level, req.source.clone());
    candidate.tags = req.tags;
    candidate.evidence_refs = evidence_records.iter().map(|e| e.id).collect();
    candidate.evidence_reference_ids = evidence_ref_records.iter().map(|r| r.id).collect();
    let cand_id = candidate.id;

    // 5. Build portable IngestPayload and emit to event store
    let ingest_payload = IngestPayload {
        source: source_record.clone(),
        snapshot: snapshot.clone(),
        evidence: evidence_records.clone(),
        candidate: candidate.clone(),
        evidence_references: evidence_ref_records.clone(),
    };

    let payload_value = serde_json::to_value(&ingest_payload).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(IngestRejection {
                reason: IngestRejectionReason::InvalidPayload,
                message: "Failed to serialize ingest payload".to_string(),
            }),
        )
    })?;

    let entry = EventStoreEntry::new(EventType::Ingest, payload_value, "gateway".to_string());
    state.event_store.append(entry).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(IngestRejection {
                reason: IngestRejectionReason::InvalidPayload,
                message: "Failed to append event to store".to_string(),
            }),
        )
    })?;

    // 6. Materialize into in-memory state
    state
        .sources
        .write()
        .await
        .insert(source_uri.clone(), source_record);
    if let Some(snap) = snapshot {
        state
            .snapshots
            .write()
            .await
            .insert(snap.snapshot_addr.clone(), snap);
    }
    for ev in &evidence_records {
        state.evidence.write().await.insert(ev.id, ev.clone());
    }
    for ev_ref in &evidence_ref_records {
        state
            .evidence_references
            .write()
            .await
            .insert(ev_ref.id, ev_ref.clone());
    }
    state
        .candidates
        .write()
        .await
        .insert(cand_id, candidate.clone());
    let review = ReviewState::new(cand_id);
    state.reviews.write().await.insert(cand_id, review);

    // 7. Audit
    {
        let mut audit = state.audit.write().await;
        let _ = audit.record(
            AuditAction::CandidateIngested,
            "gateway".to_string(),
            Some(cand_id),
            format!("Ingested candidate: {}", candidate.title),
        );
    }

    let evidence_ids: Vec<String> = evidence_records.iter().map(|e| e.id.to_string()).collect();
    let evidence_reference_ids: Vec<String> = evidence_ref_records
        .iter()
        .map(|r| r.id.to_string())
        .collect();
    tracing::info!(candidate_id = %cand_id, evidence_count = evidence_ids.len(), evidence_ref_count = evidence_reference_ids.len(), "Candidate ingested via gateway");

    let response = IngestResponse {
        source_id: source_uri,
        snapshot_id: snapshot_addr,
        evidence_ids,
        evidence_reference_ids,
        candidate_ids: vec![cand_id.to_string()],
        governance_results: vec![IngestGovernanceResult {
            candidate_id: cand_id.to_string(),
            action: "accepted_as_candidate".to_string(),
            reason: "Schema valid, evidence recorded".to_string(),
            review_state: ReviewLifecycleState::Proposed,
            candidate_state: CandidateState::Proposed,
        }],
    };

    Ok((StatusCode::CREATED, Json(response)))
}

// ── Review routes ────────────────────────────────────────────────

pub fn review_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/review", post(submit_review_command))
        .route("/api/v1/review/:id", get(get_review_state))
}

async fn submit_review_command(
    State(state): State<AppState>,
    Json(cmd): Json<ReviewCommand>,
) -> Result<(StatusCode, Json<ReviewState>), StatusCode> {
    let candidate_id = cmd.candidate_id;

    let mut reviews = state.reviews.write().await;
    let review = reviews
        .get_mut(&candidate_id)
        .ok_or(StatusCode::NOT_FOUND)?;

    use bicameral_api::review::ReviewCommandKind;
    match cmd.kind {
        ReviewCommandKind::Submit => {
            review.status = ReviewStatus::InReview;
            review.submitted_at = Some(cmd.issued_at);
        }
        ReviewCommandKind::Approve => {
            review.status = ReviewStatus::Approved;
            review.resolved_at = Some(cmd.issued_at);
            review.resolution = Some(ReviewCommandKind::Approve);
        }
        ReviewCommandKind::Reject => {
            review.status = ReviewStatus::Rejected;
            review.resolved_at = Some(cmd.issued_at);
            review.resolution = Some(ReviewCommandKind::Reject);
        }
        ReviewCommandKind::RequestEvidence => {
            review.status = ReviewStatus::NeedsEvidence;
        }
        ReviewCommandKind::Escalate => {
            review.status = ReviewStatus::Escalated;
        }
    }

    review.history.push(cmd);

    {
        let mut audit = state.audit.write().await;
        let _ = audit.record(
            AuditAction::ReviewCommandIssued,
            "gateway".to_string(),
            Some(candidate_id),
            format!("Review command for candidate {}", candidate_id),
        );
    }

    Ok((StatusCode::OK, Json(review.clone())))
}

async fn get_review_state(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<ReviewState>, StatusCode> {
    let reviews = state.reviews.read().await;
    reviews
        .get(&id)
        .cloned()
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

// ── Status routes ────────────────────────────────────────────────

pub fn status_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/candidates", get(list_candidates))
        .route("/api/v1/status", get(service_status))
}

async fn list_candidates(State(state): State<AppState>) -> Json<Vec<DecisionCandidate>> {
    let candidates = state.candidates.read().await;
    Json(candidates.values().cloned().collect())
}

#[derive(Serialize)]
struct ServiceStatusResponse {
    status: String,
    candidate_count: usize,
    decision_count: usize,
    review_count: usize,
    event_count: usize,
    substrate: SubstrateStatusResponse,
}

#[derive(Serialize)]
struct SubstrateStatusResponse {
    kind: bicameral_api::event_store::SubstrateKind,
    capabilities: Vec<bicameral_api::event_store::SubstrateCapability>,
    explanation: String,
}

async fn service_status(State(state): State<AppState>) -> Json<ServiceStatusResponse> {
    let candidate_count = state.candidates.read().await.len();
    let decision_count = state.decisions.read().await.len();
    let review_count = state.reviews.read().await.len();
    let event_count = state.event_store.replay().map(|e| e.len()).unwrap_or(0);

    let kind = state.event_store.substrate_kind();
    let caps = state.event_store.capabilities();
    let explanation = match kind {
        bicameral_api::event_store::SubstrateKind::Git => {
            if caps
                .contains(&bicameral_api::event_store::SubstrateCapability::CiMergeGateEnforcement)
            {
                "Git substrate with PR-resolution and CI/merge-gate enforcement".to_string()
            } else {
                "Git substrate with PR-resolution capabilities (CI gate not configured)".to_string()
            }
        }
        bicameral_api::event_store::SubstrateKind::DriveFolder => {
            "Drive/basic-store substrate: baseline Decision Ledger (no PR/CI capabilities)"
                .to_string()
        }
        bicameral_api::event_store::SubstrateKind::Memory => {
            "In-memory substrate (testing only, no durable capabilities)".to_string()
        }
    };

    Json(ServiceStatusResponse {
        status: "running".to_string(),
        candidate_count,
        decision_count,
        review_count,
        event_count,
        substrate: SubstrateStatusResponse {
            kind,
            capabilities: caps.into_iter().collect(),
            explanation,
        },
    })
}

// ── Dashboard API routes ─────────────────────────────────────────

pub fn dashboard_api_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/dashboard/ingestion-gate",
            get(dashboard_ingestion_gate),
        )
        .route("/api/v1/dashboard/ledger", get(dashboard_ledger))
        .route("/api/v1/dashboard/command", post(dashboard_command))
}

/// Returns the Ingestion Gate projection.
///
/// Groups in-memory candidates by source, synthesising Source/SourceSnapshot
/// wrappers. Now also includes source evidence refs when available.
///
/// Per ADR-0022: raw source/candidate context is advisory. Only promoted,
/// tracked Decisions carry governance freshness obligations. Stale untracked
/// context does not appear as a governance failure.
async fn dashboard_ingestion_gate(State(state): State<AppState>) -> Json<Vec<IngestionGateItem>> {
    use bicameral_api::dashboard::ContextDisposition;

    let candidates = state.candidates.read().await;
    let decisions = state.decisions.read().await;
    let stored_sources = state.sources.read().await;
    let stored_snapshots = state.snapshots.read().await;
    let stored_evidence = state.evidence.read().await;

    let mut by_source: std::collections::HashMap<String, Vec<&DecisionCandidate>> =
        std::collections::HashMap::new();
    for c in candidates.values() {
        by_source.entry(c.source.clone()).or_default().push(c);
    }

    let mut items: Vec<IngestionGateItem> = by_source
        .into_iter()
        .map(|(source_key, cands)| {
            let earliest = cands
                .iter()
                .map(|c| c.extracted_at)
                .min()
                .unwrap_or_else(chrono::Utc::now);

            // Use stored Source if available, otherwise synthesise
            let source = stored_sources
                .get(&source_key)
                .cloned()
                .unwrap_or_else(|| Source {
                    uri: source_key.clone(),
                    source_type: "ingested".to_string(),
                    label: None,
                    source_kind: None,
                });

            // Find matching snapshot or synthesise
            let snapshot = stored_snapshots
                .values()
                .find(|s| s.snapshot_ref == source_key)
                .cloned()
                .unwrap_or_else(|| SourceSnapshot {
                    snapshot_addr: format!("sha256:{}", sha256_hex(&source_key)),
                    snapshot_ref: source_key.clone(),
                    captured_at: earliest,
                    content: None,
                    content_hash: None,
                    capture_method: None,
                });

            // Collect evidence refs from all candidates for this source
            let evidence_refs: Vec<SourceEvidenceRef> = cands
                .iter()
                .flat_map(|c| &c.evidence_refs)
                .filter_map(|ev_id| stored_evidence.get(ev_id))
                .map(|ev| {
                    let snap = stored_snapshots
                        .values()
                        .find(|s| s.snapshot_addr == ev.snapshot_id);
                    SourceEvidenceRef {
                        id: ev.id.to_string(),
                        source_uri: source_key.clone(),
                        snapshot_addr: ev.snapshot_id.clone(),
                        snapshot_ref: snap
                            .map(|s| s.snapshot_ref.clone())
                            .unwrap_or_else(|| source_key.clone()),
                        pointer_type: "span".to_string(),
                        pointer_value: format!("{}:{}", ev.span_start, ev.span_end),
                        excerpt: ev.excerpt.clone(),
                        captured_at: ev.captured_at,
                    }
                })
                .collect();

            let previews: Vec<CandidatePreview> = cands
                .iter()
                .map(|c| {
                    let review_state = Some(c.review_state);
                    let confidence: Option<f64> = match c.extraction_confidence {
                        bicameral_api::candidate::ExtractionConfidence::Low => Some(0.3),
                        bicameral_api::candidate::ExtractionConfidence::Medium => Some(0.6),
                        bicameral_api::candidate::ExtractionConfidence::High => Some(0.9),
                    };
                    CandidatePreview {
                        id: Some(c.id.to_string()),
                        summary: c.title.clone(),
                        feature_hint: c.tags.first().cloned(),
                        evidence_refs: c.evidence_refs.iter().map(|e| e.to_string()).collect(),
                        extraction_confidence: confidence,
                        conflict_hint: None,
                        review_state,
                    }
                })
                .collect();

            // Derive tracked state and context disposition from whether
            // any candidate from this source has been promoted to a tracked
            // Decision (ADR-0022).
            let any_promoted = cands
                .iter()
                .any(|c| c.candidate_state == CandidateState::Promoted);
            let has_tracked_decision = any_promoted
                && decisions.values().any(|d| {
                    d.source_id.as_deref() == Some(&source_key)
                        && d.tracking_state == bicameral_api::candidate::TrackingState::Tracked
                });

            let context_disposition = if has_tracked_decision {
                ContextDisposition::TrackedDecision
            } else if !cands.is_empty() {
                ContextDisposition::CandidateContext
            } else {
                ContextDisposition::RawSource
            };

            // Staleness is advisory (not a governance failure) for
            // untracked context per ADR-0022.
            let stale_is_advisory = !has_tracked_decision;

            IngestionGateItem {
                source,
                snapshot,
                source_title: source_key,
                source_freshness: SourceFreshness::Unknown,
                evidence: evidence_refs,
                candidates: previews,
                tracked: has_tracked_decision,
                context_disposition,
                stale_is_advisory,
            }
        })
        .collect();

    items.sort_by(|a, b| a.source_title.cmp(&b.source_title));
    Json(items)
}

/// Returns the Ledger View projection.
///
/// Now includes both promoted Decisions and queued Candidates, per spec §7 step 9.
/// Persisted code regions from verified `BindToCode` events are surfaced here.
///
/// Per ADR-0022 and codegraph-ledger-ui-protocol-boundary spec:
/// - Tracked Decisions surface freshness warnings and refresh actions.
/// - Untracked Decisions do not surface staleness as a governance failure.
/// - Code evidence appears under the selected Decision, not as a top-level entity.
async fn dashboard_ledger(State(state): State<AppState>) -> Json<Vec<LedgerReviewItem>> {
    use bicameral_api::dashboard::{CodeRegion, FreshnessAction, FreshnessWarning};

    let candidates = state.candidates.read().await;
    let decisions = state.decisions.read().await;
    let stored_evidence = state.evidence.read().await;
    let stored_snapshots = state.snapshots.read().await;
    let bindings = state.bindings.read().await;

    let resolve_sources = |evidence_refs: &[Uuid], source_uri: &str| -> Vec<SourceEvidenceRef> {
        evidence_refs
            .iter()
            .filter_map(|ev_id| stored_evidence.get(ev_id))
            .map(|ev| {
                let snap = stored_snapshots
                    .values()
                    .find(|s| s.snapshot_addr == ev.snapshot_id);
                SourceEvidenceRef {
                    id: ev.id.to_string(),
                    source_uri: source_uri.to_string(),
                    snapshot_addr: ev.snapshot_id.clone(),
                    snapshot_ref: snap
                        .map(|s| s.snapshot_ref.clone())
                        .unwrap_or_else(|| source_uri.to_string()),
                    pointer_type: "span".to_string(),
                    pointer_value: format!("{}:{}", ev.span_start, ev.span_end),
                    excerpt: ev.excerpt.clone(),
                    captured_at: ev.captured_at,
                }
            })
            .collect()
    };

    let mut items: Vec<LedgerReviewItem> = Vec::new();

    // Promoted decisions — with persisted code regions from bindings,
    // tracking state, source freshness, code evidence, and freshness warnings.
    for d in decisions.values() {
        let source_uri = d.source_id.clone().unwrap_or_else(|| "unknown".to_string());
        let sources = resolve_sources(&d.evidence_refs, &source_uri);
        let regions: Option<Vec<CodeRegion>> = bindings
            .get(&d.id)
            .map(|bs| bs.iter().filter_map(parse_binding_to_region).collect());
        let regions = match regions {
            Some(ref r) if r.is_empty() => None,
            other => other,
        };

        // Derive source freshness from review state (stale_source_pending
        // means the source has been detected as stale).
        let source_freshness = if d.review_state == ReviewLifecycleState::StaleSourcePending {
            SourceFreshness::Stale
        } else {
            SourceFreshness::Fresh
        };

        // Build code evidence section from bindings when present.
        let code_evidence = build_code_evidence_section(d, &bindings);

        // Build freshness warning for tracked stale Decisions only.
        // Per ADR-0022: stale untracked Decisions do not create a
        // governance failure.
        let freshness_warning = if d.tracking_state
            == bicameral_api::candidate::TrackingState::Tracked
            && source_freshness == SourceFreshness::Stale
        {
            Some(FreshnessWarning {
                message: "Source evidence is stale. This tracked Decision's cited \
                          evidence may no longer reflect the current source state."
                    .to_string(),
                actions: vec![
                    FreshnessAction::RefreshSource,
                    FreshnessAction::RevalidateBinding,
                    FreshnessAction::MarkReviewed,
                    FreshnessAction::Untrack,
                ],
            })
        } else {
            None
        };

        items.push(LedgerReviewItem::Decision(Box::new(LedgerDecision {
            id: d.id.to_string(),
            summary: d.title.clone(),
            feature: source_uri,
            parent_id: None,
            signoff: d.signoff_state,
            compliance: d.compliance_state,
            review_state: d.review_state,
            sources,
            regions,
            conflicts_with: None,
            discovered: None,
            allowed_commands: allowed_decision_commands(d.signoff_state, d.tracking_state),
            // Graph readiness is view state — surfaced honestly for the
            // dashboard. The gateway does not hold a live SnapshotResolver,
            // so this is populated when a graph readiness query is available.
            graph_readiness: None,
            tracking_state: d.tracking_state,
            source_freshness,
            code_evidence,
            freshness_warning,
        })));
    }

    // Queued candidates (not yet promoted)
    for c in candidates.values() {
        if c.candidate_state == CandidateState::Promoted {
            continue; // already shown as decision
        }
        let review_state = c.review_state;
        let sources = resolve_sources(&c.evidence_refs, &c.source);

        items.push(LedgerReviewItem::Candidate(LedgerCandidate {
            id: c.id.to_string(),
            summary: c.title.clone(),
            feature_hint: c.tags.first().cloned(),
            sources,
            review_state,
            allowed_commands: vec![
                CandidateCommandKind::AcceptCandidate,
                CandidateCommandKind::RejectCandidate,
                CandidateCommandKind::RequestContext,
            ],
        }));
    }

    items.sort_by(|a, b| {
        let summary_a = match a {
            LedgerReviewItem::Decision(d) => &d.summary,
            LedgerReviewItem::Candidate(c) => &c.summary,
        };
        let summary_b = match b {
            LedgerReviewItem::Decision(d) => &d.summary,
            LedgerReviewItem::Candidate(c) => &c.summary,
        };
        summary_a.cmp(summary_b)
    });

    Json(items)
}

/// Returns the allowed commands for a decision given its signoff and tracking state.
///
/// Signoff state gates which *commands* are available but does not imply
/// compliance, enforcement, or code readiness. `ResolveCompliance` appearing
/// under `Approved` means compliance *may* be evaluated separately — it does
/// not mean signoff approval created or proved compliance (ADR-0022).
///
/// Tracked Decisions additionally expose `RefreshSource` and `UntrackDecision`
/// commands. Untracked Decisions do not expose refresh (staleness is not a
/// governance failure for untracked context per ADR-0022).
fn allowed_decision_commands(
    signoff: SignoffState,
    tracking_state: bicameral_api::candidate::TrackingState,
) -> Vec<DecisionCommandKind> {
    let mut commands = match signoff {
        SignoffState::Proposed => vec![
            DecisionCommandKind::ApproveSignoff,
            DecisionCommandKind::RejectSignoff,
            DecisionCommandKind::RequestContext,
            DecisionCommandKind::BindToCode,
        ],
        SignoffState::Approved => vec![
            DecisionCommandKind::ResolveCompliance,
            DecisionCommandKind::BindToCode,
            DecisionCommandKind::SupersedeDecision,
        ],
        SignoffState::Rejected => vec![DecisionCommandKind::SupersedeDecision],
        SignoffState::CollisionPending => vec![
            DecisionCommandKind::MarkDifferentScopes,
            DecisionCommandKind::RequestContext,
        ],
        SignoffState::Superseded => Vec::new(),
    };
    if tracking_state == bicameral_api::candidate::TrackingState::Tracked
        && signoff != SignoffState::Superseded
    {
        commands.push(DecisionCommandKind::RefreshSource);
        commands.push(DecisionCommandKind::UntrackDecision);
    }
    commands
}

/// Accepts a dashboard review command.
///
/// Now routes `accept_candidate` and `approve_signoff` through the promotion path
/// per spec §4.3, emitting events and materialising Decisions.
async fn dashboard_command(
    State(state): State<AppState>,
    Json(cmd): Json<DashboardReviewCommand>,
) -> Result<StatusCode, StatusCode> {
    // ingest_batch uses a snapshot_addr (not UUID) as target_id
    if cmd.command == "ingest_batch" {
        let snapshot_addr = &cmd.target_id;
        let mut candidates = state.candidates.write().await;
        let mut decisions_map = state.decisions.write().await;
        let to_promote: Vec<Uuid> = candidates
            .values()
            .filter(|c| {
                if c.candidate_state != CandidateState::Proposed {
                    return false;
                }
                c.source == *snapshot_addr
                    || state
                        .snapshots
                        .try_read()
                        .map(|snaps| {
                            snaps.values().any(|s| {
                                s.snapshot_addr == *snapshot_addr && s.snapshot_ref == c.source
                            })
                        })
                        .unwrap_or(false)
            })
            .map(|c| c.id)
            .collect();

        let actor = cmd
            .reason
            .clone()
            .unwrap_or_else(|| "dashboard".to_string());

        for cand_id in &to_promote {
            if let Some(c) = candidates.get_mut(cand_id) {
                c.candidate_state = CandidateState::Promoted;
                c.review_state = ReviewLifecycleState::NeedsSignoffReview;

                let decision = Decision::from_candidate(c, actor.clone());
                let decision_id = decision.id;

                let _ = state.event_store.append(EventStoreEntry::new(
                    EventType::AcceptCandidate,
                    serde_json::json!({
                        "candidate_id": cand_id.to_string(),
                        "decision_id": decision_id.to_string(),
                    }),
                    "dashboard".to_string(),
                ));

                decisions_map.insert(decision_id, decision);
            }
        }

        tracing::info!(count = to_promote.len(), snapshot = %snapshot_addr, "Batch ingest promoted candidates");
        return Ok(StatusCode::ACCEPTED);
    }

    let target_id = Uuid::parse_str(&cmd.target_id).map_err(|_| StatusCode::BAD_REQUEST)?;

    match cmd.command.as_str() {
        "accept_candidate" => {
            // Promote candidate → Decision(proposed)
            let candidate = {
                let mut candidates = state.candidates.write().await;
                let c = candidates
                    .get_mut(&target_id)
                    .ok_or(StatusCode::NOT_FOUND)?;
                if c.candidate_state != CandidateState::Proposed {
                    return Err(StatusCode::CONFLICT);
                }
                c.candidate_state = CandidateState::Promoted;
                c.review_state = ReviewLifecycleState::NeedsSignoffReview;
                c.clone()
            };

            let decision = Decision::from_candidate(
                &candidate,
                cmd.reason
                    .clone()
                    .unwrap_or_else(|| "dashboard".to_string()),
            );
            let decision_id = decision.id;

            // Emit event
            {
                let _ = state.event_store.append(EventStoreEntry::new(
                    EventType::AcceptCandidate,
                    serde_json::json!({
                        "candidate_id": target_id.to_string(),
                        "decision_id": decision_id.to_string(),
                    }),
                    "dashboard".to_string(),
                ));
            }

            state.decisions.write().await.insert(decision_id, decision);

            tracing::info!(candidate_id = %target_id, decision_id = %decision_id, "Candidate accepted → Decision(proposed)");
        }
        "reject_candidate" => {
            let mut candidates = state.candidates.write().await;
            let c = candidates
                .get_mut(&target_id)
                .ok_or(StatusCode::NOT_FOUND)?;
            c.candidate_state = CandidateState::Rejected;
            c.review_state = ReviewLifecycleState::Materialized;

            {
                let _ = state.event_store.append(EventStoreEntry::new(
                    EventType::RejectCandidate,
                    serde_json::json!({ "candidate_id": target_id.to_string() }),
                    "dashboard".to_string(),
                ));
            }

            tracing::info!(candidate_id = %target_id, "Candidate rejected");
        }
        "approve_signoff" => {
            // Decision(proposed) → Decision(approved).
            // Ownership approval only — does not change compliance state
            // or imply enforcement/readiness (ADR-0022).
            let mut decisions = state.decisions.write().await;
            let d = decisions.get_mut(&target_id).ok_or(StatusCode::NOT_FOUND)?;
            if d.signoff_state != SignoffState::Proposed {
                return Err(StatusCode::CONFLICT);
            }
            d.signoff_state = SignoffState::Approved;
            d.review_state = ReviewLifecycleState::ReadyToMaterialize;

            {
                let _ = state.event_store.append(EventStoreEntry::new(
                    EventType::ApproveSignoff,
                    serde_json::json!({ "decision_id": target_id.to_string() }),
                    "dashboard".to_string(),
                ));
            }

            tracing::info!(decision_id = %target_id, "Decision signoff approved");
        }
        "reject_signoff" => {
            let mut decisions = state.decisions.write().await;
            let d = decisions.get_mut(&target_id).ok_or(StatusCode::NOT_FOUND)?;
            d.signoff_state = SignoffState::Rejected;
            d.review_state = ReviewLifecycleState::Materialized;

            {
                let _ = state.event_store.append(EventStoreEntry::new(
                    EventType::RejectSignoff,
                    serde_json::json!({ "decision_id": target_id.to_string() }),
                    "dashboard".to_string(),
                ));
            }
        }
        "supersede_decision" => {
            let mut decisions = state.decisions.write().await;
            let d = decisions.get_mut(&target_id).ok_or(StatusCode::NOT_FOUND)?;
            d.signoff_state = SignoffState::Superseded;
            d.review_state = ReviewLifecycleState::Materialized;

            {
                let _ = state.event_store.append(EventStoreEntry::new(
                    EventType::SupersedeDecision,
                    serde_json::json!({ "decision_id": target_id.to_string() }),
                    "dashboard".to_string(),
                ));
            }
        }
        "resolve_compliance" => {
            let bindings = state.bindings.read().await;
            let dec_bindings = bindings.get(&target_id).cloned().unwrap_or_default();
            drop(bindings);

            let compliance_state = if dec_bindings.is_empty() {
                bicameral_api::dashboard::ComplianceState::Ungrounded
            } else {
                bicameral_api::dashboard::ComplianceState::Pending
            };

            let mut decisions = state.decisions.write().await;
            let d = decisions.get_mut(&target_id).ok_or(StatusCode::NOT_FOUND)?;
            d.compliance_state = compliance_state;

            let payload = bicameral_api::event_store::ResolveCompliancePayload {
                decision_id: target_id,
                compliance_state,
                detail: None,
            };

            let _ = state.event_store.append(EventStoreEntry::new(
                EventType::ResolveCompliance,
                serde_json::to_value(&payload).unwrap_or_default(),
                "dashboard".to_string(),
            ));

            tracing::info!(decision_id = %target_id, ?compliance_state, "Compliance resolved");
        }
        _ => {
            // Record unknown commands in audit and accept
            let mut audit = state.audit.write().await;
            let _ = audit.record(
                AuditAction::ReviewCommandIssued,
                "dashboard".to_string(),
                Some(target_id),
                format!(
                    "Dashboard command '{}' on target '{}'",
                    cmd.command, cmd.target_id
                ),
            );
        }
    }

    Ok(StatusCode::ACCEPTED)
}

// ── Query surface routes (history, search, preflight) ────────────

pub fn query_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/history", get(query_history_handler))
        .route("/api/v1/search", post(query_search_handler))
        .route("/api/v1/preflight", post(query_preflight_handler))
}

/// History query params aligned with spec §2.2 `bicameral.history`.
#[derive(Deserialize)]
struct HistoryParams {
    #[serde(default)]
    decision_id: Option<Uuid>,
    #[serde(default)]
    include_events: Option<bool>,
    #[serde(default)]
    include_candidates: Option<bool>,
    #[serde(default)]
    since: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Serialize)]
struct HistoryDecisionEntry {
    decision_id: Uuid,
    candidate_id: Uuid,
    title: String,
    body: String,
    level: bicameral_api::candidate::DecisionLevel,
    signoff_state: bicameral_api::dashboard::SignoffState,
    compliance_state: bicameral_api::dashboard::ComplianceState,
    review_state: ReviewLifecycleState,
    source_id: Option<String>,
    promoted_at: chrono::DateTime<chrono::Utc>,
    promoted_by: String,
}

#[derive(Serialize)]
struct HistoryCandidateEntry {
    candidate_id: Uuid,
    title: String,
    description: String,
    level: bicameral_api::candidate::DecisionLevel,
    candidate_state: CandidateState,
    source: String,
}

#[derive(Serialize)]
struct HistoryResponseBody {
    decisions: Vec<HistoryDecisionEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidates: Option<Vec<HistoryCandidateEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<Vec<bicameral_api::event_store::EventStoreEntry>>,
}

async fn query_history_handler(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<HistoryParams>,
) -> Json<HistoryResponseBody> {
    let decisions = state.decisions.read().await;
    let mut entries: Vec<HistoryDecisionEntry> = decisions
        .values()
        .filter(|d| {
            if let Some(id) = params.decision_id {
                d.id == id
            } else {
                true
            }
        })
        .filter(|d| {
            if let Some(since) = params.since {
                d.promoted_at >= since
            } else {
                true
            }
        })
        .map(|d| HistoryDecisionEntry {
            decision_id: d.id,
            candidate_id: d.candidate_id,
            title: d.title.clone(),
            body: d.body.clone(),
            level: d.level,
            signoff_state: d.signoff_state,
            compliance_state: d.compliance_state,
            review_state: d.review_state,
            source_id: d.source_id.clone(),
            promoted_at: d.promoted_at,
            promoted_by: d.promoted_by.clone(),
        })
        .collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.promoted_at));
    drop(decisions);

    let candidates = if params.include_candidates.unwrap_or(false) {
        let cands = state.candidates.read().await;
        let mut cand_entries: Vec<HistoryCandidateEntry> = cands
            .values()
            .map(|c| HistoryCandidateEntry {
                candidate_id: c.id,
                title: c.title.clone(),
                description: c.description.clone(),
                level: c.level,
                candidate_state: c.candidate_state,
                source: c.source.clone(),
            })
            .collect();
        cand_entries.sort_by(|a, b| a.title.cmp(&b.title));
        Some(cand_entries)
    } else {
        None
    };

    let events = if params.include_events.unwrap_or(false) {
        let mut evts = state.event_store.replay().unwrap_or_default();
        if let Some(since) = params.since {
            evts.retain(|e| e.timestamp >= since);
        }
        Some(evts)
    } else {
        None
    };

    Json(HistoryResponseBody {
        decisions: entries,
        candidates,
        events,
    })
}

/// Search request body aligned with spec §2.2 `bicameral.search`.
#[derive(Deserialize)]
struct SearchRequest {
    query: String,
    #[serde(default = "default_search_scope")]
    scope: SearchScope,
    #[serde(default)]
    filters: SearchFilters,
    #[serde(default = "default_search_limit")]
    limit: usize,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum SearchScope {
    Decisions,
    Candidates,
    All,
}

fn default_search_scope() -> SearchScope {
    SearchScope::All
}

fn default_search_limit() -> usize {
    20
}

#[derive(Deserialize, Default)]
struct SearchFilters {
    #[serde(default)]
    level: Option<bicameral_api::candidate::DecisionLevel>,
    #[serde(default)]
    signoff_state: Option<bicameral_api::dashboard::SignoffState>,
    #[serde(default)]
    compliance_state: Option<bicameral_api::dashboard::ComplianceState>,
}

#[derive(Serialize)]
struct SearchResult {
    #[serde(rename = "type")]
    result_type: String,
    id: String,
    title: String,
    snippet: String,
    relevance_score: f64,
}

#[derive(Serialize)]
struct SearchResponseBody {
    results: Vec<SearchResult>,
}

async fn query_search_handler(
    State(state): State<AppState>,
    Json(req): Json<SearchRequest>,
) -> Json<SearchResponseBody> {
    let q = req.query.to_lowercase();
    let mut results = Vec::new();

    if matches!(req.scope, SearchScope::All | SearchScope::Decisions) {
        let decisions = state.decisions.read().await;
        for d in decisions.values() {
            if let Some(ref level) = req.filters.level {
                if d.level != *level {
                    continue;
                }
            }
            if let Some(ref signoff) = req.filters.signoff_state {
                if d.signoff_state != *signoff {
                    continue;
                }
            }
            if let Some(ref compliance) = req.filters.compliance_state {
                if d.compliance_state != *compliance {
                    continue;
                }
            }
            let title_match = d.title.to_lowercase().contains(&q);
            let body_match = d.body.to_lowercase().contains(&q);
            if title_match || body_match {
                let score = if title_match { 1.0 } else { 0.7 };
                let snippet = if title_match {
                    d.title.clone()
                } else {
                    search_snippet(&d.body, &q)
                };
                results.push(SearchResult {
                    result_type: "decision".to_string(),
                    id: d.id.to_string(),
                    title: d.title.clone(),
                    snippet,
                    relevance_score: score,
                });
            }
        }
    }

    if matches!(req.scope, SearchScope::All | SearchScope::Candidates) {
        let candidates = state.candidates.read().await;
        for c in candidates.values() {
            if let Some(ref level) = req.filters.level {
                if c.level != *level {
                    continue;
                }
            }
            let title_match = c.title.to_lowercase().contains(&q);
            let desc_match = c.description.to_lowercase().contains(&q);
            if title_match || desc_match {
                let score = if title_match { 0.9 } else { 0.6 };
                let snippet = if title_match {
                    c.title.clone()
                } else {
                    search_snippet(&c.description, &q)
                };
                results.push(SearchResult {
                    result_type: "candidate".to_string(),
                    id: c.id.to_string(),
                    title: c.title.clone(),
                    snippet,
                    relevance_score: score,
                });
            }
        }

        let evidence = state.evidence.read().await;
        for ev in evidence.values() {
            if ev.excerpt.to_lowercase().contains(&q) {
                results.push(SearchResult {
                    result_type: "source_excerpt".to_string(),
                    id: ev.id.to_string(),
                    title: format!("Evidence from {}", ev.snapshot_id),
                    snippet: ev.excerpt.clone(),
                    relevance_score: 0.5,
                });
            }
        }
    }

    results.sort_by(|a, b| {
        b.relevance_score
            .partial_cmp(&a.relevance_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    results.truncate(req.limit);

    Json(SearchResponseBody { results })
}

fn search_snippet(text: &str, query: &str) -> String {
    let lower = text.to_lowercase();
    if let Some(pos) = lower.find(query) {
        let start = pos.saturating_sub(40);
        let end = (pos + query.len() + 40).min(text.len());
        let slice = &text[start..end];
        if start > 0 || end < text.len() {
            format!("...{}...", slice.trim())
        } else {
            slice.to_string()
        }
    } else {
        text.chars().take(80).collect()
    }
}

/// Preflight request body aligned with spec §2.2 `bicameral.preflight`.
#[derive(Deserialize)]
struct PreflightRequest {
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    symbols: Vec<String>,
    #[serde(default)]
    diff_context: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    branch: Option<String>,
}

#[derive(Serialize)]
struct PreflightDecisionEntry {
    decision_id: Uuid,
    title: String,
    level: bicameral_api::candidate::DecisionLevel,
    signoff_state: bicameral_api::dashboard::SignoffState,
    compliance_state: bicameral_api::dashboard::ComplianceState,
    review_state: ReviewLifecycleState,
    relevance_reasons: Vec<String>,
}

#[derive(Serialize)]
struct PreflightCandidateEntry {
    candidate_id: Uuid,
    title: String,
    candidate_state: CandidateState,
}

#[derive(Serialize)]
struct PreflightSnapshotScopeEntry {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    graph_snapshot_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    validated_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ref_name: Option<String>,
}

#[derive(Serialize)]
struct PreflightUnknownScopeEntry {
    scope: String,
    state: String,
    detail: String,
}

#[derive(Serialize)]
struct PreflightReadinessBody {
    state: String,
    snapshot_scope: Vec<PreflightSnapshotScopeEntry>,
    unknown_scope: Vec<PreflightUnknownScopeEntry>,
}

#[derive(Serialize)]
struct PreflightResponseBody {
    relevant_decisions: Vec<PreflightDecisionEntry>,
    relevant_candidates: Vec<PreflightCandidateEntry>,
    readiness: PreflightReadinessBody,
    warnings: Vec<String>,
}

async fn query_preflight_handler(
    State(state): State<AppState>,
    Json(req): Json<PreflightRequest>,
) -> Json<PreflightResponseBody> {
    let mut warnings = Vec::new();

    if !req.symbols.is_empty() {
        warnings.push(
            "Symbol grounding is not available in source-only preflight. \
             Symbols are matched against decision text only."
                .to_string(),
        );
    }

    let has_query_terms =
        !req.files.is_empty() || !req.symbols.is_empty() || req.diff_context.is_some();

    let query_terms = build_preflight_terms(&req);

    // Build binding target index from gateway state.
    let bindings = state.bindings.read().await;
    let binding_matched_decisions: std::collections::HashSet<Uuid> = if has_query_terms {
        let file_set: std::collections::HashSet<String> =
            req.files.iter().map(|f| f.to_lowercase()).collect();
        let file_stems: std::collections::HashSet<String> = req
            .files
            .iter()
            .filter_map(|f| {
                std::path::Path::new(f)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
            })
            .collect();
        let symbol_set: std::collections::HashSet<String> =
            req.symbols.iter().map(|s| s.to_lowercase()).collect();
        let symbol_stems: std::collections::HashSet<String> = req
            .symbols
            .iter()
            .filter_map(|s| s.rsplit("::").next().map(|n| n.to_lowercase()))
            .collect();

        let mut matched = std::collections::HashSet::new();
        for (decision_id, decision_bindings) in bindings.iter() {
            for binding in decision_bindings {
                let target_lower = binding.target.to_lowercase();
                let is_match = match binding.binding_type {
                    bicameral_api::evidence::BindingType::FilePath
                    | bicameral_api::evidence::BindingType::CodeRegion => {
                        file_set.contains(&target_lower)
                            || file_stems.contains(&target_lower)
                            || file_set.iter().any(|f| target_lower.contains(f.as_str()))
                            || file_stems.iter().any(|f| target_lower.contains(f.as_str()))
                    }
                    bicameral_api::evidence::BindingType::Symbol => {
                        symbol_set.contains(&target_lower)
                            || symbol_stems.contains(&target_lower)
                            || symbol_set.iter().any(|s| target_lower.contains(s.as_str()))
                            || symbol_stems
                                .iter()
                                .any(|s| target_lower.contains(s.as_str()))
                    }
                    _ => file_set.contains(&target_lower) || symbol_set.contains(&target_lower),
                };
                if is_match {
                    matched.insert(*decision_id);
                    break;
                }
            }
        }
        matched
    } else {
        std::collections::HashSet::new()
    };
    drop(bindings);

    let decisions = state.decisions.read().await;
    let mut seen_ids: std::collections::HashSet<Uuid> = std::collections::HashSet::new();
    let mut relevant_decisions: Vec<PreflightDecisionEntry> = Vec::new();

    for d in decisions.values() {
        let mut reasons: Vec<String> = Vec::new();

        if !has_query_terms {
            reasons.push("full_ledger".to_string());
        } else {
            let text = format!("{} {}", d.title, d.body).to_lowercase();
            if query_terms.iter().any(|term| text.contains(term)) {
                reasons.push("source_text_match".to_string());
            }
            if binding_matched_decisions.contains(&d.id) {
                reasons.push("binding_target_match".to_string());
            }
        }

        if reasons.is_empty() {
            continue;
        }
        if !seen_ids.insert(d.id) {
            continue;
        }

        let compliance_state = if reasons.contains(&"binding_target_match".to_string()) {
            d.compliance_state
        } else {
            bicameral_api::dashboard::ComplianceState::Ungrounded
        };

        relevant_decisions.push(PreflightDecisionEntry {
            decision_id: d.id,
            title: d.title.clone(),
            level: d.level,
            signoff_state: d.signoff_state,
            compliance_state,
            review_state: d.review_state,
            relevance_reasons: reasons,
        });
    }
    relevant_decisions.sort_by(|a, b| {
        a.title
            .cmp(&b.title)
            .then(a.decision_id.cmp(&b.decision_id))
    });
    drop(decisions);

    let candidates = state.candidates.read().await;
    let mut relevant_candidates: Vec<PreflightCandidateEntry> = candidates
        .values()
        .filter(|c| {
            if c.candidate_state == CandidateState::Promoted {
                return false;
            }
            if !has_query_terms {
                return true;
            }
            let text = format!("{} {}", c.title, c.description).to_lowercase();
            query_terms.iter().any(|term| text.contains(term))
        })
        .map(|c| PreflightCandidateEntry {
            candidate_id: c.id,
            title: c.title.clone(),
            candidate_state: c.candidate_state,
        })
        .collect();
    relevant_candidates.sort_by(|a, b| a.title.cmp(&b.title));
    drop(candidates);

    if !has_query_terms && (!relevant_decisions.is_empty() || !relevant_candidates.is_empty()) {
        warnings.push("No file/symbol/diff filter specified. Returning full ledger.".to_string());
    }

    if has_query_terms && relevant_decisions.is_empty() && relevant_candidates.is_empty() {
        warnings.push("No decisions or candidates match the query terms.".to_string());
    }

    // Always disclose local scope limitation per ADR-0019.
    warnings.push("Local no-conflict result is limited to resolved local snapshots.".to_string());

    let readiness = PreflightReadinessBody {
        state: "not_configured".to_string(),
        snapshot_scope: vec![],
        unknown_scope: vec![
            PreflightUnknownScopeEntry {
                scope: "graph".to_string(),
                state: "not_configured".to_string(),
                detail: "Graph data unavailable. Using source-only preflight.".to_string(),
            },
            PreflightUnknownScopeEntry {
                scope: "team_active_prs".to_string(),
                state: "hosted_required".to_string(),
                detail: "Local preflight cannot see team-wide active PR branches.".to_string(),
            },
        ],
    };

    Json(PreflightResponseBody {
        relevant_decisions,
        relevant_candidates,
        readiness,
        warnings,
    })
}

fn build_preflight_terms(req: &PreflightRequest) -> Vec<String> {
    let mut terms = Vec::new();
    for file in &req.files {
        let lower = file.to_lowercase();
        terms.push(lower.clone());
        if let Some(name) = std::path::Path::new(file).file_name() {
            let n = name.to_string_lossy().to_lowercase();
            terms.push(n.clone());
            terms.push(n.replace('_', " "));
        }
        if let Some(stem) = std::path::Path::new(file).file_stem() {
            let s = stem.to_string_lossy().to_lowercase();
            terms.push(s.clone());
            terms.push(s.replace('_', " "));
        }
    }
    for sym in &req.symbols {
        let lower = sym.to_lowercase();
        terms.push(lower.clone());
        terms.push(lower.replace('_', " "));
        if let Some(last) = sym.rsplit("::").next() {
            let l = last.to_lowercase();
            terms.push(l.clone());
            terms.push(l.replace('_', " "));
        }
    }
    if let Some(diff) = &req.diff_context {
        for line in diff.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('+') || trimmed.starts_with('-') {
                let content = trimmed[1..].trim();
                if content.len() >= 4 {
                    terms.push(content.to_lowercase());
                }
                for word in content.split_whitespace() {
                    let w = word.to_lowercase();
                    if w.len() >= 3 {
                        terms.push(w);
                    }
                }
            }
        }
    }
    terms
}

// ── Bind-to-code routes ──────────────────────────────────────────

pub fn bind_routes() -> Router<AppState> {
    Router::new().route("/api/v1/bind", post(bind_to_code))
}

/// Bind request — accepts a verified `BindingProposal` from the runtime.
///
/// The gateway is the accepted-evidence materialization boundary. Validation
/// (file inspection, snapshot resolution) happens in the runtime/daemon layer
/// before this call. The gateway gate-checks that the evidence state is
/// `verified` before promoting the proposal into accepted `BindingEvidence`
/// and emitting the `BindToCode` governance event.
///
/// Non-verified evidence is rejected. The proposal is not canonical authority
/// until this gateway path materializes it.
#[derive(Deserialize)]
struct BindRequest {
    decision_id: Uuid,
    /// Verified binding proposal from runtime prevalidation.
    proposal: bicameral_api::evidence::BindingProposal,
    evidence_state: GraphEvidenceState,
    #[serde(default)]
    line_start: Option<u32>,
    #[serde(default)]
    line_end: Option<u32>,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum BindResponse {
    Bound {
        binding_id: String,
        decision_id: String,
        target: String,
        graph_snapshot_id: String,
        validated_sha: String,
        content_hash: Option<String>,
    },
    Rejected {
        evidence_state: GraphEvidenceState,
        detail: String,
    },
}

async fn bind_to_code(
    State(state): State<AppState>,
    Json(req): Json<BindRequest>,
) -> Result<(StatusCode, Json<BindResponse>), StatusCode> {
    // Verify the decision exists.
    {
        let decisions = state.decisions.read().await;
        if !decisions.contains_key(&req.decision_id) {
            return Err(StatusCode::NOT_FOUND);
        }
    }

    // Gate: only verified evidence may materialize (ADR-0010).
    if req.evidence_state != GraphEvidenceState::Verified {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(BindResponse::Rejected {
                evidence_state: req.evidence_state,
                detail: format!(
                    "Only verified evidence may materialize bindings; got {:?}",
                    req.evidence_state
                ),
            }),
        ));
    }

    // ── Acceptance boundary ──────────────────────────────────────────
    // The proposal is a graph fact from runtime prevalidation. This is
    // the first point where it becomes accepted BindingEvidence.
    let graph_snapshot_id = req.proposal.graph_snapshot_id.clone();
    let validated_sha = req.proposal.validated_sha.clone();
    let content_hash = req.proposal.content_hash.clone();
    let target = req.proposal.target.clone();
    let accepted_binding = req.proposal.into_accepted_evidence();
    let binding_id = accepted_binding.id;

    // Emit BindToCode event to event store.
    let payload = BindToCodePayload {
        decision_id: req.decision_id,
        binding: accepted_binding.clone(),
        graph_snapshot_id: graph_snapshot_id.clone(),
        validated_sha: validated_sha.clone(),
        evidence_state: GraphEvidenceState::Verified,
        content_hash: content_hash.clone(),
        line_start: req.line_start,
        line_end: req.line_end,
    };

    let _ = state.event_store.append(EventStoreEntry::new(
        EventType::BindToCode,
        serde_json::to_value(&payload).unwrap_or_default(),
        "gateway".to_string(),
    ));

    // Materialize binding into in-memory state.
    {
        state
            .binding_content_hashes
            .write()
            .await
            .insert(binding_id, content_hash.clone());
    }
    state
        .bindings
        .write()
        .await
        .entry(req.decision_id)
        .or_default()
        .push(accepted_binding);

    // Audit
    {
        let mut audit = state.audit.write().await;
        let _ = audit.record(
            AuditAction::ReviewCommandIssued,
            "gateway".to_string(),
            Some(req.decision_id),
            format!("Bound decision {} to {}", req.decision_id, target),
        );
    }

    tracing::info!(decision_id = %req.decision_id, binding_id = %binding_id, "bind_to_code: accepted proposal as binding");
    Ok((
        StatusCode::CREATED,
        Json(BindResponse::Bound {
            binding_id: binding_id.to_string(),
            decision_id: req.decision_id.to_string(),
            target,
            graph_snapshot_id,
            validated_sha,
            content_hash,
        }),
    ))
}

/// Parse a `BindingEvidence` target into a `CodeRegion` for Ledger View display.
fn parse_binding_to_region(
    binding: &bicameral_api::evidence::BindingEvidence,
) -> Option<bicameral_api::dashboard::CodeRegion> {
    // Target format: "file:start-end" or "file:line" or "file"
    let target = &binding.target;

    if let Some((file, range)) = target.rsplit_once(':') {
        if let Some((start_s, end_s)) = range.split_once('-') {
            if let (Ok(start), Ok(end)) = (start_s.parse::<u32>(), end_s.parse::<u32>()) {
                return Some(bicameral_api::dashboard::CodeRegion {
                    file: file.to_string(),
                    start_line: start,
                    end_line: end,
                    content_hash: None,
                });
            }
        }
        if let Ok(line) = range.parse::<u32>() {
            return Some(bicameral_api::dashboard::CodeRegion {
                file: file.to_string(),
                start_line: line,
                end_line: line,
                content_hash: None,
            });
        }
    }

    // Whole-file binding: use line 0-0 as sentinel.
    Some(bicameral_api::dashboard::CodeRegion {
        file: target.clone(),
        start_line: 0,
        end_line: 0,
        content_hash: None,
    })
}

/// Build the code evidence section for a Decision's Ledger View display.
///
/// Per the codegraph-ledger-ui-protocol-boundary spec, code evidence
/// appears under the selected Decision with evidence state, label, copy,
/// and allowed actions. The evidence state and UI copy follow the spec's
/// Failure State Div contract.
fn build_code_evidence_section(
    decision: &bicameral_api::candidate::Decision,
    bindings: &std::collections::HashMap<uuid::Uuid, Vec<bicameral_api::evidence::BindingEvidence>>,
) -> Option<bicameral_api::dashboard::CodeEvidenceSection> {
    use bicameral_api::dashboard::{CodeEvidenceAction, CodeEvidenceSection};

    let decision_bindings = bindings.get(&decision.id)?;
    if decision_bindings.is_empty() {
        return None;
    }

    // Use the first binding's snapshot provenance as representative.
    let first = &decision_bindings[0];
    let graph_snapshot_id = first.graph_snapshot_id.clone();
    let validated_sha = first.validated_sha.clone();

    // Determine evidence state and UI copy from the binding's provenance.
    // If the binding has a graph_snapshot_id, it was verified; otherwise
    // it was accepted without graph verification (source-only).
    let (evidence_state, evidence_label, evidence_copy, allowed_actions) =
        if graph_snapshot_id.is_some() {
            (
                GraphEvidenceState::Verified,
                "Grounded at snapshot".to_string(),
                "This evidence was verified for the named snapshot/scope.".to_string(),
                vec![
                    CodeEvidenceAction::ViewProvenance,
                    CodeEvidenceAction::Revalidate,
                ],
            )
        } else {
            (
                GraphEvidenceState::ApproximateCandidate,
                "Suggested only".to_string(),
                "Binding was accepted without graph verification. \
                 Run exact validation or keep as source-only evidence."
                    .to_string(),
                vec![
                    CodeEvidenceAction::ValidateExactly,
                    CodeEvidenceAction::KeepSourceOnly,
                ],
            )
        };

    Some(CodeEvidenceSection {
        evidence_state,
        evidence_label,
        evidence_copy,
        graph_snapshot_id,
        validated_sha,
        scope_sufficiency: None,
        allowed_actions,
    })
}

// ── Compliance routes ────────────────────────────────────────────

pub fn compliance_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/compliance/evaluate", get(compliance_evaluate_all))
        .route(
            "/api/v1/compliance/decision/:decision_id",
            get(compliance_evaluate_one),
        )
}

/// Response for compliance evaluation.
#[derive(Serialize)]
struct ComplianceEvaluationResponse {
    verdicts: Vec<ComplianceVerdictResponse>,
    graph_available: bool,
}

#[derive(Serialize)]
struct ComplianceVerdictResponse {
    decision_id: String,
    compliance_state: bicameral_api::dashboard::ComplianceState,
    binding_count: usize,
    binding_verdicts: Vec<BindingVerdictResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

#[derive(Serialize)]
struct BindingVerdictResponse {
    binding_id: String,
    target: String,
    evidence_state: GraphEvidenceState,
    content_match: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

/// Compute compliance state for a decision based on its bindings.
///
/// Without a live `FileInspector` (graph not available from the gateway),
/// the gateway applies the baseline rule: no bindings → `Ungrounded`,
/// bindings exist but no graph → `Pending`.
fn compute_compliance_state(
    decision_id: Uuid,
    bindings: &[bicameral_api::evidence::BindingEvidence],
) -> ComplianceVerdictResponse {
    use bicameral_api::dashboard::ComplianceState;

    if bindings.is_empty() {
        return ComplianceVerdictResponse {
            decision_id: decision_id.to_string(),
            compliance_state: ComplianceState::Ungrounded,
            binding_count: 0,
            binding_verdicts: vec![],
            detail: Some("No binding evidence exists for this Decision".to_string()),
        };
    }

    ComplianceVerdictResponse {
        decision_id: decision_id.to_string(),
        compliance_state: ComplianceState::Pending,
        binding_count: bindings.len(),
        binding_verdicts: bindings
            .iter()
            .map(|b| BindingVerdictResponse {
                binding_id: b.id.to_string(),
                target: b.target.clone(),
                evidence_state: GraphEvidenceState::UnknownStale,
                content_match: None,
                detail: Some(
                    "Graph snapshot not available — compliance evaluation deferred".to_string(),
                ),
            })
            .collect(),
        detail: Some(
            "No graph snapshot available for compliance evaluation; state is pending".to_string(),
        ),
    }
}

/// Evaluate compliance for all decisions and update their compliance state.
async fn compliance_evaluate_all(
    State(state): State<AppState>,
) -> Json<ComplianceEvaluationResponse> {
    let decisions = state.decisions.read().await;
    let bindings = state.bindings.read().await;

    let mut verdicts = Vec::new();

    for (dec_id, _decision) in decisions.iter() {
        let dec_bindings = bindings.get(dec_id).cloned().unwrap_or_default();
        let verdict = compute_compliance_state(*dec_id, &dec_bindings);
        verdicts.push(verdict);
    }

    drop(decisions);
    drop(bindings);

    // Update compliance state on decisions.
    {
        let mut decisions = state.decisions.write().await;
        for v in &verdicts {
            if let Ok(id) = Uuid::parse_str(&v.decision_id) {
                if let Some(d) = decisions.get_mut(&id) {
                    d.compliance_state = v.compliance_state;
                }
            }
        }
    }

    Json(ComplianceEvaluationResponse {
        verdicts,
        graph_available: false,
    })
}

/// Evaluate compliance for a single decision.
async fn compliance_evaluate_one(
    State(state): State<AppState>,
    axum::extract::Path(decision_id): axum::extract::Path<Uuid>,
) -> Result<Json<ComplianceVerdictResponse>, StatusCode> {
    let decisions = state.decisions.read().await;
    if !decisions.contains_key(&decision_id) {
        return Err(StatusCode::NOT_FOUND);
    }
    drop(decisions);

    let bindings = state.bindings.read().await;
    let dec_bindings = bindings.get(&decision_id).cloned().unwrap_or_default();
    drop(bindings);

    let verdict = compute_compliance_state(decision_id, &dec_bindings);

    // Update compliance state on the decision.
    {
        let mut decisions = state.decisions.write().await;
        if let Some(d) = decisions.get_mut(&decision_id) {
            d.compliance_state = verdict.compliance_state;
        }
    }

    Ok(Json(verdict))
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

// ── Tests ────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use bicameral_audit::AuditStore;
    use tower::ServiceExt;

    fn test_audit() -> AuditStore {
        let dir = tempfile::tempdir().unwrap();
        AuditStore::open(dir.path()).unwrap()
    }

    fn test_app() -> Router {
        let state = AppState::new(test_audit());
        Router::new()
            .merge(health_routes())
            .merge(ingest_routes())
            .merge(review_routes())
            .merge(status_routes())
            .merge(dashboard_api_routes())
            .merge(query_routes())
            .merge(bind_routes())
            .with_state(state)
    }

    #[tokio::test]
    async fn health_returns_ok() {
        let app = test_app();
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn ingest_creates_candidate_with_evidence() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .with_state(state.clone());

        let body = serde_json::json!({
            "title": "Test decision",
            "description": "A test",
            "level": "architecture",
            "source": "https://example.com/issue/1",
            "source_type": "github",
            "snapshot_content": "Issue: test decision content here",
            "evidence": [{
                "span_start": 0,
                "span_end": 32,
                "excerpt": "Issue: test decision content here",
                "confidence": 0.85
            }]
        });

        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);

        // Verify evidence was stored
        assert_eq!(state.evidence.read().await.len(), 1);
        // Verify snapshot was stored
        assert_eq!(state.snapshots.read().await.len(), 1);
        // Verify source was stored
        assert_eq!(state.sources.read().await.len(), 1);
        // Verify candidate has evidence_refs
        let candidates = state.candidates.read().await;
        let cand = candidates.values().next().unwrap();
        assert_eq!(cand.evidence_refs.len(), 1);
    }

    #[tokio::test]
    async fn accept_candidate_creates_decision() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .with_state(state.clone());

        // Ingest a candidate
        let body = serde_json::json!({
            "title": "Promote me",
            "description": "Should become decision",
            "level": "product",
            "source": "test",
            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
        });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);

        let cand_id = state
            .candidates
            .read()
            .await
            .keys()
            .next()
            .unwrap()
            .to_string();

        // Accept candidate → creates Decision
        let cmd = serde_json::json!({
            "target_id": cand_id,
            "command": "accept_candidate"
        });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&cmd).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);

        // Verify decision was created
        assert_eq!(state.decisions.read().await.len(), 1);
        let decision = state
            .decisions
            .read()
            .await
            .values()
            .next()
            .unwrap()
            .clone();
        assert_eq!(decision.signoff_state, SignoffState::Proposed);
        assert_eq!(decision.title, "Promote me");

        // Verify candidate was marked promoted
        let cand = state
            .candidates
            .read()
            .await
            .get(&Uuid::parse_str(&cand_id).unwrap())
            .unwrap()
            .clone();
        assert_eq!(cand.candidate_state, CandidateState::Promoted);
    }

    #[tokio::test]
    async fn approve_signoff_transitions_decision() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .with_state(state.clone());

        // Ingest + accept
        let body = serde_json::json!({
            "title": "Approve me",
            "description": "Will be approved",
            "level": "architecture",
            "source": "test",
            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
        });
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();

        let cand_id = state
            .candidates
            .read()
            .await
            .keys()
            .next()
            .unwrap()
            .to_string();

        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "target_id": cand_id,
                            "command": "accept_candidate"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        let decision_id = state
            .decisions
            .read()
            .await
            .keys()
            .next()
            .unwrap()
            .to_string();

        // Approve signoff
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "target_id": decision_id,
                            "command": "approve_signoff"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);

        let d = state
            .decisions
            .read()
            .await
            .get(&Uuid::parse_str(&decision_id).unwrap())
            .unwrap()
            .clone();
        assert_eq!(d.signoff_state, SignoffState::Approved);
        // Issue #193 / ADR-0022: signoff approval must not change compliance.
        // Compliance was Ungrounded at promotion and must remain so.
        assert_eq!(
            d.compliance_state,
            bicameral_api::dashboard::ComplianceState::Ungrounded,
            "approve_signoff must not alter compliance state (ADR-0022)"
        );
    }

    #[tokio::test]
    async fn dashboard_ledger_shows_decisions_and_candidates() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .with_state(state.clone());

        // Ingest two candidates
        for title in ["Candidate A", "Candidate B"] {
            app.clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/v1/ingest")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            serde_json::to_string(&serde_json::json!({
                                "title": title,
                                "description": "test",
                                "level": "product",
                                "source": "test",
                                "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
                            }))
                            .unwrap(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
        }

        // Accept first candidate
        let first_id = state
            .candidates
            .read()
            .await
            .values()
            .find(|c| c.title == "Candidate A")
            .unwrap()
            .id
            .to_string();

        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "target_id": first_id,
                            "command": "accept_candidate"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        // Get ledger — should have 1 decision + 1 candidate
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/dashboard/ledger")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let items: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();

        assert_eq!(items.len(), 2);

        let kinds: Vec<&str> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
        assert!(kinds.contains(&"decision"));
        assert!(kinds.contains(&"candidate"));
    }

    #[tokio::test]
    async fn dashboard_no_direct_decision_creation() {
        let app = test_app();
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/decisions")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn dashboard_command_returns_202() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .with_state(state.clone());

        // Ingest a candidate first
        let body = serde_json::json!({
            "title": "Test",
            "description": "test",
            "level": "implementation",
            "source": "test",
            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
        });
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();

        let cand_id = state
            .candidates
            .read()
            .await
            .keys()
            .next()
            .unwrap()
            .to_string();

        let cmd = serde_json::json!({
            "target_id": cand_id,
            "command": "request_context"
        });

        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&cmd).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
    }

    // ── Query surface tests ──────────────────────────────────────

    #[tokio::test]
    async fn history_returns_empty_initially() {
        let app = test_app();
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/history")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(parsed["decisions"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn history_returns_decisions_after_promotion() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .merge(query_routes())
            .with_state(state.clone());

        // Ingest
        let body = serde_json::json!({
            "title": "History test decision",
            "description": "Should appear in history",
            "level": "architecture",
            "source": "test",
            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
        });
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();

        let cand_id = state
            .candidates
            .read()
            .await
            .keys()
            .next()
            .unwrap()
            .to_string();

        // Accept candidate
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "target_id": cand_id,
                            "command": "accept_candidate"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        // Query history
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/history?include_candidates=true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["decisions"].as_array().unwrap().len(), 1);
        assert_eq!(
            parsed["decisions"][0]["title"].as_str().unwrap(),
            "History test decision"
        );
        assert!(parsed["candidates"].as_array().unwrap().len() >= 1);
    }

    #[tokio::test]
    async fn search_returns_empty_for_no_match() {
        let app = test_app();
        let body = serde_json::json!({
            "query": "nonexistent_term_xyz"
        });
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/search")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(parsed["results"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn search_finds_ingested_candidates() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(query_routes())
            .with_state(state.clone());

        let body = serde_json::json!({
            "title": "Microservice architecture",
            "description": "Use microservices for scalability",
            "level": "architecture",
            "source": "test",
            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
        });
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();

        let search = serde_json::json!({
            "query": "microservice"
        });
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/search")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&search).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let results = parsed["results"].as_array().unwrap();
        assert!(!results.is_empty());
        assert_eq!(results[0]["type"].as_str().unwrap(), "candidate");
    }

    #[tokio::test]
    async fn preflight_returns_ungrounded_compliance() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .merge(query_routes())
            .with_state(state.clone());

        // Ingest + promote
        let body = serde_json::json!({
            "title": "Auth service JWT validation",
            "description": "All auth endpoints must validate JWT tokens",
            "level": "architecture",
            "source": "test",
            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "jwt validation"}]
        });
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();

        let cand_id = state
            .candidates
            .read()
            .await
            .keys()
            .next()
            .unwrap()
            .to_string();

        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "target_id": cand_id,
                            "command": "accept_candidate"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        // Preflight with matching file
        let preflight = serde_json::json!({
            "files": ["src/auth_service.rs"]
        });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/preflight")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&preflight).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let decisions = parsed["relevant_decisions"].as_array().unwrap();
        assert!(!decisions.is_empty());
        assert_eq!(
            decisions[0]["compliance_state"].as_str().unwrap(),
            "ungrounded"
        );
    }

    #[tokio::test]
    async fn preflight_no_false_conflicts() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .merge(query_routes())
            .with_state(state.clone());

        // Ingest + promote
        let body = serde_json::json!({
            "title": "Database migration strategy",
            "description": "Use PostgreSQL for production",
            "level": "architecture",
            "source": "test",
            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "postgres"}]
        });
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();

        let cand_id = state
            .candidates
            .read()
            .await
            .keys()
            .next()
            .unwrap()
            .to_string();

        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "target_id": cand_id,
                            "command": "accept_candidate"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        // Preflight with unrelated file
        let preflight = serde_json::json!({
            "files": ["src/totally_unrelated_module.rs"]
        });
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/preflight")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&preflight).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let decisions = parsed["relevant_decisions"].as_array().unwrap();
        assert!(
            decisions.is_empty(),
            "Preflight must not claim false relevance for unrelated files"
        );
    }

    #[tokio::test]
    async fn preflight_warns_about_symbols() {
        let app = test_app();
        let preflight = serde_json::json!({
            "symbols": ["foo::bar::Baz"]
        });
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/preflight")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&preflight).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let warnings = parsed["warnings"].as_array().unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.as_str().unwrap().contains("Symbol grounding")),
            "Should warn that symbol grounding is unavailable"
        );
    }

    #[tokio::test]
    async fn status_endpoint_includes_substrate_info() {
        let app = test_app();
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();

        // In-memory gateway store is SubstrateKind::Memory
        assert_eq!(parsed["substrate"]["kind"].as_str().unwrap(), "memory");
        assert!(parsed["substrate"]["capabilities"].is_array());
        assert!(parsed["substrate"]["explanation"].is_string());
        // Memory substrate does not claim CI/merge enforcement
        let explanation = parsed["substrate"]["explanation"].as_str().unwrap();
        assert!(
            !explanation.contains("CI") || explanation.contains("no durable"),
            "Memory substrate must not claim CI enforcement"
        );
    }

    #[tokio::test]
    async fn ingestion_gate_marks_unpromoted_candidates_as_untracked() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .with_state(state.clone());

        // Ingest a candidate (not promoted)
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "title": "Untracked candidate",
                            "description": "advisory context",
                            "level": "product",
                            "source": "test-source",
                            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test"}]
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        // Get ingestion gate
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/dashboard/ingestion-gate")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let items: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();

        assert_eq!(items.len(), 1);
        // Unpromoted candidates are untracked and advisory
        assert_eq!(items[0]["tracked"].as_bool().unwrap(), false);
        assert_eq!(
            items[0]["context_disposition"].as_str().unwrap(),
            "candidate_context"
        );
        // Staleness is advisory for untracked context (ADR-0022)
        assert_eq!(items[0]["stale_is_advisory"].as_bool().unwrap(), true);
    }

    #[tokio::test]
    async fn ledger_decision_exposes_tracking_state_and_freshness() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .with_state(state.clone());

        // Ingest and promote a candidate
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "title": "Tracked decision",
                            "description": "will be promoted",
                            "level": "product",
                            "source": "test-source-2",
                            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test"}]
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        let first_id = state
            .candidates
            .read()
            .await
            .values()
            .next()
            .unwrap()
            .id
            .to_string();

        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "target_id": first_id,
                            "command": "accept_candidate"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        // Get ledger
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/dashboard/ledger")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let items: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();

        // Find the decision
        let decision = items
            .iter()
            .find(|i| i["kind"].as_str().unwrap() == "decision")
            .expect("should have a decision");

        // Tracking state defaults to tracked on promotion (ADR-0022)
        assert_eq!(decision["tracking_state"].as_str().unwrap(), "tracked");
        // Fresh source (not stale_source_pending)
        assert_eq!(decision["source_freshness"].as_str().unwrap(), "fresh");
        // No freshness warning for fresh decisions
        assert!(decision["freshness_warning"].is_null());
        // Allowed commands include refresh and untrack for tracked decisions
        let commands: Vec<&str> = decision["allowed_commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(
            commands.contains(&"refresh_source"),
            "tracked decisions should have refresh_source command"
        );
        assert!(
            commands.contains(&"untrack_decision"),
            "tracked decisions should have untrack_decision command"
        );
    }

    #[tokio::test]
    async fn ingestion_gate_tracks_promoted_decisions() {
        let state = AppState::new(test_audit());
        let app = Router::new()
            .merge(ingest_routes())
            .merge(dashboard_api_routes())
            .with_state(state.clone());

        // Ingest and promote a candidate
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "title": "To be promoted",
                            "description": "will be tracked",
                            "level": "product",
                            "source": "promote-me",
                            "evidence": [{"span_start": 0, "span_end": 5, "excerpt": "test"}]
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        let first_id = state
            .candidates
            .read()
            .await
            .values()
            .next()
            .unwrap()
            .id
            .to_string();

        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboard/command")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_string(&serde_json::json!({
                            "target_id": first_id,
                            "command": "accept_candidate"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        // Get ingestion gate
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/dashboard/ingestion-gate")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let items: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();

        assert_eq!(items.len(), 1);
        // Promoted source is now tracked
        assert_eq!(items[0]["tracked"].as_bool().unwrap(), true);
        assert_eq!(
            items[0]["context_disposition"].as_str().unwrap(),
            "tracked_decision"
        );
        // Staleness is NOT advisory for tracked context
        assert_eq!(items[0]["stale_is_advisory"].as_bool().unwrap(), false);
    }
}
