//! Replay engine — reconstructs materialized state from event-store entries.
//!
//! The replay module reads events through `EventStoreAdapter::replay()` and
//! rebuilds Source, SourceSnapshot, SourceEvidence, and DecisionCandidate
//! collections. This ensures restart/replay reconstructs candidates without
//! relying on in-memory state.

use bicameral_api::candidate::TrackingState;
use bicameral_api::candidate::{CandidateState, Decision, DecisionCandidate, ReviewLifecycleState};
use bicameral_api::dashboard::{ComplianceState, SignoffState};
use bicameral_api::event_store::{
    BindToCodePayload, EventStoreAdapter, EventStoreEntry, EventStoreError, EventType,
    IngestPayload, ResolveCompliancePayload, RevalidateBindingPayload, UntrackSourcePayload,
};
use bicameral_api::evidence::{BindingEvidence, SourceEvidence};
use bicameral_api::source::{Source, SourceSnapshot};
use std::collections::HashMap;
use uuid::Uuid;

/// Materialized state reconstructed from replaying event-store entries.
#[derive(Debug, Default)]
pub struct ReplayedState {
    pub sources: HashMap<String, Source>,
    pub snapshots: HashMap<String, SourceSnapshot>,
    pub evidence: HashMap<Uuid, SourceEvidence>,
    pub candidates: HashMap<Uuid, DecisionCandidate>,
    pub decisions: HashMap<Uuid, Decision>,
    /// Binding evidence keyed by decision id.
    pub bindings: HashMap<Uuid, Vec<BindingEvidence>>,
    /// Content hashes recorded at bind time, keyed by `BindingEvidence.id`.
    /// Used by `ComplianceEvaluator` to detect content drift.
    pub binding_content_hashes: HashMap<Uuid, Option<String>>,
    /// Revalidation history keyed by binding id. Each entry accumulates
    /// lineage/revalidation events without mutating prior records.
    pub binding_revalidations: HashMap<Uuid, Vec<RevalidateBindingPayload>>,
    pub events: Vec<EventStoreEntry>,
}

