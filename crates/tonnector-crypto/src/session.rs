use crypto_box::aead::{Aead, AeadCore};
use crypto_box::{Nonce, PublicKey, SalsaBox, SecretKey};
use rand::rngs::OsRng;

use crate::{from_base64_flexible, from_hex_32, to_base64, to_hex, CryptoError, Result};

/// Length of XSalsa20-Poly1305 nonce in bytes.
pub const NONCE_LEN: usize = 24;

/// TonConnect 2.0 per-session encryption keypair (X25519 + XSalsa20-Poly1305).
///
/// Wire format matches TweetNaCl / `@tonconnect/protocol`:
/// `base64(nonce_24_bytes || nacl_box(plaintext, nonce, peer_pk, own_sk))`.
#[derive(Clone)]
pub struct SessionCrypto {
    secret_key: SecretKey,
    public_key: PublicKey,
}

impl SessionCrypto {
    /// Generate a fresh random X25519 keypair for a new TonConnect session.
    pub fn generate() -> Self {
        let secret_key = SecretKey::generate(&mut OsRng);
        let public_key = secret_key.public_key();
        Self {
            secret_key,
            public_key,
        }
    }

    /// Reconstruct from a raw 32-byte X25519 secret key.
    pub fn from_secret_bytes(bytes: [u8; 32]) -> Self {
        let secret_key = SecretKey::from(bytes);
        let public_key = secret_key.public_key();
        Self {
            secret_key,
            public_key,
        }
    }

    /// Reconstruct from a hex-encoded 32-byte X25519 secret key.
    pub fn from_secret_hex(hex_str: &str) -> Result<Self> {
        Ok(Self::from_secret_bytes(from_hex_32(hex_str)?))
    }

    /// Raw 32-byte X25519 public key.
    pub fn public_key_bytes(&self) -> [u8; 32] {
        *self.public_key.as_bytes()
    }

    /// Raw 32-byte X25519 secret key.
    pub fn secret_key_bytes(&self) -> [u8; 32] {
        self.secret_key.to_bytes()
    }

    /// Session `client_id` on the TonConnect bridge (64-char lowercase hex public key).
    pub fn session_id(&self) -> String {
        to_hex(self.public_key.as_bytes())
    }

    /// Encrypt `plaintext` for `recipient_public_key`, returning `nonce || ciphertext`.
    pub fn encrypt(&self, plaintext: &[u8], recipient_public_key: &[u8; 32]) -> Result<Vec<u8>> {
        let peer_pk = PublicKey::from(*recipient_public_key);
        let salsa_box = SalsaBox::new(&peer_pk, &self.secret_key);
        let nonce = SalsaBox::generate_nonce(&mut OsRng);
        let ciphertext = salsa_box
            .encrypt(&nonce, plaintext)
            .map_err(|_| CryptoError::EncryptionFailed)?;
        let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        out.extend_from_slice(nonce.as_slice());
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    /// Encrypt `plaintext` for a hex-encoded peer `client_id` and return standard base64.
    pub fn encrypt_to_base64(&self, plaintext: &[u8], recipient_hex: &str) -> Result<String> {
        let pk = from_hex_32(recipient_hex)?;
        let raw = self.encrypt(plaintext, &pk)?;
        Ok(to_base64(&raw))
    }

    /// Decrypt `nonce || ciphertext` received from `sender_public_key`.
    pub fn decrypt(&self, payload: &[u8], sender_public_key: &[u8; 32]) -> Result<Vec<u8>> {
        let (Some(nonce_bytes), Some(ciphertext)) =
            (payload.get(..NONCE_LEN), payload.get(NONCE_LEN..))
        else {
            return Err(CryptoError::CiphertextTooShort);
        };
        if ciphertext.is_empty() {
            return Err(CryptoError::CiphertextTooShort);
        }
        let nonce = Nonce::from_slice(nonce_bytes);
        let peer_pk = PublicKey::from(*sender_public_key);
        let salsa_box = SalsaBox::new(&peer_pk, &self.secret_key);
        salsa_box
            .decrypt(nonce, ciphertext)
            .map_err(|_| CryptoError::DecryptionFailed)
    }

    /// Decrypt a base64 bridge payload from a hex-encoded sender `client_id`.
    pub fn decrypt_from_base64(&self, payload_b64: &str, sender_hex: &str) -> Result<Vec<u8>> {
        let raw = from_base64_flexible(payload_b64)?;
        let pk = from_hex_32(sender_hex)?;
        self.decrypt(&raw, &pk)
    }
}

impl std::fmt::Debug for SessionCrypto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionCrypto")
            .field("session_id", &self.session_id())
            .finish_non_exhaustive()
    }
}
