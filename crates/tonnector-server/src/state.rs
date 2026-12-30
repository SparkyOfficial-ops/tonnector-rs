use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tonnector_bridge::BridgeHub;
use tonnector_core::{OutboundBridgeMessage, WalletEngine};

/// Optional dry-run transaction emulation backend (`--emulate-via <toncenter|tonapi>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmulationProvider {
    Toncenter { api_key: Option<String> },
    Tonapi { api_key: Option<String> },
}

/// Configuration for [`AppState`] and the HTTP server.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    /// Optional public base URL override (defaults to `http://{host}:{port}`).
    pub public_url: Option<String>,
    /// Optional JSON persistence file for sessions & seqnos (`--state-file`).
    pub state_file: Option<PathBuf>,
    /// Optional dry-run transaction emulator (`--emulate-via`).
    pub emulation: Option<EmulationProvider>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8080,
            public_url: None,
            state_file: None,
            emulation: None,
        }
    }
}

impl ServerConfig {
    pub fn base_url(&self) -> String {
        if let Some(ref url) = self.public_url {
            return url.trim_end_matches('/').to_string();
        }
        let host = if self.host == "0.0.0.0" {
            "127.0.0.1"
        } else {
            &self.host
        };
        format!("http://{host}:{}", self.port)
    }
}

/// Shared Axum application state.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ServerConfig>,
    pub engine: WalletEngine,
    pub bridge: BridgeHub,
    pub http_client: reqwest::Client,
}

impl AppState {
    pub fn new(config: ServerConfig, engine: WalletEngine, bridge: BridgeHub) -> Self {
        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent(format!("tonnector-rs/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|err| {
                tracing::warn!(
                    error = %err,
                    "failed to build configured reqwest client; falling back to default"
                );
                reqwest::Client::new()
            });
        Self {
            config: Arc::new(config),
            engine,
            bridge,
            http_client,
        }
    }

    /// Dispatch an [`OutboundBridgeMessage`] onto the local TonConnect bridge,
    /// honoring any scripted or Chaos Mode artificial delay.
    pub fn dispatch_outbound(&self, outbound: OutboundBridgeMessage) {
        let bridge = self.bridge.clone();
        if outbound.delay_ms == 0 {
            if let Err(err) = bridge.publish(
                &outbound.from,
                &outbound.to,
                outbound.encrypted_base64,
                None,
                Some(outbound.topic),
            ) {
                tracing::error!(error = %err, "failed to publish outbound bridge message");
            }
        } else {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(outbound.delay_ms)).await;
                if let Err(err) = bridge.publish(
                    &outbound.from,
                    &outbound.to,
                    outbound.encrypted_base64,
                    None,
                    Some(outbound.topic),
                ) {
                    tracing::error!(error = %err, "failed to publish delayed outbound bridge message");
                }
            });
        }
    }

    /// Persist active sessions and seqnos to `--state-file` if configured.
    pub async fn persist_if_configured(&self) {
        if let Some(ref path) = self.config.state_file {
            if let Err(err) = self.engine.save_state_file_async(path).await {
                tracing::warn!(path = %path.display(), error = %err, "failed to persist state file");
            }
        }
    }
}
