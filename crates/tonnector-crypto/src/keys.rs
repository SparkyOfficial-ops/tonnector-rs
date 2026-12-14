use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;

use crate::{from_hex_32, sha256, to_hex, CryptoError, Result};

/// Ed25519 keypair backing a TON mock wallet.
#[derive(Clone)]
pub struct WalletKeypair {
    signing_key: SigningKey,
}

impl WalletKeypair {
    /// Generate a random Ed25519 wallet keypair.
    pub fn generate() -> Self {
        let signing_key = SigningKey::generate(&mut OsRng);
        Self { signing_key }
    }

    /// Construct from a raw 32-byte Ed25519 seed.
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            signing_key: SigningKey::from_bytes(&seed),
        }
    }

    /// Construct from a 64-char hex-encoded 32-byte seed.
    pub fn from_seed_hex(seed_hex: &str) -> Result<Self> {
        Ok(Self::from_seed(from_hex_32(seed_hex)?))
    }

    /// Deterministically derive a mock wallet keypair from an integer index.
    ///
    /// Uses `SHA-256("tonnector-rs:deterministic-seed:v1:{index}")`, guaranteeing
    /// reproducible wallet addresses across local dev and CI runs.
    pub fn from_deterministic_index(index: u32) -> Self {
        let material = format!("tonnector-rs:deterministic-seed:v1:{index}");
        let seed = sha256(material.as_bytes());
        Self::from_seed(seed)
    }

    /// 32-byte Ed25519 private seed.
    pub fn seed_bytes(&self) -> [u8; 32] {
        self.signing_key.to_bytes()
    }

    /// 32-byte Ed25519 public key.
    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    /// Lowercase hex representation of the 32-byte Ed25519 public key.
    pub fn public_key_hex(&self) -> String {
        to_hex(&self.public_key_bytes())
    }

    /// Sign arbitrary message bytes using Ed25519 and return the 64-byte signature.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing_key.sign(message).to_bytes()
    }

    /// Verify an Ed25519 signature against this keypair's public key.
    pub fn verify(&self, message: &[u8], signature: &[u8; 64]) -> Result<()> {
        verify_ed25519(&self.public_key_bytes(), message, signature)
    }
}

/// Verify an Ed25519 signature given a raw 32-byte public key, message, and 64-byte signature.
pub fn verify_ed25519(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> Result<()> {
    let vk = VerifyingKey::from_bytes(public_key).map_err(|_| CryptoError::InvalidSignature)?;
    let sig = Signature::from_bytes(signature);
    vk.verify(message, &sig)
        .map_err(|_| CryptoError::InvalidSignature)
}

impl std::fmt::Debug for WalletKeypair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WalletKeypair")
            .field("public_key", &self.public_key_hex())
            .finish_non_exhaustive()
    }
}
