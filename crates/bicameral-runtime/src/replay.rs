//! Replay engine — reconstructs materialized state from event-store entries.
//!
//! The replay module reads events through `EventStoreAdapter::replay()` and
//! rebuilds Source, SourceSnapshot, SourceEvidence, and DecisionCandidate
//! collections. This ensures restart/replay reconstructs candidates without
//! relying on in-memory state.

use bicameral_api::candidate::DecisionCandidate;
use bicameral_api::event_store::{
    BindToCodePayload, EventStoreAdapter, EventStoreError, EventType, IngestPayload,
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
    /// Binding evidence keyed by binding id, grouped by decision id.
    pub bindings: HashMap<Uuid, Vec<BindingEvidence>>,
}

/// Replay all events from an adapter and reconstruct materialized state.
pub fn replay_from_adapter(
    adapter: &dyn EventStoreAdapter,
) -> Result<ReplayedState, EventStoreError> {
    let entries = adapter.replay()?;
    let mut state = ReplayedState::default();

    for entry in entries {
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

                state
                    .bindings
                    .entry(payload.decision_id)
                    .or_default()
                    .push(payload.binding);
            }
            _ => {
                // Other event types (AcceptCandidate, RejectCandidate, etc.)
                // are out of scope for this slice.
            }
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
}
