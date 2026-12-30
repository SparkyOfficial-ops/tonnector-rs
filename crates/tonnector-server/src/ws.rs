use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use futures_util::{SinkExt, StreamExt};
use serde_json::json;

use crate::AppState;

/// `GET /api/v1/ws`, live WebSocket event stream for Web UI, TUI, and automation listeners.
pub async fn handle_ws(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| run_ws_loop(socket, state))
}

async fn run_ws_loop(socket: WebSocket, state: AppState) {
    let (mut sender, mut receiver) = socket.split();

    // Send initial snapshot immediately upon WebSocket connect.
    if let Ok(wallet) = state.engine.active_wallet() {
        let wallets = match state.engine.list_wallets() {
            Ok(list) => list,
            Err(err) => {
                tracing::warn!(error = %err, "failed to list wallets for WebSocket snapshot");
                Vec::new()
            }
        };
        let snapshot = json!({
            "event": "snapshot",
            "wallet": wallet,
            "wallets": wallets,
            "sessions": state.engine.list_sessions(),
            "requests": state.engine.list_requests(),
            "policy": state.engine.policy(),
            "chaos": state.engine.chaos(),
            "frames": state.bridge.recent_frames(60),
        });
        if sender
            .send(Message::Text(snapshot.to_string().into()))
            .await
            .is_err()
        {
            return;
        }
    }

    let mut engine_rx = state.engine.subscribe();
    let mut frames_rx = state.bridge.subscribe_frames();

    loop {
        tokio::select! {
            ev = engine_rx.recv() => {
                match ev {
                    Ok(engine_event) => match serde_json::to_string(&engine_event) {
                        Ok(text) => {
                            if sender.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "failed to serialize engine event for WebSocket");
                        }
                    },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            frame = frames_rx.recv() => {
                match frame {
                    Ok(frame_log) => {
                        let msg = json!({
                            "event": "bridge_frame",
                            "frame": frame_log,
                        });
                        if sender.send(Message::Text(msg.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Ping(payload))) => {
                        if sender.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
}
