use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// TON blockchain network chain ID as specified by TonConnect 2.0 (`CHAIN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Network {
    Mainnet,
    #[default]
    Testnet,
}

impl Network {
    /// Numeric TON global ID (`-239` for mainnet, `-3` for testnet).
    pub const fn global_id(self) -> i32 {
        match self {
            Self::Mainnet => -239,
            Self::Testnet => -3,
        }
    }

    /// TonConnect 2.0 `CHAIN` string value (`"-239"` or `"-3"`).
    pub const fn chain_id_str(self) -> &'static str {
        match self {
            Self::Mainnet => "-239",
            Self::Testnet => "-3",
        }
    }

    /// Whether this network is testnet.
    pub const fn is_testnet(self) -> bool {
        matches!(self, Self::Testnet)
    }

    /// Canonical lowercase name (`"mainnet"` or `"testnet"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mainnet => "mainnet",
            Self::Testnet => "testnet",
        }
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Network {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mainnet" | "-239" => Ok(Self::Mainnet),
            "testnet" | "-3" => Ok(Self::Testnet),
            other => Err(CoreError::InvalidNetwork(other.to_string())),
        }
    }
}
