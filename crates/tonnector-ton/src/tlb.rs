use crate::{Cell, CellBuilder, CellSlice, Result, TonAddress, TonError};

/// Store a TON `VarUInt 16` (`Coins`) value: 4-bit byte length `len` followed by `len * 8` bits BE.
pub fn store_coins(builder: &mut CellBuilder, nano: u128) -> Result<()> {
    if nano == 0 {
        builder.store_uint(0, 4)?;
        return Ok(());
    }
    let bytes = nano.to_be_bytes();
    let first_nonzero = bytes.iter().position(|&b| b != 0).unwrap_or(15);
    let significant = bytes.get(first_nonzero..).unwrap_or(&[]);
    if significant.len() > 15 {
        return Err(TonError::InvalidAmount(format!(
            "nanoton amount exceeds VarUInt16 limit: {nano}"
        )));
    }
    builder.store_uint(significant.len() as u128, 4)?;
    builder.store_bytes(significant)?;
    Ok(())
}

/// Load a TON `VarUInt 16` (`Coins`) value from a [`CellSlice`].
pub fn load_coins(slice: &mut CellSlice<'_>) -> Result<u128> {
    let byte_len = slice.load_uint(4)? as usize;
    if byte_len == 0 {
        return Ok(0);
    }
    if byte_len > 15 {
        return Err(TonError::InvalidAmount(format!(
            "invalid VarUInt16 length: {byte_len}"
        )));
    }
    let bytes = slice.load_bytes(byte_len)?;
    let mut val = 0u128;
    for b in bytes {
        val = (val << 8) | u128::from(b);
    }
    Ok(val)
}

/// Store `addr_none$00`.
pub fn store_addr_none(builder: &mut CellBuilder) -> Result<()> {
    builder.store_uint(0, 2)?;
    Ok(())
}

/// Store `addr_std$10 anycast:(Maybe Anycast) workchain_id:int8 address:bits256`.
pub fn store_addr_std(builder: &mut CellBuilder, addr: &TonAddress) -> Result<()> {
    builder.store_uint(0b10, 2)?; // addr_std
    builder.store_bit(false)?; // no anycast
    builder.store_int(addr.workchain as i64, 8)?;
    builder.store_bytes(&addr.hash)?;
    Ok(())
}

/// Store an optional `MsgAddress` (`Some` → `addr_std`, `None` → `addr_none`).
pub fn store_maybe_addr(builder: &mut CellBuilder, addr: Option<&TonAddress>) -> Result<()> {
    match addr {
        Some(a) => store_addr_std(builder, a),
        None => store_addr_none(builder),
    }
}

/// Load a `MsgAddress` (`addr_none` → `Ok(None)`, `addr_std` → `Ok(Some(TonAddress))`).
pub fn load_msg_address(slice: &mut CellSlice<'_>) -> Result<Option<TonAddress>> {
    let tag = slice.load_uint(2)? as u8;
    match tag {
        0b00 => Ok(None),
        0b10 => {
            let has_anycast = slice.load_bit()?;
            if has_anycast {
                let depth = slice.load_uint(5)? as usize;
                let _prefix = slice.load_uint(depth)?;
            }
            let workchain = slice.load_int(8)? as i32;
            let hash_vec = slice.load_bytes(32)?;
            let hash: [u8; 32] = hash_vec
                .try_into()
                .map_err(|_| TonError::InvalidAddress("address hash must be 32 bytes".into()))?;
            Ok(Some(TonAddress::new(workchain, hash)))
        }
        other => Err(TonError::InvalidAddress(format!(
            "unsupported MsgAddress tag: 0b{other:02b}"
        ))),
    }
}

/// Build a TON `StateInit` cell (`split_depth:0 special:0 code:(Just ^code) data:(Just ^data) library:0`).
pub fn build_state_init(code: Cell, data: Cell) -> Result<Cell> {
    let mut b = CellBuilder::new();
    b.store_bit(false)?; // split_depth = nothing
    b.store_bit(false)?; // special = nothing
    b.store_bit(true)?; // code = just
    b.store_ref(code)?;
    b.store_bit(true)?; // data = just
    b.store_ref(data)?;
    b.store_bit(false)?; // library = nothing
    Ok(b.build())
}

fn store_maybe_state_init(b: &mut CellBuilder, state_init: Option<Cell>) -> Result<()> {
    match state_init {
        Some(init_cell) => {
            b.store_bit(true)?; // Maybe = Just
            b.store_bit(true)?; // Either = Right (^StateInit)
            b.store_ref(init_cell)?;
        }
        None => {
            b.store_bit(false)?;
        }
    }
    Ok(())
}

