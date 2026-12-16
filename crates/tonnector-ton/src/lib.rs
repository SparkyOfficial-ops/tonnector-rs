//! Rust TON primitives for `tonnector-rs`:
//! - TON Address parsing and formatting (raw + bounceable/non-bounceable CRC16-CCITT)
//! - Bit-level Cell builder, slice reader, representation hash, and Bag of Cells (BoC) codec
//! - Wallet v4r2 and Wallet W5 (`v5r1`) StateInit and external transfer signing
//! - Transaction payload decoder (Text Comment, TEP-74 Jetton Transfer/Burn, TEP-62 NFT Transfer, STON.fi/DeDust swaps)

pub mod address;
pub mod boc;
pub mod cell;
pub mod error;

pub use address::{crc16_ccitt, format_nano_to_ton, AddressFormats, TonAddress};
pub use boc::{cell_from_boc, cell_from_boc_base64, cell_to_boc, cell_to_boc_base64, cells_from_boc, cells_to_boc};
pub use cell::{Cell, CellBuilder, CellSlice, CellTreeNode, MAX_CELL_BITS, MAX_CELL_REFS};
pub use error::{Result, TonError};
