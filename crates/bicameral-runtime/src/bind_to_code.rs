//! bind_to_code — verified file/range binding proposal.
//!
//! Implements the ADR-0010 contract: only verified local graph evidence may
//! produce a `BindingProposal`. The proposal is a graph fact, not accepted
//! `BindingEvidence`. Accepted `BindingEvidence` is materialized only at the
//! gateway/event-store boundary via the `BindToCode` governance event.
//!
//! Unverified, ambiguous, unsupported, or stale bindings are rejected with a
//! typed reason. Snapshot mismatch between the inspection snapshot and the
//! requested snapshot is explicit.

use bicameral_api::evidence::{
    BindingConfidence, BindingProposal, BindingType, FileInspectionResult, GraphEvidenceState,
    GraphSnapshot,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::grounding::FileInspector;

/// Request to bind a decision to a file (and optional line range).
#[derive(Debug, Clone, Deserialize)]
pub struct BindToCodeRequest {
    pub decision_id: Uuid,
    pub file: String,
    pub line_start: Option<u32>,
    pub line_end: Option<u32>,
    pub explanation: Option<String>,
}

/// Outcome of a `bind_to_code` attempt.
///
/// Returns a `BindingProposal` (graph fact) on success — not accepted
/// `BindingEvidence`. The gateway/event-store path converts the proposal
/// into accepted evidence via `BindingProposal::into_accepted_evidence()`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BindToCodeResult {
    /// Verified graph fact — proposed binding ready for gateway acceptance.
    Bound {
        proposal: BindingProposal,
        graph_snapshot_id: String,
        validated_sha: String,
        content_hash: Option<String>,
    },
    /// Binding rejected — evidence state is not verified.
    Rejected {
        evidence_state: GraphEvidenceState,
        detail: String,
        graph_snapshot_id: String,
    },
    /// Snapshot mismatch — the requested snapshot differs from the inspector's.
    SnapshotMismatch {
        expected: String,
        actual: String,
        detail: String,
    },
}

/// Validate a file/range binding against the local graph snapshot and
/// produce a `BindingProposal` only when the evidence state is `Verified`.
///
/// The returned proposal is a graph fact. It must be sent to the gateway
/// for acceptance before it becomes canonical `BindingEvidence`.
pub fn bind_to_code(
    inspector: &FileInspector,
    snapshot: &GraphSnapshot,
    req: &BindToCodeRequest,
    expected_snapshot_id: Option<&str>,
) -> BindToCodeResult {
    // If the caller specified an expected snapshot, enforce it matches.
    if let Some(expected) = expected_snapshot_id {
        if expected != snapshot.graph_snapshot_id {
            return BindToCodeResult::SnapshotMismatch {
                expected: expected.to_string(),
                actual: snapshot.graph_snapshot_id.clone(),
                detail: "Requested snapshot does not match the inspector's resolved snapshot. \
                         Re-resolve the snapshot or re-validate at the current HEAD."
                    .to_string(),
            };
        }
    }

    let inspection: FileInspectionResult =
        inspector.inspect_file(&req.file, req.line_start, req.line_end);

    // Gate: only verified evidence may materialize.
    if inspection.evidence_state != GraphEvidenceState::Verified {
        return BindToCodeResult::Rejected {
            evidence_state: inspection.evidence_state,
            detail: inspection
                .detail
                .unwrap_or_else(|| rejection_detail(inspection.evidence_state)),
            graph_snapshot_id: snapshot.graph_snapshot_id.clone(),
        };
    }

    let binding_type = if req.line_start.is_some() {
        BindingType::CodeRegion
    } else {
        BindingType::FilePath
    };

    let target = match (req.line_start, req.line_end) {
        (Some(s), Some(e)) => format!("{}:{}-{}", req.file, s, e),
        (Some(s), None) => format!("{}:{}", req.file, s),
        _ => req.file.clone(),
    };

    let proposal = BindingProposal {
        candidate_id: req.decision_id,
        binding_type,
        target,
        confidence: BindingConfidence::High,
        explanation: req.explanation.clone(),
        graph_snapshot_id: snapshot.graph_snapshot_id.clone(),
        validated_sha: snapshot.commit_sha.clone(),
        content_hash: inspection.content_hash.clone(),
    };

    BindToCodeResult::Bound {
        proposal,
        graph_snapshot_id: snapshot.graph_snapshot_id.clone(),
        validated_sha: snapshot.commit_sha.clone(),
        content_hash: inspection.content_hash,
    }
}

