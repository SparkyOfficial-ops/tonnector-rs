use thiserror::Error;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("invalid hex string: {0}")]
    InvalidHex(#[from] hex::FromHexError),

    #[error("invalid base64 string: {0}")]
    InvalidBase64(#[from] base64::DecodeError),

    #[error("invalid key length: expected {expected} bytes, got {actual}")]
    InvalidKeyLength { expected: usize, actual: usize },

    #[error("ciphertext too short (must include 24-byte nonce)")]
    CiphertextTooShort,

    #[error("encryption failed")]
    EncryptionFailed,

    #[error("decryption failed (authentication tag mismatch or wrong key)")]
    DecryptionFailed,

    #[error("invalid mnemonic phrase: {0}")]
    InvalidMnemonic(String),

    #[error("invalid Ed25519 signature")]
    InvalidSignature,
}

pub type Result<T> = std::result::Result<T, CryptoError>;
