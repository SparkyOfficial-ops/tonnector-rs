use std::time::Duration;

use serde_json::json;
use tokio::net::TcpListener;
use tonnector_bridge::{BridgeConfig, BridgeHub};
use tonnector_core::{EngineConfig, WalletEngine, WalletEvent, WalletRpcResponse};
use tonnector_crypto::{verify_ton_proof, SessionCrypto};
use tonnector_server::{build_base_router, AppState, ServerConfig};
use tonnector_ton::{
    build_jetton_transfer_cell, cell_from_boc_base64, cell_to_boc_base64, TonAddress,
};

#[tokio::test]
async fn full_http_sse_and_control_api_e2e_flow() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://127.0.0.1:{}", addr.port());

    let engine = WalletEngine::new(EngineConfig::default()).unwrap();
    let bridge = BridgeHub::new(BridgeConfig::default());
    let state = AppState::new(
        ServerConfig {
            host: "127.0.0.1".into(),
            port: addr.port(),
            ..Default::default()
        },
        engine,
        bridge.clone(),
    );
    let app = build_base_router(state);

    let server_handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = reqwest::Client::new();

    // 1. Check /wallets-list.json
    let wallets_json: serde_json::Value = client
        .get(format!("{base}/wallets-list.json"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(wallets_json[0]["appName"], "tonnector");

    // 2. Set policy: connect=auto-approve, tx=manual (Playwright CI/CD pattern)
    let policy_resp: serde_json::Value = client
        .post(format!("{base}/api/v1/policy"))
        .json(&json!({ "connect": "auto-approve", "tx": "manual" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(policy_resp["connect"], "auto-approve");
    assert_eq!(policy_resp["tx"], "manual");

    // 3. Subscribe dApp to bridge hub before opening /tc
    let dapp = SessionCrypto::generate();
    let (mut dapp_sub, _) = bridge.subscribe(&[dapp.session_id()], 0).unwrap();

    // 4. Open universal link /tc with ton_addr + ton_proof
    let connect_req = json!({
        "manifestUrl": format!("{base}/health"),
        "items": [
            { "name": "ton_addr" },
            { "name": "ton_proof", "payload": "ci-e2e-nonce-999" }
        ]
    });
    let encoded_r: String =
        url::form_urlencoded::byte_serialize(connect_req.to_string().as_bytes()).collect();
    let tc_resp = client
        .get(format!(
            "{base}/tc?v=2&id={}&r={encoded_r}",
            dapp.session_id()
        ))
        .send()
        .await
        .unwrap();
    assert!(tc_resp.status().is_success());

    // 5. dApp receives encrypted connect event on bridge & verifies ton_proof
    let connect_msg = tokio::time::timeout(Duration::from_secs(3), dapp_sub.rx.recv())
        .await
        .unwrap()
        .unwrap();
    let wallet_client_id = connect_msg.from.clone();
    let plain_connect = dapp
        .decrypt_from_base64(&connect_msg.message, &wallet_client_id)
        .unwrap();
    let wallet_ev: WalletEvent = serde_json::from_slice(&plain_connect).unwrap();

    match wallet_ev {
        WalletEvent::Connect { payload, .. } => {
            let (raw_addr, pubkey_hex) = match &payload.items[0] {
                tonnector_core::ConnectItemReply::TonAddr {
                    address,
                    public_key,
                    ..
                } => (address.clone(), public_key.clone()),
                _ => panic!("expected TonAddr"),
            };
            let parsed_addr = TonAddress::parse(&raw_addr).unwrap();
            let pubkey = tonnector_crypto::from_hex_32(&pubkey_hex).unwrap();
            match &payload.items[1] {
                tonnector_core::ConnectItemReply::TonProof { proof } => {
                    verify_ton_proof(&pubkey, parsed_addr.workchain, &parsed_addr.hash, proof)
                        .expect("ton_proof must verify");
                }
                _ => panic!("expected TonProof"),
            }
        }
        other => panic!("expected Connect event, got {other:?}"),
    }

    // 6. Start long-poll /api/v1/wait/tx in background while dApp sends 10 USDT Jetton Transfer
    let wait_client = client.clone();
    let wait_url = format!("{base}/api/v1/wait/tx?timeout_ms=5000");
    let wait_task = tokio::spawn(async move {
        wait_client
            .post(wait_url)
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap()
    });

    tokio::time::sleep(Duration::from_millis(50)).await;

    let dest = TonAddress::new(0, [0x77u8; 32]);
    let jetton_boc = cell_to_boc_base64(
        &build_jetton_transfer_cell(1, 10_000_000, &dest, None, 1, None).unwrap(),
    )
    .unwrap();
    let tx_params = json!({
        "valid_until": chrono::Utc::now().timestamp() + 300,
        "messages": [{
            "address": dest.to_friendly(true, true),
            "amount": "50000000",
            "payload": jetton_boc
        }]
    });
    let rpc = json!({
        "method": "sendTransaction",
        "params": [tx_params.to_string()],
        "id": "e2e-tx-1"
    });
    let enc_rpc = dapp
        .encrypt_to_base64(&serde_json::to_vec(&rpc).unwrap(), &wallet_client_id)
        .unwrap();

    let post_res = client
        .post(format!(
            "{base}/bridge/message?client_id={}&to={}&ttl=60",
            dapp.session_id(),
            wallet_client_id
        ))
        .body(enc_rpc)
        .send()
        .await
        .unwrap();
    assert!(post_res.status().is_success());

    // 7. Long-poll resolves with decoded Jetton Transfer!
    let tx_json = wait_task.await.unwrap();
    assert_eq!(tx_json["decoded"][0]["kind"], "jetton_transfer");
    assert_eq!(tx_json["decoded"][0]["amount"], "10000000");
    let tx_id = tx_json["id"].as_str().unwrap().to_string();

    // 8. Approve tx via Control API
    let approve_resp = client
        .post(format!("{base}/api/v1/requests/{tx_id}/approve"))
        .send()
        .await
        .unwrap();
    assert!(approve_resp.status().is_success());

    // 9. dApp receives signed BoC response on bridge!
    let tx_reply = tokio::time::timeout(Duration::from_secs(3), dapp_sub.rx.recv())
        .await
        .unwrap()
        .unwrap();
    let plain_reply = dapp
        .decrypt_from_base64(&tx_reply.message, &wallet_client_id)
        .unwrap();
    let rpc_resp: WalletRpcResponse = serde_json::from_slice(&plain_reply).unwrap();
    match rpc_resp {
        WalletRpcResponse::Success { id, result } => {
            assert_eq!(id, "e2e-tx-1");
            cell_from_boc_base64(result.as_str().unwrap()).expect("valid signed BoC");
        }
        other => panic!("expected Success response, got {other:?}"),
    }

    server_handle.abort();
}
