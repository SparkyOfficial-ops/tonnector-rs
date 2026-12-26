use serde::{Deserialize, Serialize};

use crate::{
    from_base64_flexible, sha256, to_base64, verify_ed25519, CryptoError, Result, WalletKeypair,
};

const TON_PROOF_PREFIX: &[u8] = b"ton-proof-item-v2/";
const TON_CONNECT_PREFIX: &[u8] = b"ton-connect";

/// TonConnect 2.0 `ton_proof` domain field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TonProofDomain {
    pub length_bytes: u32,
    pub value: String,
}

/// Complete TonConnect 2.0 `ton_proof` payload returned in `connect` `items[]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TonProof {
    pub timestamp: u64,
    pub domain: TonProofDomain,
    pub signature: String,
    pub payload: String,
}

/// Construct the inner `ton-proof-item-v2/` byte buffer per the TonConnect 2.0 spec:
///
/// `"ton-proof-item-v2/" || workchain(i32 BE) || hash(32B) || domain_len(u32 LE) || domain || timestamp(u64 LE) || payload`
pub fn build_ton_proof_message(
    workchain: i32,
    address_hash: &[u8; 32],
    domain: &str,
    timestamp: u64,
    payload: &str,
) -> Vec<u8> {
    let domain_bytes = domain.as_bytes();
    let payload_bytes = payload.as_bytes();
    let mut buf = Vec::with_capacity(
        TON_PROOF_PREFIX.len() + 4 + 32 + 4 + domain_bytes.len() + 8 + payload_bytes.len(),
    );
    buf.extend_from_slice(TON_PROOF_PREFIX);
    buf.extend_from_slice(&workchain.to_be_bytes());
    buf.extend_from_slice(address_hash);
    buf.extend_from_slice(&(domain_bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(domain_bytes);
    buf.extend_from_slice(&timestamp.to_le_bytes());
    buf.extend_from_slice(payload_bytes);
    buf
}

/// Compute the final 32-byte signing digest:
///
/// `sha256(0xffff || "ton-connect" || sha256(ton_proof_message))`
pub fn compute_ton_proof_hash(
    workchain: i32,
    address_hash: &[u8; 32],
    domain: &str,
    timestamp: u64,
    payload: &str,
) -> [u8; 32] {
    let message = build_ton_proof_message(workchain, address_hash, domain, timestamp, payload);
    let inner = sha256(&message);
    let mut full = Vec::with_capacity(2 + TON_CONNECT_PREFIX.len() + 32);
    full.extend_from_slice(&[0xff, 0xff]);
    full.extend_from_slice(TON_CONNECT_PREFIX);
    full.extend_from_slice(&inner);
    sha256(&full)
}

/// Produce a cryptographically valid TonConnect 2.0 [`TonProof`] signed by `keypair`.
pub fn sign_ton_proof(
    keypair: &WalletKeypair,
    workchain: i32,
    address_hash: &[u8; 32],
    domain: &str,
    timestamp: u64,
    payload: &str,
) -> TonProof {
    let digest = compute_ton_proof_hash(workchain, address_hash, domain, timestamp, payload);
    let sig = keypair.sign(&digest);
    TonProof {
        timestamp,
        domain: TonProofDomain {
            length_bytes: domain.len() as u32,
            value: domain.to_string(),
        },
        signature: to_base64(&sig),
        payload: payload.to_string(),
    }
}

/// Produce an intentionally corrupted [`TonProof`] (Chaos Mode: flips signature bits)
/// so backend authentication tests can assert that forged proofs are rejected.
pub fn sign_ton_proof_corrupted(
    keypair: &WalletKeypair,
    workchain: i32,
    address_hash: &[u8; 32],
    domain: &str,
    timestamp: u64,
    payload: &str,
) -> TonProof {
    let digest = compute_ton_proof_hash(workchain, address_hash, domain, timestamp, payload);
    let mut sig = keypair.sign(&digest);
    sig[0] ^= 0xff;
    sig[63] ^= 0xaa;
    TonProof {
        timestamp,
        domain: TonProofDomain {
            length_bytes: domain.len() as u32,
            value: domain.to_string(),
        },
        signature: to_base64(&sig),
        payload: payload.to_string(),
    }
}

/// Verify a [`TonProof`] against a wallet address and Ed25519 public key.
pub fn verify_ton_proof(
    public_key: &[u8; 32],
    workchain: i32,
    address_hash: &[u8; 32],
    proof: &TonProof,
) -> Result<()> {
    if proof.domain.length_bytes as usize != proof.domain.value.len() {
        return Err(CryptoError::InvalidSignature);
    }
    let sig_bytes = from_base64_flexible(&proof.signature)?;
    let sig: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| CryptoError::InvalidSignature)?;
    let digest = compute_ton_proof_hash(
        workchain,
        address_hash,
        &proof.domain.value,
        proof.timestamp,
        &proof.payload,
    );
    verify_ed25519(public_key, &digest, &sig)
}
