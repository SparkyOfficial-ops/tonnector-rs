use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tonnector_crypto::{sha256, to_hex};

use crate::{Result, TonError};

/// Maximum data bits in a single TVM cell.
pub const MAX_CELL_BITS: usize = 1023;
/// Maximum child references in a single TVM cell.
pub const MAX_CELL_REFS: usize = 4;

/// Immutable TVM Cell storing up to 1023 bits and up to 4 child cell references.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cell {
    /// MSB-first packed bit storage (trailing unused bits in last byte are zeroed).
    data: Vec<u8>,
    bit_len: usize,
    refs: Vec<Arc<Cell>>,
    exotic: bool,
}

impl Cell {
    /// Create an empty cell (0 bits, 0 refs).
    pub fn empty() -> Self {
        Self {
            data: Vec::new(),
            bit_len: 0,
            refs: Vec::new(),
            exotic: false,
        }
    }

    /// Construct a cell from raw MSB-first bytes, exact bit length, child references, and exotic flag.
    pub fn new(
        mut data: Vec<u8>,
        bit_len: usize,
        refs: Vec<Arc<Cell>>,
        exotic: bool,
    ) -> Result<Self> {
        if bit_len > MAX_CELL_BITS {
            return Err(TonError::CellBitOverflow {
                attempted: bit_len,
                remaining: MAX_CELL_BITS,
            });
        }
        if refs.len() > MAX_CELL_REFS {
            return Err(TonError::CellRefOverflow);
        }
        let byte_len = bit_len.div_ceil(8);
        data.resize(byte_len, 0);
        if !bit_len.is_multiple_of(8) {
            let mask = 0xffu8 << (8 - (bit_len % 8));
            if let Some(last) = data.last_mut() {
                *last &= mask;
            }
        }
        Ok(Self {
            data,
            bit_len,
            refs,
            exotic,
        })
    }

    /// Raw MSB-first packed bytes (trailing padding bits are zero).
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Number of valid bits stored in this cell (`0..=1023`).
    pub fn bit_len(&self) -> usize {
        self.bit_len
    }

    /// Child cell references (`0..=4`).
    pub fn refs(&self) -> &[Arc<Cell>] {
        &self.refs
    }

    /// Whether this cell is marked as exotic.
    pub fn is_exotic(&self) -> bool {
        self.exotic
    }

    /// Read a single bit at `index` (MSB-first).
    pub fn get_bit(&self, index: usize) -> bool {
        let Some(&byte) = self.data.get(index / 8) else {
            return false;
        };
        let shift = 7 - (index % 8);
        ((byte >> shift) & 1) != 0
    }

    /// Return the augmented byte payload used by TVM hashing and BoC serialization.
    ///
    /// If `bit_len` is not a multiple of 8, sets the completion tag bit `1` immediately
    /// after the last data bit and zeros the remaining bits in the final byte.
    pub fn augmented_bytes(&self) -> Vec<u8> {
        if self.bit_len == 0 {
            return Vec::new();
        }
        let mut out = self.data.clone();
        let rem = self.bit_len % 8;
        if rem != 0 {
            if let Some(last) = out.last_mut() {
                let mask = 0xffu8 << (8 - rem);
                *last = (*last & mask) | (1u8 << (7 - rem));
            }
        }
        out
    }

    /// Descriptor byte `d1 = refs_count + 8 * exotic + 32 * level`.
    pub fn descriptor_d1(&self) -> u8 {
        let mut d1 = self.refs.len() as u8;
        if self.exotic {
            d1 |= 0x08;
        }
        d1
    }

    /// Descriptor byte `d2 = floor(bit_len / 8) + ceil(bit_len / 8)`.
    pub fn descriptor_d2(&self) -> u8 {
        ((self.bit_len / 8) + self.bit_len.div_ceil(8)) as u8
    }

    /// Recursive depth of this cell (`0` for leaf cells).
    pub fn depth(&self) -> u16 {
        self.refs
            .iter()
            .map(|r| r.depth().saturating_add(1))
            .max()
            .unwrap_or(0)
    }

    /// TVM SHA-256 representation hash of this cell.
    pub fn hash(&self) -> [u8; 32] {
        let aug = self.augmented_bytes();
        let mut repr = Vec::with_capacity(2 + aug.len() + self.refs.len() * 34);
        repr.push(self.descriptor_d1());
        repr.push(self.descriptor_d2());
        repr.extend_from_slice(&aug);
        for child in &self.refs {
            repr.extend_from_slice(&child.depth().to_be_bytes());
        }
        for child in &self.refs {
            repr.extend_from_slice(&child.hash());
        }
        sha256(&repr)
    }