/// Build a `MessageRelaxed` internal message (`int_msg_info$0`) for wallet transfer outgoing actions.
pub fn build_internal_message(
    dest: &TonAddress,
    amount_nano: u128,
    bounce: bool,
    state_init: Option<Cell>,
    body: Option<Cell>,
) -> Result<Cell> {
    let mut b = CellBuilder::new();
    // CommonMsgInfoRelaxed: int_msg_info$0
    b.store_bit(false)?;
    b.store_bit(true)?; // ihr_disabled = 1
    b.store_bit(bounce)?; // bounce
    b.store_bit(false)?; // bounced = 0
    store_addr_none(&mut b)?; // src = addr_none
    store_addr_std(&mut b, dest)?; // dest
    store_coins(&mut b, amount_nano)?; // value.grams
    b.store_bit(false)?; // value.other = empty ExtraCurrencyCollection
    store_coins(&mut b, 0)?; // ihr_fee = 0
    store_coins(&mut b, 0)?; // fwd_fee = 0
    b.store_uint(0, 64)?; // created_lt = 0
    b.store_uint(0, 32)?; // created_at = 0

    // init:(Maybe (Either StateInit ^StateInit))
    store_maybe_state_init(&mut b, state_init)?;

    // body:(Either X ^X)
    match body {
        Some(body_cell) => {
            // Store inline if it fits comfortably with zero refs; otherwise store as ref.
            if body_cell.refs().is_empty() && body_cell.bit_len() < b.remaining_bits() {
                b.store_bit(false)?;
                b.store_cell_bits(&body_cell)?;
            } else {
                b.store_bit(true)?;
                b.store_ref(body_cell)?;
            }
        }
        None => {
            b.store_bit(false)?;
        }
    }

    Ok(b.build())
}

/// Build an external-in message (`ext_in_msg_info$10`) wrapping a wallet's signed body and optional `StateInit`.
pub fn build_external_in_message(
    dest: &TonAddress,
    state_init: Option<Cell>,
    body: Cell,
) -> Result<Cell> {
    let mut b = CellBuilder::new();
    // ext_in_msg_info$10 src:addr_none dest:MsgAddressInt import_fee:0
    b.store_uint(0b10, 2)?;
    store_addr_none(&mut b)?;
    store_addr_std(&mut b, dest)?;
    store_coins(&mut b, 0)?;

    // init:(Maybe (Either StateInit ^StateInit))
    store_maybe_state_init(&mut b, state_init)?;

    // body:(Either X ^X), store as Right (^Cell) for universal compatibility
    b.store_bit(true)?;
    b.store_ref(body)?;
    Ok(b.build())
}

/// Encode arbitrary bytes as TON `SnakeData` across chained cells (up to 127 bytes per cell).
pub fn build_snake_cell(data: &[u8]) -> Result<Cell> {
    const CHUNK: usize = 127;
    if data.is_empty() {
        return Ok(Cell::empty());
    }
    let chunks: Vec<&[u8]> = data.chunks(CHUNK).collect();
    let mut next: Option<Cell> = None;
    for chunk in chunks.into_iter().rev() {
        let mut b = CellBuilder::new();
        b.store_bytes(chunk)?;
        if let Some(child) = next {
            b.store_ref(child)?;
        }
        next = Some(b.build());
    }
    Ok(next.unwrap_or_else(Cell::empty))
}

/// Encode a domain name in TEP-81 DNS wire format (reversed labels separated by `\0`, terminated by `\0`).
pub fn encode_dns_wire(domain: &str) -> Vec<u8> {
    let host = domain.split(':').next().unwrap_or(domain);
    let labels: Vec<&str> = host
        .trim_matches('.')
        .split('.')
        .filter(|s| !s.is_empty())
        .rev()
        .collect();
    let mut out = Vec::new();
    for label in labels {
        out.extend_from_slice(label.as_bytes());
        out.push(0);
    }
    out
}

/// Build the TVM cell hashed for TonConnect `signData` (`cell` payload variant):
///
/// `message#75569022 schema_hash:uint32 timestamp:uint64 userAddress:MsgAddress appDomain:^(SnakeData) payload:^Cell`
pub fn build_sign_data_cell(
    schema: &str,
    timestamp: u64,
    user_address: &TonAddress,
    domain: &str,
    payload_cell: Cell,
) -> Result<Cell> {
    let schema_hash = tonnector_crypto::crc32_schema(schema);
    let domain_cell = build_snake_cell(&encode_dns_wire(domain))?;
    let mut b = CellBuilder::new();
    b.store_uint(0x7556_9022, 32)?;
    b.store_uint(schema_hash as u128, 32)?;
    b.store_uint(timestamp as u128, 64)?;
    store_addr_std(&mut b, user_address)?;
    b.store_ref(domain_cell)?;
    b.store_ref(payload_cell)?;
    Ok(b.build())
}
