//! Search query surface — deterministic text search over materialized ledger.
//!
//! Implements the source-only `bicameral.search` contract from MCP v0.2 spec
//! §2.2. Searches decisions, candidates, and source evidence excerpts using
//! simple case-insensitive substring matching. No external index infrastructure.

use crate::replay::ReplayedState;
use serde::{Deserialize, Serialize};

/// Search query input aligned with spec §2.2 `bicameral.search`.
#[derive(Debug, Clone, Deserialize)]
pub struct SearchQuery {
    pub query: String,
    #[serde(default = "default_scope")]
    pub scope: SearchScope,
    #[serde(default)]
    pub filters: SearchFilters,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_scope() -> SearchScope {
    SearchScope::All
}

fn default_limit() -> usize {
    20
}

/// Scope of the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    Decisions,
    Candidates,
    All,
}

/// Optional search filters.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SearchFilters {
    #[serde(default)]
    pub level: Option<bicameral_api::candidate::DecisionLevel>,
    #[serde(default)]
    pub signoff_state: Option<bicameral_api::dashboard::SignoffState>,
    #[serde(default)]
    pub compliance_state: Option<bicameral_api::dashboard::ComplianceState>,
}

/// A single search result.
#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    #[serde(rename = "type")]
    pub result_type: SearchResultType,
    pub id: String,
    pub title: String,
    pub snippet: String,
    pub relevance_score: f64,
}

/// The type of entity found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchResultType {
    Decision,
    Candidate,
    SourceExcerpt,
}

/// Search response.
#[derive(Debug, Clone, Serialize)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
}

