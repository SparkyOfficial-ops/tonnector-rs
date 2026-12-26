use tonnector_crypto::{
    compute_ton_proof_hash, crc32_schema, keypair_from_mnemonic, sign_data_bytes, sign_ton_proof,
    sign_ton_proof_corrupted, verify_sign_data_bytes, verify_ton_proof, SessionCrypto,
    SignDataKind, WalletKeypair,
};

#[test]
fn session_crypto_roundtrip_between_dapp_and_wallet() {
    let dapp = SessionCrypto::generate();
    let wallet = SessionCrypto::generate();

    let plaintext = br#"{"method":"sendTransaction","params":["{}"],"id":"1"}"#;
    let encrypted = dapp
        .encrypt_to_base64(plaintext, &wallet.session_id())
        .expect("encrypt");
    let decrypted = wallet
        .decrypt_from_base64(&encrypted, &dapp.session_id())
        .expect("decrypt");
    assert_eq!(decrypted, plaintext);

    // Wrong sender key must fail decryption
    let attacker = SessionCrypto::generate();
    assert!(wallet
        .decrypt_from_base64(&encrypted, &attacker.session_id())
        .is_err());
}

#[test]
fn deterministic_keypair_is_reproducible() {
    let kp0a = WalletKeypair::from_deterministic_index(0);
    let kp0b = WalletKeypair::from_deterministic_index(0);
    let kp1 = WalletKeypair::from_deterministic_index(1);
    assert_eq!(kp0a.public_key_bytes(), kp0b.public_key_bytes());
    assert_ne!(kp0a.public_key_bytes(), kp1.public_key_bytes());
}

#[test]
fn mnemonic_derivation_validates_word_count_and_is_deterministic() {
    let phrase = "abandon ability able about above absent absorb abstract absurd abuse access accident account accuse achieve acid acoustic acquire across act action actor actress actual";
    let kp1 = keypair_from_mnemonic(phrase).expect("valid 24 words");
    let kp2 = keypair_from_mnemonic(&phrase.to_uppercase()).expect("case insensitive");
    assert_eq!(kp1.public_key_bytes(), kp2.public_key_bytes());

    assert!(keypair_from_mnemonic("too few words").is_err());
}

#[test]
fn ton_proof_sign_and_verify_roundtrip() {
    let kp = WalletKeypair::from_deterministic_index(0);
    let address_hash = [0x42u8; 32];
    let domain = "app.tonnector.dev";
    let timestamp = 1_735_000_000u64;
    let payload = "nonce-e2e-login-12345";

    let proof = sign_ton_proof(&kp, 0, &address_hash, domain, timestamp, payload);
    assert_eq!(proof.domain.length_bytes, domain.len() as u32);
    assert_eq!(proof.domain.value, domain);

    verify_ton_proof(&kp.public_key_bytes(), 0, &address_hash, &proof)
        .expect("valid ton_proof should verify");

    // Wrong domain fails verification
    let mut tampered = proof.clone();
    tampered.domain.value = "evil.example.com".to_string();
    tampered.domain.length_bytes = tampered.domain.value.len() as u32;
    assert!(verify_ton_proof(&kp.public_key_bytes(), 0, &address_hash, &tampered).is_err());

    // Chaos Mode corrupted proof fails verification
    let corrupted = sign_ton_proof_corrupted(&kp, 0, &address_hash, domain, timestamp, payload);
    assert!(verify_ton_proof(&kp.public_key_bytes(), 0, &address_hash, &corrupted).is_err());

    // Hash is deterministic
    let h1 = compute_ton_proof_hash(0, &address_hash, domain, timestamp, payload);
    let h2 = compute_ton_proof_hash(0, &address_hash, domain, timestamp, payload);
    assert_eq!(h1, h2);
}

#[test]
fn sign_data_text_and_binary_roundtrip() {
    let kp = WalletKeypair::from_deterministic_index(3);
    let addr = [0x11u8; 32];
    let domain = "localhost";
    let ts = 1_735_100_000u64;

    let sig_txt = sign_data_bytes(&kp, 0, &addr, domain, ts, SignDataKind::Text, b"Hello TON!");
    verify_sign_data_bytes(
        &kp.public_key_bytes(),
        0,
        &addr,
        domain,
        ts,
        SignDataKind::Text,
        b"Hello TON!",
        &sig_txt,
    )
    .expect("text signData verifies");

    // Binary kind with text signature must fail
    assert!(verify_sign_data_bytes(
        &kp.public_key_bytes(),
        0,
        &addr,
        domain,
        ts,
        SignDataKind::Binary,
        b"Hello TON!",
        &sig_txt,
    )
    .is_err());

    let bin_payload = [0xde, 0xad, 0xbe, 0xef];
    let sig_bin = sign_data_bytes(
        &kp,
        0,
        &addr,
        domain,
        ts,
        SignDataKind::Binary,
        &bin_payload,
    );
    verify_sign_data_bytes(
        &kp.public_key_bytes(),
        0,
        &addr,
        domain,
        ts,
        SignDataKind::Binary,
        &bin_payload,
        &sig_bin,
    )
    .expect("binary signData verifies");

    assert_ne!(crc32_schema("transfer#0f8a7ea5 = Transfer;"), 0);
}
