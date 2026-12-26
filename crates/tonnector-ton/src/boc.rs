use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crc::{Crc, CRC_32_ISCSI};
use tonnector_crypto::{from_base64_flexible, to_base64};

use crate::{Cell, Result, TonError};

const BOC_GENERIC_MAGIC: u32 = 0xb5ee_9c72;
const BOC_INDEXED_MAGIC: u32 = 0x68ff_65f3;
const BOC_INDEXED_CRC32C_MAGIC: u32 = 0xacc3_a728;

const CRC32C: Crc<u32> = Crc::<u32>::new(&CRC_32_ISCSI);

/// Serialize a single root [`Cell`] into standard TON Bag of Cells (BoC) bytes.
pub fn cell_to_boc(root: &Cell) -> Result<Vec<u8>> {
    cells_to_boc(&[Arc::new(root.clone())], false)
}

/// Serialize a single root [`Cell`] into a standard Base64 BoC string.
pub fn cell_to_boc_base64(root: &Cell) -> Result<String> {
    Ok(to_base64(&cell_to_boc(root)?))
}

/// Deserialize a BoC byte slice into its root [`Cell`].
pub fn cell_from_boc(bytes: &[u8]) -> Result<Cell> {
    let roots = cells_from_boc(bytes)?;
    roots
        .into_iter()
        .next()
        .map(|arc| (*arc).clone())
        .ok_or_else(|| TonError::InvalidBoc("BoC contains no root cells".into()))
}

/// Deserialize a Base64 (standard or URL-safe) BoC string into its root [`Cell`].
pub fn cell_from_boc_base64(encoded: &str) -> Result<Cell> {
    let bytes = from_base64_flexible(encoded)
        .map_err(|e| TonError::InvalidBoc(format!("base64 decode failed: {e}")))?;
    cell_from_boc(&bytes)
}

/// Serialize one or more root cells into a deduplicated, topologically sorted TON BoC.
pub fn cells_to_boc(roots: &[Arc<Cell>], has_crc32c: bool) -> Result<Vec<u8>> {
    if roots.is_empty() {
        return Err(TonError::InvalidBoc(
            "cannot serialize empty root list".into(),
        ));
    }

    // Topological post-order DFS, then reverse so parents always precede children.
    let mut visited: HashSet<[u8; 32]> = HashSet::new();
    let mut post_order: Vec<([u8; 32], Arc<Cell>)> = Vec::new();

    fn dfs(
        cell: &Arc<Cell>,
        visited: &mut HashSet<[u8; 32]>,
        post_order: &mut Vec<([u8; 32], Arc<Cell>)>,
    ) {
        let h = cell.hash();
        if !visited.insert(h) {
            return;
        }
        for child in cell.refs() {
            dfs(child, visited, post_order);
        }
        post_order.push((h, cell.clone()));
    }

    for root in roots {
        dfs(root, &mut visited, &mut post_order);
    }

    post_order.reverse();
    let mut index_map: HashMap<[u8; 32], usize> = HashMap::with_capacity(post_order.len());
    for (idx, (h, _)) in post_order.iter().enumerate() {
        index_map.insert(*h, idx);
    }

    let cell_count = post_order.len();
    let size_bytes = min_bytes_for_uint(cell_count as u64);

    // Serialize all cells into a temporary buffer to compute `tot_cells_size`.
    let mut cells_buf = Vec::new();
    for (_, cell) in &post_order {
        cells_buf.push(cell.descriptor_d1());
        cells_buf.push(cell.descriptor_d2());
        cells_buf.extend_from_slice(&cell.augmented_bytes());
        for child in cell.refs() {
            let child_idx = *index_map
                .get(&child.hash())
                .ok_or_else(|| TonError::InvalidBoc("missing child index".into()))?;
            write_be_uint(&mut cells_buf, child_idx as u64, size_bytes);
        }
    }

    let tot_cells_size = cells_buf.len() as u64;
    let off_bytes = min_bytes_for_uint(tot_cells_size);

    let mut out = Vec::with_capacity(16 + cells_buf.len());
    out.extend_from_slice(&BOC_GENERIC_MAGIC.to_be_bytes());

    let mut flags = (size_bytes as u8) & 0x07;
    if has_crc32c {
        flags |= 0x40;
    }
    out.push(flags);
    out.push(off_bytes as u8);

    write_be_uint(&mut out, cell_count as u64, size_bytes);
    write_be_uint(&mut out, roots.len() as u64, size_bytes);
    write_be_uint(&mut out, 0, size_bytes); // absent cells = 0
    write_be_uint(&mut out, tot_cells_size, off_bytes);

    for root in roots {
        let idx = *index_map
            .get(&root.hash())
            .ok_or_else(|| TonError::InvalidBoc("missing root index".into()))?;
        write_be_uint(&mut out, idx as u64, size_bytes);
    }

    out.extend_from_slice(&cells_buf);

    if has_crc32c {
        let checksum = CRC32C.checksum(&out);
        out.extend_from_slice(&checksum.to_le_bytes());
    }

    Ok(out)
}

