use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tonnector_core::{parse_connect_uri, CoreError, KeySource, Network, WalletVersion};

use crate::tonconnect::fetch_manifest;
use crate::AppState;

/// Map [`CoreError`] to clean JSON HTTP error responses.
pub fn core_error_response(err: CoreError) -> Response {
    let status = match &err {
        CoreError::SessionNotFound(_)
        | CoreError::RequestNotFound(_)
        | CoreError::WalletNotFound(_) => StatusCode::NOT_FOUND,
        CoreError::Timeout(_) => StatusCode::REQUEST_TIMEOUT,
        CoreError::RequestAlreadyResolved(_, _) => StatusCode::CONFLICT,
        CoreError::InvalidNetwork(_)
        | CoreError::InvalidWalletVersion(_)
        | CoreError::InvalidUri(_)
        | CoreError::Protocol { .. } => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(json!({
            "ok": false,
            "error": err.to_string(),
        })),
    )
        .into_response()
}

/// `GET /api/v1/status`
pub async fn get_status(State(state): State<AppState>) -> Response {
    let wallet = match state.engine.active_wallet() {
        Ok(w) => w,
        Err(err) => return core_error_response(err),
    };
    let sessions = state.engine.list_sessions();
    let active_sessions = sessions.iter().filter(|s| s.active).count();
    let requests = state.engine.list_requests();
    let pending_requests = requests
        .iter()
        .filter(|r| r.status == tonnector_core::RequestStatus::Pending)
        .count();
    let base = state.config.base_url();

    Json(json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "urls": {
            "webUi": base,
            "bridge": format!("{base}/bridge"),
            "universalLink": format!("{base}/tc"),
            "walletsList": format!("{base}/wallets-list.json"),
            "ws": format!("{}/api/v1/ws", base.replacen("http", "ws", 1)),
        },
        "wallet": wallet,
        "activeSessions": active_sessions,
        "totalSessions": sessions.len(),
        "pendingRequests": pending_requests,
        "sseSubscribers": state.bridge.active_subscriber_count(),
        "policy": state.engine.policy(),
        "chaos": state.engine.chaos(),
        "emulationEnabled": state.config.emulation.is_some(),
    }))
    .into_response()
}

/// `GET /api/v1/wallets`
pub async fn list_wallets(State(state): State<AppState>) -> Response {
    match (state.engine.active_wallet(), state.engine.list_wallets()) {
        (Ok(active), Ok(wallets)) => Json(json!({
            "activeId": active.id,
            "active": active,
            "wallets": wallets,
        }))
        .into_response(),
        (Err(e), _) | (_, Err(e)) => core_error_response(e),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectWalletBody {
    pub wallet_id: Option<String>,
    pub network: Option<Network>,
    pub version: Option<WalletVersion>,
}

/// `POST /api/v1/wallets/select`
pub async fn select_wallet(
    State(state): State<AppState>,
    Json(body): Json<SelectWalletBody>,
) -> Response {
    match state
        .engine
        .select_wallet(body.wallet_id.as_deref(), body.network, body.version)
    {
        Ok(wallet) => {
            state.persist_if_configured().await;
            Json(wallet).into_response()
        }
        Err(err) => core_error_response(err),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddWalletBody {
    pub label: String,
    #[serde(default)]
    pub version: WalletVersion,
    #[serde(default)]
    pub network: Network,
    #[serde(default)]
    pub workchain: i32,
    pub key_source: KeySource,
    #[serde(default = "default_true")]
    pub activate: bool,
}

fn default_true() -> bool {
    true
}

/// `POST /api/v1/wallets`, create or import a wallet profile from seed index, private key, or 24-word mnemonic.
pub async fn add_wallet(
    State(state): State<AppState>,
    Json(body): Json<AddWalletBody>,
) -> Response {
    match state.engine.add_wallet(
        body.label,
        body.version,
        body.network,
        body.workchain,
        body.key_source,
        body.activate,
    ) {
        Ok(wallet) => {
            state.persist_if_configured().await;
            (StatusCode::CREATED, Json(wallet)).into_response()
        }
        Err(err) => core_error_response(err),
    }
}

/// `GET /api/v1/sessions`
pub async fn list_sessions(State(state): State<AppState>) -> Response {
    Json(state.engine.list_sessions()).into_response()
}

/// `POST /api/v1/sessions/{id}/disconnect`
pub async fn disconnect_session(
    State(state): State<AppState>,
    Path(dapp_client_id): Path<String>,
) -> Response {
    match state.engine.disconnect_session(&dapp_client_id) {
        Ok(outbound) => {
            state.dispatch_outbound(outbound);
            state.persist_if_configured().await;
            Json(json!({ "ok": true, "dappClientId": dapp_client_id })).into_response()
        }
        Err(err) => core_error_response(err),
    }
}

#[derive(Debug, Deserialize)]
pub struct ManualConnectBody {
    pub uri: String,
}

/// `POST /api/v1/connect`, paste any `tc://` or universal link manually (works even with external/prod dApps).
pub async fn manual_connect(
    State(state): State<AppState>,
    Json(body): Json<ManualConnectBody>,
) -> Response {
    let parsed = match parse_connect_uri(&body.uri) {
        Ok(p) => p,
        Err(err) => return core_error_response(err),
    };
    let manifest = fetch_manifest(&state.http_client, &parsed.request.manifest_url).await;
    match state.engine.open_connect_request(parsed, manifest) {
        Ok((req, outbound)) => {
            if let Some(msg) = outbound {
                state.dispatch_outbound(msg);
                state.persist_if_configured().await;
            }
            Json(req).into_response()
        }
        Err(err) => core_error_response(err),
    }
}

#[derive(Debug, Deserialize)]
pub struct FramesQuery {
    pub limit: Option<usize>,
}

/// `GET /api/v1/bridge/frames`
pub async fn list_bridge_frames(
    State(state): State<AppState>,
    Query(query): Query<FramesQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).min(500);
    Json(state.bridge.recent_frames(limit)).into_response()
}

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
}

pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

/// Core REST routes for status, wallets, sessions, manual connect, and bridge frames.
pub fn core_api_router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .route("/api/v1/status", get(get_status))
        .route("/api/v1/wallets", get(list_wallets).post(add_wallet))
        .route("/api/v1/wallets/select", post(select_wallet))
        .route("/api/v1/sessions", get(list_sessions))
        .route("/api/v1/sessions/{id}/disconnect", post(disconnect_session))
        .route("/api/v1/connect", post(manual_connect))
        .route("/api/v1/bridge/frames", get(list_bridge_frames))
}
