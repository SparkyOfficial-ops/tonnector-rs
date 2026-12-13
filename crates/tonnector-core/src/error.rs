use thiserror::Error;

/// Canonical error type for `tonnector-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid network: {0} (expected mainnet/-239 or testnet/-3)")]
    InvalidNetwork(String),

    #[error("invalid wallet version: {0} (expected v4r2 or v5r1)")]
    InvalidWalletVersion(String),

    #[error("invalid TonConnect URI: {0}")]
    InvalidUri(String),

    #[error("session not found: {0}")]
    SessionNotFound(String),

    #[error("request not found: {0}")]
    RequestNotFound(String),

    #[error("request {0} is already resolved with status {1}")]
    RequestAlreadyResolved(String, String),

    #[error("wallet profile not found: {0}")]
    WalletNotFound(String),

    #[error("protocol error ({code}): {message}")]
    Protocol { code: i32, message: String },

    #[error("crypto error: {0}")]
    Crypto(String),

    #[error("ton encoding error: {0}")]
    Ton(String),

    #[error("timed out waiting for event after {0} ms")]
    Timeout(u64),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, CoreError>;
