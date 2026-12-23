use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use tonnector_bridge::BridgeChaos;
use tonnector_core::{error_codes, ChaosUpdate, PolicyUpdate, RequestKind};

use crate::api::core_error_response;
use crate::AppState;

/// `GET /api/v1/policy`
pub async fn get_policy(State(state): State<AppState>) -> Response {
    Json(state.engine.policy()).into_response()
}

/// `POST /api/v1/policy`
pub async fn set_policy(
    State(state): State<AppState>,
    Json(update): Json<PolicyUpdate>,
) -> Response {
    let updated = state.engine.update_policy(update);
    Json(updated).into_response()
}

/// `GET /api/v1/chaos`
pub async fn get_chaos(State(state): State<AppState>) -> Response {
    Json(state.engine.chaos()).into_response()
}

/// `POST /api/v1/chaos`, updates engine chaos settings and syncs bridge latency/SSE drop rules.
pub async fn set_chaos(
    State(state): State<AppState>,
    Json(update): Json<ChaosUpdate>,
) -> Response {
    let updated = state.engine.update_chaos(update);
    state.bridge.set_chaos(BridgeChaos {
        latency_ms: updated.latency_ms,
        drop_sse_probability: updated.drop_sse_probability,
    });
    Json(updated).into_response()
}

/// `POST /api/v1/chaos/drop-sse`, closes all currently active SSE clients.
pub async fn drop_sse(State(state): State<AppState>) -> Response {
    let notified = state.bridge.force_drop_all_sse();
    Json(json!({ "ok": true, "droppedStreams": notified })).into_response()
}

/// `GET /api/v1/requests`
pub async fn list_requests(State(state): State<AppState>) -> Response {
    Json(state.engine.list_requests()).into_response()
}

/// `GET /api/v1/requests/{id}`
pub async fn get_request(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    match state.engine.get_request(&id) {
        Ok(req) => Json(req).into_response(),
        Err(err) => core_error_response(err),
    }
}

/// `POST /api/v1/requests/{id}/approve`
pub async fn approve_request(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    match state.engine.approve_request(&id) {
        Ok((req, outbound)) => {
            state.dispatch_outbound(outbound);
            state.persist_if_configured();
            Json(req).into_response()
        }
        Err(err) => core_error_response(err),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct RejectBody {
    pub code: Option<i32>,
    pub message: Option<String>,
}

/// `POST /api/v1/requests/{id}/reject`
pub async fn reject_request(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<RejectBody>>,
) -> Response {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let code = body.code.unwrap_or(error_codes::USER_DECLINED_TX);
    let message = body
        .message
        .unwrap_or_else(|| "User declined the request".to_string());

    match state.engine.reject_request(&id, code, &message) {
        Ok((req, outbound)) => {
            state.dispatch_outbound(outbound);
            Json(req).into_response()
        }
        Err(err) => core_error_response(err),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct WaitQuery {
    pub timeout_ms: Option<u64>,
    pub include_pending: Option<bool>,
}

async fn wait_kind(state: AppState, kind: RequestKind, query: WaitQuery) -> Response {
    let timeout_ms = query.timeout_ms.unwrap_or(10_000).min(120_000);
    let include_pending = query.include_pending.unwrap_or(true);
    match state
        .engine
        .wait_for_request(kind, timeout_ms, include_pending)
        .await
    {
        Ok(req) => Json(req).into_response(),
        Err(err) => core_error_response(err),
    }
}

/// `POST /api/v1/wait/connect?timeout_ms=10000`
pub async fn wait_connect(
    State(state): State<AppState>,
    Query(query): Query<WaitQuery>,
) -> Response {
    wait_kind(state, RequestKind::Connect, query).await
}

/// `POST /api/v1/wait/tx?timeout_ms=10000`
pub async fn wait_tx(
    State(state): State<AppState>,
    Query(query): Query<WaitQuery>,
) -> Response {
    wait_kind(state, RequestKind::SendTransaction, query).await
}

/// `POST /api/v1/wait/sign-data?timeout_ms=10000`
pub async fn wait_sign_data(
    State(state): State<AppState>,
    Query(query): Query<WaitQuery>,
) -> Response {
    wait_kind(state, RequestKind::SignData, query).await
}

/// Control REST routes for policy, chaos, requests, and CI/CD long-poll waiters.
pub fn control_api_router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/policy", get(get_policy).post(set_policy))
        .route("/api/v1/chaos", get(get_chaos).post(set_chaos))
        .route("/api/v1/chaos/drop-sse", post(drop_sse))
        .route("/api/v1/requests", get(list_requests))
        .route("/api/v1/requests/{id}", get(get_request))
        .route("/api/v1/requests/{id}/approve", post(approve_request))
        .route("/api/v1/requests/{id}/reject", post(reject_request))
        .route("/api/v1/wait/connect", post(wait_connect))
        .route("/api/v1/wait/tx", post(wait_tx))
        .route("/api/v1/wait/sign-data", post(wait_sign_data))
}
