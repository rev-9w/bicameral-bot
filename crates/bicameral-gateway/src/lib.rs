//! Local HTTP gateway for Bicameral ingest, review, and mod execution.
//!
//! The gateway accepts protocol-shaped inputs via HTTP (file-first ingest,
//! future webhook integration, local dashboard). It does not claim canonical
//! authority — all inputs flow through governance before materialization.
//!
//! Derived from ZeroClaw's gateway layer, narrowed to Bicameral's governance domain.
//! See NOTICE and runtime/UPSTREAM-ZEROCLAW.md for attribution.

pub mod canary_patterns;
pub mod routes;
pub mod sensitive_patterns;
pub mod state;
pub mod static_assets;
pub mod tool_dispatch;

pub use state::AppState;

use axum::extract::DefaultBodyLimit;
use axum::Router;
use bicameral_config::GatewayConfig;
use std::net::SocketAddr;
use std::path::PathBuf;
use tokio::sync::watch;

/// Returns true if the host address is a loopback address.
pub fn is_loopback_host(host: &str) -> bool {
    host == "127.0.0.1" || host == "::1" || host == "localhost"
}

/// Start the gateway HTTP server.
///
/// Returns when a shutdown signal is received via the `shutdown_rx` channel.
pub async fn serve(
    config: &GatewayConfig,
    state: AppState,
    shutdown_rx: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    serve_with_dashboard(config, state, shutdown_rx, None).await
}

/// Start the gateway with optional dashboard asset serving.
pub async fn serve_with_dashboard(
    config: &GatewayConfig,
    state: AppState,
    mut shutdown_rx: watch::Receiver<bool>,
    dashboard_dir: Option<PathBuf>,
) -> anyhow::Result<()> {
    if !is_loopback_host(&config.host) {
        tracing::warn!(
            host = %config.host,
            "Gateway binding to non-loopback address. \
             v0.1 has no authentication — exposing the gateway outside \
             localhost allows unauthenticated mutation of candidate state. \
             Use a loopback address (127.0.0.1) unless you understand the risk."
        );
    }

    let app = build_router(state, dashboard_dir.as_deref());

    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
    tracing::info!(%addr, "Gateway listening");

    let listener = tokio::net::TcpListener::bind(addr).await?;

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.wait_for(|v| *v).await;
            tracing::info!("Gateway shutting down");
        })
        .await?;

    Ok(())
}

/// Maximum request body size for the ingest endpoint (1 MiB).
const INGEST_BODY_LIMIT: usize = 1024 * 1024;

fn build_router(state: AppState, dashboard_dir: Option<&std::path::Path>) -> Router {
    // Ingest routes get body-size limit; rate limiting + canary/sensitive gates
    // are enforced inside the handler via governor token bucket on AppState.
    let ingest_router = routes::ingest_routes().layer(DefaultBodyLimit::max(INGEST_BODY_LIMIT));

    let mut router = Router::new()
        .merge(routes::health_routes())
        .merge(ingest_router)
        .merge(routes::review_routes())
        .merge(routes::status_routes())
        .merge(routes::dashboard_api_routes())
        .merge(routes::query_routes())
        .merge(routes::bind_routes())
        .merge(routes::compliance_routes())
        .merge(tool_dispatch::tool_routes())
        .with_state(state);

    if let Some(dir) = dashboard_dir {
        router = static_assets::add_static_serving(router, dir);
    }

    router
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use bicameral_audit::store::AuditStore;
    use tower::ServiceExt;

    fn test_state() -> AppState {
        let dir = tempfile::tempdir().unwrap();
        let audit = AuditStore::open(dir.path()).unwrap();
        AppState::new(audit)
    }

    #[test]
    fn default_gateway_config_is_loopback() {
        let config = GatewayConfig::default();
        assert!(
            is_loopback_host(&config.host),
            "Default gateway host {} is not loopback",
            config.host
        );
    }

    #[test]
    fn is_loopback_host_rejects_external() {
        assert!(!is_loopback_host("0.0.0.0"));
        assert!(!is_loopback_host("192.168.1.1"));
        assert!(!is_loopback_host("10.0.0.1"));
    }

    #[test]
    fn is_loopback_host_accepts_loopback() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("localhost"));
    }

    #[tokio::test]
    async fn health_endpoint_returns_ok() {
        let app = build_router(test_state(), None);
        let req = Request::builder()
            .uri("/health")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn ingest_returns_created_with_candidate() {
        let app = build_router(test_state(), None);
        let body = serde_json::json!({
            "title": "Test decision",
            "description": "A test candidate",
            "level": "architecture",
            "source": "test",
            "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/ingest")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_string(&body).unwrap()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    #[tokio::test]
    async fn dashboard_ingestion_gate_returns_empty() {
        let app = build_router(test_state(), None);
        let req = Request::builder()
            .uri("/api/v1/dashboard/ingestion-gate")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let items: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert!(items.is_empty(), "v0.1 ingestion gate should be empty");
    }

    #[tokio::test]
    async fn dashboard_ledger_returns_empty() {
        let app = build_router(test_state(), None);
        let req = Request::builder()
            .uri("/api/v1/dashboard/ledger")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let items: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert!(items.is_empty(), "v0.1 ledger should be empty");
    }

    #[tokio::test]
    async fn dashboard_command_rejects_unknown_target() {
        let state = test_state();
        let app = build_router(state, None);
        let body = serde_json::json!({
            "target_id": uuid::Uuid::new_v4().to_string(),
            "command": "reject_candidate"
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/dashboard/command")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_string(&body).unwrap()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        // Now validates: unknown target returns 404, not blind 202
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn dashboard_command_reject_candidate_succeeds() {
        let state = test_state();

        // Ingest a candidate first
        {
            let app = build_router(state.clone(), None);
            let body = serde_json::json!({
                "title": "Test decision",
                "description": "A test",
                "level": "architecture",
                "source": "test",
                "evidence": [{"span_start": 0, "span_end": 10, "excerpt": "test excerpt"}]
            });
            let req = Request::builder()
                .method("POST")
                .uri("/api/v1/ingest")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap();
            let resp = app.oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::CREATED);
        }

        // Get the candidate id
        let cand_id = {
            let cands = state.candidates.read().await;
            cands.keys().next().unwrap().to_string()
        };

        // Reject it
        let app = build_router(state, None);
        let body = serde_json::json!({
            "target_id": cand_id,
            "command": "reject_candidate"
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/dashboard/command")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_string(&body).unwrap()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn no_direct_decision_creation_endpoint() {
        let app = build_router(test_state(), None);
        let body = serde_json::json!({
            "summary": "Backdoor decision",
            "feature": "test",
            "signoff": "approved"
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/dashboard/decisions")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_string(&body).unwrap()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "There must be no direct Decision creation endpoint"
        );
    }

    #[tokio::test]
    async fn ingest_rejects_empty_evidence() {
        let app = build_router(test_state(), None);
        let body = serde_json::json!({
            "title": "No evidence",
            "description": "Should be rejected",
            "level": "architecture",
            "source": "test",
            "evidence": []
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/ingest")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_string(&body).unwrap()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn static_assets_served_from_dashboard_dir() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html>dashboard</html>").unwrap();

        let app = build_router(test_state(), Some(dir.path()));
        let req = Request::builder().uri("/").body(Body::empty()).unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(
            String::from_utf8_lossy(&body).contains("dashboard"),
            "Root should serve dashboard index.html"
        );
    }
}
