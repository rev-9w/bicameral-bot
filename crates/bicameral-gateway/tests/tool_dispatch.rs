//! Integration tests for canonical `ToolRequest` daemon dispatch (issue #114).
//!
//! Exercises the `POST /api/v1/tool` entry point end-to-end against `AppState`:
//! the seven distinct response cases, read-model dispatch, review state
//! transitions / idempotency, capability enforcement, and — critically — that
//! materialized events are stamped with the *authenticated* actor rather than a
//! hardcoded or client-supplied string.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use bicameral_api::event_store::EventStoreAdapter;
use bicameral_audit::AuditStore;
use bicameral_gateway::routes;
use bicameral_gateway::state::AppState;
use bicameral_gateway::tool_dispatch;
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

fn test_state() -> AppState {
    let dir = tempfile::tempdir().unwrap();
    let audit = AuditStore::open(dir.path()).unwrap();
    AppState::new(audit)
}

fn app(state: AppState) -> Router {
    Router::new()
        .merge(routes::ingest_routes())
        .merge(tool_dispatch::tool_routes())
        .with_state(state)
}

fn authority(actor: &str, scope: Vec<&str>) -> Value {
    json!({
        "actor_id": actor,
        "auth_method": "mcp_session",
        "policy_scope": scope,
    })
}

fn tool(name: &str, params: Value, authority: Value) -> Value {
    json!({
        "request_id": Uuid::new_v4().to_string(),
        "command": { "name": name, "params": params },
        "authority": authority,
        "issued_at": "2026-06-06T00:00:00Z",
    })
}

/// POST a raw JSON value to /api/v1/tool and return the parsed ToolResponse.
async fn post_tool(app: Router, body: &Value) -> Value {
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/tool")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_string(body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "dispatch always answers 200 with a ToolResponse body"
    );
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