    /// Lowercase hex representation of the cell hash.
    pub fn hash_hex(&self) -> String {
        to_hex(&self.hash())
    }

    /// Begin parsing this cell as a [`CellSlice`].
    pub fn begin_parse(&self) -> CellSlice<'_> {
        CellSlice {
            cell: self,
            bit_offset: 0,
            ref_offset: 0,
        }
    }

    /// Produce a readable recursive tree summary (for Transaction Inspector).
    pub fn to_tree_node(&self, max_depth: usize) -> CellTreeNode {
        let children = if max_depth == 0 {
            Vec::new()
        } else {
            self.refs
                .iter()
                .map(|r| r.to_tree_node(max_depth - 1))
                .collect()
        };
        CellTreeNode {
            bits: self.bit_len,
            hex: to_hex(&self.data),
            refs_count: self.refs.len(),
            hash: self.hash_hex(),
            refs: children,
        }
    }
}

/// JSON-serializable cell tree node shown by Transaction Inspector for unknown opcodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellTreeNode {
    pub bits: usize,
    pub hex: String,
    pub refs_count: usize,
    pub hash: String,
    pub refs: Vec<CellTreeNode>,
}

/// Mutable builder for constructing TVM [`Cell`] instances bit-by-bit.
#[derive(Debug, Clone, Default)]
pub struct CellBuilder {
    data: Vec<u8>,
    bit_len: usize,
    refs: Vec<Arc<Cell>>,
}

impl CellBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bit_len(&self) -> usize {
        self.bit_len
    }

    pub fn remaining_bits(&self) -> usize {
        MAX_CELL_BITS - self.bit_len
    }

    pub fn remaining_refs(&self) -> usize {
        MAX_CELL_REFS - self.refs.len()
    }

    /// Append a single bit.
    pub fn store_bit(&mut self, bit: bool) -> Result<&mut Self> {
        if self.bit_len >= MAX_CELL_BITS {
            return Err(TonError::CellBitOverflow {
                attempted: 1,
                remaining: 0,
            });
        }
        let byte_idx = self.bit_len / 8;
        let bit_pos = 7 - (self.bit_len % 8);
        if byte_idx == self.data.len() {
            self.data.push(0);
        }
        if bit {
            if let Some(slot) = self.data.get_mut(byte_idx) {
                *slot |= 1u8 << bit_pos;
            }
        }
        self.bit_len += 1;
        Ok(self)
    }

    /// Append the lowest `bits` bits of `value` in big-endian (MSB-first) order.
    pub fn store_uint(&mut self, value: u128, bits: usize) -> Result<&mut Self> {
        if bits > self.remaining_bits() {
            return Err(TonError::CellBitOverflow {
                attempted: bits,
                remaining: self.remaining_bits(),
            });
        }
        for i in (0..bits).rev() {
            let bit = if i >= 128 {
                false
            } else {
                ((value >> i) & 1) != 0
            };
            self.store_bit(bit)?;
        }
        Ok(self)
    }

    /// Append a signed two's-complement integer of `bits` bits (MSB-first).
    pub fn store_int(&mut self, value: i64, bits: usize) -> Result<&mut Self> {
        let uval = value as u64 as u128;
        self.store_uint(uval, bits)
    }

    /// Append raw bytes (8 bits per byte).
    pub fn store_bytes(&mut self, bytes: &[u8]) -> Result<&mut Self> {
        let needed = bytes.len() * 8;
        if needed > self.remaining_bits() {
            return Err(TonError::CellBitOverflow {
                attempted: needed,
                remaining: self.remaining_bits(),
            });
        }
        if self.bit_len.is_multiple_of(8) {
            self.data.extend_from_slice(bytes);
            self.bit_len += needed;
            return Ok(self);
        }
        for &b in bytes {
            self.store_uint(b as u128, 8)?;
        }
        Ok(self)
    }

    /// Append all bits (and optionally refs) from an existing cell's bit content.
    pub fn store_cell_bits(&mut self, cell: &Cell) -> Result<&mut Self> {
        if cell.bit_len > self.remaining_bits() {
            return Err(TonError::CellBitOverflow {
                attempted: cell.bit_len,
                remaining: self.remaining_bits(),
            });
        }
        for i in 0..cell.bit_len {
            self.store_bit(cell.get_bit(i))?;
        }
        Ok(self)
    }

    /// Append a child cell reference.
    pub fn store_ref(&mut self, cell: Cell) -> Result<&mut Self> {
        self.store_arc_ref(Arc::new(cell))
    }

    /// Append an `Arc<Cell>` reference.
    pub fn store_arc_ref(&mut self, cell: Arc<Cell>) -> Result<&mut Self> {
        if self.refs.len() >= MAX_CELL_REFS {
            return Err(TonError::CellRefOverflow);
        }
        self.refs.push(cell);
        Ok(self)
    }

    /// Finalize into an immutable [`Cell`].
    pub fn build(self) -> Cell {
        Cell {
            data: self.data,
            bit_len: self.bit_len,
            refs: self.refs,
            exotic: false,
        }
    }
}