/// Execute a search over replayed state.
pub fn query_search(state: &ReplayedState, query: &SearchQuery) -> SearchResponse {
    let q = query.query.to_lowercase();
    let mut results = Vec::new();

    if matches!(query.scope, SearchScope::All | SearchScope::Decisions) {
        for decision in state.decisions.values() {
            if let Some(level_filter) = &query.filters.level {
                if decision.level != *level_filter {
                    continue;
                }
            }
            if let Some(signoff_filter) = &query.filters.signoff_state {
                if decision.signoff_state != *signoff_filter {
                    continue;
                }
            }
            if let Some(compliance_filter) = &query.filters.compliance_state {
                if decision.compliance_state != *compliance_filter {
                    continue;
                }
            }

            let title_lower = decision.title.to_lowercase();
            let body_lower = decision.body.to_lowercase();

            let title_match = title_lower.contains(&q);
            let body_match = body_lower.contains(&q);

            if title_match || body_match {
                let score = if title_match { 1.0 } else { 0.7 };
                let snippet = if title_match {
                    decision.title.clone()
                } else {
                    extract_snippet(&decision.body, &q)
                };
                results.push(SearchResult {
                    result_type: SearchResultType::Decision,
                    id: decision.id.to_string(),
                    title: decision.title.clone(),
                    snippet,
                    relevance_score: score,
                });
            }
        }
    }

    if matches!(query.scope, SearchScope::All | SearchScope::Candidates) {
        for candidate in state.candidates.values() {
            if let Some(level_filter) = &query.filters.level {
                if candidate.level != *level_filter {
                    continue;
                }
            }

            let title_lower = candidate.title.to_lowercase();
            let desc_lower = candidate.description.to_lowercase();

            let title_match = title_lower.contains(&q);
            let desc_match = desc_lower.contains(&q);

            if title_match || desc_match {
                let score = if title_match { 0.9 } else { 0.6 };
                let snippet = if title_match {
                    candidate.title.clone()
                } else {
                    extract_snippet(&candidate.description, &q)
                };
                results.push(SearchResult {
                    result_type: SearchResultType::Candidate,
                    id: candidate.id.to_string(),
                    title: candidate.title.clone(),
                    snippet,
                    relevance_score: score,
                });
            }
        }

        // Search source evidence excerpts
        for evidence in state.evidence.values() {
            let excerpt_lower = evidence.excerpt.to_lowercase();
            if excerpt_lower.contains(&q) {
                results.push(SearchResult {
                    result_type: SearchResultType::SourceExcerpt,
                    id: evidence.id.to_string(),
                    title: format!("Evidence from {}", evidence.snapshot_id),
                    snippet: evidence.excerpt.clone(),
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
    results.truncate(query.limit);

    SearchResponse { results }
}

fn extract_snippet(text: &str, query: &str) -> String {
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

    fn seed_adapter() -> MemoryAdapter {
        let adapter = MemoryAdapter::new();

        for (uri, title, desc, excerpt) in [
            (
                "jira://PROJ-1",
                "Use microservices",
                "Architecture should use microservices pattern",
                "The system shall use microservices",
            ),
            (
                "slack://msg-1",
                "API rate limits",
                "We need rate limiting on all public APIs",
                "rate limiting is essential for public endpoints",
            ),
            (
                "github://pr-1",
                "Database migration",
                "Switch from SQLite to PostgreSQL for production",
                "PostgreSQL required for scaling",
            ),
        ] {
            let source = Source {
                uri: uri.to_string(),
                source_type: "test".to_string(),
                label: None,
                source_kind: None,
            };
            let evidence = vec![SourceEvidence::new(
                format!("inline:{uri}"),
                0,
                excerpt.len(),
                excerpt.to_string(),
                0.9,
            )];
            let mut candidate = DecisionCandidate::new(
                title.to_string(),
                desc.to_string(),
                DecisionLevel::Architecture,
                uri.to_string(),
            );
            candidate.evidence_refs = evidence.iter().map(|e| e.id).collect();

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
        }
        adapter
    }

    #[test]
    fn search_finds_candidates_by_title() {
        let adapter = seed_adapter();
        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_search(
            &state,
            &SearchQuery {
                query: "microservices".to_string(),
                scope: SearchScope::Candidates,
                filters: SearchFilters::default(),
                limit: 20,
            },
        );

        assert!(!resp.results.is_empty());
        assert_eq!(resp.results[0].result_type, SearchResultType::Candidate);
        assert!(resp.results[0].title.contains("microservices"));
    }

    #[test]
    fn search_finds_source_excerpts() {
        let adapter = seed_adapter();
        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_search(
            &state,
            &SearchQuery {
                query: "PostgreSQL".to_string(),
                scope: SearchScope::All,
                filters: SearchFilters::default(),
                limit: 20,
            },
        );

        let has_excerpt = resp
            .results
            .iter()
            .any(|r| r.result_type == SearchResultType::SourceExcerpt);
        assert!(has_excerpt);
    }

    #[test]
    fn search_respects_limit() {
        let adapter = seed_adapter();
        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_search(
            &state,
            &SearchQuery {
                query: "".to_string(),
                scope: SearchScope::All,
                filters: SearchFilters::default(),
                limit: 1,
            },
        );

        assert!(resp.results.len() <= 1);
    }

    #[test]
    fn search_finds_decisions_after_promotion() {
        let adapter = seed_adapter();

        // Promote first candidate
        let state_before = replay_from_adapter(&adapter).unwrap();
        let first_cand = state_before.candidates.values().next().unwrap();
        let cand_id = first_cand.id;
        let decision_id = uuid::Uuid::new_v4();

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

        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_search(
            &state,
            &SearchQuery {
                query: first_cand.title.to_lowercase(),
                scope: SearchScope::Decisions,
                filters: SearchFilters::default(),
                limit: 20,
            },
        );

        assert!(!resp.results.is_empty());
        assert_eq!(resp.results[0].result_type, SearchResultType::Decision);
    }

    #[test]
    fn search_case_insensitive() {
        let adapter = seed_adapter();
        let state = replay_from_adapter(&adapter).unwrap();

        let resp = query_search(
            &state,
            &SearchQuery {
                query: "RATE LIMITS".to_string(),
                scope: SearchScope::Candidates,
                filters: SearchFilters::default(),
                limit: 20,
            },
        );

        assert!(!resp.results.is_empty());
    }
}
