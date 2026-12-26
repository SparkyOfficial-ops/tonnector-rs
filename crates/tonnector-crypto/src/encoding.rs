use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::{CryptoError, Result};

/// Compute SHA-256 digest of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

/// Encode bytes as lowercase hex.
pub fn to_hex(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

/// Decode hex string (accepting optional `0x` prefix and surrounding whitespace).
pub fn from_hex(input: &str) -> Result<Vec<u8>> {
    let clean = input
        .trim()
        .strip_prefix("0x")
        .or_else(|| input.trim().strip_prefix("0X"))
        .unwrap_or(input.trim());
    Ok(hex::decode(clean)?)
}

/// Decode a 32-byte key from hex.
pub fn from_hex_32(input: &str) -> Result<[u8; 32]> {
    let bytes = from_hex(input)?;
    let len = bytes.len();
    bytes.try_into().map_err(|_| CryptoError::InvalidKeyLength {
        expected: 32,
        actual: len,
    })
}

/// Encode bytes with standard base64 (`+`, `/`, `=` padding).
pub fn to_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// Encode bytes with URL-safe base64 without padding.
pub fn to_base64_url_nopad(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decode standard or URL-safe base64 (with or without padding).
pub fn from_base64_flexible(input: &str) -> Result<Vec<u8>> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if let Ok(bytes) = STANDARD.decode(&cleaned) {
        return Ok(bytes);
    }
    if let Ok(bytes) = URL_SAFE_NO_PAD.decode(&cleaned) {
        return Ok(bytes);
    }
    if let Ok(bytes) = URL_SAFE.decode(&cleaned) {
        return Ok(bytes);
    }
    // Try standard with added padding
    let pad = (4 - cleaned.len() % 4) % 4;
    let padded = format!("{cleaned}{}", "=".repeat(pad));
    STANDARD
        .decode(&padded)
        .or_else(|_| URL_SAFE.decode(&padded))
        .map_err(CryptoError::from)
}
