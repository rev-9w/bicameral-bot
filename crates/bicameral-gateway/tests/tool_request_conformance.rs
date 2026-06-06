//! Conformance: drive committed `protocol/schemas/v2` ToolRequest fixtures
//! through the daemon dispatch path and assert each fixture's `_expected_case`.
//!
//! Valid and negative (`invalid-*`) fixtures ship together so the Rust daemon
//! and the Python producer (`bicameral-integrations`) conformance-test against
//! the same source of truth and cannot drift (#114 review, #93 precedent).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use bicameral_audit::AuditStore;
use bicameral_gateway::state::AppState;
use bicameral_gateway::tool_dispatch;
use serde_json::Value;
use tower::ServiceExt;

fn fixtures_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../protocol/schemas/v2/fixtures")
}

fn app() -> Router {
    let dir = tempfile::tempdir().unwrap();
    let audit = AuditStore::open(dir.path()).unwrap();
    Router::new()
        .merge(tool_dispatch::tool_routes())
        .with_state(AppState::new(audit))
}

async fn dispatch_fixture(file: &str) -> Value {
    let raw = std::fs::read_to_string(fixtures_dir().join(file))
        .unwrap_or_else(|e| panic!("read {file}: {e}"));
    let resp = app()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/tool")
                .header("content-type", "application/json")
                .body(Body::from(raw))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "{file}: dispatch returns 200"
    );
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn expected_case(file: &str) -> String {
    let raw = std::fs::read_to_string(fixtures_dir().join(file)).unwrap();
    let v: Value = serde_json::from_str(&raw).unwrap();
    v["_expected_case"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn v2_tool_request_fixtures_dispatch_to_expected_case() {
    let fixtures = [
        "tool-request-dispatch-history-list.json",
        "tool-request-dispatch-search-query.json",
        "invalid-tool-request-forbidden-canonical-field.json",
        "invalid-tool-request-missing-authority.json",
        "invalid-tool-request-unknown-command.json",
        "invalid-tool-request-search-bindings-unsupported.json",
    ];

    for file in fixtures {
        let expected = expected_case(file);
        let resp = dispatch_fixture(file).await;
        let actual = resp["result"]["case"].as_str().unwrap_or("<none>");
        assert_eq!(
            actual, expected,
            "fixture {file}: expected case '{expected}', got '{actual}' (message: {:?})",
            resp["message"]
        );
    }
}

/// Every committed `invalid-tool-request-*` fixture must be rejected (never
/// `accepted`). Guards against a future change that silently honors a payload
/// these fixtures assert the daemon must refuse.
#[tokio::test]
async fn invalid_tool_request_fixtures_are_never_accepted() {
    let entries = std::fs::read_dir(fixtures_dir()).unwrap();
    let mut checked = 0;
    for entry in entries {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.starts_with("invalid-tool-request-") {
            continue;
        }
        let resp = dispatch_fixture(&name).await;
        let case = resp["result"]["case"].as_str().unwrap_or("<none>");
        assert_ne!(
            case, "accepted",
            "invalid fixture {name} must not be accepted"
        );
        assert_ne!(
            resp["status"], "ok",
            "invalid fixture {name} must not be ok"
        );
        checked += 1;
    }
    assert!(
        checked >= 4,
        "expected at least 4 invalid fixtures, found {checked}"
    );
}