async fn post_tool_raw(app: Router, raw: &str) -> Value {
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/tool")
                .header("content-type", "application/json")
                .body(Body::from(raw.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn case(resp: &Value) -> &str {
    resp["result"]["case"].as_str().unwrap_or("<none>")
}

/// Ingest one candidate and return its id.
async fn seed_candidate(state: &AppState, title: &str) -> Uuid {
    let body = json!({
        "title": title,
        "description": "seeded for dispatch tests",
        "level": "architecture",
        "source": "test",
        "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
    });
    let resp = app(state.clone())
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
    *state
        .candidates
        .read()
        .await
        .iter()
        .find(|(_, c)| c.title == title)
        .map(|(id, _)| id)
        .unwrap()
}

// ── The seven distinct response cases ─────────────────────────────────

#[tokio::test]
async fn accepted_history_list_on_empty_state() {
    let resp = post_tool(
        app(test_state()),
        &tool("history.list", json!({}), authority("user-1", vec![])),
    )
    .await;
    assert_eq!(resp["status"], "ok");
    assert_eq!(case(&resp), "accepted");
    assert!(resp["result"]["data"]["decisions"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn malformed_invalid_json() {
    let resp = post_tool_raw(app(test_state()), "{not json").await;
    assert_eq!(case(&resp), "malformed");
    assert_eq!(resp["status"], "error");
}

#[tokio::test]
async fn malformed_rejects_forbidden_canonical_field() {
    // A caller must not be able to author canonical state via params.
    let req = tool(
        "review.accept_candidate",
        json!({ "target_id": Uuid::new_v4().to_string(), "signoff_state": "approved" }),
        authority("user-1", vec![]),
    );
    let resp = post_tool(app(test_state()), &req).await;
    assert_eq!(case(&resp), "malformed");
    assert!(resp["message"].as_str().unwrap().contains("signoff_state"));
}

#[tokio::test]
async fn missing_authority_rejects_reserved_actor() {
    // The old spoofable "dashboard" actor must be rejected as unauthenticated.
    let req = tool(
        "review.accept_candidate",
        json!({ "target_id": Uuid::new_v4().to_string() }),
        authority("dashboard", vec![]),
    );
    let resp = post_tool(app(test_state()), &req).await;
    assert_eq!(case(&resp), "missing_authority");
    assert_eq!(resp["status"], "rejected");
}

#[tokio::test]
async fn missing_authority_rejects_empty_actor() {
    let req = tool(
        "history.list",
        json!({}),
        json!({ "actor_id": "", "auth_method": "cli" }),
    );
    let resp = post_tool(app(test_state()), &req).await;
    assert_eq!(case(&resp), "missing_authority");
}

#[tokio::test]
async fn policy_rejection_when_capability_missing() {
    // Explicit read-only scope cannot issue a write/review command.
    let req = tool(
        "review.accept_candidate",
        json!({ "target_id": Uuid::new_v4().to_string() }),
        authority("user-1", vec!["state:read"]),
    );
    let resp = post_tool(app(test_state()), &req).await;
    assert_eq!(case(&resp), "policy_rejection");
    assert_eq!(resp["status"], "rejected");
}

#[tokio::test]
async fn unknown_command_is_distinct() {
    // A legacy MCP name is not bot protocol authority.
    let req = tool(
        "ratify",
        json!({ "target_id": "x" }),
        authority("user-1", vec![]),
    );
    let resp = post_tool(app(test_state()), &req).await;
    assert_eq!(case(&resp), "unknown_command");
    assert_eq!(resp["status"], "error");
}

#[tokio::test]
async fn unsupported_capability_for_out_of_scope_command() {
    let req = tool(
        "preflight.run",
        json!({ "files": ["src/main.rs"], "symbols": [] }),
        authority("user-1", vec![]),
    );
    let resp = post_tool(app(test_state()), &req).await;
    assert_eq!(case(&resp), "unsupported_capability");
    assert!(resp["message"].as_str().unwrap().contains("#117"));
}

#[tokio::test]
async fn unsupported_capability_for_search_bindings_scope() {
    let req = tool(
        "search.query",
        json!({ "query": "x", "scope": "bindings" }),
        authority("user-1", vec![]),
    );
    let resp = post_tool(app(test_state()), &req).await;
    assert_eq!(case(&resp), "unsupported_capability");
    assert!(resp["message"].as_str().unwrap().contains("#116"));
}

// ── Read-model dispatch + actor provenance ────────────────────────────

#[tokio::test]
async fn accept_candidate_stamps_authenticated_actor_on_event() {
    let state = test_state();
    let cand = seed_candidate(&state, "Provenance test").await;

    let req = tool(
        "review.accept_candidate",
        json!({ "target_id": cand.to_string(), "reason": "evidence sufficient" }),
        authority("user-reviewer-42", vec![]),
    );
    let resp = post_tool(app(state.clone()), &req).await;
    assert_eq!(case(&resp), "accepted");

    // The materialized AcceptCandidate event must carry the authenticated
    // actor, never "dashboard"/"gateway".
    let events = state.event_store.replay().unwrap();
    let accept = events
        .iter()
        .find(|e| {
            matches!(
                e.event_type,
                bicameral_api::event_store::EventType::AcceptCandidate
            )
        })
        .expect("accept event materialized");
    assert_eq!(accept.actor, "user-reviewer-42");
    assert_ne!(accept.actor, "dashboard");

    // history.list now reflects the new decision (bot-owned materialized state).
    let hist = post_tool(
        app(state.clone()),
        &tool("history.list", json!({}), authority("user-1", vec![])),
    )
    .await;
    let decisions = hist["result"]["data"]["decisions"].as_array().unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0]["title"], "Provenance test");
    assert_eq!(decisions[0]["promoted_by"], "user-reviewer-42");
}

#[tokio::test]
async fn search_query_finds_promoted_decision() {
    let state = test_state();
    let cand = seed_candidate(&state, "Microservice boundary decision").await;
    post_tool(
        app(state.clone()),
        &tool(
            "review.accept_candidate",
            json!({ "target_id": cand.to_string() }),
            authority("user-1", vec![]),
        ),
    )
    .await;

    let resp = post_tool(
        app(state.clone()),
        &tool(
            "search.query",
            json!({ "query": "microservice", "scope": "decisions" }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    assert_eq!(case(&resp), "accepted");
    let results = resp["result"]["data"]["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["type"], "decision");
}

// ── State transitions + idempotency ───────────────────────────────────

#[tokio::test]
async fn full_review_lifecycle_and_transition_rules() {
    let state = test_state();
    let cand = seed_candidate(&state, "Lifecycle decision").await;

    // accept → decision
    let accept = post_tool(
        app(state.clone()),
        &tool(
            "review.accept_candidate",
            json!({ "target_id": cand.to_string() }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    assert_eq!(case(&accept), "accepted");
    let decision_id = accept["result"]["data"]["decision_id"]
        .as_str()
        .unwrap()
        .to_string();

    // accept again → idempotent
    let again = post_tool(
        app(state.clone()),
        &tool(
            "review.accept_candidate",
            json!({ "target_id": cand.to_string() }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    assert_eq!(case(&again), "accepted");
    assert_eq!(again["result"]["data"]["idempotent"], true);

    // approve signoff → ok
    let approve = post_tool(
        app(state.clone()),
        &tool(
            "review.approve_signoff",
            json!({ "target_id": decision_id }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    assert_eq!(case(&approve), "accepted");

    // reject signoff after approval → illegal transition (policy rejection)
    let illegal = post_tool(
        app(state.clone()),
        &tool(
            "review.reject_signoff",
            json!({ "target_id": decision_id }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    assert_eq!(case(&illegal), "policy_rejection");
    assert!(illegal["message"].as_str().unwrap().contains("illegal"));

    // resolve compliance → ok, prior state recorded
    let comply = post_tool(
        app(state.clone()),
        &tool(
            "review.resolve_compliance",
            json!({ "target_id": decision_id, "compliance_verdict": "reflected" }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    assert_eq!(case(&comply), "accepted");
    assert_eq!(
        comply["result"]["data"]["prior_compliance_state"],
        "ungrounded"
    );
    assert_eq!(comply["result"]["data"]["compliance_state"], "reflected");

    // resolve compliance to same state → idempotent
    let comply2 = post_tool(
        app(state.clone()),
        &tool(
            "review.resolve_compliance",
            json!({ "target_id": decision_id, "compliance_verdict": "reflected" }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    assert_eq!(comply2["result"]["data"]["idempotent"], true);
}

#[tokio::test]
async fn resolve_compliance_rejects_unknown_verdict() {
    let state = test_state();
    let cand = seed_candidate(&state, "Verdict decision").await;
    let accept = post_tool(
        app(state.clone()),
        &tool(
            "review.accept_candidate",
            json!({ "target_id": cand.to_string() }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    let decision_id = accept["result"]["data"]["decision_id"]
        .as_str()
        .unwrap()
        .to_string();

    let resp = post_tool(
        app(state.clone()),
        &tool(
            "review.resolve_compliance",
            json!({ "target_id": decision_id, "compliance_verdict": "totally-bogus" }),
            authority("user-1", vec![]),
        ),
    )
    .await;
    assert_eq!(case(&resp), "malformed");
}

#[tokio::test]
async fn review_on_unknown_target_is_policy_rejection() {
    let req = tool(
        "review.approve_signoff",
        json!({ "target_id": Uuid::new_v4().to_string() }),
        authority("user-1", vec![]),
    );
    let resp = post_tool(app(test_state()), &req).await;
    assert_eq!(case(&resp), "policy_rejection");
}
