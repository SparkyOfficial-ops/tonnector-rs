use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream::Stream;
use serde::{Deserialize, Serialize};

use crate::hub::BridgeSubEvent;
use crate::{BridgeHub, StoredBridgeMessage};

/// Query parameters for `GET /bridge/events`.
#[derive(Debug, Deserialize)]
pub struct EventsQuery {
    pub client_id: Option<String>,
    pub last_event_id: Option<String>,
}

#[derive(Debug, Serialize)]
struct SseBridgePayload<'a> {
    from: &'a str,
    message: &'a str,
}

fn to_sse_event(msg: &StoredBridgeMessage) -> Event {
    let data = match serde_json::to_string(&SseBridgePayload {
        from: &msg.from,
        message: &msg.message,
    }) {
        Ok(json) => json,
        Err(err) => {
            tracing::error!(
                error = %err,
                event_id = msg.event_id,
                "failed to serialize SSE bridge payload"
            );
            "{}".to_string()
        }
    };

    Event::default()
        .id(msg.event_id.to_string())
        .event("message")
        .data(data)
}

/// Axum handler for `GET /bridge/events?client_id=<id1,id2>&last_event_id=<id>`.
pub async fn handle_bridge_events(
    State(hub): State<BridgeHub>,
    Query(query): Query<EventsQuery>,
) -> Response {
    let raw_ids = match query.client_id {
        Some(ref s) if !s.trim().is_empty() => s
            .split(',')
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                "client_id query parameter required",
            )
                .into_response();
        }
    };

    let last_event_id = query
        .last_event_id
        .as_deref()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);

    let (sub, missed) = match hub.subscribe(&raw_ids, last_event_id) {
        Ok(pair) => pair,
        Err(err) => {
            return (StatusCode::BAD_REQUEST, err.to_string()).into_response();
        }
    };

    let heartbeat_secs = hub.config().heartbeat_secs.max(1);
    let hub_for_stream = hub.clone();

    let stream = build_sse_stream(hub_for_stream, sub, missed);

    Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(heartbeat_secs))
                .text("heartbeat"),
        )
        .into_response()
}

fn build_sse_stream(
    hub: BridgeHub,
    mut sub: crate::BridgeSubscription,
    missed: Vec<StoredBridgeMessage>,
) -> impl Stream<Item = Result<Event, Infallible>> + Send + 'static {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(128);

    tokio::spawn(async move {
        // Initial comment frame so EventSource resolves `onopen` immediately.
        if tx
            .send(Ok(Event::default().comment("connected")))
            .await
            .is_err()
        {
            return;
        }

        let mut last_sent_id = 0u64;
        for msg in missed {
            if msg.event_id > last_sent_id {
                last_sent_id = msg.event_id;
                if tx.send(Ok(to_sse_event(&msg))).await.is_err() {
                    return;
                }
            }
        }

        loop {
            match sub.next_event().await {
                BridgeSubEvent::ForceDrop => {
                    tracing::warn!("Chaos Mode: forcing SSE stream disconnect");
                    break;
                }
                BridgeSubEvent::Closed => {
                    break;
                }
                BridgeSubEvent::Message(msg) => {
                    if msg.event_id <= last_sent_id {
                        continue;
                    }
                    last_sent_id = msg.event_id;
                    let chaos = hub.chaos();
                    if chaos.latency_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(chaos.latency_ms)).await;
                    }
                    if chaos.drop_sse_probability > 0.0
                        && rand::random::<f64>() < chaos.drop_sse_probability
                    {
                        tracing::warn!(
                            probability = chaos.drop_sse_probability,
                            "Chaos Mode: probabilistically dropping SSE stream"
                        );
                        break;
                    }
                    if tx.send(Ok(to_sse_event(&msg))).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    tokio_stream::wrappers::ReceiverStream::new(rx)
}
