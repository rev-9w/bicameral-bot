//! Canonical `ToolRequest` dispatch into the local daemon read/write path.
//!
//! Issue #114. This is the single entry point through which local surfaces
//! (MCP, CLI, TUI, dashboard) drive the daemon: each surface constructs one
//! canonical `ToolRequest`, attaches an `AuthorityContext`, and POSTs it here.
//! The daemon owns dispatch, authority enforcement, policy routing, read-model
//! access, and event-store materialization. Surfaces keep no local authority.
//!
//! The pure policy (authentication, capabilities, scope, state transitions)
//! lives in [`bicameral_api::dispatch`]; this module binds it to `AppState` and
//! the event store, and stamps every materialized event with the *authenticated*
//! actor — never a client-supplied or hardcoded string.

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use bicameral_api::candidate::{CandidateState, Decision, DecisionCandidate, ReviewLifecycleState};
use bicameral_api::dashboard::SignoffState;
use bicameral_api::dispatch::{
    authenticate, check_accept_candidate, check_compliance_transition, check_reject_candidate,
    check_signoff_transition, command_scope, dispatch_response, first_forbidden_param_field,
    granted_capabilities, parse_compliance_verdict, required_capability, CommandScope,
    DispatchCase, TransitionCheck,
};
use bicameral_api::event_store::{
    EventStoreAdapter, EventStoreEntry, EventType, ResolveCompliancePayload,
};
use bicameral_api::tool_request::{
    HistoryListParams, ResolveComplianceParams, ReviewTargetParams, SearchQueryParams, SearchScope,
    ToolCommand, ToolRequest, ToolResponse,
};
use bicameral_audit::receipt::AuditAction;
use uuid::Uuid;

use crate::state::AppState;

/// Canonical command names accepted by the daemon. A `command.name` outside this
/// set is an unknown command (distinct from a malformed request).
const KNOWN_COMMANDS: &[&str] = &[
    "ingest.submit_local",
    "preflight.run",
    "binding.create",
    "binding.inspect",
    "review.accept_candidate",
    "review.reject_candidate",
    "review.approve_signoff",
    "review.reject_signoff",
    "review.resolve_compliance",
    "history.list",
    "search.query",
];

pub fn tool_routes() -> Router<AppState> {
    Router::new().route("/api/v1/tool", post(tool_dispatch_handler))
}

/// HTTP boundary for `ToolRequest` dispatch.
///
/// Always responds `200 OK` with a `ToolResponse` whose `status` + `result.case`
/// carry the real outcome. The seven distinct cases (accepted, malformed,
/// missing authority, policy rejection, unknown command, unsupported
/// capability, unavailable) are never collapsed into a generic HTTP failure.
async fn tool_dispatch_handler(
    State(state): State<AppState>,
    body: axum::body::Bytes,
) -> Json<ToolResponse> {
    // Parse loosely first so we can distinguish malformed JSON, unknown
    // commands, and forbidden ingress fields before strict typing.
    let value: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return Json(dispatch_response(
                Uuid::nil(),
                DispatchCase::Malformed,
                format!("request body is not valid JSON: {e}"),
                None,
            ));
        }
    };

    let request_id = value
        .get("request_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or_else(Uuid::nil);

    let command_name = value
        .get("command")
        .and_then(|c| c.get("name"))
        .and_then(|n| n.as_str());

    let Some(name) = command_name.map(str::to_string) else {
        return Json(dispatch_response(
            request_id,
            DispatchCase::Malformed,
            "request is missing command.name",
            None,
        ));
    };

    if !KNOWN_COMMANDS.contains(&name.as_str()) {
        return Json(dispatch_response(
            request_id,
            DispatchCase::UnknownCommand,
            format!(
                "'{name}' is not a canonical command. Legacy MCP names (ratify, resolve_collision) are not bot protocol authority and must be mapped to a canonical command at the edge."
            ),
            None,
        ));
    }

    // Reject — never silently drop — ingress that tries to author canonical
    // state (e.g. signoff_state, candidate_state). #93 forbidden-field rule.
    if let Some(params) = value.get("command").and_then(|c| c.get("params")) {
        if let Some(field) = first_forbidden_param_field(params) {
            return Json(dispatch_response(
                request_id,
                DispatchCase::Malformed,
                format!(
                    "parameter '{field}' is a daemon-owned canonical field and may not be supplied by a caller"
                ),
                None,
            ));
        }
    }

    // Strict typing. A name we know but params we cannot type is malformed.
    let request: ToolRequest = match serde_json::from_value(value) {
        Ok(r) => r,
        Err(e) => {
            return Json(dispatch_response(
                request_id,
                DispatchCase::Malformed,
                format!("parameters do not match the '{name}' command schema: {e}"),
                None,
            ));
        }
    };

    Json(dispatch_tool_request(&state, request).await)
}

