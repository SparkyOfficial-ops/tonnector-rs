use thiserror::Error;

#[derive(Debug, Error)]
pub enum TonError {
    #[error("invalid TON address: {0}")]
    InvalidAddress(String),

    #[error("CRC16 checksum mismatch in friendly TON address")]
    InvalidChecksum,

    #[error("cell bit overflow: attempted to write {attempted} bits, remaining {remaining}")]
    CellBitOverflow { attempted: usize, remaining: usize },

    #[error("cell ref overflow: maximum 4 references per cell")]
    CellRefOverflow,

    #[error("cell slice underflow: needed {needed} bits, remaining {remaining}")]
    SliceBitUnderflow { needed: usize, remaining: usize },

    #[error("cell slice ref underflow: no remaining references")]
    SliceRefUnderflow,

    #[error("invalid BoC: {0}")]
    InvalidBoc(String),

    #[error("invalid amount: {0}")]
    InvalidAmount(String),

    #[error("too many messages: wallet supports at most {max}, got {actual}")]
    TooManyMessages { max: usize, actual: usize },

    #[error("crypto error: {0}")]
    Crypto(#[from] tonnector_crypto::CryptoError),
}

pub type Result<T> = std::result::Result<T, TonError>;
