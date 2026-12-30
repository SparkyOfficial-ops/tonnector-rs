use tonnector_crypto::WalletKeypair;
use tonnector_ton::{
    build_jetton_transfer_cell, build_nft_transfer_cell, build_text_comment_cell, cell_from_boc,
    cell_from_boc_base64, cell_to_boc, cell_to_boc_base64, cells_to_boc, decode_payload_boc,
    decode_payload_cell, format_nano_to_ton, sign_v4r2_transfer, sign_v5r1_transfer,
    store_addr_std, store_coins, wallet_v4r2_address, wallet_v4r2_code, wallet_v5r1_address,
    wallet_v5r1_code, BocChecksum, CellBuilder, DecodedPayload, OutgoingTransfer, TonAddress,
    OP_DEDUST_SWAP_NATIVE, OP_JETTON_BURN, OP_STONFI_SWAP_V1,
};

#[test]
fn wallet_v4r2_code_hash_matches_mainnet_canonical_hash() {
    let code = wallet_v4r2_code();
    assert_eq!(
        code.hash_hex(),
        "feb5ff6820e2ff0d9483e7e0d62c817d846789fb4ae580c878866d959dabd5c0"
    );
}

#[test]
fn wallet_v5r1_code_parses_and_roundtrips_boc() {
    let code = wallet_v5r1_code();
    let boc = cell_to_boc(code).expect("serialize v5r1 code");
    let decoded = cell_from_boc(&boc).expect("deserialize v5r1 code");
    assert_eq!(code.hash(), decoded.hash());
}

#[test]
fn boc_with_crc32c_roundtrip_and_corruption_detection() {
    let mut child = CellBuilder::new();
    child.store_uint(0xdead_beef, 32).unwrap();
    let child_cell = child.build();

    let mut root = CellBuilder::new();
    root.store_uint(0b10110, 5).unwrap(); // non-byte-aligned bits
    root.store_ref(child_cell).unwrap();
    let root_cell = root.build();

    let mut boc = cells_to_boc(
        &[std::sync::Arc::new(root_cell.clone())],
        BocChecksum::Crc32c,
    )
    .unwrap();
    let decoded = cell_from_boc(&boc).unwrap();
    assert_eq!(decoded.hash(), root_cell.hash());
    assert_eq!(decoded.bit_len(), 5);

    // Flip last byte (CRC32C) -> must reject
    *boc.last_mut().unwrap() ^= 0x01;
    assert!(cell_from_boc(&boc).is_err());
}

#[test]
fn ton_address_raw_and_friendly_roundtrip() {
    let kp = WalletKeypair::from_deterministic_index(0);
    let (addr, _init) = wallet_v4r2_address(&kp.public_key_bytes(), 0).unwrap();

    let bounce_mainnet = addr.to_bounceable(false);
    let non_bounce_mainnet = addr.to_non_bounceable(false);
    let bounce_testnet = addr.to_bounceable(true);
    let non_bounce_testnet = addr.to_non_bounceable(true);

    assert!(bounce_mainnet.starts_with("EQ"));
    assert!(non_bounce_mainnet.starts_with("UQ"));
    assert!(bounce_testnet.starts_with("kQ"));
    assert!(non_bounce_testnet.starts_with("0Q"));

    let parsed = TonAddress::parse(&non_bounce_testnet).unwrap();
    assert_eq!(parsed.workchain, addr.workchain);
    assert_eq!(parsed.hash, addr.hash);
    assert!(!parsed.bounceable);
    assert!(parsed.testnet_only);

    let parsed_raw = TonAddress::parse(&addr.to_raw()).unwrap();
    assert_eq!(parsed_raw.hash, addr.hash);

    assert_eq!(format_nano_to_ton("1500000000").unwrap(), "1.5");
    assert_eq!(format_nano_to_ton("1000000000").unwrap(), "1");
    assert_eq!(format_nano_to_ton("50000000").unwrap(), "0.05");
}

#[test]
fn wallet_v4r2_and_v5r1_sign_valid_external_messages() {
    let kp = WalletKeypair::from_deterministic_index(0);
    let (v4_addr, _) = wallet_v4r2_address(&kp.public_key_bytes(), 0).unwrap();
    let (v5_addr, _) = wallet_v5r1_address(&kp.public_key_bytes(), -3, 0).unwrap();
    assert_ne!(v4_addr.hash, v5_addr.hash);

    let transfer = OutgoingTransfer {
        destination: v4_addr,
        amount_nano: 1_000_000_000,
        bounce: true,
        state_init: None,
        payload: Some(build_text_comment_cell("hello tonnector").unwrap()),
        send_mode: 3,
    };

    let boc_v4 =
        sign_v4r2_transfer(&kp, 0, 0, 1_900_000_000, std::slice::from_ref(&transfer)).unwrap();
    let parsed_v4 = cell_from_boc_base64(&boc_v4).unwrap();
    assert!(!parsed_v4.refs().is_empty());

    let boc_v5 = sign_v5r1_transfer(&kp, -3, 0, 0, 1_900_000_000, &[transfer]).unwrap();
    let parsed_v5 = cell_from_boc_base64(&boc_v5).unwrap();
    assert!(!parsed_v5.refs().is_empty());
}