/// Dispatch a typed `ToolRequest` against daemon state. Pure-policy decisions
/// are delegated to [`bicameral_api::dispatch`]; this function performs the
/// authorized reads and writes.
pub async fn dispatch_tool_request(state: &AppState, req: ToolRequest) -> ToolResponse {
    let request_id = req.request_id;

    // 1. Authority must be authenticated for every command.
    if let Err(reason) = authenticate(&req.authority) {
        return dispatch_response(request_id, DispatchCase::MissingAuthority, reason, None);
    }
    let actor = req.authority.actor_id.trim().to_string();

    // 2. Scope: canonical commands not served by this build return a typed
    //    unsupported-capability response naming the owning RFQ.
    if let CommandScope::OutOfScope(reason) = command_scope(&req.command) {
        return dispatch_response(
            request_id,
            DispatchCase::UnsupportedCapability,
            reason,
            None,
        );
    }

    // 3. Capability: write/review commands require the ReviewWrite grant; reads
    //    require ReadState. Denied → policy rejection.
    if let Some(required) = required_capability(&req.command) {
        if !granted_capabilities(&req.authority).contains(&required) {
            return dispatch_response(
                request_id,
                DispatchCase::PolicyRejection,
                format!(
                    "actor '{actor}' lacks the {required:?} capability required for this command"
                ),
                None,
            );
        }
    }

    // 4. Route.
    match req.command {
        ToolCommand::HistoryList(p) => history_list(state, request_id, p).await,
        ToolCommand::SearchQuery(p) => search_query(state, request_id, p).await,
        ToolCommand::ReviewAcceptCandidate(p) => {
            accept_candidate(state, request_id, &actor, p).await
        }
        ToolCommand::ReviewRejectCandidate(p) => {
            reject_candidate(state, request_id, &actor, p).await
        }
        ToolCommand::ReviewApproveSignoff(p) => {
            signoff(state, request_id, &actor, p, SignoffState::Approved).await
        }
        ToolCommand::ReviewRejectSignoff(p) => {
            signoff(state, request_id, &actor, p, SignoffState::Rejected).await
        }
        ToolCommand::ReviewResolveCompliance(p) => {
            resolve_compliance(state, request_id, &actor, p).await
        }
        // Unreachable: out-of-scope commands are handled in step 2.
        other => dispatch_response(
            request_id,
            DispatchCase::UnsupportedCapability,
            format!("command {other:?} is not served by this daemon build"),
            None,
        ),
    }
}

// ── Read-model dispatch ──────────────────────────────────────────────

