//! Replay engine — reconstructs materialized state from event-store entries.
//!
//! The replay module reads events through `EventStoreAdapter::replay()` and
//! rebuilds Source, SourceSnapshot, SourceEvidence, and DecisionCandidate
//! collections. This ensures restart/replay reconstructs candidates without
//! relying on in-memory state.

use bicameral_api::candidate::{Decision, DecisionCandidate};
use bicameral_api::dashboard::ComplianceState;
use bicameral_api::event_store::{
    EventStoreAdapter, EventStoreEntry, EventStoreError, EventType, IngestPayload,
};
use bicameral_api::evidence::SourceEvidence;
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
            EventType::AcceptCandidate => {
                if let (Some(cand_id_val), Some(decision_id_val)) = (
                    entry.payload.get("candidate_id"),
                    entry.payload.get("decision_id"),
                ) {
                    let cand_id_str = cand_id_val.as_str().unwrap_or_default();
                    let decision_id_str = decision_id_val.as_str().unwrap_or_default();
                    if let (Ok(cand_id), Ok(decision_id)) = (
                        Uuid::parse_str(cand_id_str),
                        Uuid::parse_str(decision_id_str),
                    ) {
                        if let Some(candidate) = state.candidates.get(&cand_id) {
                            let mut decision =
                                Decision::from_candidate(candidate, entry.actor.clone());
                            decision.id = decision_id;
                            decision.compliance_state = ComplianceState::Ungrounded;
                            state.decisions.insert(decision_id, decision);
                        }
                        if let Some(candidate) = state.candidates.get_mut(&cand_id) {
                            candidate.candidate_state =
                                bicameral_api::candidate::CandidateState::Promoted;
                        }
                    }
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
}
