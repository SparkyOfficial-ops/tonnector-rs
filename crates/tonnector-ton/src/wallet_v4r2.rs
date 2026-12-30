use std::sync::OnceLock;

use tonnector_crypto::WalletKeypair;

use crate::{
    build_external_in_message, build_internal_message, build_state_init, cell_from_boc_base64,
    cell_to_boc_base64, Cell, CellBuilder, Result, TonAddress, TonError,
};

/// Default subwallet ID for standard TON Wallet v4r2 (`0x29a9a317` = 698983191).
pub const DEFAULT_V4R2_WALLET_ID: u32 = 698_983_191;

/// Official TON Wallet v4r2 code BoC (SHA-256 hash: `feb5ff6820e2ff0d9483e7e0d62c817d846789fb4ae580c878866d959dabd5c0`).
pub const WALLET_V4R2_CODE_BOC_BASE64: &str = "te6ccgECFAEAAtQAART/APSkE/S88sgLAQIBIAIDAgFIBAUE+PKDCNcYINMf0x/THwL4I7vyZO1E0NMf0x/T//QE0VFDuvKhUVG68qIF+QFUEGT5EPKj+AAkpMjLH1JAyx9SMMv/UhD0AMntVPgPAdMHIcAAn2xRkyDXSpbTB9QC+wDoMOAhwAHjACHAAuMAAcADkTDjDQOkyMsfEssfy/8QERITAubQAdDTAyFxsJJfBOAi10nBIJJfBOAC0x8hghBwbHVnvSKCEGRzdHK9sJJfBeAD+kAwIPpEAcjKB8v/ydDtRNCBAUDXIfQEMFyBAQj0Cm+hMbOSXwfgBdM/yCWCEHBsdWe6kjgw4w0DghBkc3RyupJfBuMNBgcCASAICQB4AfoA9AQw+CdvIjBQCqEhvvLgUIIQcGx1Z4MesXCAGFAEywUmzxZY+gIZ9ADLaRfLH1Jgyz8gyYBA+wAGAIpQBIEBCPRZMO1E0IEBQNcgyAHPFvQAye1UAXKwjiOCEGRzdHKDHrFwgBhQBcsFUAPPFiP6AhPLassfyz/JgED7AJJfA+ICASAKCwBZvSQrb2omhAgKBrkPoCGEcNQICEekk30pkQzmkD6f+YN4EoAbeBAUiYcVnzGEAgFYDA0AEbjJftRNDXCx+AA9sp37UTQgQFA1yH0BDACyMoHy//J0AGBAQj0Cm+hMYAIBIA4PABmtznaiaEAga5Drhf/AABmvHfaiaEAQa5DrhY/AAG7SB/oA1NQi+QAFyMoHFcv/ydB3dIAYyMsFywIizxZQBfoCFMtrEszMyXP7AMhAFIEBCPRR8qcCAHCBAQjXGPoA0z/IVCBHgQEI9FHyp4IQbm90ZXB0gBjIywXLAlAGzxZQBPoCFMtqEssfyz/Jc/sAAgBsgQEI1xj6ANM/MFIkgQEI9Fnyp4IQZHN0cnB0gBjIywXLAlAFzxZQA/oCE8tqyx8Syz/Jc/sAAAr0AMntVA==";

/// Outgoing transfer message requested via TonConnect `sendTransaction`.
#[derive(Debug, Clone)]
pub struct OutgoingTransfer {
    pub destination: TonAddress,
    pub amount_nano: u128,
    pub bounce: bool,
    pub state_init: Option<Cell>,
    pub payload: Option<Cell>,
    pub send_mode: u8,
}

/// Return the parsed official Wallet v4r2 code [`Cell`].
pub fn wallet_v4r2_code() -> &'static Cell {
    static CODE: OnceLock<Cell> = OnceLock::new();
    CODE.get_or_init(|| {
        // korsai-ignore[panic-reachable-from-pub]: parses compile-time constant embedded Wallet v4r2 code BoC
        cell_from_boc_base64(WALLET_V4R2_CODE_BOC_BASE64)
            .expect("embedded Wallet v4r2 code BoC must be valid")
    })
}

/// Compute the default Wallet v4r2 subwallet ID for a given workchain.
pub fn wallet_v4r2_id(workchain: i32) -> u32 {
    DEFAULT_V4R2_WALLET_ID.wrapping_add(workchain as u32)
}

/// Build the Wallet v4r2 `StateInit` cell (`seqno = 0`, `wallet_id`, `pubkey`, empty plugins dict).
pub fn wallet_v4r2_state_init(public_key: &[u8; 32], workchain: i32) -> Result<Cell> {
    let mut data = CellBuilder::new();
    data.store_uint(0, 32)?; // seqno = 0
    data.store_uint(wallet_v4r2_id(workchain) as u128, 32)?;
    data.store_bytes(public_key)?;
    data.store_bit(false)?; // empty plugins dictionary
    build_state_init(wallet_v4r2_code().clone(), data.build())
}

/// Compute the deterministic Wallet v4r2 [`TonAddress`] and `StateInit` cell.
pub fn wallet_v4r2_address(public_key: &[u8; 32], workchain: i32) -> Result<(TonAddress, Cell)> {
    let init = wallet_v4r2_state_init(public_key, workchain)?;
    let addr = TonAddress::new(workchain, init.hash());
    Ok((addr, init))
}

/// Build and sign a standard Wallet v4r2 external-in transfer BoC (up to 4 outgoing messages).
pub fn sign_v4r2_transfer(
    keypair: &WalletKeypair,
    workchain: i32,
    seqno: u32,
    valid_until: u32,
    messages: &[OutgoingTransfer],
) -> Result<String> {
    if messages.is_empty() || messages.len() > 4 {
        return Err(TonError::TooManyMessages {
            max: 4,
            actual: messages.len(),
        });
    }

    let (wallet_addr, state_init) = wallet_v4r2_address(&keypair.public_key_bytes(), workchain)?;

    let mut signing = CellBuilder::new();
    signing.store_uint(wallet_v4r2_id(workchain) as u128, 32)?;
    signing.store_uint(valid_until as u128, 32)?;
    signing.store_uint(seqno as u128, 32)?;
    signing.store_uint(0, 8)?; // op = 0 (simple send)

    for msg in messages {
        let internal = build_internal_message(
            &msg.destination,
            msg.amount_nano,
            msg.bounce,
            msg.state_init.clone(),
            msg.payload.clone(),
        )?;
        signing.store_uint(msg.send_mode as u128, 8)?;
        signing.store_ref(internal)?;
    }

    let signing_cell = signing.build();
    let signature = keypair.sign(&signing_cell.hash());

    let mut body = CellBuilder::new();
    body.store_bytes(&signature)?;
    body.store_cell_bits(&signing_cell)?;
    for child in signing_cell.refs() {
        body.store_arc_ref(child.clone())?;
    }

    let ext = build_external_in_message(
        &wallet_addr,
        if seqno == 0 { Some(state_init) } else { None },
        body.build(),
    )?;

    cell_to_boc_base64(&ext)
}
