//! Rust cryptography for TonConnect 2.0 and TON wallets:
//! - X25519 + XSalsa20-Poly1305 (`crypto_box`) session encryption compatible with TweetNaCl
//! - Deterministic Ed25519 key derivation and 24-word TON mnemonic derivation
//! - `ton-proof-item-v2/` hashing, signing, and verification
//! - TonConnect `signData` (`text`, `binary`, `cell`)

pub mod encoding;
pub mod error;
pub mod keys;
pub mod mnemonic;
pub mod session;
pub mod sign_data;
pub mod ton_proof;

pub use encoding::{
    from_base64_flexible, from_hex, from_hex_32, sha256, to_base64, to_base64_url_nopad, to_hex,
};
pub use error::{CryptoError, Result};
pub use keys::{verify_ed25519, WalletKeypair};
pub use mnemonic::{keypair_from_mnemonic, mnemonic_to_seed};
pub use session::{SessionCrypto, NONCE_LEN};
pub use sign_data::{
    compute_sign_data_hash, crc32_schema, sign_cell_hash, sign_data_bytes, verify_sign_data_bytes,
    SignDataKind,
};
pub use ton_proof::{
    build_ton_proof_message, compute_ton_proof_hash, sign_ton_proof, sign_ton_proof_corrupted,
    verify_ton_proof, TonProof, TonProofDomain,
};
