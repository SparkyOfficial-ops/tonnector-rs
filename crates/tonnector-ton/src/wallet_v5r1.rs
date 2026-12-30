use std::sync::OnceLock;

use tonnector_crypto::{from_hex, WalletKeypair};

use crate::{
    build_external_in_message, build_internal_message, build_state_init, cell_from_boc,
    cell_to_boc_base64, Cell, CellBuilder, OutgoingTransfer, Result, TonAddress, TonError,
};

/// Official TON Wallet W5 (`v5r1`) code BoC (hex).
pub const WALLET_V5R1_CODE_BOC_HEX: &str = "b5ee9c7241021401000281000114ff00f4a413f4bcf2c80b01020120020d020148030402dcd020d749c120915b8f6320d70b1f2082106578746ebd21821073696e74bdb0925f03e082106578746eba8eb48020d72101d074d721fa4030fa44f828fa443058bd915be0ed44d0810141d721f4058307f40e6fa1319130e18040d721707fdb3ce03120d749810280b99130e070e2100f020120050c020120060902016e07080019adce76a2684020eb90eb85ffc00019af1df6a2684010eb90eb858fc00201480a0b0017b325fb51341c75c875c2c7e00011b262fb513435c280200019be5f0f6a2684080a0eb90fa02c0102f20e011e20d70b1f82107369676ebaf2e08a7f0f01e68ef0eda2edfb218308d722028308d723208020d721d31fd31fd31fed44d0d200d31f20d31fd3ffd70a000af90140ccf9109a28945f0adb31e1f2c087df02b35007b0f2d0845125baf2e0855036baf2e086f823bbf2d0882292f800de01a47fc8ca00cb1f01cf16c9ed542092f80fde70db3cd81003f6eda2edfb02f404216e926c218e4c0221d73930709421c700b38e2d01d72820761e436c20d749c008f2e09320d74ac002f2e09320d71d06c712c2005230b0f2d089d74cd7393001a4e86c128407bbf2e093d74ac000f2e093ed55e2d20001c000915be0ebd72c08142091709601d72c081c12e25210b1e30f20d74a111213009601fa4001fa44f828fa443058baf2e091ed44d0810141d718f405049d7fc8ca0040048307f453f2e08b8e14038307f45bf2e08c22d70a00216e01b3b0f2d090e2c85003cf1612f400c9ed54007230d72c08248e2d21f2e092d200ed44d0d2005113baf2d08f54503091319c01810140d721d70a00f2e08ee2c8ca0058cf16c9ed5493f2c08de20010935bdb31e1d74cd0b4d6c35e";

const W5_OPCODE_SIGN_EXTERNAL: u32 = 0x7369_676e;
const ACTION_SEND_MSG_TAG: u32 = 0x0ec3_c86d;

/// Return the parsed official Wallet W5 (`v5r1`) code [`Cell`].
pub fn wallet_v5r1_code() -> &'static Cell {
    static CODE: OnceLock<Cell> = OnceLock::new();
    CODE.get_or_init(|| {
        // korsai-ignore[panic-reachable-from-pub]: parses compile-time constant embedded Wallet W5 code hex
        let bytes = from_hex(WALLET_V5R1_CODE_BOC_HEX).expect("valid v5r1 hex");
        // korsai-ignore[panic-reachable-from-pub]: parses compile-time constant embedded Wallet W5 code BoC
        cell_from_boc(&bytes).expect("embedded Wallet W5 (v5r1) code BoC must be valid")
    })
}

/// Compute the W5 (`v5r1`) `wallet_id` for a given network global ID (`-239` / `-3`),
/// workchain (`0`), and subwallet number (`0..=0x7FFF`).
pub fn wallet_v5r1_id(network_global_id: i32, workchain: i32, subwallet: u16) -> u32 {
    let mut context: u32 = 1u32 << 31; // client context flag
    context |= ((workchain as u32) & 0xff) << 23;
    context |= u32::from(subwallet & 0x7fff);
    (network_global_id as u32) ^ context
}

/// Build the Wallet W5 (`v5r1`) `StateInit` cell.
pub fn wallet_v5r1_state_init(
    public_key: &[u8; 32],
    network_global_id: i32,
    workchain: i32,
) -> Result<Cell> {
    let wallet_id = wallet_v5r1_id(network_global_id, workchain, 0);
    let mut data = CellBuilder::new();
    data.store_bit(true)?; // is_signature_allowed = 1
    data.store_uint(0, 32)?; // seqno = 0
    data.store_uint(wallet_id as u128, 32)?;
    data.store_bytes(public_key)?;
    data.store_bit(false)?; // empty extensions dictionary
    build_state_init(wallet_v5r1_code().clone(), data.build())
}

/// Compute the deterministic Wallet W5 (`v5r1`) [`TonAddress`] and `StateInit` cell.
pub fn wallet_v5r1_address(
    public_key: &[u8; 32],
    network_global_id: i32,
    workchain: i32,
) -> Result<(TonAddress, Cell)> {
    let init = wallet_v5r1_state_init(public_key, network_global_id, workchain)?;
    let addr = TonAddress::new(workchain, init.hash());
    Ok((addr, init))
}

/// Build and sign a Wallet W5 (`v5r1`) external-in transfer BoC (up to 255 outgoing messages).
pub fn sign_v5r1_transfer(
    keypair: &WalletKeypair,
    network_global_id: i32,
    workchain: i32,
    seqno: u32,
    valid_until: u32,
    messages: &[OutgoingTransfer],
) -> Result<String> {
    if messages.is_empty() || messages.len() > 255 {
        return Err(TonError::TooManyMessages {
            max: 255,
            actual: messages.len(),
        });
    }

    let (wallet_addr, state_init) =
        wallet_v5r1_address(&keypair.public_key_bytes(), network_global_id, workchain)?;
    let wallet_id = wallet_v5r1_id(network_global_id, workchain, 0);

    // Construct chained TVM OutList
    let mut out_list = Cell::empty();
    for msg in messages {
        let internal = build_internal_message(
            &msg.destination,
            msg.amount_nano,
            msg.bounce,
            msg.state_init.clone(),
            msg.payload.clone(),
        )?;
        let mode = msg.send_mode | 2; // W5 requires ignore_errors bit for external transfers
        let mut node = CellBuilder::new();
        node.store_ref(out_list)?;
        node.store_uint(ACTION_SEND_MSG_TAG as u128, 32)?;
        node.store_uint(mode as u128, 8)?;
        node.store_ref(internal)?;
        out_list = node.build();
    }

    let mut signing = CellBuilder::new();
    signing.store_uint(W5_OPCODE_SIGN_EXTERNAL as u128, 32)?;
    signing.store_uint(wallet_id as u128, 32)?;
    signing.store_uint(valid_until as u128, 32)?;
    signing.store_uint(seqno as u128, 32)?;
    signing.store_bit(true)?; // has out actions
    signing.store_ref(out_list)?;
    signing.store_bit(false)?; // no extended actions

    let signing_cell = signing.build();
    let signature = keypair.sign(&signing_cell.hash());

    // W5 appends signature AFTER the signing payload bits
    let mut body = CellBuilder::new();
    body.store_cell_bits(&signing_cell)?;
    body.store_bytes(&signature)?;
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
