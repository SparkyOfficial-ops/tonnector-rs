use serde::{Deserialize, Serialize};

use crate::{
    build_snake_cell, cell_from_boc_base64, load_coins, load_msg_address, store_addr_std,
    store_coins, store_maybe_addr, AddressFormats, Cell, CellBuilder, CellSlice, CellTreeNode,
    Result, TonAddress,
};

/// Well-known TON internal message opcodes.
pub const OP_TEXT_COMMENT: u32 = 0x0000_0000;
/// TEP-74 Jetton Transfer opcode (`transfer#0f8a7ea5`).
pub const OP_JETTON_TRANSFER: u32 = 0x0f8a_7ea5;
/// TEP-74 Jetton Burn opcode (`burn#595f07bc`).
pub const OP_JETTON_BURN: u32 = 0x595f_07bc;
/// TEP-62 NFT Transfer opcode (`transfer#5fcc3d14`).
pub const OP_NFT_TRANSFER: u32 = 0x5fcc_3d14;
/// STON.fi v1 router swap opcode.
pub const OP_STONFI_SWAP_V1: u32 = 0x2593_8561;
/// STON.fi v2 router swap opcode.
pub const OP_STONFI_SWAP_V2: u32 = 0x6664_de2a;
/// DeDust native TON swap opcode.
pub const OP_DEDUST_SWAP_NATIVE: u32 = 0xea06_185d;
/// DeDust jetton swap forward payload opcode.
pub const OP_DEDUST_SWAP_JETTON: u32 = 0xe3a0_d482;

