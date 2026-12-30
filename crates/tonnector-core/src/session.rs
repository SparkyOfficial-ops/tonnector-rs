use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{Network, WalletVersion};

/// Metadata fetched from a dApp's `manifestUrl` (or fallback derived from URI).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DappManifest {
    pub url: String,
    pub name: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub terms_of_use_url: Option<String>,
    #[serde(default)]
    pub privacy_policy_url: Option<String>,
}

impl DappManifest {
    /// Extract the domain host (without scheme/path) required by `ton_proof` and `signData`.
    pub fn domain(&self) -> String {
        // korsai-ignore[silent-error]: non-URL manifest values intentionally fall back to manual host extraction
        if let Ok(parsed) = url::Url::parse(&self.url) {
            if let Some(host) = parsed.host_str() {
                return host.to_string();
            }
        }
        self.url
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("localhost")
            .split(':')
            .next()
            .unwrap_or("localhost")
            .to_string()
    }
}

/// Active TonConnect 2.0 encrypted session between a dApp client and a mock wallet.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    /// Local wallet-side X25519 public key (hex), identifies our side on the bridge.
    pub wallet_client_id: String,
    /// Remote dApp X25519 public key (hex), `id` from the TonConnect universal link.
    pub dapp_client_id: String,
    /// Connected wallet profile ID.
    pub wallet_id: String,
    pub wallet_address_raw: String,
    pub wallet_address_friendly: String,
    pub wallet_version: WalletVersion,
    pub network: Network,
    pub manifest_url: String,
    pub manifest: DappManifest,
    pub domain: String,
    pub last_event_id: u64,
    pub connected_at: DateTime<Utc>,
    pub active: bool,
}