/// Deserialize a TON BoC byte slice into all root cells.
pub fn cells_from_boc(bytes: &[u8]) -> Result<Vec<Arc<Cell>>> {
    if bytes.len() < 5 {
        return Err(TonError::InvalidBoc("BoC too short".into()));
    }

    let magic = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let mut pos = 4usize;

    let (has_idx, has_crc32c, size_bytes) = match magic {
        BOC_GENERIC_MAGIC => {
            let flags = bytes[pos];
            pos += 1;
            let has_idx = (flags & 0x80) != 0;
            let has_crc32c = (flags & 0x40) != 0;
            let size_bytes = (flags & 0x07) as usize;
            (has_idx, has_crc32c, size_bytes)
        }
        BOC_INDEXED_MAGIC => {
            let size_bytes = bytes[pos] as usize;
            pos += 1;
            (true, false, size_bytes)
        }
        BOC_INDEXED_CRC32C_MAGIC => {
            let size_bytes = bytes[pos] as usize;
            pos += 1;
            (true, true, size_bytes)
        }
        other => {
            return Err(TonError::InvalidBoc(format!(
                "unknown BoC magic: 0x{other:08x}"
            )));
        }
    };

    if size_bytes == 0 || size_bytes > 4 {
        return Err(TonError::InvalidBoc(format!(
            "invalid size_bytes: {size_bytes}"
        )));
    }

    let off_bytes = *bytes
        .get(pos)
        .ok_or_else(|| TonError::InvalidBoc("unexpected EOF reading off_bytes".into()))?
        as usize;
    pos += 1;
    if off_bytes == 0 || off_bytes > 8 {
        return Err(TonError::InvalidBoc(format!(
            "invalid off_bytes: {off_bytes}"
        )));
    }

    let cell_count = read_be_uint(bytes, &mut pos, size_bytes)? as usize;
    let root_count = read_be_uint(bytes, &mut pos, size_bytes)? as usize;
    let _absent = read_be_uint(bytes, &mut pos, size_bytes)?;
    let tot_cells_size = read_be_uint(bytes, &mut pos, off_bytes)? as usize;

    let mut root_indices = Vec::with_capacity(root_count);
    if magic == BOC_GENERIC_MAGIC {
        for _ in 0..root_count {
            root_indices.push(read_be_uint(bytes, &mut pos, size_bytes)? as usize);
        }
    } else {
        root_indices.push(0);
    }

    if has_idx {
        let idx_len = cell_count
            .checked_mul(off_bytes)
            .ok_or_else(|| TonError::InvalidBoc("index size overflow".into()))?;
        if pos + idx_len > bytes.len() {
            return Err(TonError::InvalidBoc("truncated BoC index table".into()));
        }
        pos += idx_len;
    }

    let cells_end = pos
        .checked_add(tot_cells_size)
        .ok_or_else(|| TonError::InvalidBoc("cells size overflow".into()))?;
    if cells_end > bytes.len() {
        return Err(TonError::InvalidBoc("truncated BoC cells payload".into()));
    }

    if has_crc32c {
        if cells_end + 4 > bytes.len() {
            return Err(TonError::InvalidBoc("missing trailing CRC32C".into()));
        }
        let expected = u32::from_le_bytes([
            bytes[cells_end],
            bytes[cells_end + 1],
            bytes[cells_end + 2],
            bytes[cells_end + 3],
        ]);
        let actual = CRC32C.checksum(&bytes[..cells_end]);
        if expected != actual {
            return Err(TonError::InvalidBoc(format!(
                "CRC32C mismatch: expected 0x{expected:08x}, got 0x{actual:08x}"
            )));
        }
    }

    struct RawCell {
        data: Vec<u8>,
        bit_len: usize,
        ref_indices: Vec<usize>,
        exotic: bool,
    }

    let mut raw_cells = Vec::with_capacity(cell_count);
    for _ in 0..cell_count {
        if pos + 2 > cells_end {
            return Err(TonError::InvalidBoc("truncated cell descriptors".into()));
        }
        let d1 = bytes[pos];
        let d2 = bytes[pos + 1];
        pos += 2;

        let refs_count = (d1 & 0x07) as usize;
        let exotic = (d1 & 0x08) != 0;
        let has_hashes = (d1 & 0x10) != 0;
        let level_mask = d1 >> 5;

        if refs_count > 4 {
            return Err(TonError::InvalidBoc(format!(
                "invalid refs_count {refs_count} (absent cells unsupported)"
            )));
        }

        if has_hashes {
            let hash_count = (level_mask.count_ones() as usize) + 1;
            let skip = hash_count * (32 + 2);
            if pos + skip > cells_end {
                return Err(TonError::InvalidBoc("truncated stored hashes".into()));
            }
            pos += skip;
        }

        let data_bytes = ((d2 >> 1) + (d2 & 1)) as usize;
        let padded = (d2 & 1) != 0;
        if pos + data_bytes > cells_end {
            return Err(TonError::InvalidBoc("truncated cell data".into()));
        }

        let mut data = bytes[pos..pos + data_bytes].to_vec();
        pos += data_bytes;

        let bit_len = if padded {
            if data.is_empty() {
                return Err(TonError::InvalidBoc("padded cell with 0 bytes".into()));
            }
            let last = *data.last().unwrap();
            if last == 0 {
                return Err(TonError::InvalidBoc(
                    "invalid completion tag in padded cell".into(),
                ));
            }
            let trailing_zeros = last.trailing_zeros() as usize;
            let bits_in_last = 7 - trailing_zeros;
            // Clear the completion tag bit (`1 << trailing_zeros`)
            *data.last_mut().unwrap() &= !(1u8 << trailing_zeros);
            (data_bytes - 1) * 8 + bits_in_last
        } else {
            data_bytes * 8
        };

        let mut ref_indices = Vec::with_capacity(refs_count);
        for _ in 0..refs_count {
            let idx = read_be_uint(bytes, &mut pos, size_bytes)? as usize;
            if idx >= cell_count {
                return Err(TonError::InvalidBoc(format!(
                    "cell ref index {idx} out of bounds ({cell_count})"
                )));
            }
            ref_indices.push(idx);
        }

        raw_cells.push(RawCell {
            data,
            bit_len,
            ref_indices,
            exotic,
        });
    }

    // Reconstruct cells bottom-up (children have higher indices than parents).
    let mut built: Vec<Option<Arc<Cell>>> = vec![None; cell_count];
    for idx in (0..cell_count).rev() {
        let raw = &raw_cells[idx];
        let mut refs = Vec::with_capacity(raw.ref_indices.len());
        for &ridx in &raw.ref_indices {
            let child = built[ridx]
                .clone()
                .ok_or_else(|| TonError::InvalidBoc("non-topological BoC reference".into()))?;
            refs.push(child);
        }
        let cell = Cell::new(raw.data.clone(), raw.bit_len, refs, raw.exotic)?;
        built[idx] = Some(Arc::new(cell));
    }

    let mut roots = Vec::with_capacity(root_indices.len());
    for ridx in root_indices {
        let root = built
            .get(ridx)
            .and_then(|c| c.clone())
            .ok_or_else(|| TonError::InvalidBoc(format!("root index {ridx} out of bounds")))?;
        roots.push(root);
    }

    Ok(roots)
}

fn min_bytes_for_uint(n: u64) -> usize {
    if n == 0 {
        return 1;
    }
    let bits = 64 - n.leading_zeros() as usize;
    bits.div_ceil(8)
}

fn write_be_uint(out: &mut Vec<u8>, value: u64, byte_len: usize) {
    let bytes = value.to_be_bytes();
    out.extend_from_slice(&bytes[8 - byte_len..]);
}

fn read_be_uint(buf: &[u8], pos: &mut usize, byte_len: usize) -> Result<u64> {
    if *pos + byte_len > buf.len() {
        return Err(TonError::InvalidBoc("unexpected EOF".into()));
    }
    let mut acc = 0u64;
    for &b in &buf[*pos..*pos + byte_len] {
        acc = (acc << 8) | u64::from(b);
    }
    *pos += byte_len;
    Ok(acc)
}