/// Readable representation of a decoded TON message payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecodedPayload {
    Empty,
    #[serde(rename_all = "camelCase")]
    TextComment {
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    JettonTransfer {
        query_id: u64,
        amount: String,
        destination: Option<AddressFormats>,
        response_destination: Option<AddressFormats>,
        has_custom_payload: bool,
        forward_ton_amount: String,
        forward_payload: Option<Box<DecodedPayload>>,
    },
    #[serde(rename_all = "camelCase")]
    JettonBurn {
        query_id: u64,
        amount: String,
        response_destination: Option<AddressFormats>,
        has_custom_payload: bool,
    },
    #[serde(rename_all = "camelCase")]
    NftTransfer {
        query_id: u64,
        new_owner: Option<AddressFormats>,
        response_destination: Option<AddressFormats>,
        has_custom_payload: bool,
        forward_amount: String,
        forward_payload: Option<Box<DecodedPayload>>,
    },
    #[serde(rename_all = "camelCase")]
    StonfiSwap {
        version: String,
        opcode: String,
        token_wallet: Option<AddressFormats>,
        min_out: Option<String>,
        to_address: Option<AddressFormats>,
        has_referral: bool,
    },
    #[serde(rename_all = "camelCase")]
    DedustSwap {
        variant: String,
        opcode: String,
        query_id: Option<u64>,
        amount: Option<String>,
        pool_address: Option<AddressFormats>,
        limit: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Unknown {
        opcode: Option<String>,
        bits: usize,
        refs_count: usize,
        tree: CellTreeNode,
    },
    #[serde(rename_all = "camelCase")]
    InvalidBoc {
        error: String,
    },
}

/// Decode an optional base64 BoC payload string into a [`DecodedPayload`].
pub fn decode_payload_boc(payload_b64: Option<&str>, testnet: bool) -> DecodedPayload {
    let Some(raw) = payload_b64.map(str::trim).filter(|s| !s.is_empty()) else {
        return DecodedPayload::Empty;
    };
    match cell_from_boc_base64(raw) {
        Ok(cell) => decode_payload_cell(&cell, testnet),
        Err(err) => DecodedPayload::InvalidBoc {
            error: err.to_string(),
        },
    }
}

/// Decode a parsed TVM [`Cell`] payload into a readable [`DecodedPayload`].
pub fn decode_payload_cell(cell: &Cell, testnet: bool) -> DecodedPayload {
    decode_payload_cell_depth(cell, testnet, 0)
}

fn decode_payload_cell_depth(cell: &Cell, testnet: bool, depth: usize) -> DecodedPayload {
    if cell.bit_len() == 0 && cell.refs().is_empty() {
        return DecodedPayload::Empty;
    }

    let mut slice = cell.begin_parse();
    if slice.remaining_bits() < 32 {
        return DecodedPayload::Unknown {
            opcode: None,
            bits: cell.bit_len(),
            refs_count: cell.refs().len(),
            tree: cell.to_tree_node(4),
        };
    }

    let opcode = match slice.load_u32() {
        Ok(op) => op,
        Err(_) => {
            return DecodedPayload::Unknown {
                opcode: None,
                bits: cell.bit_len(),
                refs_count: cell.refs().len(),
                tree: cell.to_tree_node(4),
            };
        }
    };

    match opcode {
        OP_TEXT_COMMENT => {
            if let Ok(bytes) = slice.load_snake_bytes() {
                // korsai-ignore[silent-error]: non-UTF-8 0x00000000 payloads intentionally fall back to Unknown
                if let Ok(text) = String::from_utf8(bytes) {
                    return DecodedPayload::TextComment { text };
                }
            }
        }
        OP_JETTON_TRANSFER => {
            if let Ok(decoded) = decode_jetton_transfer(&mut slice, testnet, depth) {
                return decoded;
            }
        }
        OP_JETTON_BURN => {
            if let Ok(decoded) = decode_jetton_burn(&mut slice, testnet) {
                return decoded;
            }
        }
        OP_NFT_TRANSFER => {
            if let Ok(decoded) = decode_nft_transfer(&mut slice, testnet, depth) {
                return decoded;
            }
        }
        OP_STONFI_SWAP_V1 | OP_STONFI_SWAP_V2 => {
            return decode_stonfi_swap(opcode, &mut slice, testnet);
        }
        OP_DEDUST_SWAP_NATIVE | OP_DEDUST_SWAP_JETTON => {
            return decode_dedust_swap(opcode, &mut slice, testnet);
        }
        _ => {}
    }

    DecodedPayload::Unknown {
        opcode: Some(format!("0x{opcode:08x}")),
        bits: cell.bit_len(),
        refs_count: cell.refs().len(),
        tree: cell.to_tree_node(4),
    }
}

fn decode_either_forward_payload(
    slice: &mut CellSlice<'_>,
    testnet: bool,
    depth: usize,
) -> Result<Option<Box<DecodedPayload>>> {
    if slice.remaining_bits() == 0 || depth >= 4 {
        return Ok(None);
    }
    let is_ref = slice.load_bit()?;
    if is_ref {
        if slice.remaining_refs() > 0 {
            let fwd_cell = slice.load_ref()?;
            Ok(Some(Box::new(decode_payload_cell_depth(
                fwd_cell,
                testnet,
                depth + 1,
            ))))
        } else {
            Ok(None)
        }
    } else if slice.remaining_bits() > 0 {
        let inline = slice_remainder_to_cell(slice)?;
        Ok(Some(Box::new(decode_payload_cell_depth(
            &inline,
            testnet,
            depth + 1,
        ))))
    } else {
        Ok(None)
    }
}

fn decode_jetton_transfer(
    slice: &mut CellSlice<'_>,
    testnet: bool,
    depth: usize,
) -> Result<DecodedPayload> {
    let query_id = slice.load_u64()?;
    let amount = load_coins(slice)?;
    let destination = load_msg_address(slice)?.map(|a| a.formats(testnet));
    let response_destination = load_msg_address(slice)?.map(|a| a.formats(testnet));
    let has_custom_payload = slice.load_bit()?;
    if has_custom_payload && slice.remaining_refs() > 0 {
        let _ = slice.load_ref()?;
    }
    let forward_ton_amount = load_coins(slice)?;
    let forward_payload = decode_either_forward_payload(slice, testnet, depth)?;

    Ok(DecodedPayload::JettonTransfer {
        query_id,
        amount: amount.to_string(),
        destination,
        response_destination,
        has_custom_payload,
        forward_ton_amount: forward_ton_amount.to_string(),
        forward_payload,
    })
}

fn decode_jetton_burn(slice: &mut CellSlice<'_>, testnet: bool) -> Result<DecodedPayload> {
    let query_id = slice.load_u64()?;
    let amount = load_coins(slice)?;
    let response_destination = load_msg_address(slice)?.map(|a| a.formats(testnet));
    let has_custom_payload = if slice.remaining_bits() > 0 {
        slice.load_bit()?
    } else {
        false
    };
    Ok(DecodedPayload::JettonBurn {
        query_id,
        amount: amount.to_string(),
        response_destination,
        has_custom_payload,
    })
}

fn decode_nft_transfer(
    slice: &mut CellSlice<'_>,
    testnet: bool,
    depth: usize,
) -> Result<DecodedPayload> {
    let query_id = slice.load_u64()?;
    let new_owner = load_msg_address(slice)?.map(|a| a.formats(testnet));
    let response_destination = load_msg_address(slice)?.map(|a| a.formats(testnet));
    let has_custom_payload = slice.load_bit()?;
    if has_custom_payload && slice.remaining_refs() > 0 {
        let _ = slice.load_ref()?;
    }
    let forward_amount = load_coins(slice)?;
    let forward_payload = decode_either_forward_payload(slice, testnet, depth)?;

    Ok(DecodedPayload::NftTransfer {
        query_id,
        new_owner,
        response_destination,
        has_custom_payload,
        forward_amount: forward_amount.to_string(),
        forward_payload,
    })
}

fn decode_stonfi_swap(opcode: u32, slice: &mut CellSlice<'_>, testnet: bool) -> DecodedPayload {
    let version = if opcode == OP_STONFI_SWAP_V1 {
        "v1"
    } else {
        "v2"
    }
    .to_string();
    let token_wallet = load_msg_address(slice)
        .ok()
        .flatten()
        .map(|a| a.formats(testnet));
    let min_out = load_coins(slice).ok().map(|v| v.to_string());
    let to_address = load_msg_address(slice)
        .ok()
        .flatten()
        .map(|a| a.formats(testnet));
    // korsai-ignore[silent-error]: referral flag bit is optional in truncated STON.fi swap payloads
    let has_referral = slice.load_bit().unwrap_or(false);

    DecodedPayload::StonfiSwap {
        version,
        opcode: format!("0x{opcode:08x}"),
        token_wallet,
        min_out,
        to_address,
        has_referral,
    }
}

fn decode_dedust_swap(opcode: u32, slice: &mut CellSlice<'_>, testnet: bool) -> DecodedPayload {
    if opcode == OP_DEDUST_SWAP_NATIVE {
        let query_id = slice.load_u64().ok();
        let amount = load_coins(slice).ok().map(|v| v.to_string());
        let pool_address = load_msg_address(slice)
            .ok()
            .flatten()
            .map(|a| a.formats(testnet));
        let _kind = slice.load_bit().ok();
        let limit = load_coins(slice).ok().map(|v| v.to_string());
        DecodedPayload::DedustSwap {
            variant: "native".to_string(),
            opcode: format!("0x{opcode:08x}"),
            query_id,
            amount,
            pool_address,
            limit,
        }
    } else {
        let pool_address = load_msg_address(slice)
            .ok()
            .flatten()
            .map(|a| a.formats(testnet));
        let _kind = slice.load_bit().ok();
        let limit = load_coins(slice).ok().map(|v| v.to_string());
        DecodedPayload::DedustSwap {
            variant: "jetton".to_string(),
            opcode: format!("0x{opcode:08x}"),
            query_id: None,
            amount: None,
            pool_address,
            limit,
        }
    }
}

pub(crate) fn slice_remainder_to_cell(slice: &mut CellSlice<'_>) -> Result<Cell> {
    let mut b = CellBuilder::new();
    while slice.remaining_bits() > 0 {
        b.store_bit(slice.load_bit()?)?;
    }
    while slice.remaining_refs() > 0 {
        b.store_arc_ref(slice.load_ref()?.clone())?;
    }
    Ok(b.build())
}

/// Build a standard `0x00000000` UTF-8 text comment payload [`Cell`].
pub fn build_text_comment_cell(comment: &str) -> Result<Cell> {
    let bytes = comment.as_bytes();
    let mut b = CellBuilder::new();
    b.store_uint(OP_TEXT_COMMENT as u128, 32)?;
    let inline = bytes.len().min(123);
    b.store_bytes(&bytes[..inline])?;
    if inline < bytes.len() {
        let rest = build_snake_cell(&bytes[inline..])?;
        b.store_ref(rest)?;
    }
    Ok(b.build())
}

fn store_transfer_tail(
    b: &mut CellBuilder,
    destination: &TonAddress,
    response_destination: Option<&TonAddress>,
    forward_ton_amount: u128,
    forward_payload: Option<Cell>,
) -> Result<()> {
    store_addr_std(b, destination)?;
    store_maybe_addr(b, response_destination)?;
    b.store_bit(false)?; // custom_payload = nothing
    store_coins(b, forward_ton_amount)?;
    match forward_payload {
        Some(fwd) => {
            b.store_bit(true)?;
            b.store_ref(fwd)?;
        }
        None => {
            b.store_bit(false)?;
        }
    }
    Ok(())
}

/// Build a TEP-74 Jetton Transfer (`0x0f8a7ea5`) payload [`Cell`].
pub fn build_jetton_transfer_cell(
    query_id: u64,
    amount: u128,
    destination: &TonAddress,
    response_destination: Option<&TonAddress>,
    forward_ton_amount: u128,
    forward_payload: Option<Cell>,
) -> Result<Cell> {
    let mut b = CellBuilder::new();
    b.store_uint(OP_JETTON_TRANSFER as u128, 32)?;
    b.store_uint(query_id as u128, 64)?;
    store_coins(&mut b, amount)?;
    store_transfer_tail(
        &mut b,
        destination,
        response_destination,
        forward_ton_amount,
        forward_payload,
    )?;
    Ok(b.build())
}

/// Build a TEP-62 NFT Transfer (`0x5fcc3d14`) payload [`Cell`].
pub fn build_nft_transfer_cell(
    query_id: u64,
    new_owner: &TonAddress,
    response_destination: Option<&TonAddress>,
    forward_amount: u128,
    forward_payload: Option<Cell>,
) -> Result<Cell> {
    let mut b = CellBuilder::new();
    b.store_uint(OP_NFT_TRANSFER as u128, 32)?;
    b.store_uint(query_id as u128, 64)?;
    store_transfer_tail(
        &mut b,
        new_owner,
        response_destination,
        forward_amount,
        forward_payload,
    )?;
    Ok(b.build())
}
