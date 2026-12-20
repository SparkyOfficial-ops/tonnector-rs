use tonnector_core::{
    parse_connect_uri, ChaosUpdate, DappManifest, EngineConfig, Network, PolicyConfig,
    PolicyDecision, PolicyMode, PolicyTarget, PolicyUpdate, RequestKind, RequestStatus,
    ScriptedAction, ScriptedRule, WalletEngine, WalletEvent, WalletRpcResponse, WalletVersion,
};
use tonnector_crypto::{verify_ton_proof, SessionCrypto};
use tonnector_ton::{build_jetton_transfer_cell, cell_to_boc_base64, DecodedPayload, TonAddress};

#[test]
fn parses_tc_and_universal_connect_links() {
    let dapp = SessionCrypto::generate();
    let req_json = r#"{"manifestUrl":"http://localhost:3000/tonconnect-manifest.json","items":[{"name":"ton_addr"},{"name":"ton_proof","payload":"nonce-123"}]}"#;
    let encoded = url::form_urlencoded::byte_serialize(req_json.as_bytes()).collect::<String>();

    let tc_uri = format!("tc://?v=2&id={}&r={encoded}", dapp.session_id());
    let parsed_tc = parse_connect_uri(&tc_uri).expect("tc:// URI");
    assert_eq!(parsed_tc.client_id, dapp.session_id());
    assert_eq!(parsed_tc.request.items.len(), 2);

    let universal = format!("http://127.0.0.1:8080/tc?v=2&id={}&r={encoded}", dapp.session_id());
    let parsed_http = parse_connect_uri(&universal).expect("universal link");
    assert_eq!(parsed_http.client_id, dapp.session_id());
}

#[test]
fn policy_engine_scripted_queue_overrides_default_modes() {
    let mut policy = PolicyConfig::default();
    policy.apply_update(PolicyUpdate {
        connect: Some(PolicyMode::AutoApprove),
        tx: Some(PolicyMode::Manual),
        scripted: Some(vec![
            ScriptedRule {
                target: PolicyTarget::Tx,
                action: ScriptedAction::Reject,
                delay_ms: 0,
                code: Some(300),
                message: Some("Declined first tx".into()),
            },
            ScriptedRule {
                target: PolicyTarget::Tx,
                action: ScriptedAction::Approve,
                delay_ms: 1500,
                code: None,
                message: None,
            },
        ]),
        ..Default::default()
    });

    assert_eq!(
        policy.evaluate(PolicyTarget::Connect),
        PolicyDecision::Approve { delay_ms: 0 }
    );
    assert_eq!(
        policy.evaluate(PolicyTarget::Tx),
        PolicyDecision::Reject {
            code: 300,
            message: "Declined first tx".into(),
            delay_ms: 0,
        }
    );
    assert_eq!(
        policy.evaluate(PolicyTarget::Tx),
        PolicyDecision::Approve { delay_ms: 1500 }
    );
    // Queue exhausted -> falls back to `tx: Manual`
    assert_eq!(policy.evaluate(PolicyTarget::Tx), PolicyDecision::Manual);
}

