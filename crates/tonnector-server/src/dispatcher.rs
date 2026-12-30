use std::sync::Arc;

use tonnector_bridge::{MessageHook, StoredBridgeMessage};

use crate::AppState;

/// Create a [`MessageHook`] connecting `POST /bridge/message` directly to [`WalletEngine`].
///
/// Whenever a dApp sends an encrypted RPC (`sendTransaction`, `signData`, `disconnect`) to a
/// local mock session, this hook decrypts, decodes, applies automation policies, and
/// dispatches any immediate outbound response back onto the bridge.
pub fn create_bridge_dispatcher(state: AppState) -> MessageHook {
    Arc::new(move |msg: StoredBridgeMessage| {
        match state
            .engine
            .handle_dapp_bridge_message(&msg.from, &msg.to, &msg.message)
        {
            Ok(Some((maybe_req, maybe_outbound))) => {
                if let Some(req) = maybe_req {
                    tracing::info!(
                        request_id = %req.id,
                        kind = ?req.kind,
                        status = ?req.status,
                        summary = %req.summary,
                        "wallet received dApp RPC request"
                    );
                }
                if let Some(outbound) = maybe_outbound {
                    state.dispatch_outbound(outbound);
                    let state_persist = state.clone();
                    tokio::spawn(async move {
                        state_persist.persist_if_configured().await;
                    });
                }
            }
            Ok(None) => {
                // Message not addressed to a local mock wallet (pass-through bridge traffic)
            }
            Err(err) => {
                tracing::warn!(
                    from = %msg.from,
                    to = %msg.to,
                    error = %err,
                    "failed to process inbound dApp bridge message"
                );
            }
        }
    })
}
