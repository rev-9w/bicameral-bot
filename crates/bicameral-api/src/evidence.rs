//! Evidence types — linking decisions to sources and code.
//!
//! Aligned with MCP v0.2 spec §5 (source evidence pipeline).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Source evidence — a span pointer into a `SourceSnapshot`.
///
/// Per spec §5.2 stage 3: `SourceEvidence` is a span pointer into a snapshot
/// — the specific excerpt that supports a claim.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceEvidence {
    pub id: Uuid,
    /// The snapshot this evidence points into.
    pub snapshot_id: String,
    pub span_start: usize,
    pub span_end: usize,
    pub excerpt: String,
    pub confidence: f64,
    #[serde(default)]
    pub extraction_method: Option<ExtractionMethod>,
    pub captured_at: DateTime<Utc>,
}

impl SourceEvidence {
    pub fn new(
        snapshot_id: String,
        span_start: usize,
        span_end: usize,
        excerpt: String,
        confidence: f64,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            snapshot_id,
            span_start,
            span_end,
            excerpt,
            confidence,
            extraction_method: None,
            captured_at: Utc::now(),
        }
    }
}

/// How evidence was extracted from a source snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionMethod {
    LlmExtract,
    Regex,
    Manual,
}

/// Evidence binding a decision to specific code symbols, files, or paths.
///
/// Binding evidence answers "what code does this decision constrain?" — a file
/// path, function symbol, dependency, deploy surface, or code region.
///
/// Binding confidence is intentionally separate from extraction confidence and
/// compliance confidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BindingEvidence {
    pub id: Uuid,
    pub candidate_id: Uuid,
    pub binding_type: BindingType,
    pub target: String,
    pub confidence: BindingConfidence,
    pub explanation: Option<String>,
    pub bound_at: DateTime<Utc>,
    #[serde(default)]
    pub metadata: serde_json::Value,
}

impl BindingEvidence {
    pub fn new(
        candidate_id: Uuid,
        binding_type: BindingType,
        target: String,
        confidence: BindingConfidence,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            candidate_id,
            binding_type,
            target,
            confidence,
            explanation: None,
            bound_at: Utc::now(),
            metadata: serde_json::Value::Null,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingType {
    FilePath,
    Symbol,
    Dependency,
    DeploySurface,
    CodeRegion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingConfidence {
    Low,
    Medium,
    High,
}

/// Graph evidence state from ADR-0010 §Evidence States.
///
/// Distinguishes evidence state from ranking confidence. Only `Verified` graph
/// claims may materialize bindings, support compliance conclusions, or produce
/// blocking governance results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphEvidenceState {
    /// Proven against the requested snapshot.
    Verified,
    /// The relevant snapshot and required files were inspected; symbol/edge absent.
    NotFound,
    /// Required files or neighborhoods have not been parsed or resolved.
    UnknownNotIndexed,
    /// Available index data does not match the requested snapshot, parser version, or index version.
    UnknownStale,
    /// Multiple occurrences match; API cannot select one without more caller input.
    Ambiguous,
    /// Language, file type, generated artifact, or resolver behavior is outside supported exact validation.
    Unsupported,
    /// Search or ranking found a possible match, but it is not verified graph evidence.
    ApproximateCandidate,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_evidence_state_serializes_to_snake_case() {
        let cases = vec![
            (GraphEvidenceState::Verified, "\"verified\""),
            (GraphEvidenceState::NotFound, "\"not_found\""),
            (
                GraphEvidenceState::UnknownNotIndexed,
                "\"unknown_not_indexed\"",
            ),
            (GraphEvidenceState::UnknownStale, "\"unknown_stale\""),
            (GraphEvidenceState::Ambiguous, "\"ambiguous\""),
            (GraphEvidenceState::Unsupported, "\"unsupported\""),
            (
                GraphEvidenceState::ApproximateCandidate,
                "\"approximate_candidate\"",
            ),
        ];
        for (variant, expected) in cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }
    }

    #[test]
    fn graph_evidence_state_deserializes_from_snake_case() {
        let cases = vec![
            ("\"verified\"", GraphEvidenceState::Verified),
            ("\"not_found\"", GraphEvidenceState::NotFound),
            (
                "\"unknown_not_indexed\"",
                GraphEvidenceState::UnknownNotIndexed,
            ),
            ("\"unknown_stale\"", GraphEvidenceState::UnknownStale),
            ("\"ambiguous\"", GraphEvidenceState::Ambiguous),
            ("\"unsupported\"", GraphEvidenceState::Unsupported),
            (
                "\"approximate_candidate\"",
                GraphEvidenceState::ApproximateCandidate,
            ),
        ];
        for (json, expected) in cases {
            assert_eq!(
                serde_json::from_str::<GraphEvidenceState>(json).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn graph_evidence_state_rejects_unknown_variant() {
        assert!(serde_json::from_str::<GraphEvidenceState>("\"ratified\"").is_err());
    }
}
