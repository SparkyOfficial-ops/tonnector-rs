//! Rust TON primitives for `tonnector-rs`:
//! - TON Address parsing and formatting (raw + bounceable/non-bounceable CRC16-CCITT)
//! - Bit-level Cell builder, slice reader, representation hash, and Bag of Cells (BoC) codec
//! - TL-B codecs for Coins, MsgAddress, StateInit, Internal/External Messages, and SnakeData
//! - Wallet v4r2 and Wallet W5 (`v5r1`) StateInit and external transfer signing
//! - Transaction payload decoder (Text Comment, TEP-74 Jetton Transfer/Burn, TEP-62 NFT Transfer, STON.fi/DeDust swaps)

pub mod address;
pub mod boc;
pub mod cell;
pub mod decoder;
pub mod error;
pub mod tlb;
pub mod wallet_v4r2;
pub mod wallet_v5r1;

pub use address::{crc16_ccitt, format_nano_to_ton, AddressFormats, TonAddress};
pub use boc::{
    cell_from_boc, cell_from_boc_base64, cell_to_boc, cell_to_boc_base64, cells_from_boc,
    cells_to_boc, BocChecksum,
};
pub use cell::{Cell, CellBuilder, CellSlice, CellTreeNode, MAX_CELL_BITS, MAX_CELL_REFS};
pub use decoder::{
    build_jetton_transfer_cell, build_nft_transfer_cell, build_text_comment_cell,
    decode_payload_boc, decode_payload_cell, DecodedPayload, OP_DEDUST_SWAP_JETTON,
    OP_DEDUST_SWAP_NATIVE, OP_JETTON_BURN, OP_JETTON_TRANSFER, OP_NFT_TRANSFER, OP_STONFI_SWAP_V1,
    OP_STONFI_SWAP_V2, OP_TEXT_COMMENT,
};
pub use error::{Result, TonError};
pub use tlb::{
    build_external_in_message, build_internal_message, build_sign_data_cell, build_snake_cell,
    build_state_init, encode_dns_wire, load_coins, load_msg_address, store_addr_none,
    store_addr_std, store_coins, store_maybe_addr,
};
pub use wallet_v4r2::{
    sign_v4r2_transfer, wallet_v4r2_address, wallet_v4r2_code, wallet_v4r2_id,
    wallet_v4r2_state_init, OutgoingTransfer, DEFAULT_V4R2_WALLET_ID, WALLET_V4R2_CODE_BOC_BASE64,
};
pub use wallet_v5r1::{
    sign_v5r1_transfer, wallet_v5r1_address, wallet_v5r1_code, wallet_v5r1_id,
    wallet_v5r1_state_init, WALLET_V5R1_CODE_BOC_HEX,
};
