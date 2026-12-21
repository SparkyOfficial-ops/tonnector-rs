use thiserror::Error;

#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("missing or empty client_id query parameter")]
    MissingClientId,

    #[error("missing or empty `to` recipient query parameter")]
    MissingRecipient,

    #[error("invalid TTL {0}: must be between 1 and {1} seconds")]
    InvalidTtl(u64, u64),

    #[error("empty message body")]
    EmptyBody,
}

pub type Result<T> = std::result::Result<T, BridgeError>;
