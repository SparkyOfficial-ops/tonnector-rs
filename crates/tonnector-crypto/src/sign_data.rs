use crate::{sha256, to_base64, verify_ed25519, CryptoError, Result, WalletKeypair};

const SIGN_DATA_PREFIX: &[u8] = b"ton-connect/sign-data/";

/// Payload variant for TonConnect 2.0 `signData` (`text` or `binary`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignDataKind {
    Text,
    Binary,
}

impl SignDataKind {
    pub const fn prefix(self) -> &'static [u8; 3] {
        match self {
            Self::Text => b"txt",
            Self::Binary => b"bin",
        }
    }
}

/// Compute the SHA-256 digest for TonConnect `signData` (`text` or `binary`):
///
/// `sha256(0xffff || "ton-connect/sign-data/" || workchain(i32 BE) || hash(32B) || domain_len(u32 BE) || domain || timestamp(u64 BE) || ("txt"|"bin") || payload_len(u32 BE) || payload)`
pub fn compute_sign_data_hash(
    workchain: i32,
    address_hash: &[u8; 32],
    domain: &str,
    timestamp: u64,
    kind: SignDataKind,
    payload: &[u8],
) -> [u8; 32] {
    let domain_bytes = domain.as_bytes();
    let mut buf = Vec::with_capacity(
        2 + SIGN_DATA_PREFIX.len() + 4 + 32 + 4 + domain_bytes.len() + 8 + 3 + 4 + payload.len(),
    );
    buf.extend_from_slice(&[0xff, 0xff]);
    buf.extend_from_slice(SIGN_DATA_PREFIX);
    buf.extend_from_slice(&workchain.to_be_bytes());
    buf.extend_from_slice(address_hash);
    buf.extend_from_slice(&(domain_bytes.len() as u32).to_be_bytes());
    buf.extend_from_slice(domain_bytes);
    buf.extend_from_slice(&timestamp.to_be_bytes());
    buf.extend_from_slice(kind.prefix());
    buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    buf.extend_from_slice(payload);
    sha256(&buf)
}

/// Sign a TonConnect `signData` text or binary payload, returning the base64 Ed25519 signature.
pub fn sign_data_bytes(
    keypair: &WalletKeypair,
    workchain: i32,
    address_hash: &[u8; 32],
    domain: &str,
    timestamp: u64,
    kind: SignDataKind,
    payload: &[u8],
) -> String {
    let hash = compute_sign_data_hash(workchain, address_hash, domain, timestamp, kind, payload);
    to_base64(&keypair.sign(&hash))
}

/// Verify a base64 `signData` signature for text or binary payload.
#[allow(clippy::too_many_arguments)]
pub fn verify_sign_data_bytes(
    public_key: &[u8; 32],
    workchain: i32,
    address_hash: &[u8; 32],
    domain: &str,
    timestamp: u64,
    kind: SignDataKind,
    payload: &[u8],
    signature_b64: &str,
) -> Result<()> {
    let sig_bytes = crate::from_base64_flexible(signature_b64)?;
    let sig: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| CryptoError::InvalidSignature)?;
    let hash = compute_sign_data_hash(workchain, address_hash, domain, timestamp, kind, payload);
    verify_ed25519(public_key, &hash, &sig)
}

/// Compute unsigned CRC-32 of a TL-B schema string (used by `signData` cell variant).
pub fn crc32_schema(schema: &str) -> u32 {
    crc32fast::hash(schema.as_bytes())
}

/// Sign a pre-computed 32-byte Cell representation hash (for `signData` cell variant).
pub fn sign_cell_hash(keypair: &WalletKeypair, cell_hash: &[u8; 32]) -> String {
    to_base64(&keypair.sign(cell_hash))
}