async fn history_list(state: &AppState, request_id: Uuid, p: HistoryListParams) -> ToolResponse {
    let decisions = state.decisions.read().await;
    let mut entries: Vec<serde_json::Value> = decisions
        .values()
        .filter(|d| match p.decision_id.as_deref() {
            Some(id) => d.id.to_string() == id,
            None => true,
        })
        .filter(|d| match p.since {
            Some(since) => d.promoted_at >= since,
            None => true,
        })
        .map(|d| {
            serde_json::json!({
                "decision_id": d.id,
                "candidate_id": d.candidate_id,
                "title": d.title,
                "level": d.level,
                "signoff_state": d.signoff_state,
                "compliance_state": d.compliance_state,
                "review_state": d.review_state,
                "source_id": d.source_id,
                "promoted_at": d.promoted_at,
                "promoted_by": d.promoted_by,
            })
        })
        .collect();
    entries.sort_by(|a, b| b["promoted_at"].as_str().cmp(&a["promoted_at"].as_str()));
    drop(decisions);

    let mut result = serde_json::Map::new();
    result.insert("decisions".to_string(), serde_json::Value::Array(entries));

    if p.include_bindings {
        let bindings = state.bindings.read().await;
        let by_decision: serde_json::Map<String, serde_json::Value> = bindings
            .iter()
            .filter(|(id, _)| match p.decision_id.as_deref() {
                Some(d) => id.to_string() == d,
                None => true,
            })
            .map(|(id, bs)| {
                (
                    id.to_string(),
                    serde_json::to_value(bs).unwrap_or(serde_json::Value::Null),
                )
            })
            .collect();
        result.insert(
            "bindings".to_string(),
            serde_json::Value::Object(by_decision),
        );
    }

    if p.include_events {
        let mut events = state.event_store.replay().unwrap_or_default();
        if let Some(since) = p.since {
            events.retain(|e| e.timestamp >= since);
        }
        result.insert(
            "events".to_string(),
            serde_json::to_value(events).unwrap_or(serde_json::Value::Null),
        );
    }

    dispatch_response(
        request_id,
        DispatchCase::Accepted,
        "",
        Some(serde_json::Value::Object(result)),
    )
}

