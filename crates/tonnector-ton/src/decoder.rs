use serde::{Deserialize, Serialize};

use crate::{cell_from_boc_base64, build_snake_cell, Cell, CellBuilder, CellTreeNode, Result};

/// Well-known TON internal message opcodes.
pub const OP_TEXT_COMMENT: u32 = 0x0000_0000;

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
pub fn decode_payload_cell(cell: &Cell, _testnet: bool) -> DecodedPayload {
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

    if opcode == OP_TEXT_COMMENT {
        if let Ok(bytes) = slice.load_snake_bytes() {
            if let Ok(text) = String::from_utf8(bytes) {
                return DecodedPayload::TextComment { text };
            }
        }
    }

    DecodedPayload::Unknown {
        opcode: Some(format!("0x{opcode:08x}")),
        bits: cell.bit_len(),
        refs_count: cell.refs().len(),
        tree: cell.to_tree_node(4),
    }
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
