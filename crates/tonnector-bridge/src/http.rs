use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::{handle_bridge_events, BridgeHub, StoredBridgeMessage};

/// Optional callback invoked after a valid message is stored and fanned out on the bridge.
pub type MessageHook = Arc<dyn Fn(StoredBridgeMessage) + Send + Sync>;

/// Query parameters for `POST /bridge/message`.
#[derive(Debug, Deserialize)]
pub struct MessageQuery {
    pub client_id: Option<String>,
    pub to: Option<String>,
    pub ttl: Option<u64>,
    pub topic: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeOkResponse {
    message: &'static str,
    status_code: u16,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeErrResponse {
    message: String,
    status_code: u16,
}

/// Shared Axum state for standalone bridge routes.
#[derive(Clone)]
pub struct BridgeState {
    pub hub: BridgeHub,
    pub on_message: Option<MessageHook>,
}

/// Axum handler for `POST /bridge/message?client_id=<sender>&to=<recipient>&ttl=<sec>&topic=<topic>`.
pub async fn handle_bridge_message(
    State(state): State<BridgeState>,
    Query(query): Query<MessageQuery>,
    body: String,
) -> Response {
    let from = match query.client_id {
        Some(ref s) if !s.trim().is_empty() => s.as_str(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(BridgeErrResponse {
                    message: "client_id query parameter is required".into(),
                    status_code: 400,
                }),
            )
                .into_response();
        }
    };

    let to = match query.to {
        Some(ref s) if !s.trim().is_empty() => s.as_str(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(BridgeErrResponse {
                    message: "to query parameter is required".into(),
                    status_code: 400,
                }),
            )
                .into_response();
        }
    };

    let chaos = state.hub.chaos();
    if chaos.latency_ms > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(chaos.latency_ms)).await;
    }

    match state.hub.publish(from, to, body, query.ttl, query.topic) {
        Ok(stored) => {
            tracing::debug!(
                event_id = stored.event_id,
                from = %stored.from,
                to = %stored.to,
                topic = ?stored.topic,
                ttl = stored.ttl_secs,
                bytes = stored.message.len(),
                "bridge message accepted"
            );
            if let Some(hook) = &state.on_message {
                hook(stored);
            }
            (
                StatusCode::OK,
                Json(BridgeOkResponse {
                    message: "OK",
                    status_code: 200,
                }),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(BridgeErrResponse {
                message: err.to_string(),
                status_code: 400,
            }),
        )
            .into_response(),
    }
}

/// Build an Axum [`Router`] serving `/events` and `/message` (meant to be nested at `/bridge`).
pub fn bridge_router(hub: BridgeHub, on_message: Option<MessageHook>) -> Router {
    let events_router = Router::new()
        .route("/events", get(handle_bridge_events))
        .with_state(hub.clone());

    let message_router = Router::new()
        .route("/message", post(handle_bridge_message))
        .with_state(BridgeState { hub, on_message });

    events_router.merge(message_router)
}