fn rejection_detail(state: GraphEvidenceState) -> String {
    match state {
        GraphEvidenceState::NotFound => "File or range not found at the requested snapshot".into(),
        GraphEvidenceState::UnknownStale => {
            "Working tree differs from committed snapshot — binding would be stale".into()
        }
        GraphEvidenceState::UnknownNotIndexed => {
            "Required files have not been parsed or indexed".into()
        }
        GraphEvidenceState::Ambiguous => {
            "Multiple matches found — cannot select without more input".into()
        }
        GraphEvidenceState::Unsupported => {
            "File type or path is outside supported validation".into()
        }
        GraphEvidenceState::ApproximateCandidate => {
            "Approximate match only — not verified graph evidence".into()
        }
        GraphEvidenceState::Verified => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grounding::SnapshotResolver;
    use std::process::Command;

    fn setup_temp_repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();

        Command::new("git")
            .args(["init"])
            .current_dir(p)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@test.com"])
            .current_dir(p)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(p)
            .output()
            .unwrap();

        std::fs::write(p.join("src.rs"), "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
        std::fs::create_dir_all(p.join("lib")).unwrap();
        std::fs::write(
            p.join("lib/mod.rs"),
            "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
        )
        .unwrap();

        Command::new("git")
            .args(["add", "."])
            .current_dir(p)
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(p)
            .output()
            .unwrap();

        dir
    }

    #[test]
    fn verified_file_produces_proposal() {
        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();
        let inspector = FileInspector::new(dir.path(), snap.clone());

        let req = BindToCodeRequest {
            decision_id: Uuid::new_v4(),
            file: "src.rs".to_string(),
            line_start: None,
            line_end: None,
            explanation: Some("main entrypoint".to_string()),
        };

        let result = bind_to_code(&inspector, &snap, &req, None);
        match result {
            BindToCodeResult::Bound {
                proposal,
                graph_snapshot_id,
                validated_sha,
                content_hash,
            } => {
                assert_eq!(proposal.target, "src.rs");
                assert_eq!(proposal.binding_type, BindingType::FilePath);
                assert_eq!(proposal.confidence, BindingConfidence::High);
                assert_eq!(proposal.graph_snapshot_id, graph_snapshot_id);
                assert_eq!(validated_sha, snap.commit_sha);
                assert!(content_hash.is_some());
            }
            other => panic!("expected Bound, got {other:?}"),
        }
    }

    #[test]
    fn verified_range_produces_proposal() {
        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();
        let inspector = FileInspector::new(dir.path(), snap.clone());

        let req = BindToCodeRequest {
            decision_id: Uuid::new_v4(),
            file: "lib/mod.rs".to_string(),
            line_start: Some(1),
            line_end: Some(3),
            explanation: None,
        };

        let result = bind_to_code(&inspector, &snap, &req, None);
        match result {
            BindToCodeResult::Bound { proposal, .. } => {
                assert_eq!(proposal.target, "lib/mod.rs:1-3");
                assert_eq!(proposal.binding_type, BindingType::CodeRegion);
            }
            other => panic!("expected Bound, got {other:?}"),
        }
    }

    #[test]
    fn missing_file_rejected() {
        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();
        let inspector = FileInspector::new(dir.path(), snap.clone());

        let req = BindToCodeRequest {
            decision_id: Uuid::new_v4(),
            file: "nonexistent.rs".to_string(),
            line_start: None,
            line_end: None,
            explanation: None,
        };

        let result = bind_to_code(&inspector, &snap, &req, None);
        match result {
            BindToCodeResult::Rejected { evidence_state, .. } => {
                assert_eq!(evidence_state, GraphEvidenceState::NotFound);
            }
            other => panic!("expected Rejected, got {other:?}"),
        }
    }

    #[test]
    fn stale_dirty_file_rejected() {
        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();

        // Dirty the file without committing
        std::fs::write(dir.path().join("src.rs"), "fn main() {}\n").unwrap();

        let inspector = FileInspector::new(dir.path(), snap.clone());
        let req = BindToCodeRequest {
            decision_id: Uuid::new_v4(),
            file: "src.rs".to_string(),
            line_start: None,
            line_end: None,
            explanation: None,
        };

        let result = bind_to_code(&inspector, &snap, &req, None);
        match result {
            BindToCodeResult::Rejected { evidence_state, .. } => {
                assert_eq!(evidence_state, GraphEvidenceState::UnknownStale);
            }
            other => panic!("expected Rejected, got {other:?}"),
        }
    }

    #[test]
    fn out_of_range_rejected() {
        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();
        let inspector = FileInspector::new(dir.path(), snap.clone());

        let req = BindToCodeRequest {
            decision_id: Uuid::new_v4(),
            file: "src.rs".to_string(),
            line_start: Some(999),
            line_end: Some(1000),
            explanation: None,
        };

        let result = bind_to_code(&inspector, &snap, &req, None);
        match result {
            BindToCodeResult::Rejected { evidence_state, .. } => {
                assert_eq!(evidence_state, GraphEvidenceState::NotFound);
            }
            other => panic!("expected Rejected, got {other:?}"),
        }
    }

    #[test]
    fn snapshot_mismatch_explicit() {
        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();
        let inspector = FileInspector::new(dir.path(), snap.clone());

        let req = BindToCodeRequest {
            decision_id: Uuid::new_v4(),
            file: "src.rs".to_string(),
            line_start: None,
            line_end: None,
            explanation: None,
        };

        let result = bind_to_code(&inspector, &snap, &req, Some("gs-stale-snapshot-id"));
        match result {
            BindToCodeResult::SnapshotMismatch {
                expected, actual, ..
            } => {
                assert_eq!(expected, "gs-stale-snapshot-id");
                assert_eq!(actual, snap.graph_snapshot_id);
            }
            other => panic!("expected SnapshotMismatch, got {other:?}"),
        }
    }

    #[test]
    fn directory_path_rejected_as_unsupported() {
        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();
        let inspector = FileInspector::new(dir.path(), snap.clone());

        let req = BindToCodeRequest {
            decision_id: Uuid::new_v4(),
            file: "lib".to_string(),
            line_start: None,
            line_end: None,
            explanation: None,
        };

        let result = bind_to_code(&inspector, &snap, &req, None);
        match result {
            BindToCodeResult::Rejected { evidence_state, .. } => {
                assert_eq!(evidence_state, GraphEvidenceState::Unsupported);
            }
            other => panic!("expected Rejected, got {other:?}"),
        }
    }

    #[test]
    fn proposal_survives_serialization_roundtrip() {
        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();
        let inspector = FileInspector::new(dir.path(), snap.clone());

        let req = BindToCodeRequest {
            decision_id: Uuid::new_v4(),
            file: "src.rs".to_string(),
            line_start: Some(1),
            line_end: Some(2),
            explanation: Some("entrypoint".to_string()),
        };

        let result = bind_to_code(&inspector, &snap, &req, None);
        let json = serde_json::to_string(&result).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["status"], "bound");
        assert!(parsed["content_hash"].is_string());
        assert_eq!(parsed["proposal"]["binding_type"], "code_region");
    }

    #[test]
    fn proposal_promotes_to_accepted_evidence() {
        use bicameral_api::evidence::BindingEvidence;

        let dir = setup_temp_repo();
        let resolver = SnapshotResolver::new(dir.path());
        let snap = resolver.resolve_head().unwrap();
        let inspector = FileInspector::new(dir.path(), snap.clone());

        let decision_id = Uuid::new_v4();
        let req = BindToCodeRequest {
            decision_id,
            file: "src.rs".to_string(),
            line_start: None,
            line_end: None,
            explanation: Some("test promotion".to_string()),
        };

        let result = bind_to_code(&inspector, &snap, &req, None);
        match result {
            BindToCodeResult::Bound { proposal, .. } => {
                let evidence: BindingEvidence = proposal.into_accepted_evidence();
                assert_eq!(evidence.candidate_id, decision_id);
                assert_eq!(evidence.target, "src.rs");
                assert_eq!(evidence.binding_type, BindingType::FilePath);
                assert_eq!(evidence.confidence, BindingConfidence::High);
                assert!(evidence.graph_snapshot_id.is_some());
            }
            other => panic!("expected Bound, got {other:?}"),
        }
    }
}
