//! History query surface — reads replayed/materialized decision state.
//!
//! Implements the source-only `bicameral.history` contract from MCP v0.2 spec
//! §2.2. Returns decisions, candidates, and optionally events from the
//! replayed event store. No grounding or compliance claims are made.

use crate::replay::ReplayedState;
use bicameral_api::candidate::Decision;
use bicameral_api::dashboard::ComplianceState;
use bicameral_api::event_store::EventStoreEntry;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// History query input aligned with spec §2.2 `bicameral.history`.
#[derive(Debug, Clone, Deserialize)]
pub struct HistoryQuery {
    #[serde(default)]
    pub decision_id: Option<Uuid>,
    #[serde(default)]
    pub include_events: bool,
    #[serde(default)]
    pub include_candidates: bool,
    #[serde(default)]
    pub since: Option<DateTime<Utc>>,
}

/// A single decision entry in the history response.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryDecision {
    pub decision_id: Uuid,
    pub candidate_id: Uuid,
    pub title: String,
    pub body: String,
    pub level: bicameral_api::candidate::DecisionLevel,
    pub signoff_state: bicameral_api::dashboard::SignoffState,
    pub compliance_state: ComplianceState,
    pub review_state: bicameral_api::candidate::ReviewLifecycleState,
    pub source_id: Option<String>,
    pub promoted_at: DateTime<Utc>,
    pub promoted_by: String,
}

impl From<&Decision> for HistoryDecision {
    fn from(d: &Decision) -> Self {
        Self {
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
        }
    }
}

/// A single candidate entry in the history response.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryCandidate {
    pub candidate_id: Uuid,
    pub title: String,
    pub description: String,
    pub level: bicameral_api::candidate::DecisionLevel,
    pub candidate_state: bicameral_api::candidate::CandidateState,
    pub source: String,
}

/// History response aligned with spec §2.2.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryResponse {
    pub decisions: Vec<HistoryDecision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidates: Option<Vec<HistoryCandidate>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<EventStoreEntry>>,
}

/// Query history from replayed state.
pub fn query_history(state: &ReplayedState, query: &HistoryQuery) -> HistoryResponse {
    let mut decisions: Vec<HistoryDecision> = if let Some(id) = query.decision_id {
        state
            .decisions
            .get(&id)
            .map(|d| vec![HistoryDecision::from(d)])
            .unwrap_or_default()
    } else {
        state
            .decisions
            .values()
            .map(HistoryDecision::from)
            .collect()
    };

    if let Some(since) = query.since {
        decisions.retain(|d| d.promoted_at >= since);
    }

    decisions.sort_by_key(|d| std::cmp::Reverse(d.promoted_at));

    let candidates = if query.include_candidates {
        let mut cands: Vec<HistoryCandidate> = state
            .candidates
            .values()
            .map(|c| HistoryCandidate {
                candidate_id: c.id,
                title: c.title.clone(),
                description: c.description.clone(),
                level: c.level,
                candidate_state: c.candidate_state,
                source: c.source.clone(),
            })
            .collect();
        cands.sort_by(|a, b| a.title.cmp(&b.title));
        Some(cands)
    } else {
        None
    };

    let events = if query.include_events {
        let mut evts = state.events.clone();
        if let Some(since) = query.since {
            evts.retain(|e| e.timestamp >= since);
        }
        Some(evts)
    } else {
        None
    };

    HistoryResponse {
        decisions,
        candidates,
        events,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_store_adapters::MemoryAdapter;
    use crate::replay::replay_from_adapter;
    use bicameral_api::candidate::{DecisionCandidate, DecisionLevel};
    use bicameral_api::event_store::{
        EventStoreAdapter, EventStoreEntry, EventType, IngestPayload,
    };
    use bicameral_api::evidence::SourceEvidence;
    use bicameral_api::source::Source;

    fn seed_adapter_with_decision() -> (MemoryAdapter, Uuid, Uuid) {
        let adapter = MemoryAdapter::new();

        let source = Source {
            uri: "jira://TEST-1".to_string(),
            source_type: "jira".to_string(),
            label: None,
            source_kind: None,
        };
        let evidence = vec![SourceEvidence::new(
            "inline:jira://TEST-1".to_string(),
            0,
            10,
            "test excerpt".to_string(),
            0.9,
        )];
        let mut candidate = DecisionCandidate::new(
            "Architecture Decision".to_string(),
            "We should use microservices".to_string(),
            DecisionLevel::Architecture,
            "jira://TEST-1".to_string(),
        );
        candidate.evidence_refs = evidence.iter().map(|e| e.id).collect();
        let cand_id = candidate.id;

        let payload = IngestPayload {
            source,
            snapshot: None,
            evidence,
            candidate,
            evidence_references: Vec::new(),
        };
        adapter
            .append(EventStoreEntry::new(
                EventType::Ingest,
                serde_json::to_value(&payload).unwrap(),
                "test".to_string(),
            ))
            .unwrap();

        let decision_id = Uuid::new_v4();
        adapter
            .append(EventStoreEntry::new(
                EventType::AcceptCandidate,
                serde_json::json!({
                    "candidate_id": cand_id.to_string(),
                    "decision_id": decision_id.to_string(),
                }),
                "test".to_string(),
            ))
            .unwrap();

        (adapter, cand_id, decision_id)
    }

    #[test]
    fn history_returns_all_decisions() {
        let (adapter, _, _) = seed_adapter_with_decision();
        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_history(
            &state,
            &HistoryQuery {
                decision_id: None,
                include_events: false,
                include_candidates: false,
                since: None,
            },
        );

        assert_eq!(resp.decisions.len(), 1);
        assert_eq!(resp.decisions[0].title, "Architecture Decision");
        assert_eq!(
            resp.decisions[0].compliance_state,
            ComplianceState::Ungrounded
        );
        assert!(resp.candidates.is_none());
        assert!(resp.events.is_none());
    }

    #[test]
    fn history_filters_by_decision_id() {
        let (adapter, _, decision_id) = seed_adapter_with_decision();
        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_history(
            &state,
            &HistoryQuery {
                decision_id: Some(decision_id),
                include_events: false,
                include_candidates: false,
                since: None,
            },
        );
        assert_eq!(resp.decisions.len(), 1);

        let resp_miss = query_history(
            &state,
            &HistoryQuery {
                decision_id: Some(Uuid::new_v4()),
                include_events: false,
                include_candidates: false,
                since: None,
            },
        );
        assert!(resp_miss.decisions.is_empty());
    }

    #[test]
    fn history_includes_candidates_when_requested() {
        let (adapter, _, _) = seed_adapter_with_decision();
        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_history(
            &state,
            &HistoryQuery {
                decision_id: None,
                include_events: false,
                include_candidates: true,
                since: None,
            },
        );
        assert!(resp.candidates.is_some());
        assert_eq!(resp.candidates.unwrap().len(), 1);
    }

    #[test]
    fn history_includes_events_when_requested() {
        let (adapter, _, _) = seed_adapter_with_decision();
        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_history(
            &state,
            &HistoryQuery {
                decision_id: None,
                include_events: true,
                include_candidates: false,
                since: None,
            },
        );
        assert!(resp.events.is_some());
        assert_eq!(resp.events.unwrap().len(), 2);
    }
}