#[test]
fn payload_decoder_handles_comments_jettons_nfts_and_dex_swaps() {
    let dest = TonAddress::new(0, [0x22u8; 32]);
    let resp = TonAddress::new(0, [0x33u8; 32]);

    // 1. Text comment
    let comment_cell = build_text_comment_cell("Order #42").unwrap();
    let comment_b64 = cell_to_boc_base64(&comment_cell).unwrap();
    assert_eq!(
        decode_payload_boc(Some(&comment_b64), true),
        DecodedPayload::TextComment {
            text: "Order #42".into()
        }
    );

    // 2. TEP-74 Jetton Transfer with nested forward comment
    let jetton_cell = build_jetton_transfer_cell(
        77,
        10_000_000,
        &dest,
        Some(&resp),
        1,
        Some(build_text_comment_cell("10 USDT payment").unwrap()),
    )
    .unwrap();
    match decode_payload_cell(&jetton_cell, true) {
        DecodedPayload::JettonTransfer {
            query_id,
            amount,
            forward_payload,
            ..
        } => {
            assert_eq!(query_id, 77);
            assert_eq!(amount, "10000000");
            assert_eq!(
                *forward_payload.expect("nested forward payload"),
                DecodedPayload::TextComment {
                    text: "10 USDT payment".into()
                }
            );
        }
        other => panic!("expected JettonTransfer, got {other:?}"),
    }

    // 3. TEP-74 Jetton Burn
    let mut burn = CellBuilder::new();
    burn.store_uint(OP_JETTON_BURN as u128, 32).unwrap();
    burn.store_uint(9, 64).unwrap();
    store_coins(&mut burn, 500_000).unwrap();
    store_addr_std(&mut burn, &resp).unwrap();
    burn.store_bit(false).unwrap();
    match decode_payload_cell(&burn.build(), false) {
        DecodedPayload::JettonBurn {
            query_id, amount, ..
        } => {
            assert_eq!(query_id, 9);
            assert_eq!(amount, "500000");
        }
        other => panic!("expected JettonBurn, got {other:?}"),
    }

    // 4. TEP-62 NFT Transfer
    let nft_cell = build_nft_transfer_cell(123, &dest, Some(&resp), 50_000_000, None).unwrap();
    match decode_payload_cell(&nft_cell, false) {
        DecodedPayload::NftTransfer {
            query_id,
            forward_amount,
            ..
        } => {
            assert_eq!(query_id, 123);
            assert_eq!(forward_amount, "50000000");
        }
        other => panic!("expected NftTransfer, got {other:?}"),
    }

    // 5. STON.fi swap
    let mut ston = CellBuilder::new();
    ston.store_uint(OP_STONFI_SWAP_V1 as u128, 32).unwrap();
    store_addr_std(&mut ston, &dest).unwrap();
    store_coins(&mut ston, 123_456).unwrap();
    store_addr_std(&mut ston, &resp).unwrap();
    ston.store_bit(false).unwrap();
    match decode_payload_cell(&ston.build(), false) {
        DecodedPayload::StonfiSwap {
            version, min_out, ..
        } => {
            assert_eq!(version, "v1");
            assert_eq!(min_out.as_deref(), Some("123456"));
        }
        other => panic!("expected StonfiSwap, got {other:?}"),
    }

    // 6. DeDust native swap
    let mut dedust = CellBuilder::new();
    dedust
        .store_uint(OP_DEDUST_SWAP_NATIVE as u128, 32)
        .unwrap();
    dedust.store_uint(555, 64).unwrap();
    store_coins(&mut dedust, 2_000_000_000).unwrap();
    store_addr_std(&mut dedust, &dest).unwrap();
    dedust.store_bit(false).unwrap();
    store_coins(&mut dedust, 999).unwrap();
    match decode_payload_cell(&dedust.build(), false) {
        DecodedPayload::DedustSwap {
            variant,
            amount,
            limit,
            ..
        } => {
            assert_eq!(variant, "native");
            assert_eq!(amount.as_deref(), Some("2000000000"));
            assert_eq!(limit.as_deref(), Some("999"));
        }
        other => panic!("expected DedustSwap, got {other:?}"),
    }
}