/// Cursor for sequentially reading bits and child references from a [`Cell`].
#[derive(Debug, Clone)]
pub struct CellSlice<'a> {
    cell: &'a Cell,
    bit_offset: usize,
    ref_offset: usize,
}

impl<'a> CellSlice<'a> {
    pub fn remaining_bits(&self) -> usize {
        self.cell.bit_len.saturating_sub(self.bit_offset)
    }

    pub fn remaining_refs(&self) -> usize {
        self.cell.refs.len().saturating_sub(self.ref_offset)
    }

    pub fn is_empty(&self) -> bool {
        self.remaining_bits() == 0 && self.remaining_refs() == 0
    }

    pub fn load_bit(&mut self) -> Result<bool> {
        if self.remaining_bits() < 1 {
            return Err(TonError::SliceBitUnderflow {
                needed: 1,
                remaining: 0,
            });
        }
        let bit = self.cell.get_bit(self.bit_offset);
        self.bit_offset += 1;
        Ok(bit)
    }

    pub fn load_uint(&mut self, bits: usize) -> Result<u128> {
        if bits > self.remaining_bits() {
            return Err(TonError::SliceBitUnderflow {
                needed: bits,
                remaining: self.remaining_bits(),
            });
        }
        let mut acc = 0u128;
        for _ in 0..bits {
            acc = (acc << 1) | u128::from(self.load_bit()?);
        }
        Ok(acc)
    }

    pub fn load_u32(&mut self) -> Result<u32> {
        Ok(self.load_uint(32)? as u32)
    }

    pub fn load_u64(&mut self) -> Result<u64> {
        Ok(self.load_uint(64)? as u64)
    }

    pub fn load_int(&mut self, bits: usize) -> Result<i64> {
        let raw = self.load_uint(bits)? as u64;
        if bits == 0 || bits >= 64 {
            return Ok(raw as i64);
        }
        let sign_bit = 1u64 << (bits - 1);
        if (raw & sign_bit) != 0 {
            let mask = !((1u64 << bits) - 1);
            Ok((raw | mask) as i64)
        } else {
            Ok(raw as i64)
        }
    }

    pub fn load_bytes(&mut self, byte_len: usize) -> Result<Vec<u8>> {
        let needed = byte_len * 8;
        if needed > self.remaining_bits() {
            return Err(TonError::SliceBitUnderflow {
                needed,
                remaining: self.remaining_bits(),
            });
        }
        let mut out = Vec::with_capacity(byte_len);
        for _ in 0..byte_len {
            out.push(self.load_uint(8)? as u8);
        }
        Ok(out)
    }

    pub fn load_ref(&mut self) -> Result<&'a Arc<Cell>> {
        if self.ref_offset >= self.cell.refs.len() {
            return Err(TonError::SliceRefUnderflow);
        }
        let r = &self.cell.refs[self.ref_offset];
        self.ref_offset += 1;
        Ok(r)
    }

    /// Read all remaining whole bytes in this slice, following snake-format child refs.
    pub fn load_snake_bytes(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let whole = self.remaining_bits() / 8;
        if whole > 0 {
            out.extend_from_slice(&self.load_bytes(whole)?);
        }
        if self.remaining_refs() > 0 {
            let mut current = self.load_ref()?.clone();
            loop {
                let mut sub = current.begin_parse();
                let n = sub.remaining_bits() / 8;
                if n > 0 {
                    out.extend_from_slice(&sub.load_bytes(n)?);
                }
                if sub.remaining_refs() > 0 {
                    current = sub.load_ref()?.clone();
                } else {
                    break;
                }
            }
        }
        Ok(out)
    }
}
