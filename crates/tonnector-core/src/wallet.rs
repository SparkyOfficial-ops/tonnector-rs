use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{CoreError, Network};

/// Supported TON wallet smart-contract versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WalletVersion {
    #[default]
    V4R2,
    V5R1,
}

impl WalletVersion {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::V4R2 => "v4r2",
            Self::V5R1 => "v5r1",
        }
    }

    pub const fn max_messages(self) -> usize {
        match self {
            Self::V4R2 => 4,
            Self::V5R1 => 255,
        }
    }
}

impl fmt::Display for WalletVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WalletVersion {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "v4" | "v4r2" | "wallet_v4r2" => Ok(Self::V4R2),
            "v5" | "w5" | "v5r1" | "wallet_v5r1" => Ok(Self::V5R1),
            other => Err(CoreError::InvalidWalletVersion(other.to_string())),
        }
    }
}

/// Source material used to derive a mock wallet's Ed25519 keypair.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeySource {
    /// Deterministic seed derived from `"tonnector-seed:{index}"`.
    Deterministic { index: u32 },
    /// Raw 32-byte hex-encoded Ed25519 seed.
    PrivateKeyHex { hex: String },
    /// 24-word TON mnemonic phrase.
    Mnemonic { words: String },
}

impl Default for KeySource {
    fn default() -> Self {
        Self::Deterministic { index: 0 }
    }
}

/// Publicly inspectable wallet profile exposed via Web UI, TUI, and Control API.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletProfile {
    pub id: String,
    pub label: String,
    pub version: WalletVersion,
    pub network: Network,
    pub workchain: i32,
    pub wallet_id: u32,
    pub public_key_hex: String,
    pub address_raw: String,
    pub address_bounceable: String,
    pub address_non_bounceable: String,
    pub state_init_boc: String,
    pub seqno: u32,
}