async fn search_query(state: &AppState, request_id: Uuid, p: SearchQueryParams) -> ToolResponse {
    // `bindings` scope is intentionally not served until the binding
    // materialization chain lands (#116). Typed-unsupported beats silently
    // accepting a scope that cannot be honored.
    if matches!(p.scope, Some(SearchScope::Bindings)) {
        return dispatch_response(
            request_id,
            DispatchCase::UnsupportedCapability,
            "search scope 'bindings' is not served yet; sequenced with binding materialization (#116)",
            None,
        );
    }

    let scope = p.scope.unwrap_or(SearchScope::All);
    let q = p.query.to_lowercase();
    let limit = p.limit.unwrap_or(20);
    let mut results: Vec<serde_json::Value> = Vec::new();

    if matches!(scope, SearchScope::All | SearchScope::Decisions) {
        let decisions = state.decisions.read().await;
        for d in decisions.values() {
            let title_match = d.title.to_lowercase().contains(&q);
            let body_match = d.body.to_lowercase().contains(&q);
            if title_match || body_match {
                results.push(serde_json::json!({
                    "type": "decision",
                    "id": d.id,
                    "title": d.title,
                    "relevance_score": if title_match { 1.0 } else { 0.7 },
                }));
            }
        }
    }

    if matches!(scope, SearchScope::All | SearchScope::Candidates) {
        let candidates = state.candidates.read().await;
        for c in candidates.values() {
            let title_match = c.title.to_lowercase().contains(&q);
            let desc_match = c.description.to_lowercase().contains(&q);
            if title_match || desc_match {
                results.push(serde_json::json!({
                    "type": "candidate",
                    "id": c.id,
                    "title": c.title,
                    "relevance_score": if title_match { 0.9 } else { 0.6 },
                }));
            }
        }
    }

    results.sort_by(|a, b| {
        b["relevance_score"]
            .as_f64()
            .partial_cmp(&a["relevance_score"].as_f64())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    results.truncate(limit);

    dispatch_response(
        request_id,
        DispatchCase::Accepted,
        "",
        Some(serde_json::json!({ "results": results })),
    )
}

// ── Write/review dispatch ────────────────────────────────────────────

/// Parse a review target id, treating a non-UUID or unknown id as a policy
/// rejection rather than a malformed request.
fn parse_target(request_id: Uuid, raw: &str) -> Result<Uuid, ToolResponse> {
    Uuid::parse_str(raw).map_err(|_| {
        dispatch_response(
            request_id,
            DispatchCase::PolicyRejection,
            format!("target_id '{raw}' is not a known decision/candidate id"),
            None,
        )
    })
}

async fn accept_candidate(
    state: &AppState,
    request_id: Uuid,
    actor: &str,
    p: ReviewTargetParams,
) -> ToolResponse {
    let target = match parse_target(request_id, &p.target_id) {
        Ok(id) => id,
        Err(resp) => return resp,
    };

    let candidate: DecisionCandidate = {
        let mut candidates = state.candidates.write().await;
        let Some(c) = candidates.get_mut(&target) else {
            return dispatch_response(
                request_id,
                DispatchCase::PolicyRejection,
                "no candidate exists for target_id",
                None,
            );
        };
        match check_accept_candidate(c.candidate_state) {
            TransitionCheck::Idempotent => {
                return dispatch_response(
                    request_id,
                    DispatchCase::Accepted,
                    "candidate already accepted",
                    Some(serde_json::json!({ "idempotent": true, "candidate_id": target })),
                );
            }
            TransitionCheck::Illegal => {
                return dispatch_response(
                    request_id,
                    DispatchCase::PolicyRejection,
                    format!("cannot accept candidate in state {:?}", c.candidate_state),
                    None,
                );
            }
            TransitionCheck::Apply => {}
        }
        c.candidate_state = CandidateState::Promoted;
        c.review_state = ReviewLifecycleState::NeedsSignoffReview;
        c.clone()
    };

    let decision = Decision::from_candidate(&candidate, actor.to_string());
    let decision_id = decision.id;

    let _ = state.event_store.append(EventStoreEntry::new(
        EventType::AcceptCandidate,
        serde_json::json!({
            "candidate_id": target.to_string(),
            "decision_id": decision_id.to_string(),
            "actor": actor,
            "reason": p.reason,
        }),
        actor.to_string(),
    ));
    state.decisions.write().await.insert(decision_id, decision);
    audit(
        state,
        actor,
        target,
        format!("accept_candidate {target} -> decision {decision_id}"),
    )
    .await;

    dispatch_response(
        request_id,
        DispatchCase::Accepted,
        "candidate accepted; decision created",
        Some(serde_json::json!({
            "candidate_id": target,
            "decision_id": decision_id,
        })),
    )
}

async fn reject_candidate(
    state: &AppState,
    request_id: Uuid,
    actor: &str,
    p: ReviewTargetParams,
) -> ToolResponse {
    let target = match parse_target(request_id, &p.target_id) {
        Ok(id) => id,
        Err(resp) => return resp,
    };

    {
        let mut candidates = state.candidates.write().await;
        let Some(c) = candidates.get_mut(&target) else {
            return dispatch_response(
                request_id,
                DispatchCase::PolicyRejection,
                "no candidate exists for target_id",
                None,
            );
        };
        match check_reject_candidate(c.candidate_state) {
            TransitionCheck::Idempotent => {
                return dispatch_response(
                    request_id,
                    DispatchCase::Accepted,
                    "candidate already rejected",
                    Some(serde_json::json!({ "idempotent": true, "candidate_id": target })),
                );
            }
            TransitionCheck::Illegal => {
                return dispatch_response(
                    request_id,
                    DispatchCase::PolicyRejection,
                    format!("cannot reject candidate in state {:?}", c.candidate_state),
                    None,
                );
            }
            TransitionCheck::Apply => {}
        }
        c.candidate_state = CandidateState::Rejected;
        c.review_state = ReviewLifecycleState::Materialized;
    }

    let _ = state.event_store.append(EventStoreEntry::new(
        EventType::RejectCandidate,
        serde_json::json!({ "candidate_id": target.to_string(), "actor": actor, "reason": p.reason }),
        actor.to_string(),
    ));
    audit(state, actor, target, format!("reject_candidate {target}")).await;

    dispatch_response(
        request_id,
        DispatchCase::Accepted,
        "candidate rejected",
        Some(serde_json::json!({ "candidate_id": target })),
    )
}

async fn signoff(
    state: &AppState,
    request_id: Uuid,
    actor: &str,
    p: ReviewTargetParams,
    target_state: SignoffState,
) -> ToolResponse {
    let target = match parse_target(request_id, &p.target_id) {
        Ok(id) => id,
        Err(resp) => return resp,
    };

    {
        let mut decisions = state.decisions.write().await;
        let Some(d) = decisions.get_mut(&target) else {
            return dispatch_response(
                request_id,
                DispatchCase::PolicyRejection,
                "no decision exists for target_id",
                None,
            );
        };
        match check_signoff_transition(d.signoff_state, target_state) {
            TransitionCheck::Idempotent => {
                return dispatch_response(
                    request_id,
                    DispatchCase::Accepted,
                    "signoff already in requested state",
                    Some(serde_json::json!({ "idempotent": true, "decision_id": target })),
                );
            }
            TransitionCheck::Illegal => {
                return dispatch_response(
                    request_id,
                    DispatchCase::PolicyRejection,
                    format!(
                        "illegal signoff transition {:?} -> {:?}",
                        d.signoff_state, target_state
                    ),
                    None,
                );
            }
            TransitionCheck::Apply => {}
        }
        d.signoff_state = target_state;
        d.review_state = match target_state {
            SignoffState::Approved => ReviewLifecycleState::ReadyToMaterialize,
            _ => ReviewLifecycleState::Materialized,
        };
    }

    let event_type = match target_state {
        SignoffState::Approved => EventType::ApproveSignoff,
        _ => EventType::RejectSignoff,
    };
    let _ = state.event_store.append(EventStoreEntry::new(
        event_type,
        serde_json::json!({ "decision_id": target.to_string(), "actor": actor, "reason": p.reason }),
        actor.to_string(),
    ));
    audit(
        state,
        actor,
        target,
        format!("{target_state:?} signoff on decision {target}"),
    )
    .await;

    dispatch_response(
        request_id,
        DispatchCase::Accepted,
        "signoff resolved",
        Some(serde_json::json!({ "decision_id": target, "signoff_state": target_state })),
    )
}

async fn resolve_compliance(
    state: &AppState,
    request_id: Uuid,
    actor: &str,
    p: ResolveComplianceParams,
) -> ToolResponse {
    let target = match parse_target(request_id, &p.target_id) {
        Ok(id) => id,
        Err(resp) => return resp,
    };

    let Some(target_state) = parse_compliance_verdict(&p.compliance_verdict) else {
        return dispatch_response(
            request_id,
            DispatchCase::Malformed,
            format!("unknown compliance_verdict '{}'", p.compliance_verdict),
            None,
        );
    };

    let prior = {
        let mut decisions = state.decisions.write().await;
        let Some(d) = decisions.get_mut(&target) else {
            return dispatch_response(
                request_id,
                DispatchCase::PolicyRejection,
                "no decision exists for target_id",
                None,
            );
        };
        let prior = d.compliance_state;
        if check_compliance_transition(prior, target_state) == TransitionCheck::Idempotent {
            return dispatch_response(
                request_id,
                DispatchCase::Accepted,
                "compliance already in requested state",
                Some(serde_json::json!({ "idempotent": true, "decision_id": target })),
            );
        }
        d.compliance_state = target_state;
        prior
    };

    // Reuse the existing compliance event-store machinery; the detail records
    // the authenticated actor, the prior state, and the caller's rationale.
    let payload = ResolveCompliancePayload {
        decision_id: target,
        compliance_state: target_state,
        detail: Some(format!(
            "actor={actor}; prior={prior:?}; reason={}",
            p.reason.as_deref().unwrap_or("")
        )),
    };
    let _ = state.event_store.append(EventStoreEntry::new(
        EventType::ResolveCompliance,
        serde_json::to_value(&payload).unwrap_or(serde_json::Value::Null),
        actor.to_string(),
    ));
    audit(
        state,
        actor,
        target,
        format!("resolve_compliance {prior:?} -> {target_state:?} on decision {target}"),
    )
    .await;

    dispatch_response(
        request_id,
        DispatchCase::Accepted,
        "compliance resolved",
        Some(serde_json::json!({
            "decision_id": target,
            "prior_compliance_state": prior,
            "compliance_state": target_state,
        })),
    )
}

async fn audit(state: &AppState, actor: &str, target: Uuid, detail: String) {
    let mut audit = state.audit.write().await;
    let _ = audit.record(
        AuditAction::ReviewCommandIssued,
        actor.to_string(),
        Some(target),
        detail,
    );
}