#[tokio::test]
async fn full_encrypted_connect_ton_proof_and_jetton_tx_flow() {
    let engine = WalletEngine::new(EngineConfig {
        network: Network::Testnet,
        version: WalletVersion::V4R2,
        policy: PolicyConfig {
            connect: PolicyMode::AutoApprove,
            tx: PolicyMode::Manual,
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();

    let dapp_crypto = SessionCrypto::generate();
    let req_json = r#"{"manifestUrl":"https://demo.tonnector.dev/manifest.json","items":[{"name":"ton_addr"},{"name":"ton_proof","payload":"e2e-login-42"}]}"#;
    let encoded = url::form_urlencoded::byte_serialize(req_json.as_bytes()).collect::<String>();
    let parsed = parse_connect_uri(&format!(
        "http://127.0.0.1:8080/tc?v=2&id={}&r={encoded}",
        dapp_crypto.session_id()
    ))
    .unwrap();

    let manifest = DappManifest {
        url: "https://demo.tonnector.dev".into(),
        name: "Demo dApp".into(),
        ..Default::default()
    };

    // 1. Connect auto-approves and emits encrypted connect event with valid ton_proof
    let (connect_req, outbound_opt) = engine.open_connect_request(parsed, manifest).unwrap();
    assert_eq!(connect_req.status, RequestStatus::Approved);
    let outbound = outbound_opt.expect("auto-approved connect emits outbound message");

    let decrypted = dapp_crypto
        .decrypt_from_base64(&outbound.encrypted_base64, &outbound.from)
        .expect("dApp decrypts connect event");
    let wallet_event: WalletEvent = serde_json::from_slice(&decrypted).unwrap();

    let wallet_client_id = outbound.from.clone();
    match wallet_event {
        WalletEvent::Connect { payload, .. } => {
            assert_eq!(payload.items.len(), 2);
            let wallet = engine.active_wallet().unwrap();
            let parsed_addr = TonAddress::parse(&wallet.address_raw).unwrap();
            let pubkey = tonnector_crypto::from_hex_32(&wallet.public_key_hex).unwrap();

            if let tonnector_core::ConnectItemReply::TonProof { proof } = &payload.items[1] {
                verify_ton_proof(&pubkey, parsed_addr.workchain, &parsed_addr.hash, proof)
                    .expect("backend must verify mock ton_proof cryptographically");
            } else {
                panic!("expected TonProof item");
            }
        }
        other => panic!("expected Connect event, got {other:?}"),
    }

    // 2. dApp sends an encrypted sendTransaction with a 10 USDT TEP-74 Jetton transfer
    let dest = TonAddress::new(0, [0x99u8; 32]);
    let jetton_cell =
        build_jetton_transfer_cell(1, 10_000_000, &dest, None, 1, None).unwrap();
    let jetton_boc = cell_to_boc_base64(&jetton_cell).unwrap();

    let tx_params = serde_json::json!({
        "valid_until": chrono::Utc::now().timestamp() + 300,
        "messages": [{
            "address": dest.to_friendly(true, true),
            "amount": "50000000",
            "payload": jetton_boc
        }]
    });
    let app_req = serde_json::json!({
        "method": "sendTransaction",
        "params": [tx_params.to_string()],
        "id": "tx-1"
    });
    let enc_tx = dapp_crypto
        .encrypt_to_base64(&serde_json::to_vec(&app_req).unwrap(), &wallet_client_id)
        .unwrap();

    let (maybe_req, maybe_out) = engine
        .handle_dapp_bridge_message(&dapp_crypto.session_id(), &wallet_client_id, &enc_tx)
        .unwrap()
        .expect("recognized session");
    assert!(maybe_out.is_none(), "tx policy is manual");
    let tx_req = maybe_req.expect("pending tx request created");
    assert_eq!(tx_req.kind, RequestKind::SendTransaction);
    assert_eq!(tx_req.status, RequestStatus::Pending);
    match &tx_req.decoded[0] {
        DecodedPayload::JettonTransfer { amount, .. } => assert_eq!(amount, "10000000"),
        other => panic!("expected decoded JettonTransfer, got {other:?}"),
    }

    // 3. Approve tx -> dApp receives signed BoC
    let (approved_req, tx_out) = engine.approve_request(&tx_req.id).unwrap();
    assert_eq!(approved_req.status, RequestStatus::Approved);
    assert!(approved_req.signed_boc.is_some());

    let tx_resp_bytes = dapp_crypto
        .decrypt_from_base64(&tx_out.encrypted_base64, &tx_out.from)
        .unwrap();
    let rpc_resp: WalletRpcResponse = serde_json::from_slice(&tx_resp_bytes).unwrap();
    match rpc_resp {
        WalletRpcResponse::Success { id, result } => {
            assert_eq!(id, "tx-1");
            let boc_str = result.as_str().expect("result is base64 BoC");
            tonnector_ton::cell_from_boc_base64(boc_str).expect("valid signed BoC");
        }
        other => panic!("expected Success response, got {other:?}"),
    }

    // 4. Chaos Mode corrupt_ton_proof produces invalid proof
    engine.update_chaos(ChaosUpdate {
        corrupt_ton_proof: Some(true),
        ..Default::default()
    });
    let dapp2 = SessionCrypto::generate();
    let parsed2 = parse_connect_uri(&format!(
        "tc://?v=2&id={}&r={encoded}",
        dapp2.session_id()
    ))
    .unwrap();
    let (_, out2) = engine
        .open_connect_request(
            parsed2,
            DappManifest {
                url: "https://demo.tonnector.dev".into(),
                name: "Demo".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let out2 = out2.unwrap();
    let dec2 = dapp2
        .decrypt_from_base64(&out2.encrypted_base64, &out2.from)
        .unwrap();
    let ev2: WalletEvent = serde_json::from_slice(&dec2).unwrap();
    if let WalletEvent::Connect { payload, .. } = ev2 {
        let wallet = engine.active_wallet().unwrap();
        let addr = TonAddress::parse(&wallet.address_raw).unwrap();
        let pubkey = tonnector_crypto::from_hex_32(&wallet.public_key_hex).unwrap();
        if let tonnector_core::ConnectItemReply::TonProof { proof } = &payload.items[1] {
            assert!(verify_ton_proof(&pubkey, addr.workchain, &addr.hash, proof).is_err());
        }
    }
}
