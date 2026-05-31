//! Source-only preflight query surface.
//!
//! Implements the source-only `bicameral.preflight` contract from MCP v0.2 spec
//! §2.2. Returns relevant decisions and candidates with honest `ungrounded`
//! compliance state. Makes no false conflict or grounding claims because no
//! graph/binding evidence is consulted.

use crate::replay::ReplayedState;
use bicameral_api::candidate::{CandidateState, DecisionLevel};
use bicameral_api::dashboard::ComplianceState;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Preflight query input aligned with spec §2.2 `bicameral.preflight`.
#[derive(Debug, Clone, Deserialize)]
pub struct PreflightQuery {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub diff_context: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
}

/// A relevant decision returned by source-only preflight.
#[derive(Debug, Clone, Serialize)]
pub struct PreflightDecision {
    pub decision_id: Uuid,
    pub title: String,
    pub level: DecisionLevel,
    pub signoff_state: bicameral_api::dashboard::SignoffState,
    pub compliance_state: ComplianceState,
    pub review_state: bicameral_api::candidate::ReviewLifecycleState,
    pub relevance: PreflightRelevance,
}

/// A relevant candidate returned by source-only preflight.
#[derive(Debug, Clone, Serialize)]
pub struct PreflightCandidate {
    pub candidate_id: Uuid,
    pub title: String,
    pub candidate_state: CandidateState,
}

/// How the decision/candidate is relevant to the preflight query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PreflightRelevance {
    /// Query terms match decision/candidate text.
    SourceTextMatch,
    /// All decisions returned (no file/symbol filter specified).
    FullLedger,
}

/// Preflight response aligned with spec §2.2.
#[derive(Debug, Clone, Serialize)]
pub struct PreflightResponse {
    pub relevant_decisions: Vec<PreflightDecision>,
    pub relevant_candidates: Vec<PreflightCandidate>,
    pub warnings: Vec<String>,
}

/// Execute a source-only preflight query.
///
/// Without graph/binding evidence, this returns all decisions and candidates
/// whose source text intersects with the query terms (file paths, symbols,
/// diff context). If no query terms are provided, returns the full ledger.
///
/// All decisions are returned with `compliance_state = ungrounded` because
/// no code grounding has been performed.
pub fn query_preflight(state: &ReplayedState, query: &PreflightQuery) -> PreflightResponse {
    let mut warnings = Vec::new();

    if !query.symbols.is_empty() {
        warnings.push(
            "Symbol grounding is not available in source-only preflight. \
             Symbols are matched against decision text only."
                .to_string(),
        );
    }

    let has_query_terms =
        !query.files.is_empty() || !query.symbols.is_empty() || query.diff_context.is_some();

    let query_terms: Vec<String> = build_query_terms(query);

    let mut relevant_decisions: Vec<PreflightDecision> = state
        .decisions
        .values()
        .filter(|d| {
            if !has_query_terms {
                return true;
            }
            let text = format!("{} {}", d.title, d.body).to_lowercase();
            query_terms.iter().any(|term| text.contains(term))
        })
        .map(|d| PreflightDecision {
            decision_id: d.id,
            title: d.title.clone(),
            level: d.level,
            signoff_state: d.signoff_state,
            compliance_state: ComplianceState::Ungrounded,
            review_state: d.review_state,
            relevance: if has_query_terms {
                PreflightRelevance::SourceTextMatch
            } else {
                PreflightRelevance::FullLedger
            },
        })
        .collect();

    relevant_decisions.sort_by(|a, b| a.title.cmp(&b.title));

    let mut relevant_candidates: Vec<PreflightCandidate> = state
        .candidates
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
        .map(|c| PreflightCandidate {
            candidate_id: c.id,
            title: c.title.clone(),
            candidate_state: c.candidate_state,
        })
        .collect();

    relevant_candidates.sort_by(|a, b| a.title.cmp(&b.title));

    if !has_query_terms && (!relevant_decisions.is_empty() || !relevant_candidates.is_empty()) {
        warnings.push("No file/symbol/diff filter specified. Returning full ledger.".to_string());
    }

    if has_query_terms && relevant_decisions.is_empty() && relevant_candidates.is_empty() {
        warnings.push("No decisions or candidates match the query terms.".to_string());
    }

    PreflightResponse {
        relevant_decisions,
        relevant_candidates,
        warnings,
    }
}

