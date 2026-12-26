use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use sha2::Sha512;

use crate::{CryptoError, Result, WalletKeypair};

type HmacSha512 = Hmac<Sha512>;

const TON_DEFAULT_SEED_SALT: &[u8] = b"TON default seed";
const TON_PBKDF2_ITERATIONS: u32 = 100_000;

/// Derive a 32-byte TON Ed25519 seed from a 24-word TON mnemonic phrase.
///
/// Follows the official TON mnemonic derivation specification (`@ton/crypto`):
/// 1. `entropy = HMAC-SHA512(key = words.join(" "), msg = password)`
/// 2. `seed = PBKDF2-HMAC-SHA512(password = entropy, salt = "TON default seed", rounds = 100_000)[..32]`
pub fn mnemonic_to_seed(words: &[&str], password: &str) -> Result<[u8; 32]> {
    if words.len() != 24 {
        return Err(CryptoError::InvalidMnemonic(format!(
            "expected 24 words, got {}",
            words.len()
        )));
    }
    let normalized = words
        .iter()
        .map(|w| w.trim().to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");

    let mut mac = HmacSha512::new_from_slice(normalized.as_bytes())
        .map_err(|_| CryptoError::InvalidMnemonic("failed to initialize HMAC-SHA512".into()))?;
    mac.update(password.as_bytes());
    let entropy = mac.finalize().into_bytes();

    let mut dk = [0u8; 64];
    pbkdf2_hmac::<Sha512>(
        &entropy,
        TON_DEFAULT_SEED_SALT,
        TON_PBKDF2_ITERATIONS,
        &mut dk,
    );

    let mut seed = [0u8; 32];
    seed.copy_from_slice(&dk[..32]);
    Ok(seed)
}

/// Convenience helper parsing a whitespace-separated 24-word mnemonic phrase into a [`WalletKeypair`].
pub fn keypair_from_mnemonic(phrase: &str) -> Result<WalletKeypair> {
    let words: Vec<&str> = phrase.split_whitespace().collect();
    let seed = mnemonic_to_seed(&words, "")?;
    Ok(WalletKeypair::from_seed(seed))
}