/// Replay all events from an adapter and reconstruct materialized state.
pub fn replay_from_adapter(
    adapter: &dyn EventStoreAdapter,
) -> Result<ReplayedState, EventStoreError> {
    let entries = adapter.replay()?;
    let mut state = ReplayedState::default();

    for entry in entries {
        state.events.push(entry.clone());
        match entry.event_type {
            EventType::Ingest => {
                let payload: IngestPayload =
                    serde_json::from_value(entry.payload).map_err(|e| {
                        EventStoreError::Serialization {
                            reason: format!("failed to deserialize IngestPayload: {e}"),
                        }
                    })?;

                state
                    .sources
                    .insert(payload.source.uri.clone(), payload.source);

                if let Some(snap) = payload.snapshot {
                    state.snapshots.insert(snap.snapshot_addr.clone(), snap);
                }

                for ev in payload.evidence {
                    state.evidence.insert(ev.id, ev);
                }

                state
                    .candidates
                    .insert(payload.candidate.id, payload.candidate);
            }
            EventType::BindToCode => {
                let payload: BindToCodePayload =
                    serde_json::from_value(entry.payload).map_err(|e| {
                        EventStoreError::Serialization {
                            reason: format!("failed to deserialize BindToCodePayload: {e}"),
                        }
                    })?;

                let binding_id = payload.binding.id;
                state
                    .binding_content_hashes
                    .insert(binding_id, payload.content_hash.clone());
                state
                    .bindings
                    .entry(payload.decision_id)
                    .or_default()
                    .push(payload.binding);
            }
            EventType::AcceptCandidate => {
                let candidate_id: Uuid = entry
                    .payload
                    .get("candidate_id")
                    .and_then(|v| v.as_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| EventStoreError::Serialization {
                        reason: "AcceptCandidate missing candidate_id".to_string(),
                    })?;
                let decision_id: Uuid = entry
                    .payload
                    .get("decision_id")
                    .and_then(|v| v.as_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| EventStoreError::Serialization {
                        reason: "AcceptCandidate missing decision_id".to_string(),
                    })?;

                if let Some(candidate) = state.candidates.get_mut(&candidate_id) {
                    candidate.candidate_state = CandidateState::Promoted;
                    candidate.review_state = ReviewLifecycleState::NeedsSignoffReview;

                    let decision = Decision::from_candidate(candidate, entry.actor.clone());
                    let mut decision = decision;
                    decision.id = decision_id;
                    decision.compliance_state = ComplianceState::Ungrounded;
                    state.decisions.insert(decision_id, decision);
                }
            }
            EventType::RejectCandidate => {
                let candidate_id: Uuid = entry
                    .payload
                    .get("candidate_id")
                    .and_then(|v| v.as_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| EventStoreError::Serialization {
                        reason: "RejectCandidate missing candidate_id".to_string(),
                    })?;

                if let Some(candidate) = state.candidates.get_mut(&candidate_id) {
                    candidate.candidate_state = CandidateState::Rejected;
                    candidate.review_state = ReviewLifecycleState::Materialized;
                }
            }
            EventType::ApproveSignoff => {
                let decision_id: Uuid = entry
                    .payload
                    .get("decision_id")
                    .and_then(|v| v.as_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| EventStoreError::Serialization {
                        reason: "ApproveSignoff missing decision_id".to_string(),
                    })?;

                if let Some(decision) = state.decisions.get_mut(&decision_id) {
                    decision.signoff_state = SignoffState::Approved;
                    decision.review_state = ReviewLifecycleState::ReadyToMaterialize;
                }
            }
            EventType::RejectSignoff => {
                let decision_id: Uuid = entry
                    .payload
                    .get("decision_id")
                    .and_then(|v| v.as_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| EventStoreError::Serialization {
                        reason: "RejectSignoff missing decision_id".to_string(),
                    })?;

                if let Some(decision) = state.decisions.get_mut(&decision_id) {
                    decision.signoff_state = SignoffState::Rejected;
                    decision.review_state = ReviewLifecycleState::Materialized;
                }
            }
            EventType::SupersedeDecision => {
                let decision_id: Uuid = entry
                    .payload
                    .get("decision_id")
                    .and_then(|v| v.as_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| EventStoreError::Serialization {
                        reason: "SupersedeDecision missing decision_id".to_string(),
                    })?;

                if let Some(decision) = state.decisions.get_mut(&decision_id) {
                    decision.signoff_state = SignoffState::Superseded;
                    decision.review_state = ReviewLifecycleState::Materialized;
                }
            }
            EventType::ResolveCompliance => {
                let payload: ResolveCompliancePayload = serde_json::from_value(entry.payload)
                    .map_err(|e| EventStoreError::Serialization {
                        reason: format!("failed to deserialize ResolveCompliancePayload: {e}"),
                    })?;

                if let Some(decision) = state.decisions.get_mut(&payload.decision_id) {
                    decision.compliance_state = payload.compliance_state;
                }
            }
            EventType::RevalidateBinding => {
                let payload: RevalidateBindingPayload = serde_json::from_value(entry.payload)
                    .map_err(|e| EventStoreError::Serialization {
                        reason: format!("failed to deserialize RevalidateBindingPayload: {e}"),
                    })?;

                state
                    .binding_revalidations
                    .entry(payload.binding_id)
                    .or_default()
                    .push(payload);
            }
            EventType::UntrackSource => {
                let payload: UntrackSourcePayload =
                    serde_json::from_value(entry.payload).map_err(|e| {
                        EventStoreError::Serialization {
                            reason: format!("failed to deserialize UntrackSourcePayload: {e}"),
                        }
                    })?;

                if let Some(decision) = state.decisions.get_mut(&payload.decision_id) {
                    decision.tracking_state = TrackingState::Untracked;
                }
            }
            _ => {}
        }
    }

    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_store_adapters::MemoryAdapter;
    use bicameral_api::candidate::DecisionLevel;
    use bicameral_api::event_store::{EventStoreEntry, EventType, IngestPayload};
    use bicameral_api::evidence::SourceEvidence;
    use bicameral_api::source::{Source, SourceSnapshot};

    fn make_ingest_entry(source_uri: &str, with_snapshot: bool) -> EventStoreEntry {
        let source = Source {
            uri: source_uri.to_string(),
            source_type: "test".to_string(),
            label: None,
            source_kind: None,
        };
        let snapshot = if with_snapshot {
            Some(SourceSnapshot {
                snapshot_addr: format!("sha256:abc123_{source_uri}"),
                snapshot_ref: source_uri.to_string(),
                captured_at: chrono::Utc::now(),
                content: Some("test content".to_string()),
                content_hash: Some("abc123".to_string()),
                capture_method: None,
            })
        } else {
            None
        };
        let snap_id = snapshot
            .as_ref()
            .map(|s| s.snapshot_addr.clone())
            .unwrap_or_else(|| format!("inline:{source_uri}"));
        let evidence = vec![SourceEvidence::new(
            snap_id,
            0,
            10,
            "test excerpt".to_string(),
            0.9,
        )];
        let mut candidate = DecisionCandidate::new(
            "Test Decision".to_string(),
            "A test".to_string(),
            DecisionLevel::Architecture,
            source_uri.to_string(),
        );
        candidate.evidence_refs = evidence.iter().map(|e| e.id).collect();
        let payload = IngestPayload {
            source,
            snapshot,
            evidence,
            candidate,
            evidence_references: Vec::new(),
        };
        EventStoreEntry::new(
            EventType::Ingest,
            serde_json::to_value(&payload).unwrap(),
            "test".to_string(),
        )
    }

    #[test]
    fn replay_reconstructs_candidates_from_adapter() {
        let adapter = MemoryAdapter::new();
        let entry = make_ingest_entry("jira://PROJ-123", true);
        adapter.append(entry).unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        assert_eq!(state.candidates.len(), 1);
        assert_eq!(state.sources.len(), 1);
        assert_eq!(state.snapshots.len(), 1);
        assert_eq!(state.evidence.len(), 1);
        assert!(state.sources.contains_key("jira://PROJ-123"));
    }

    #[test]
    fn replay_handles_multiple_ingest_events() {
        let adapter = MemoryAdapter::new();
        adapter
            .append(make_ingest_entry("jira://PROJ-1", true))
            .unwrap();
        adapter
            .append(make_ingest_entry("slack://msg-2", false))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        assert_eq!(state.candidates.len(), 2);
        assert_eq!(state.sources.len(), 2);
        assert_eq!(state.snapshots.len(), 1, "only one entry had a snapshot");
        assert_eq!(state.evidence.len(), 2);
    }

    #[test]
    fn replay_from_empty_adapter() {
        let adapter = MemoryAdapter::new();
        let state = replay_from_adapter(&adapter).unwrap();
        assert!(state.candidates.is_empty());
        assert!(state.sources.is_empty());
    }

    #[test]
    fn replay_uses_portable_identifiers_not_paths() {
        let adapter = MemoryAdapter::new();
        adapter
            .append(make_ingest_entry("jira://PROJ-1", true))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let source = state.sources.values().next().unwrap();
        assert!(
            !source.uri.contains(".bicameral"),
            "Source URI must be a portable identifier, not a .bicameral path"
        );
        let snap = state.snapshots.values().next().unwrap();
        assert!(
            snap.snapshot_addr.starts_with("sha256:"),
            "Snapshot address must be content-addressed, not a file path"
        );
    }

    #[test]
    fn ingest_payload_is_drive_folder_compatible() {
        // Prove that IngestPayload serializes/deserializes identically regardless
        // of substrate — the DriveFolder adapter stores each event as individual
        // JSON (not JSONL), and the payload must round-trip correctly.
        use crate::event_store_adapters::DriveFolderAdapter;

        let dir = tempfile::tempdir().unwrap();
        let drive_adapter = DriveFolderAdapter::new(dir.path());
        let entry = make_ingest_entry("gdrive://doc-42", true);
        drive_adapter.append(entry).unwrap();

        let state = replay_from_adapter(&drive_adapter).unwrap();
        assert_eq!(state.candidates.len(), 1);
        assert_eq!(state.sources.len(), 1);
        assert!(state.sources.contains_key("gdrive://doc-42"));

        // Verify the adapter reports DriveFolder kind
        assert_eq!(
            drive_adapter.substrate_kind(),
            bicameral_api::event_store::SubstrateKind::DriveFolder
        );
    }

    #[test]
    fn git_adapter_replay_round_trips() {
        use crate::event_store_adapters::GitAdapter;

        let dir = tempfile::tempdir().unwrap();
        let git_adapter = GitAdapter::new(dir.path());
        let entry = make_ingest_entry("github://pr-99", true);
        git_adapter.append(entry).unwrap();

        let state = replay_from_adapter(&git_adapter).unwrap();
        assert_eq!(state.candidates.len(), 1);
        assert_eq!(state.sources.len(), 1);
        assert_eq!(state.snapshots.len(), 1);
        assert_eq!(state.evidence.len(), 1);
    }

    #[test]
    fn replay_reconstructs_bind_to_code_events() {
        use bicameral_api::evidence::{BindingConfidence, BindingEvidence, BindingType};

        let adapter = MemoryAdapter::new();
        adapter
            .append(make_ingest_entry("jira://PROJ-1", true))
            .unwrap();

        let decision_id = uuid::Uuid::new_v4();
        let mut binding = BindingEvidence::new(
            decision_id,
            BindingType::CodeRegion,
            "src.rs:1-5".to_string(),
            BindingConfidence::High,
        );
        binding.graph_snapshot_id = Some("gs-abc123".to_string());

        let bind_payload = BindToCodePayload {
            decision_id,
            binding: binding.clone(),
            graph_snapshot_id: "gs-abc123".to_string(),
            validated_sha: "abc123def".to_string(),
            evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
            content_hash: Some("sha256:content".to_string()),
            line_start: Some(1),
            line_end: Some(5),
        };

        adapter
            .append(EventStoreEntry::new(
                EventType::BindToCode,
                serde_json::to_value(&bind_payload).unwrap(),
                "test".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        assert_eq!(state.candidates.len(), 1);
        assert_eq!(state.bindings.len(), 1);
        let decision_bindings = state.bindings.get(&decision_id).unwrap();
        assert_eq!(decision_bindings.len(), 1);
        assert_eq!(decision_bindings[0].target, "src.rs:1-5");
        assert_eq!(
            decision_bindings[0].graph_snapshot_id.as_deref(),
            Some("gs-abc123")
        );
    }

    #[test]
    fn replay_groups_multiple_bindings_per_decision() {
        use bicameral_api::evidence::{BindingConfidence, BindingEvidence, BindingType};

        let adapter = MemoryAdapter::new();
        let decision_id = uuid::Uuid::new_v4();

        for target in &["src/a.rs:1-10", "src/b.rs:5-20"] {
            let binding = BindingEvidence::new(
                decision_id,
                BindingType::CodeRegion,
                target.to_string(),
                BindingConfidence::High,
            );
            let payload = BindToCodePayload {
                decision_id,
                binding,
                graph_snapshot_id: "gs-abc".to_string(),
                validated_sha: "abc123".to_string(),
                evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
                content_hash: None,
                line_start: None,
                line_end: None,
            };
            adapter
                .append(EventStoreEntry::new(
                    EventType::BindToCode,
                    serde_json::to_value(&payload).unwrap(),
                    "test".to_string(),
                ))
                .unwrap();
        }

        let state = replay_from_adapter(&adapter).unwrap();
        let bindings = state.bindings.get(&decision_id).unwrap();
        assert_eq!(bindings.len(), 2);
    }

    // ── Lifecycle replay tests ──────────────────────────────────

    /// Helper: ingest a candidate and return its UUID.
    fn ingest_and_get_id(adapter: &MemoryAdapter, source_uri: &str) -> Uuid {
        let entry = make_ingest_entry(source_uri, true);
        let payload: IngestPayload = serde_json::from_value(entry.payload.clone()).unwrap();
        let id = payload.candidate.id;
        adapter.append(entry).unwrap();
        id
    }

    /// Helper: emit an AcceptCandidate event and return the generated decision id.
    fn emit_accept(adapter: &MemoryAdapter, candidate_id: Uuid) -> Uuid {
        let decision_id = Uuid::new_v4();
        adapter
            .append(EventStoreEntry::new(
                EventType::AcceptCandidate,
                serde_json::json!({
                    "candidate_id": candidate_id.to_string(),
                    "decision_id": decision_id.to_string(),
                }),
                "test".to_string(),
            ))
            .unwrap();
        decision_id
    }

    #[test]
    fn replay_accept_candidate_creates_decision_proposed() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-10");
        let dec_id = emit_accept(&adapter, cand_id);

        let state = replay_from_adapter(&adapter).unwrap();
        assert_eq!(state.decisions.len(), 1);
        let decision = state.decisions.get(&dec_id).unwrap();
        assert_eq!(decision.signoff_state, SignoffState::Proposed);
        assert_eq!(decision.candidate_id, cand_id);

        let candidate = state.candidates.get(&cand_id).unwrap();
        assert_eq!(candidate.candidate_state, CandidateState::Promoted);
    }

    #[test]
    fn replay_approve_signoff_transitions_to_approved() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-11");
        let dec_id = emit_accept(&adapter, cand_id);

        adapter
            .append(EventStoreEntry::new(
                EventType::ApproveSignoff,
                serde_json::json!({ "decision_id": dec_id.to_string() }),
                "test".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();
        assert_eq!(decision.signoff_state, SignoffState::Approved);
        assert_eq!(
            decision.review_state,
            ReviewLifecycleState::ReadyToMaterialize
        );
    }

    #[test]
    fn replay_reject_candidate_marks_rejected() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-12");

        adapter
            .append(EventStoreEntry::new(
                EventType::RejectCandidate,
                serde_json::json!({ "candidate_id": cand_id.to_string() }),
                "test".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        assert!(state.decisions.is_empty());
        let candidate = state.candidates.get(&cand_id).unwrap();
        assert_eq!(candidate.candidate_state, CandidateState::Rejected);
        assert_eq!(candidate.review_state, ReviewLifecycleState::Materialized);
    }

    #[test]
    fn replay_reject_signoff_marks_rejected() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-13");
        let dec_id = emit_accept(&adapter, cand_id);

        adapter
            .append(EventStoreEntry::new(
                EventType::RejectSignoff,
                serde_json::json!({ "decision_id": dec_id.to_string() }),
                "test".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();
        assert_eq!(decision.signoff_state, SignoffState::Rejected);
        assert_eq!(decision.review_state, ReviewLifecycleState::Materialized);
    }

    #[test]
    fn replay_supersede_decision_marks_superseded() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-14");
        let dec_id = emit_accept(&adapter, cand_id);

        adapter
            .append(EventStoreEntry::new(
                EventType::SupersedeDecision,
                serde_json::json!({ "decision_id": dec_id.to_string() }),
                "test".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();
        assert_eq!(decision.signoff_state, SignoffState::Superseded);
        assert_eq!(decision.review_state, ReviewLifecycleState::Materialized);
    }

    #[test]
    fn replay_full_lifecycle_sequence() {
        let adapter = MemoryAdapter::new();

        // Ingest two candidates
        let cand_a = ingest_and_get_id(&adapter, "jira://A");
        let cand_b = ingest_and_get_id(&adapter, "jira://B");

        // Accept both
        let dec_a = emit_accept(&adapter, cand_a);
        let dec_b = emit_accept(&adapter, cand_b);

        // Approve A, reject B's signoff
        adapter
            .append(EventStoreEntry::new(
                EventType::ApproveSignoff,
                serde_json::json!({ "decision_id": dec_a.to_string() }),
                "test".to_string(),
            ))
            .unwrap();
        adapter
            .append(EventStoreEntry::new(
                EventType::RejectSignoff,
                serde_json::json!({ "decision_id": dec_b.to_string() }),
                "test".to_string(),
            ))
            .unwrap();

        // Supersede A
        adapter
            .append(EventStoreEntry::new(
                EventType::SupersedeDecision,
                serde_json::json!({ "decision_id": dec_a.to_string() }),
                "test".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        assert_eq!(state.decisions.len(), 2);

        let da = state.decisions.get(&dec_a).unwrap();
        assert_eq!(da.signoff_state, SignoffState::Superseded);

        let db = state.decisions.get(&dec_b).unwrap();
        assert_eq!(db.signoff_state, SignoffState::Rejected);

        // Both candidates should be promoted
        assert_eq!(
            state.candidates.get(&cand_a).unwrap().candidate_state,
            CandidateState::Promoted
        );
        assert_eq!(
            state.candidates.get(&cand_b).unwrap().candidate_state,
            CandidateState::Promoted
        );
    }

    #[test]
    fn replay_lifecycle_is_substrate_neutral() {
        use crate::event_store_adapters::GitAdapter;

        let dir = tempfile::tempdir().unwrap();
        let git = GitAdapter::new(dir.path());

        let entry = make_ingest_entry("github://pr-200", true);
        let payload: IngestPayload = serde_json::from_value(entry.payload.clone()).unwrap();
        let cand_id = payload.candidate.id;
        git.append(entry).unwrap();

        let dec_id = Uuid::new_v4();
        git.append(EventStoreEntry::new(
            EventType::AcceptCandidate,
            serde_json::json!({
                "candidate_id": cand_id.to_string(),
                "decision_id": dec_id.to_string(),
            }),
            "test".to_string(),
        ))
        .unwrap();
        git.append(EventStoreEntry::new(
            EventType::ApproveSignoff,
            serde_json::json!({ "decision_id": dec_id.to_string() }),
            "test".to_string(),
        ))
        .unwrap();

        let state = replay_from_adapter(&git).unwrap();
        assert_eq!(state.decisions.len(), 1);
        let d = state.decisions.get(&dec_id).unwrap();
        assert_eq!(d.signoff_state, SignoffState::Approved);
    }

    // ── Binding revalidation replay tests ───────────────────────

    fn make_revalidation_payload(
        decision_id: Uuid,
        binding_id: Uuid,
        outcome: bicameral_api::event_store::RevalidationOutcome,
    ) -> RevalidateBindingPayload {
        use bicameral_api::evidence::BindingType;
        RevalidateBindingPayload {
            decision_id,
            binding_id,
            root_binding_id: binding_id,
            binding_type: BindingType::CodeRegion,
            target: "src/lib.rs:10-20".to_string(),
            original_graph_snapshot_id: "gs-original".to_string(),
            original_validated_sha: "aaa111".to_string(),
            current_graph_snapshot_id: "gs-revalidated".to_string(),
            current_validated_sha: "bbb222".to_string(),
            evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
            content_hash: Some("sha256:newcontent".to_string()),
            line_start: Some(10),
            line_end: Some(20),
            outcome,
            symbol_identity: None,
            replacement_binding_id: None,
            governance_id: None,
        }
    }

    // ── Tracking-state replay tests (issue #191, ADR-0022) ───────

    #[test]
    fn replay_accept_candidate_materializes_tracked_decision() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-191a");
        let dec_id = emit_accept(&adapter, cand_id);

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();

        assert_eq!(
            decision.tracking_state,
            bicameral_api::candidate::TrackingState::Tracked,
            "promoted Decision must default to Tracked per ADR-0022"
        );
        assert_eq!(
            decision.signoff_state,
            SignoffState::Proposed,
            "freshly promoted Decision must have signoff_state == Proposed"
        );
    }

    #[test]
    fn replay_approve_signoff_leaves_tracking_unchanged() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-191b");
        let dec_id = emit_accept(&adapter, cand_id);

        adapter
            .append(EventStoreEntry::new(
                EventType::ApproveSignoff,
                serde_json::json!({ "decision_id": dec_id.to_string() }),
                "reviewer".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();

        assert_eq!(
            decision.signoff_state,
            SignoffState::Approved,
            "signoff must transition to Approved"
        );
        assert_eq!(
            decision.tracking_state,
            bicameral_api::candidate::TrackingState::Tracked,
            "approve_signoff must not toggle tracking_state"
        );
    }

    #[test]
    fn replay_reject_signoff_leaves_tracking_unchanged() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-191c");
        let dec_id = emit_accept(&adapter, cand_id);

        adapter
            .append(EventStoreEntry::new(
                EventType::RejectSignoff,
                serde_json::json!({ "decision_id": dec_id.to_string() }),
                "reviewer".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();

        assert_eq!(
            decision.signoff_state,
            SignoffState::Rejected,
            "signoff must transition to Rejected"
        );
        assert_eq!(
            decision.tracking_state,
            bicameral_api::candidate::TrackingState::Tracked,
            "reject_signoff must not toggle tracking_state"
        );
    }

    #[test]
    fn replay_supersede_decision_leaves_tracking_unchanged() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-191d");
        let dec_id = emit_accept(&adapter, cand_id);

        adapter
            .append(EventStoreEntry::new(
                EventType::SupersedeDecision,
                serde_json::json!({ "decision_id": dec_id.to_string() }),
                "system".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();

        assert_eq!(decision.signoff_state, SignoffState::Superseded);
        assert_eq!(
            decision.tracking_state,
            bicameral_api::candidate::TrackingState::Tracked,
            "supersede must not toggle tracking_state"
        );
    }

    #[test]
    fn replay_full_lifecycle_preserves_tracking_through_signoff_transitions() {
        let adapter = MemoryAdapter::new();
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-191e");
        let dec_id = emit_accept(&adapter, cand_id);

        // Approve signoff
        adapter
            .append(EventStoreEntry::new(
                EventType::ApproveSignoff,
                serde_json::json!({ "decision_id": dec_id.to_string() }),
                "reviewer".to_string(),
            ))
            .unwrap();

        // Then supersede
        adapter
            .append(EventStoreEntry::new(
                EventType::SupersedeDecision,
                serde_json::json!({ "decision_id": dec_id.to_string() }),
                "system".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();

        assert_eq!(
            decision.signoff_state,
            SignoffState::Superseded,
            "signoff must reflect the final transition"
        );
        assert_eq!(
            decision.tracking_state,
            bicameral_api::candidate::TrackingState::Tracked,
            "tracking must remain Tracked through all signoff transitions"
        );
    }

    #[test]
    fn replay_legacy_decision_without_tracking_field_defaults_to_tracked() {
        let adapter = MemoryAdapter::new();

        // Simulate a legacy AcceptCandidate event whose payload was written
        // before the tracking_state field existed. The Decision constructor
        // + serde default ensures backward compatibility.
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-191-legacy");
        let dec_id = emit_accept(&adapter, cand_id);

        let state = replay_from_adapter(&adapter).unwrap();
        let decision = state.decisions.get(&dec_id).unwrap();

        assert_eq!(
            decision.tracking_state,
            bicameral_api::candidate::TrackingState::Tracked,
            "legacy events without tracking_state must default to Tracked"
        );
    }

    // ── Binding revalidation replay tests ───────────────────────

    #[test]
    fn replay_revalidate_binding_accepted() {
        use bicameral_api::event_store::RevalidationOutcome;
        use bicameral_api::evidence::{BindingConfidence, BindingEvidence, BindingType};

        let adapter = MemoryAdapter::new();

        // Set up a decision with a binding
        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-100");
        let dec_id = emit_accept(&adapter, cand_id);
        let binding_id = Uuid::new_v4();

        let mut binding = BindingEvidence::new(
            dec_id,
            BindingType::CodeRegion,
            "src/lib.rs:10-20".to_string(),
            BindingConfidence::High,
        );
        binding.id = binding_id;
        binding.graph_snapshot_id = Some("gs-original".to_string());

        let bind_payload = BindToCodePayload {
            decision_id: dec_id,
            binding,
            graph_snapshot_id: "gs-original".to_string(),
            validated_sha: "aaa111".to_string(),
            evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
            content_hash: Some("sha256:oldcontent".to_string()),
            line_start: Some(10),
            line_end: Some(20),
        };
        adapter
            .append(EventStoreEntry::new(
                EventType::BindToCode,
                serde_json::to_value(&bind_payload).unwrap(),
                "test".to_string(),
            ))
            .unwrap();

        // Emit a confirmed revalidation at a later snapshot
        let reval_payload =
            make_revalidation_payload(dec_id, binding_id, RevalidationOutcome::Confirmed);
        adapter
            .append(EventStoreEntry::new(
                EventType::RevalidateBinding,
                serde_json::to_value(&reval_payload).unwrap(),
                "reviewer-bot".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();

        // Original binding is preserved immutably
        let decision_bindings = state.bindings.get(&dec_id).unwrap();
        assert_eq!(decision_bindings.len(), 1);
        assert_eq!(decision_bindings[0].id, binding_id);

        // Revalidation history accumulated
        let revals = state.binding_revalidations.get(&binding_id).unwrap();
        assert_eq!(revals.len(), 1);
        assert_eq!(revals[0].outcome, RevalidationOutcome::Confirmed);
        assert_eq!(revals[0].current_graph_snapshot_id, "gs-revalidated");
        assert_eq!(revals[0].current_validated_sha, "bbb222");
        assert_eq!(revals[0].original_graph_snapshot_id, "gs-original");
    }

    #[test]
    fn replay_revalidate_binding_replacement_lineage() {
        use bicameral_api::event_store::{RevalidationOutcome, SymbolIdentity};
        use bicameral_api::evidence::{BindingConfidence, BindingEvidence, BindingType};

        let adapter = MemoryAdapter::new();

        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-200");
        let dec_id = emit_accept(&adapter, cand_id);
        let original_binding_id = Uuid::new_v4();
        let replacement_binding_id = Uuid::new_v4();

        // Original binding (symbol type)
        let mut binding = BindingEvidence::new(
            dec_id,
            BindingType::Symbol,
            "my_module::process_data".to_string(),
            BindingConfidence::High,
        );
        binding.id = original_binding_id;
        binding.graph_snapshot_id = Some("gs-v1".to_string());

        let bind_payload = BindToCodePayload {
            decision_id: dec_id,
            binding,
            graph_snapshot_id: "gs-v1".to_string(),
            validated_sha: "sha-v1".to_string(),
            evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
            content_hash: Some("sha256:sym-v1".to_string()),
            line_start: Some(50),
            line_end: Some(80),
        };
        adapter
            .append(EventStoreEntry::new(
                EventType::BindToCode,
                serde_json::to_value(&bind_payload).unwrap(),
                "test".to_string(),
            ))
            .unwrap();

        // Emit a replacement revalidation (symbol moved/renamed)
        let reval_payload = RevalidateBindingPayload {
            decision_id: dec_id,
            binding_id: original_binding_id,
            root_binding_id: original_binding_id,
            binding_type: BindingType::Symbol,
            target: "my_module::transform_data".to_string(),
            original_graph_snapshot_id: "gs-v1".to_string(),
            original_validated_sha: "sha-v1".to_string(),
            current_graph_snapshot_id: "gs-v2".to_string(),
            current_validated_sha: "sha-v2".to_string(),
            evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
            content_hash: Some("sha256:sym-v2".to_string()),
            line_start: Some(55),
            line_end: Some(90),
            outcome: RevalidationOutcome::Replaced,
            symbol_identity: Some(SymbolIdentity {
                symbol_name: "transform_data".to_string(),
                qualified_name: Some("my_module::transform_data".to_string()),
                structural_hash: Some("struct-hash-v2".to_string()),
                resolver_identity: Some("tree-sitter-rust@0.21".to_string()),
                parser_metadata: Some("rust/tags.scm".to_string()),
            }),
            replacement_binding_id: Some(replacement_binding_id),
            governance_id: None,
        };
        adapter
            .append(EventStoreEntry::new(
                EventType::RevalidateBinding,
                serde_json::to_value(&reval_payload).unwrap(),
                "revalidation-bot".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();

        // Original binding preserved
        let decision_bindings = state.bindings.get(&dec_id).unwrap();
        assert_eq!(decision_bindings.len(), 1);
        assert_eq!(decision_bindings[0].id, original_binding_id);
        assert_eq!(decision_bindings[0].target, "my_module::process_data");

        // Revalidation history tracks the replacement
        let revals = state
            .binding_revalidations
            .get(&original_binding_id)
            .unwrap();
        assert_eq!(revals.len(), 1);
        assert_eq!(revals[0].outcome, RevalidationOutcome::Replaced);
        assert_eq!(
            revals[0].replacement_binding_id,
            Some(replacement_binding_id)
        );
        assert_eq!(revals[0].target, "my_module::transform_data");

        // Symbol identity is preserved
        let sym = revals[0].symbol_identity.as_ref().unwrap();
        assert_eq!(sym.symbol_name, "transform_data");
        assert_eq!(
            sym.qualified_name.as_deref(),
            Some("my_module::transform_data")
        );
        assert_eq!(sym.structural_hash.as_deref(), Some("struct-hash-v2"));
    }

    #[test]
    fn replay_revalidate_binding_failed_distinguishable() {
        use bicameral_api::event_store::RevalidationOutcome;
        use bicameral_api::evidence::{BindingConfidence, BindingEvidence, BindingType};

        let adapter = MemoryAdapter::new();

        let cand_id = ingest_and_get_id(&adapter, "jira://PROJ-300");
        let dec_id = emit_accept(&adapter, cand_id);
        let binding_id = Uuid::new_v4();

        let mut binding = BindingEvidence::new(
            dec_id,
            BindingType::FilePath,
            "src/old_file.rs".to_string(),
            BindingConfidence::High,
        );
        binding.id = binding_id;
        binding.graph_snapshot_id = Some("gs-init".to_string());

        let bind_payload = BindToCodePayload {
            decision_id: dec_id,
            binding,
            graph_snapshot_id: "gs-init".to_string(),
            validated_sha: "sha-init".to_string(),
            evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
            content_hash: None,
            line_start: None,
            line_end: None,
        };
        adapter
            .append(EventStoreEntry::new(
                EventType::BindToCode,
                serde_json::to_value(&bind_payload).unwrap(),
                "test".to_string(),
            ))
            .unwrap();

        // Failed revalidation — file was deleted
        let mut reval_payload =
            make_revalidation_payload(dec_id, binding_id, RevalidationOutcome::Failed);
        reval_payload.evidence_state = bicameral_api::evidence::GraphEvidenceState::NotFound;
        reval_payload.content_hash = None;
        adapter
            .append(EventStoreEntry::new(
                EventType::RevalidateBinding,
                serde_json::to_value(&reval_payload).unwrap(),
                "ci-bot".to_string(),
            ))
            .unwrap();

        // Then a successful re-confirmation later
        let reval_confirmed =
            make_revalidation_payload(dec_id, binding_id, RevalidationOutcome::Confirmed);
        adapter
            .append(EventStoreEntry::new(
                EventType::RevalidateBinding,
                serde_json::to_value(&reval_confirmed).unwrap(),
                "reviewer".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();

        let revals = state.binding_revalidations.get(&binding_id).unwrap();
        assert_eq!(revals.len(), 2);

        // First is failed
        assert_eq!(revals[0].outcome, RevalidationOutcome::Failed);
        assert_eq!(
            revals[0].evidence_state,
            bicameral_api::evidence::GraphEvidenceState::NotFound
        );

        // Second is confirmed — distinguishable from the failed one
        assert_eq!(revals[1].outcome, RevalidationOutcome::Confirmed);
        assert_eq!(
            revals[1].evidence_state,
            bicameral_api::evidence::GraphEvidenceState::Verified
        );
    }

    #[test]
    fn replay_revalidation_substrate_neutral_drive_folder() {
        use crate::event_store_adapters::DriveFolderAdapter;
        use bicameral_api::event_store::RevalidationOutcome;
        use bicameral_api::evidence::{BindingConfidence, BindingEvidence, BindingType};

        let dir = tempfile::tempdir().unwrap();
        let adapter = DriveFolderAdapter::new(dir.path());

        let cand_id = {
            let entry = make_ingest_entry("gdrive://doc-reval", true);
            let payload: IngestPayload = serde_json::from_value(entry.payload.clone()).unwrap();
            let id = payload.candidate.id;
            adapter.append(entry).unwrap();
            id
        };

        let dec_id = Uuid::new_v4();
        adapter
            .append(EventStoreEntry::new(
                EventType::AcceptCandidate,
                serde_json::json!({
                    "candidate_id": cand_id.to_string(),
                    "decision_id": dec_id.to_string(),
                }),
                "test".to_string(),
            ))
            .unwrap();

        let binding_id = Uuid::new_v4();
        let mut binding = BindingEvidence::new(
            dec_id,
            BindingType::CodeRegion,
            "main.rs:1-10".to_string(),
            BindingConfidence::Medium,
        );
        binding.id = binding_id;

        let bind_payload = BindToCodePayload {
            decision_id: dec_id,
            binding,
            graph_snapshot_id: "gs-drive".to_string(),
            validated_sha: "sha-drive".to_string(),
            evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
            content_hash: None,
            line_start: Some(1),
            line_end: Some(10),
        };
        adapter
            .append(EventStoreEntry::new(
                EventType::BindToCode,
                serde_json::to_value(&bind_payload).unwrap(),
                "test".to_string(),
            ))
            .unwrap();

        // Revalidation on Drive substrate
        let reval = make_revalidation_payload(dec_id, binding_id, RevalidationOutcome::Confirmed);
        adapter
            .append(EventStoreEntry::new(
                EventType::RevalidateBinding,
                serde_json::to_value(&reval).unwrap(),
                "drive-sync".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        assert_eq!(state.decisions.len(), 1);
        let revals = state.binding_revalidations.get(&binding_id).unwrap();
        assert_eq!(revals.len(), 1);
        assert_eq!(revals[0].outcome, RevalidationOutcome::Confirmed);
    }

    #[test]
    fn replay_revalidation_substrate_neutral_git() {
        use crate::event_store_adapters::GitAdapter;
        use bicameral_api::event_store::RevalidationOutcome;
        use bicameral_api::evidence::{BindingConfidence, BindingEvidence, BindingType};

        let dir = tempfile::tempdir().unwrap();
        let adapter = GitAdapter::new(dir.path());

        let entry = make_ingest_entry("github://pr-reval", true);
        let payload: IngestPayload = serde_json::from_value(entry.payload.clone()).unwrap();
        let cand_id = payload.candidate.id;
        adapter.append(entry).unwrap();

        let dec_id = Uuid::new_v4();
        adapter
            .append(EventStoreEntry::new(
                EventType::AcceptCandidate,
                serde_json::json!({
                    "candidate_id": cand_id.to_string(),
                    "decision_id": dec_id.to_string(),
                }),
                "test".to_string(),
            ))
            .unwrap();

        let binding_id = Uuid::new_v4();
        let mut binding = BindingEvidence::new(
            dec_id,
            BindingType::Symbol,
            "crate::foo::bar".to_string(),
            BindingConfidence::High,
        );
        binding.id = binding_id;

        let bind_payload = BindToCodePayload {
            decision_id: dec_id,
            binding,
            graph_snapshot_id: "gs-git".to_string(),
            validated_sha: "sha-git".to_string(),
            evidence_state: bicameral_api::evidence::GraphEvidenceState::Verified,
            content_hash: Some("sha256:git-content".to_string()),
            line_start: Some(100),
            line_end: Some(150),
        };
        adapter
            .append(EventStoreEntry::new(
                EventType::BindToCode,
                serde_json::to_value(&bind_payload).unwrap(),
                "test".to_string(),
            ))
            .unwrap();

        // Revalidation on Git substrate
        let reval = make_revalidation_payload(dec_id, binding_id, RevalidationOutcome::Confirmed);
        adapter
            .append(EventStoreEntry::new(
                EventType::RevalidateBinding,
                serde_json::to_value(&reval).unwrap(),
                "git-bot".to_string(),
            ))
            .unwrap();

        let state = replay_from_adapter(&adapter).unwrap();
        let revals = state.binding_revalidations.get(&binding_id).unwrap();
        assert_eq!(revals.len(), 1);
        assert_eq!(revals[0].outcome, RevalidationOutcome::Confirmed);
    }
}