fn build_query_terms(query: &PreflightQuery) -> Vec<String> {
    let mut terms = Vec::new();

    for file in &query.files {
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

    for sym in &query.symbols {
        let lower = sym.to_lowercase();
        terms.push(lower.clone());
        terms.push(lower.replace('_', " "));
        if let Some(last) = sym.rsplit("::").next() {
            let l = last.to_lowercase();
            terms.push(l.clone());
            terms.push(l.replace('_', " "));
        }
    }

    if let Some(diff) = &query.diff_context {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_store_adapters::MemoryAdapter;
    use crate::replay::replay_from_adapter;
    use bicameral_api::candidate::DecisionCandidate;
    use bicameral_api::event_store::{
        EventStoreAdapter, EventStoreEntry, EventType, IngestPayload,
    };
    use bicameral_api::evidence::SourceEvidence;
    use bicameral_api::source::Source;

    fn seed_with_decisions() -> ReplayedState {
        let adapter = MemoryAdapter::new();

        for (uri, title, desc) in [
            (
                "jira://PROJ-1",
                "API gateway rate limiting",
                "All public API endpoints must implement rate limiting",
            ),
            (
                "slack://msg-1",
                "Database migration strategy",
                "Use incremental migration from SQLite to PostgreSQL",
            ),
            (
                "github://pr-1",
                "Auth service architecture",
                "Authentication uses JWT with RS256 in auth_service module",
            ),
        ] {
            let source = Source {
                uri: uri.to_string(),
                source_type: "test".to_string(),
                label: None,
            };
            let evidence = vec![SourceEvidence::new(
                format!("inline:{uri}"),
                0,
                10,
                "test".to_string(),
                0.9,
            )];
            let mut candidate = DecisionCandidate::new(
                title.to_string(),
                desc.to_string(),
                DecisionLevel::Architecture,
                uri.to_string(),
            );
            candidate.evidence_refs = evidence.iter().map(|e| e.id).collect();
            let cand_id = candidate.id;

            let payload = IngestPayload {
                source,
                snapshot: None,
                evidence,
                candidate,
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
        }

        replay_from_adapter(&adapter).unwrap()
    }

    #[test]
    fn preflight_returns_all_with_no_filter() {
        let state = seed_with_decisions();

        let resp = query_preflight(
            &state,
            &PreflightQuery {
                files: vec![],
                symbols: vec![],
                diff_context: None,
                branch: None,
            },
        );

        assert_eq!(resp.relevant_decisions.len(), 3);
        for d in &resp.relevant_decisions {
            assert_eq!(d.compliance_state, ComplianceState::Ungrounded);
            assert_eq!(d.relevance, PreflightRelevance::FullLedger);
        }
    }

    #[test]
    fn preflight_filters_by_file_terms() {
        let state = seed_with_decisions();

        let resp = query_preflight(
            &state,
            &PreflightQuery {
                files: vec!["src/auth_service.rs".to_string()],
                symbols: vec![],
                diff_context: None,
                branch: None,
            },
        );

        assert!(
            !resp.relevant_decisions.is_empty(),
            "auth_service file should match auth service decision"
        );
        for d in &resp.relevant_decisions {
            assert_eq!(d.compliance_state, ComplianceState::Ungrounded);
            assert_eq!(d.relevance, PreflightRelevance::SourceTextMatch);
        }
    }

    #[test]
    fn preflight_compliance_always_ungrounded() {
        let state = seed_with_decisions();

        let resp = query_preflight(
            &state,
            &PreflightQuery {
                files: vec![],
                symbols: vec![],
                diff_context: None,
                branch: None,
            },
        );

        for d in &resp.relevant_decisions {
            assert_eq!(
                d.compliance_state,
                ComplianceState::Ungrounded,
                "Source-only preflight must report ungrounded compliance"
            );
        }
    }

    #[test]
    fn preflight_no_false_conflict_claims() {
        let state = seed_with_decisions();

        let resp = query_preflight(
            &state,
            &PreflightQuery {
                files: vec!["nonexistent.rs".to_string()],
                symbols: vec![],
                diff_context: None,
                branch: None,
            },
        );

        assert!(
            resp.relevant_decisions.is_empty(),
            "Preflight must not claim false relevance for unrelated files"
        );
    }

    #[test]
    fn preflight_warns_about_symbol_grounding() {
        let state = seed_with_decisions();

        let resp = query_preflight(
            &state,
            &PreflightQuery {
                files: vec![],
                symbols: vec!["auth_service::jwt_verify".to_string()],
                diff_context: None,
                branch: None,
            },
        );

        assert!(
            resp.warnings.iter().any(|w| w.contains("Symbol grounding")),
            "Should warn that symbol grounding is unavailable"
        );
    }

    #[test]
    fn preflight_excludes_promoted_candidates() {
        let state = seed_with_decisions();

        let resp = query_preflight(
            &state,
            &PreflightQuery {
                files: vec![],
                symbols: vec![],
                diff_context: None,
                branch: None,
            },
        );

        assert!(
            resp.relevant_candidates.is_empty(),
            "All candidates were promoted; none should appear in preflight candidates"
        );
    }

    #[test]
    fn preflight_matches_diff_context() {
        let state = seed_with_decisions();

        let diff = "+ implement rate limiting for API gateway\n- old code";

        let resp = query_preflight(
            &state,
            &PreflightQuery {
                files: vec![],
                symbols: vec![],
                diff_context: Some(diff.to_string()),
                branch: None,
            },
        );

        assert!(
            !resp.relevant_decisions.is_empty(),
            "Diff context mentioning rate limiting should match"
        );
    }
}
