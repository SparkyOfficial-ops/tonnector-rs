use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tonnector_bridge::{bridge_router, BridgeConfig, BridgeHub};
use tower::ServiceExt;

#[tokio::test]
async fn bridge_delivers_live_and_replays_by_last_event_id() {
    let hub = BridgeHub::new(BridgeConfig::default());
    let app = bridge_router(hub.clone(), None);

    // 1. Publish two messages before client subscribes
    let res1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/message?client_id=walletA&to=dapp1&ttl=60&topic=connect")
                .body(Body::from("ZW5jcnlwdGVkLTE="))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res1.status(), StatusCode::OK);

    let res2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/message?client_id=walletA&to=dapp1&ttl=60&topic=tx")
                .body(Body::from("ZW5jcnlwdGVkLTI="))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::OK);

    // 2. Subscribe with last_event_id=1 -> must only replay event #2
    let (mut sub, missed) = hub.subscribe(&["dapp1".to_string()], 1).unwrap();
    assert_eq!(missed.len(), 1);
    assert_eq!(missed[0].event_id, 2);
    assert_eq!(missed[0].message, "ZW5jcnlwdGVkLTI=");

    // 3. Publish live message #3 -> delivered immediately to active subscriber
    hub.publish(
        "walletA",
        "dapp1",
        "ZW5jcnlwdGVkLTM=".into(),
        Some(60),
        None,
    )
    .unwrap();
    let live = tokio::time::timeout(Duration::from_secs(2), sub.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(live.event_id, 3);
    assert_eq!(live.message, "ZW5jcnlwdGVkLTM=");
}

#[tokio::test(start_paused = true)]
async fn bridge_validates_ttl_and_expires_messages() {
    let hub = BridgeHub::new(BridgeConfig::default());
    let app = bridge_router(hub.clone(), None);

    let bad_ttl = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/message?client_id=a&to=b&ttl=0")
                .body(Body::from("payload"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_ttl.status(), StatusCode::BAD_REQUEST);

    // Publish with 1s TTL, advance paused clock past 1s, then purge -> no replay
    hub.publish("a", "b", "short-lived".into(), Some(1), None)
        .unwrap();
    tokio::time::advance(Duration::from_millis(1150)).await;
    let purged = hub.purge_expired();
    assert_eq!(purged, 1);

    let (_sub, missed) = hub.subscribe(&["b".into()], 0).unwrap();
    assert!(missed.is_empty());
}

#[tokio::test]
async fn sse_endpoint_streams_event_and_honors_chaos_force_drop() {
    let hub = BridgeHub::new(BridgeConfig::default());
    let app = bridge_router(hub.clone(), None);

    hub.publish("wallet1", "client99", "aGVsbG8=".into(), Some(60), None)
        .unwrap();

    let response = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/events?client_id=client99&last_event_id=0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let mut body = response.into_body();

    // First frame: `: connected`
    let chunk1 = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let s1 = String::from_utf8_lossy(chunk1.data_ref().unwrap());
    assert!(s1.contains("connected"));

    // Second frame: replayed message
    let chunk2 = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let s2 = String::from_utf8_lossy(chunk2.data_ref().unwrap());
    assert!(s2.contains("aGVsbG8="));
    assert!(s2.contains("wallet1"));

    // Chaos Mode force drop terminates stream cleanly
    hub.force_drop_all_sse();
    let end = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .unwrap();
    assert!(end.is_none());
}
