use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tonnector_crypto::{
    from_base64_flexible, keypair_from_mnemonic, sign_cell_hash, sign_data_bytes, sign_ton_proof,
    sign_ton_proof_corrupted, SessionCrypto, SignDataKind, WalletKeypair,
};
use tonnector_ton::{
    build_sign_data_cell, cell_from_boc_base64, cell_to_boc_base64, decode_payload_boc,
    format_nano_to_ton, sign_v4r2_transfer, sign_v5r1_transfer, wallet_v4r2_address,
    wallet_v4r2_id, wallet_v5r1_address, wallet_v5r1_id, DecodedPayload, OutgoingTransfer,
    TonAddress,
};
use uuid::Uuid;

use crate::{
    error_codes, AppRequest, ChaosConfig, ChaosUpdate, ConnectEventPayload, ConnectItemReply,
    ConnectItemRequest, CoreError, DappManifest, DeviceInfo, KeySource, Network, ParsedConnectUri,
    PolicyConfig, PolicyDecision, PolicyTarget, PolicyUpdate, Result, RpcErrorPayload,
    SendTransactionParams, SessionInfo, SignDataParams, WalletEvent, WalletProfile,
    WalletRpcResponse, WalletVersion,
};

/// Encrypted outbound message ready to be dispatched over the local TonConnect HTTP Bridge.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboundBridgeMessage {
    pub from: String,
    pub to: String,
    pub encrypted_base64: String,
    pub topic: String,
    pub delay_ms: u64,
}

/// Kind of request tracked in the wallet engine queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    Connect,
    SendTransaction,
    SignData,
}

/// Lifecycle status of a wallet request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Pending,
    Approved,
    Rejected,
    Failed,
}

/// Inspected outgoing message inside a `sendTransaction` request.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectedMessage {
    pub destination_input: String,
    pub address_raw: String,
    pub address_bounceable: String,
    pub address_non_bounceable: String,
    pub bounceable: bool,
    pub amount_nano: String,
    pub amount_ton: String,
    pub has_state_init: bool,
    pub payload_boc: Option<String>,
    pub state_init_boc: Option<String>,
    pub decoded: DecodedPayload,
}

/// Parsed & inspected `sendTransaction` details.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionInspection {
    pub valid_until: Option<u64>,
    pub valid_until_warning: Option<String>,
    pub network: Option<String>,
    pub from: Option<String>,
    pub total_amount_nano: String,
    pub total_amount_ton: String,
    pub messages: Vec<InspectedMessage>,
}

/// Connect request details shown in UI / Control API.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectInspection {
    pub manifest_url: String,
    pub manifest: DappManifest,
    pub domain: String,
    pub requests_ton_addr: bool,
    pub ton_proof_payload: Option<String>,
}

/// `signData` request details shown in UI / Control API.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignDataInspection {
    pub variant: String,
    pub preview: String,
    pub params: SignDataParams,
}

/// Publicly visible request record returned by Control API, WebSocket, Web UI, and TUI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletRequest {
    pub id: String,
    pub rpc_id: Option<String>,
    pub kind: RequestKind,
    pub status: RequestStatus,
    pub dapp_client_id: String,
    pub wallet_client_id: String,
    pub summary: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub connect: Option<ConnectInspection>,
    pub transaction: Option<TransactionInspection>,
    /// Flat array of decoded payloads for each message in a transaction (handy for E2E assertions).
    pub decoded: Vec<DecodedPayload>,
    pub sign_data: Option<SignDataInspection>,
    pub signed_boc: Option<String>,
    pub signature: Option<String>,
    pub error_code: Option<i32>,
    pub error_message: Option<String>,
}

/// Live events broadcast by [`WalletEngine`] to WebSocket clients, TUI, and long-poll waiters.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EngineEvent {
    RequestCreated { request: WalletRequest },
    RequestUpdated { request: WalletRequest },
    SessionConnected { session: SessionInfo },
    SessionDisconnected { dapp_client_id: String },
    WalletChanged { wallet: WalletProfile },
    PolicyChanged { policy: PolicyConfig },
    ChaosChanged { chaos: ChaosConfig },
}

/// Internal wallet profile holding private keypair alongside public metadata.
#[derive(Clone)]
pub(crate) struct InternalWallet {
    pub id: String,
    pub label: String,
    pub keypair: WalletKeypair,
    #[allow(dead_code)]
    pub key_source: KeySource,
    pub version: WalletVersion,
    pub network: Network,
    pub workchain: i32,
    pub seqno: u32,
}

impl InternalWallet {
    pub fn to_profile(&self) -> Result<WalletProfile> {
        let pk = self.keypair.public_key_bytes();
        let (addr, init, wallet_id) = match self.version {
            WalletVersion::V4R2 => {
                let (a, i) = wallet_v4r2_address(&pk, self.workchain)
                    .map_err(|e| CoreError::Ton(e.to_string()))?;
                (a, i, wallet_v4r2_id(self.workchain))
            }
            WalletVersion::V5R1 => {
                let (a, i) = wallet_v5r1_address(&pk, self.network.global_id(), self.workchain)
                    .map_err(|e| CoreError::Ton(e.to_string()))?;
                (
                    a,
                    i,
                    wallet_v5r1_id(self.network.global_id(), self.workchain, 0),
                )
            }
        };
        let state_init_boc =
            cell_to_boc_base64(&init).map_err(|e| CoreError::Ton(e.to_string()))?;
        let testnet = self.network.is_testnet();
        Ok(WalletProfile {
            id: self.id.clone(),
            label: self.label.clone(),
            version: self.version,
            network: self.network,
            workchain: self.workchain,
            wallet_id,
            public_key_hex: self.keypair.public_key_hex(),
            address_raw: addr.to_raw(),
            address_bounceable: addr.to_friendly(true, testnet),
            address_non_bounceable: addr.to_friendly(false, testnet),
            state_init_boc,
            seqno: self.seqno,
        })
    }

    pub fn address_hash(&self) -> Result<[u8; 32]> {
        let pk = self.keypair.public_key_bytes();
        let (addr, _) = match self.version {
            WalletVersion::V4R2 => wallet_v4r2_address(&pk, self.workchain),
            WalletVersion::V5R1 => {
                wallet_v5r1_address(&pk, self.network.global_id(), self.workchain)
            }
        }
        .map_err(|e| CoreError::Ton(e.to_string()))?;
        Ok(addr.hash)
    }
}

/// Internal session holding its dedicated [`SessionCrypto`] keypair.
pub(crate) struct InternalSession {
    pub info: SessionInfo,
    pub crypto: SessionCrypto,
}

/// Internal state stored behind `RwLock`.
pub(crate) struct EngineState {
    pub wallets: Vec<InternalWallet>,
    pub active_wallet_id: String,
    pub sessions: HashMap<String, InternalSession>, // keyed by dapp_client_id
    pub wallet_to_dapp: HashMap<String, String>,    // wallet_client_id -> dapp_client_id
    pub requests: Vec<WalletRequest>,
    pub pending_connect_crypto: HashMap<String, SessionCrypto>, // request_id -> SessionCrypto
    pub policy: PolicyConfig,
    pub chaos: ChaosConfig,
    pub next_event_id: u64,
}

/// Central thread-safe TonConnect 2.0 mock wallet engine.
#[derive(Clone)]
pub struct WalletEngine {
    pub(crate) state: Arc<RwLock<EngineState>>,
    pub(crate) events_tx: broadcast::Sender<EngineEvent>,
}

/// Initial configuration for creating a [`WalletEngine`].
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub network: Network,
    pub version: WalletVersion,
    pub workchain: i32,
    #[allow(dead_code)]
    pub key_source: KeySource,
    pub policy: PolicyConfig,
    pub chaos: ChaosConfig,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            network: Network::Testnet,
            version: WalletVersion::V4R2,
            workchain: 0,
            key_source: KeySource::Deterministic { index: 0 },
            policy: PolicyConfig::default(),
            chaos: ChaosConfig::default(),
        }
    }
}

impl WalletEngine {
    /// Construct a new [`WalletEngine`] pre-populated with default deterministic mock wallets.
    pub fn new(config: EngineConfig) -> Result<Self> {
        let primary_kp = derive_keypair(&config.key_source)?;
        let primary = InternalWallet {
            id: "wallet-0".to_string(),
            label: "Primary Mock Wallet".to_string(),
            keypair: primary_kp,
            key_source: config.key_source.clone(),
            version: config.version,
            network: config.network,
            workchain: config.workchain,
            seqno: 0,
        };

        let secondary_v4 = InternalWallet {
            id: "wallet-1".to_string(),
            label: "Secondary Wallet (#1)".to_string(),
            keypair: WalletKeypair::from_deterministic_index(1),
            key_source: KeySource::Deterministic { index: 1 },
            version: WalletVersion::V4R2,
            network: config.network,
            workchain: config.workchain,
            seqno: 0,
        };

        let secondary_w5 = InternalWallet {
            id: "wallet-w5".to_string(),
            label: "Wallet W5 (v5r1 #2)".to_string(),
            keypair: WalletKeypair::from_deterministic_index(2),
            key_source: KeySource::Deterministic { index: 2 },
            version: WalletVersion::V5R1,
            network: config.network,
            workchain: config.workchain,
            seqno: 0,
        };

        let (events_tx, _) = broadcast::channel(512);
        let state = EngineState {
            wallets: vec![primary, secondary_v4, secondary_w5],
            active_wallet_id: "wallet-0".to_string(),
            sessions: HashMap::new(),
            wallet_to_dapp: HashMap::new(),
            requests: Vec::new(),
            pending_connect_crypto: HashMap::new(),
            policy: config.policy,
            chaos: config.chaos,
            next_event_id: 1,
        };

        Ok(Self {
            state: Arc::new(RwLock::new(state)),
            events_tx,
        })
    }

    /// Subscribe to live [`EngineEvent`] notifications.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.events_tx.subscribe()
    }

    /// Return the currently active wallet profile.
    pub fn active_wallet(&self) -> Result<WalletProfile> {
        let guard = self.state.read();
        let w = guard
            .wallets
            .iter()
            .find(|w| w.id == guard.active_wallet_id)
            .ok_or_else(|| CoreError::WalletNotFound(guard.active_wallet_id.clone()))?;
        w.to_profile()
    }

    /// List all configured wallet profiles.
    pub fn list_wallets(&self) -> Result<Vec<WalletProfile>> {
        let guard = self.state.read();
        guard.wallets.iter().map(|w| w.to_profile()).collect()
    }

    /// Switch active wallet, version, or network.
    pub fn select_wallet(
        &self,
        wallet_id: Option<&str>,
        network: Option<Network>,
        version: Option<WalletVersion>,
    ) -> Result<WalletProfile> {
        let profile = {
            let mut guard = self.state.write();
            if let Some(id) = wallet_id {
                if !guard.wallets.iter().any(|w| w.id == id) {
                    return Err(CoreError::WalletNotFound(id.to_string()));
                }
                guard.active_wallet_id = id.to_string();
            }
            let active_id = guard.active_wallet_id.clone();
            let w = guard
                .wallets
                .iter_mut()
                .find(|w| w.id == active_id)
                .ok_or(CoreError::WalletNotFound(active_id))?;
            if let Some(net) = network {
                w.network = net;
            }
            if let Some(ver) = version {
                w.version = ver;
            }
            w.to_profile()?
        };
        let _ = self.events_tx.send(EngineEvent::WalletChanged {
            wallet: profile.clone(),
        });
        Ok(profile)
    }

    /// Import or create a new custom wallet profile from seed index, private key hex, or 24-word mnemonic.
    pub fn add_wallet(
        &self,
        label: String,
        version: WalletVersion,
        network: Network,
        workchain: i32,
        key_source: KeySource,
        activate: bool,
    ) -> Result<WalletProfile> {
        let keypair = derive_keypair(&key_source)?;
        let id = format!("wallet-{}", &Uuid::new_v4().to_string()[..8]);
        let internal = InternalWallet {
            id: id.clone(),
            label,
            keypair,
            key_source,
            version,
            network,
            workchain,
            seqno: 0,
        };
        let profile = internal.to_profile()?;
        {
            let mut guard = self.state.write();
            guard.wallets.push(internal);
            if activate {
                guard.active_wallet_id = id;
            }
        }
        if activate {
            let _ = self.events_tx.send(EngineEvent::WalletChanged {
                wallet: profile.clone(),
            });
        }
        Ok(profile)
    }

    /// Get current policy configuration.
    pub fn policy(&self) -> PolicyConfig {
        self.state.read().policy.clone()
    }

    /// Update automation policy configuration.
    pub fn update_policy(&self, update: PolicyUpdate) -> PolicyConfig {
        let updated = {
            let mut guard = self.state.write();
            guard.policy.apply_update(update);
            guard.policy.clone()
        };
        let _ = self.events_tx.send(EngineEvent::PolicyChanged {
            policy: updated.clone(),
        });
        updated
    }

    /// Get current Chaos Mode configuration.
    pub fn chaos(&self) -> ChaosConfig {
        self.state.read().chaos.clone()
    }

    /// Update Chaos Mode configuration.
    pub fn update_chaos(&self, update: ChaosUpdate) -> ChaosConfig {
        let updated = {
            let mut guard = self.state.write();
            guard.chaos.apply_update(update);
            guard.chaos.clone()
        };
        let _ = self.events_tx.send(EngineEvent::ChaosChanged {
            chaos: updated.clone(),
        });
        updated
    }

    /// Return all active and historical sessions.
    pub fn list_sessions(&self) -> Vec<SessionInfo> {
        let guard = self.state.read();
        let mut list: Vec<SessionInfo> = guard.sessions.values().map(|s| s.info.clone()).collect();
        list.sort_by_key(|b| std::cmp::Reverse(b.connected_at));
        list
    }

    /// Return all wallet requests (newest first).
    pub fn list_requests(&self) -> Vec<WalletRequest> {
        let guard = self.state.read();
        guard.requests.iter().rev().cloned().collect()
    }

    /// Fetch a single request by ID.
    pub fn get_request(&self, id: &str) -> Result<WalletRequest> {
        let guard = self.state.read();
        guard
            .requests
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or_else(|| CoreError::RequestNotFound(id.to_string()))
    }

    /// Register a new TonConnect `connect` request parsed from `/tc` or manual URI paste.
    ///
    /// Returns the created [`WalletRequest`] and an optional immediate [`OutboundBridgeMessage`]
    /// if the active policy is `auto-approve`, `auto-reject`, or matched a scripted rule.
    pub fn open_connect_request(
        &self,
        parsed: ParsedConnectUri,
        manifest: DappManifest,
    ) -> Result<(WalletRequest, Option<OutboundBridgeMessage>)> {
        let crypto = SessionCrypto::generate();
        let wallet_client_id = crypto.session_id();
        let req_id = Uuid::new_v4().to_string();

        let mut requests_ton_addr = false;
        let mut ton_proof_payload = None;
        for item in &parsed.request.items {
            match item {
                ConnectItemRequest::TonAddr => requests_ton_addr = true,
                ConnectItemRequest::TonProof { payload } => {
                    ton_proof_payload = Some(payload.clone());
                }
                ConnectItemRequest::Unknown => {}
            }
        }
        let domain = manifest.domain();
        let summary = if ton_proof_payload.is_some() {
            format!("Connect {} (+ ton_proof)", manifest.name)
        } else {
            format!("Connect {}", manifest.name)
        };

        let request = WalletRequest {
            id: req_id.clone(),
            rpc_id: None,
            kind: RequestKind::Connect,
            status: RequestStatus::Pending,
            dapp_client_id: parsed.client_id.clone(),
            wallet_client_id: wallet_client_id.clone(),
            summary,
            created_at: Utc::now(),
            resolved_at: None,
            connect: Some(ConnectInspection {
                manifest_url: parsed.request.manifest_url.clone(),
                manifest,
                domain,
                requests_ton_addr,
                ton_proof_payload,
            }),
            transaction: None,
            decoded: Vec::new(),
            sign_data: None,
            signed_boc: None,
            signature: None,
            error_code: None,
            error_message: None,
        };

        let decision = {
            let mut guard = self.state.write();
            guard.pending_connect_crypto.insert(req_id.clone(), crypto);
            guard.requests.push(request.clone());
            guard.policy.evaluate(PolicyTarget::Connect)
        };

        let _ = self.events_tx.send(EngineEvent::RequestCreated {
            request: request.clone(),
        });

        match decision {
            PolicyDecision::Manual => Ok((request, None)),
            PolicyDecision::Approve { delay_ms } => {
                let (updated, mut outbound) = self.approve_request(&req_id)?;
                outbound.delay_ms = outbound.delay_ms.saturating_add(delay_ms);
                Ok((updated, Some(outbound)))
            }
            PolicyDecision::Reject {
                code,
                message,
                delay_ms,
            } => {
                let (updated, mut outbound) = self.reject_request(&req_id, code, &message)?;
                outbound.delay_ms = outbound.delay_ms.saturating_add(delay_ms);
                Ok((updated, Some(outbound)))
            }
        }
    }

    /// Handle an encrypted bridge payload sent from a dApp (`from`) to one of our mock sessions (`to`).
    ///
    /// Returns `Ok(None)` if `to` does not belong to a known local mock wallet session.
    pub fn handle_dapp_bridge_message(
        &self,
        from_dapp_id: &str,
        to_wallet_id: &str,
        encrypted_b64: &str,
    ) -> Result<Option<(Option<WalletRequest>, Option<OutboundBridgeMessage>)>> {
        let from_norm = from_dapp_id.trim().to_ascii_lowercase();
        let to_norm = to_wallet_id.trim().to_ascii_lowercase();

        let (plaintext, testnet) = {
            let guard = self.state.read();
            let Some(dapp_key) = guard.wallet_to_dapp.get(&to_norm) else {
                return Ok(None);
            };
            if dapp_key != &from_norm {
                return Ok(None);
            }
            let Some(session) = guard.sessions.get(&from_norm) else {
                return Ok(None);
            };
            let plain = session
                .crypto
                .decrypt_from_base64(encrypted_b64, &from_norm)
                .map_err(|e| CoreError::Crypto(e.to_string()))?;
            (plain, session.info.network.is_testnet())
        };

        let app_req: AppRequest = serde_json::from_slice(&plaintext)?;
        match app_req.method.as_str() {
            "disconnect" => {
                let outbound = self.handle_dapp_disconnect(&from_norm, &app_req.id)?;
                Ok(Some((None, Some(outbound))))
            }
            "sendTransaction" => {
                let params = parse_send_tx_params(&app_req)?;
                let (req, outbound) = self
                    .enqueue_send_transaction(&from_norm, &to_norm, app_req.id, params, testnet)?;
                Ok(Some((Some(req), outbound)))
            }
            "signData" => {
                let params = parse_sign_data_params(&app_req)?;
                let (req, outbound) =
                    self.enqueue_sign_data(&from_norm, &to_norm, app_req.id, params)?;
                Ok(Some((Some(req), outbound)))
            }
            other => {
                let resp = WalletRpcResponse::err(
                    app_req.id,
                    error_codes::METHOD_NOT_SUPPORTED,
                    format!("Unsupported method: {other}"),
                );
                let outbound = self.encrypt_for_session(&from_norm, &resp, "response")?;
                Ok(Some((None, Some(outbound))))
            }
        }
    }

    fn handle_dapp_disconnect(
        &self,
        dapp_client_id: &str,
        rpc_id: &str,
    ) -> Result<OutboundBridgeMessage> {
        let resp = WalletRpcResponse::ok(rpc_id, serde_json::json!({}));
        let outbound = self.encrypt_for_session(dapp_client_id, &resp, "disconnect")?;
        {
            let mut guard = self.state.write();
            if let Some(session) = guard.sessions.get_mut(dapp_client_id) {
                session.info.active = false;
            }
        }
        let _ = self.events_tx.send(EngineEvent::SessionDisconnected {
            dapp_client_id: dapp_client_id.to_string(),
        });
        Ok(outbound)
    }

    /// Initiate a wallet-side `disconnect` event toward a connected dApp (also used by Chaos Mode).
    pub fn disconnect_session(&self, dapp_client_id: &str) -> Result<OutboundBridgeMessage> {
        let dapp_norm = dapp_client_id.trim().to_ascii_lowercase();
        let event_id = {
            let mut guard = self.state.write();
            let id = guard.next_event_id;
            guard.next_event_id += 1;
            if let Some(session) = guard.sessions.get_mut(&dapp_norm) {
                session.info.active = false;
                session.info.last_event_id = id;
            } else {
                return Err(CoreError::SessionNotFound(dapp_norm));
            }
            id
        };
        let ev = WalletEvent::Disconnect {
            id: event_id,
            payload: serde_json::json!({}),
        };
        let outbound = self.encrypt_for_session(&dapp_norm, &ev, "disconnect")?;
        let _ = self.events_tx.send(EngineEvent::SessionDisconnected {
            dapp_client_id: dapp_norm,
        });
        Ok(outbound)
    }

    fn enqueue_send_transaction(
        &self,
        dapp_client_id: &str,
        wallet_client_id: &str,
        rpc_id: String,
        params: SendTransactionParams,
        testnet: bool,
    ) -> Result<(WalletRequest, Option<OutboundBridgeMessage>)> {
        let now_secs = Utc::now().timestamp() as u64;
        let valid_until_warning = params.valid_until.and_then(|vu| {
            if vu <= now_secs {
                Some(format!("validUntil ({vu}) is already expired!"))
            } else if vu > now_secs + 86_400 {
                Some(format!("validUntil ({vu}) is more than 24h in the future"))
            } else {
                None
            }
        });

        let mut inspected_messages = Vec::with_capacity(params.messages.len());
        let mut decoded_list = Vec::with_capacity(params.messages.len());
        let mut total_nano: u128 = 0;

        for msg in &params.messages {
            let parsed_addr = TonAddress::parse(&msg.address)
                .map_err(|e| CoreError::Ton(format!("invalid message destination: {e}")))?;
            let formats = parsed_addr.formats(testnet);
            let nano: u128 =
                msg.amount.trim().parse().map_err(|_| {
                    CoreError::Ton(format!("invalid nanoton amount: {}", msg.amount))
                })?;
            total_nano = total_nano.saturating_add(nano);
            let amount_ton = format_nano_to_ton(&msg.amount).unwrap_or_else(|_| msg.amount.clone());
            let decoded = decode_payload_boc(msg.payload.as_deref(), testnet);
            let bounceable = if msg.state_init.is_some() {
                false
            } else {
                parsed_addr.bounceable
            };
            decoded_list.push(decoded.clone());
            inspected_messages.push(InspectedMessage {
                destination_input: msg.address.clone(),
                address_raw: formats.raw,
                address_bounceable: formats.bounceable,
                address_non_bounceable: formats.non_bounceable,
                bounceable,
                amount_nano: msg.amount.clone(),
                amount_ton,
                has_state_init: msg.state_init.is_some(),
                payload_boc: msg.payload.clone(),
                state_init_boc: msg.state_init.clone(),
                decoded,
            });
        }

        let total_amount_nano = total_nano.to_string();
        let total_amount_ton =
            format_nano_to_ton(&total_amount_nano).unwrap_or_else(|_| total_amount_nano.clone());
        let summary = format!(
            "Send {} TON ({} msg{})",
            total_amount_ton,
            inspected_messages.len(),
            if inspected_messages.len() == 1 {
                ""
            } else {
                "s"
            }
        );

        let req_id = Uuid::new_v4().to_string();
        let request = WalletRequest {
            id: req_id.clone(),
            rpc_id: Some(rpc_id),
            kind: RequestKind::SendTransaction,
            status: RequestStatus::Pending,
            dapp_client_id: dapp_client_id.to_string(),
            wallet_client_id: wallet_client_id.to_string(),
            summary,
            created_at: Utc::now(),
            resolved_at: None,
            connect: None,
            transaction: Some(TransactionInspection {
                valid_until: params.valid_until,
                valid_until_warning,
                network: params.network,
                from: params.from,
                total_amount_nano,
                total_amount_ton,
                messages: inspected_messages,
            }),
            decoded: decoded_list,
            sign_data: None,
            signed_boc: None,
            signature: None,
            error_code: None,
            error_message: None,
        };

        let (decision, forced_err) = {
            let mut guard = self.state.write();
            guard.requests.push(request.clone());
            let forced = guard.chaos.force_error_code.map(|code| {
                (
                    code,
                    guard
                        .chaos
                        .force_error_message
                        .clone()
                        .unwrap_or_else(|| format!("Chaos forced error ({code})")),
                )
            });
            let dec = guard.policy.evaluate(PolicyTarget::Tx);
            (dec, forced)
        };

        let _ = self.events_tx.send(EngineEvent::RequestCreated {
            request: request.clone(),
        });

        if let Some((code, msg)) = forced_err {
            let (updated, outbound) = self.reject_request(&req_id, code, &msg)?;
            return Ok((updated, Some(outbound)));
        }

        match decision {
            PolicyDecision::Manual => Ok((request, None)),
            PolicyDecision::Approve { delay_ms } => {
                let (updated, mut outbound) = self.approve_request(&req_id)?;
                outbound.delay_ms = outbound.delay_ms.saturating_add(delay_ms);
                Ok((updated, Some(outbound)))
            }
            PolicyDecision::Reject {
                code,
                message,
                delay_ms,
            } => {
                let (updated, mut outbound) = self.reject_request(&req_id, code, &message)?;
                outbound.delay_ms = outbound.delay_ms.saturating_add(delay_ms);
                Ok((updated, Some(outbound)))
            }
        }
    }

    fn enqueue_sign_data(
        &self,
        dapp_client_id: &str,
        wallet_client_id: &str,
        rpc_id: String,
        params: SignDataParams,
    ) -> Result<(WalletRequest, Option<OutboundBridgeMessage>)> {
        let (variant, preview) = match &params {
            SignDataParams::Text { text, .. } => ("text".to_string(), text.clone()),
            SignDataParams::Binary { bytes, .. } => ("binary".to_string(), bytes.clone()),
            SignDataParams::Cell { schema, .. } => ("cell".to_string(), schema.clone()),
        };

        let req_id = Uuid::new_v4().to_string();
        let request = WalletRequest {
            id: req_id.clone(),
            rpc_id: Some(rpc_id),
            kind: RequestKind::SignData,
            status: RequestStatus::Pending,
            dapp_client_id: dapp_client_id.to_string(),
            wallet_client_id: wallet_client_id.to_string(),
            summary: format!("Sign {variant} data"),
            created_at: Utc::now(),
            resolved_at: None,
            connect: None,
            transaction: None,
            decoded: Vec::new(),
            sign_data: Some(SignDataInspection {
                variant,
                preview,
                params,
            }),
            signed_boc: None,
            signature: None,
            error_code: None,
            error_message: None,
        };

        let decision = {
            let mut guard = self.state.write();
            guard.requests.push(request.clone());
            guard.policy.evaluate(PolicyTarget::SignData)
        };

        let _ = self.events_tx.send(EngineEvent::RequestCreated {
            request: request.clone(),
        });

        match decision {
            PolicyDecision::Manual => Ok((request, None)),
            PolicyDecision::Approve { delay_ms } => {
                let (updated, mut outbound) = self.approve_request(&req_id)?;
                outbound.delay_ms = outbound.delay_ms.saturating_add(delay_ms);
                Ok((updated, Some(outbound)))
            }
            PolicyDecision::Reject {
                code,
                message,
                delay_ms,
            } => {
                let (updated, mut outbound) = self.reject_request(&req_id, code, &message)?;
                outbound.delay_ms = outbound.delay_ms.saturating_add(delay_ms);
                Ok((updated, Some(outbound)))
            }
        }
    }

    /// Approve a pending `connect`, `sendTransaction`, or `signData` request.
    pub fn approve_request(
        &self,
        request_id: &str,
    ) -> Result<(WalletRequest, OutboundBridgeMessage)> {
        let req_snapshot = self.get_request(request_id)?;
        if req_snapshot.status != RequestStatus::Pending {
            return Err(CoreError::RequestAlreadyResolved(
                request_id.to_string(),
                format!("{:?}", req_snapshot.status),
            ));
        }

        match req_snapshot.kind {
            RequestKind::Connect => self.approve_connect(request_id),
            RequestKind::SendTransaction => self.approve_send_transaction(request_id),
            RequestKind::SignData => self.approve_sign_data(request_id),
        }
    }

    fn approve_connect(&self, request_id: &str) -> Result<(WalletRequest, OutboundBridgeMessage)> {
        let (updated_req, session_info, outbound) = {
            let mut guard = self.state.write();
            let corrupt_proof = guard.chaos.corrupt_ton_proof;
            let latency_ms = guard.chaos.latency_ms;
            let active_id = guard.active_wallet_id.clone();
            let wallet = guard
                .wallets
                .iter()
                .find(|w| w.id == active_id)
                .ok_or(CoreError::WalletNotFound(active_id))?
                .clone();
            let profile = wallet.to_profile()?;
            let addr_hash = wallet.address_hash()?;

            let crypto = guard
                .pending_connect_crypto
                .remove(request_id)
                .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;

            let event_id = guard.next_event_id;
            guard.next_event_id += 1;

            let req = guard
                .requests
                .iter_mut()
                .find(|r| r.id == request_id)
                .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;

            let connect_info = req
                .connect
                .clone()
                .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;

            let mut items = vec![ConnectItemReply::TonAddr {
                address: profile.address_raw.clone(),
                network: profile.network.chain_id_str().to_string(),
                wallet_state_init: profile.state_init_boc.clone(),
                public_key: profile.public_key_hex.clone(),
            }];

            if let Some(payload) = &connect_info.ton_proof_payload {
                let ts = Utc::now().timestamp() as u64;
                let proof = if corrupt_proof {
                    sign_ton_proof_corrupted(
                        &wallet.keypair,
                        wallet.workchain,
                        &addr_hash,
                        &connect_info.domain,
                        ts,
                        payload,
                    )
                } else {
                    sign_ton_proof(
                        &wallet.keypair,
                        wallet.workchain,
                        &addr_hash,
                        &connect_info.domain,
                        ts,
                        payload,
                    )
                };
                items.push(ConnectItemReply::TonProof { proof });
            }

            let event = WalletEvent::Connect {
                id: event_id,
                payload: ConnectEventPayload {
                    items,
                    device: DeviceInfo::tonnector_default(wallet.version.max_messages()),
                },
            };

            let plaintext = serde_json::to_vec(&event)?;
            let encrypted_base64 = crypto
                .encrypt_to_base64(&plaintext, &req.dapp_client_id)
                .map_err(|e| CoreError::Crypto(e.to_string()))?;

            let outbound = OutboundBridgeMessage {
                from: crypto.session_id(),
                to: req.dapp_client_id.clone(),
                encrypted_base64,
                topic: "connect".to_string(),
                delay_ms: latency_ms,
            };

            req.status = RequestStatus::Approved;
            req.resolved_at = Some(Utc::now());
            let updated_req = req.clone();

            let dapp_id = updated_req.dapp_client_id.clone();

            let session_info = SessionInfo {
                wallet_client_id: crypto.session_id(),
                dapp_client_id: dapp_id.clone(),
                wallet_id: profile.id.clone(),
                wallet_address_raw: profile.address_raw.clone(),
                wallet_address_friendly: profile.address_non_bounceable.clone(),
                wallet_version: profile.version,
                network: profile.network,
                manifest_url: connect_info.manifest_url,
                manifest: connect_info.manifest,
                domain: connect_info.domain,
                last_event_id: event_id,
                connected_at: Utc::now(),
                active: true,
            };

            guard
                .wallet_to_dapp
                .insert(crypto.session_id(), dapp_id.clone());
            guard.sessions.insert(
                dapp_id,
                InternalSession {
                    info: session_info.clone(),
                    crypto,
                },
            );

            (updated_req, session_info, outbound)
        };

        let _ = self.events_tx.send(EngineEvent::SessionConnected {
            session: session_info,
        });
        let _ = self.events_tx.send(EngineEvent::RequestUpdated {
            request: updated_req.clone(),
        });

        Ok((updated_req, outbound))
    }

    fn approve_send_transaction(
        &self,
        request_id: &str,
    ) -> Result<(WalletRequest, OutboundBridgeMessage)> {
        let (updated_req, outbound) = {
            let mut guard = self.state.write();
            let latency_ms = guard.chaos.latency_ms;
            let active_id = guard.active_wallet_id.clone();

            let req_idx = guard
                .requests
                .iter()
                .position(|r| r.id == request_id)
                .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;

            let req_clone = guard.requests[req_idx].clone();
            let tx_info = req_clone
                .transaction
                .clone()
                .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;
            let rpc_id = req_clone.rpc_id.clone().unwrap_or_default();

            let wallet_idx = guard
                .wallets
                .iter()
                .position(|w| w.id == active_id)
                .ok_or(CoreError::WalletNotFound(active_id))?;

            let transfers: Result<Vec<OutgoingTransfer>> = tx_info
                .messages
                .iter()
                .map(|m| {
                    let destination = TonAddress::parse(&m.address_raw)
                        .map_err(|e| CoreError::Ton(e.to_string()))?;
                    let amount_nano: u128 = m
                        .amount_nano
                        .parse()
                        .map_err(|_| CoreError::Ton(format!("bad amount: {}", m.amount_nano)))?;
                    let payload = m
                        .payload_boc
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(cell_from_boc_base64)
                        .transpose()
                        .map_err(|e| CoreError::Ton(e.to_string()))?;
                    let state_init = m
                        .state_init_boc
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(cell_from_boc_base64)
                        .transpose()
                        .map_err(|e| CoreError::Ton(e.to_string()))?;
                    Ok(OutgoingTransfer {
                        destination,
                        amount_nano,
                        bounce: m.bounceable,
                        state_init,
                        payload,
                        send_mode: 3,
                    })
                })
                .collect();
            let transfers = transfers?;

            let valid_until = tx_info
                .valid_until
                .unwrap_or_else(|| (Utc::now().timestamp() as u64) + 300)
                .min(u32::MAX as u64) as u32;

            let wallet = &mut guard.wallets[wallet_idx];
            let signed_boc = match wallet.version {
                WalletVersion::V4R2 => sign_v4r2_transfer(
                    &wallet.keypair,
                    wallet.workchain,
                    wallet.seqno,
                    valid_until,
                    &transfers,
                ),
                WalletVersion::V5R1 => sign_v5r1_transfer(
                    &wallet.keypair,
                    wallet.network.global_id(),
                    wallet.workchain,
                    wallet.seqno,
                    valid_until,
                    &transfers,
                ),
            }
            .map_err(|e| CoreError::Ton(e.to_string()))?;

            wallet.seqno = wallet.seqno.saturating_add(1);

            let session = guard
                .sessions
                .get(&req_clone.dapp_client_id)
                .ok_or_else(|| CoreError::SessionNotFound(req_clone.dapp_client_id.clone()))?;

            let rpc_resp =
                WalletRpcResponse::ok(rpc_id, serde_json::Value::String(signed_boc.clone()));
            let plaintext = serde_json::to_vec(&rpc_resp)?;
            let encrypted_base64 = session
                .crypto
                .encrypt_to_base64(&plaintext, &req_clone.dapp_client_id)
                .map_err(|e| CoreError::Crypto(e.to_string()))?;

            let outbound = OutboundBridgeMessage {
                from: session.crypto.session_id(),
                to: req_clone.dapp_client_id.clone(),
                encrypted_base64,
                topic: "sendTransaction".to_string(),
                delay_ms: latency_ms,
            };

            let req = &mut guard.requests[req_idx];
            req.status = RequestStatus::Approved;
            req.resolved_at = Some(Utc::now());
            req.signed_boc = Some(signed_boc);
            (req.clone(), outbound)
        };

        let _ = self.events_tx.send(EngineEvent::RequestUpdated {
            request: updated_req.clone(),
        });

        Ok((updated_req, outbound))
    }

    fn approve_sign_data(
        &self,
        request_id: &str,
    ) -> Result<(WalletRequest, OutboundBridgeMessage)> {
        let (updated_req, outbound) = {
            let mut guard = self.state.write();
            let latency_ms = guard.chaos.latency_ms;
            let active_id = guard.active_wallet_id.clone();

            let req_idx = guard
                .requests
                .iter()
                .position(|r| r.id == request_id)
                .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;

            let req_clone = guard.requests[req_idx].clone();
            let sign_info = req_clone
                .sign_data
                .clone()
                .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;
            let rpc_id = req_clone.rpc_id.clone().unwrap_or_default();

            let wallet = guard
                .wallets
                .iter()
                .find(|w| w.id == active_id)
                .ok_or(CoreError::WalletNotFound(active_id))?
                .clone();
            let profile = wallet.to_profile()?;
            let addr_hash = wallet.address_hash()?;

            let session = guard
                .sessions
                .get(&req_clone.dapp_client_id)
                .ok_or_else(|| CoreError::SessionNotFound(req_clone.dapp_client_id.clone()))?;

            let domain = session.info.domain.clone();
            let timestamp = Utc::now().timestamp() as u64;

            let signature = match &sign_info.params {
                SignDataParams::Text { text, .. } => sign_data_bytes(
                    &wallet.keypair,
                    wallet.workchain,
                    &addr_hash,
                    &domain,
                    timestamp,
                    SignDataKind::Text,
                    text.as_bytes(),
                ),
                SignDataParams::Binary { bytes, .. } => {
                    let raw = from_base64_flexible(bytes)
                        .map_err(|e| CoreError::Crypto(e.to_string()))?;
                    sign_data_bytes(
                        &wallet.keypair,
                        wallet.workchain,
                        &addr_hash,
                        &domain,
                        timestamp,
                        SignDataKind::Binary,
                        &raw,
                    )
                }
                SignDataParams::Cell { schema, cell, .. } => {
                    let payload_cell =
                        cell_from_boc_base64(cell).map_err(|e| CoreError::Ton(e.to_string()))?;
                    let user_addr = TonAddress::new(wallet.workchain, addr_hash);
                    let signing_cell =
                        build_sign_data_cell(schema, timestamp, &user_addr, &domain, payload_cell)
                            .map_err(|e| CoreError::Ton(e.to_string()))?;
                    sign_cell_hash(&wallet.keypair, &signing_cell.hash())
                }
            };

            let result_json = serde_json::json!({
                "signature": signature,
                "address": profile.address_raw,
                "timestamp": timestamp,
                "domain": domain,
                "payload": sign_info.params,
            });

            let rpc_resp = WalletRpcResponse::ok(rpc_id, result_json);
            let plaintext = serde_json::to_vec(&rpc_resp)?;
            let encrypted_base64 = session
                .crypto
                .encrypt_to_base64(&plaintext, &req_clone.dapp_client_id)
                .map_err(|e| CoreError::Crypto(e.to_string()))?;

            let outbound = OutboundBridgeMessage {
                from: session.crypto.session_id(),
                to: req_clone.dapp_client_id.clone(),
                encrypted_base64,
                topic: "signData".to_string(),
                delay_ms: latency_ms,
            };

            let req = &mut guard.requests[req_idx];
            req.status = RequestStatus::Approved;
            req.resolved_at = Some(Utc::now());
            req.signature = Some(signature);
            (req.clone(), outbound)
        };

        let _ = self.events_tx.send(EngineEvent::RequestUpdated {
            request: updated_req.clone(),
        });

        Ok((updated_req, outbound))
    }

    /// Reject a pending request with a TonConnect error code (e.g. `300`) and message.
    pub fn reject_request(
        &self,
        request_id: &str,
        code: i32,
        message: &str,
    ) -> Result<(WalletRequest, OutboundBridgeMessage)> {
        let (updated_req, outbound) = {
            let mut guard = self.state.write();
            let latency_ms = guard.chaos.latency_ms;
            let req_idx = guard
                .requests
                .iter()
                .position(|r| r.id == request_id)
                .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;

            if guard.requests[req_idx].status != RequestStatus::Pending {
                return Err(CoreError::RequestAlreadyResolved(
                    request_id.to_string(),
                    format!("{:?}", guard.requests[req_idx].status),
                ));
            }

            let req_clone = guard.requests[req_idx].clone();
            let outbound = match req_clone.kind {
                RequestKind::Connect => {
                    let crypto = guard
                        .pending_connect_crypto
                        .remove(request_id)
                        .ok_or_else(|| CoreError::RequestNotFound(request_id.to_string()))?;
                    let event_id = guard.next_event_id;
                    guard.next_event_id += 1;
                    let ev = WalletEvent::ConnectError {
                        id: event_id,
                        payload: RpcErrorPayload {
                            code,
                            message: message.to_string(),
                        },
                    };
                    let plaintext = serde_json::to_vec(&ev)?;
                    let encrypted_base64 = crypto
                        .encrypt_to_base64(&plaintext, &req_clone.dapp_client_id)
                        .map_err(|e| CoreError::Crypto(e.to_string()))?;
                    OutboundBridgeMessage {
                        from: crypto.session_id(),
                        to: req_clone.dapp_client_id.clone(),
                        encrypted_base64,
                        topic: "connect_error".to_string(),
                        delay_ms: latency_ms,
                    }
                }
                RequestKind::SendTransaction | RequestKind::SignData => {
                    let session =
                        guard
                            .sessions
                            .get(&req_clone.dapp_client_id)
                            .ok_or_else(|| {
                                CoreError::SessionNotFound(req_clone.dapp_client_id.clone())
                            })?;
                    let rpc_id = req_clone.rpc_id.clone().unwrap_or_default();
                    let resp = WalletRpcResponse::err(rpc_id, code, message);
                    let plaintext = serde_json::to_vec(&resp)?;
                    let encrypted_base64 = session
                        .crypto
                        .encrypt_to_base64(&plaintext, &req_clone.dapp_client_id)
                        .map_err(|e| CoreError::Crypto(e.to_string()))?;
                    OutboundBridgeMessage {
                        from: session.crypto.session_id(),
                        to: req_clone.dapp_client_id.clone(),
                        encrypted_base64,
                        topic: "error".to_string(),
                        delay_ms: latency_ms,
                    }
                }
            };

            let req = &mut guard.requests[req_idx];
            req.status = RequestStatus::Rejected;
            req.resolved_at = Some(Utc::now());
            req.error_code = Some(code);
            req.error_message = Some(message.to_string());
            (req.clone(), outbound)
        };

        let _ = self.events_tx.send(EngineEvent::RequestUpdated {
            request: updated_req.clone(),
        });

        Ok((updated_req, outbound))
    }

    fn encrypt_for_session<T: Serialize>(
        &self,
        dapp_client_id: &str,
        payload: &T,
        topic: &str,
    ) -> Result<OutboundBridgeMessage> {
        let guard = self.state.read();
        let session = guard
            .sessions
            .get(dapp_client_id)
            .ok_or_else(|| CoreError::SessionNotFound(dapp_client_id.to_string()))?;
        let plaintext = serde_json::to_vec(payload)?;
        let encrypted_base64 = session
            .crypto
            .encrypt_to_base64(&plaintext, dapp_client_id)
            .map_err(|e| CoreError::Crypto(e.to_string()))?;
        Ok(OutboundBridgeMessage {
            from: session.crypto.session_id(),
            to: dapp_client_id.to_string(),
            encrypted_base64,
            topic: topic.to_string(),
            delay_ms: guard.chaos.latency_ms,
        })
    }
}

fn derive_keypair(source: &KeySource) -> Result<WalletKeypair> {
    match source {
        KeySource::Deterministic { index } => Ok(WalletKeypair::from_deterministic_index(*index)),
        KeySource::PrivateKeyHex { hex } => {
            WalletKeypair::from_seed_hex(hex).map_err(|e| CoreError::Crypto(e.to_string()))
        }
        KeySource::Mnemonic { words } => {
            keypair_from_mnemonic(words).map_err(|e| CoreError::Crypto(e.to_string()))
        }
    }
}

fn parse_send_tx_params(req: &AppRequest) -> Result<SendTransactionParams> {
    let first = req.params.first().ok_or_else(|| CoreError::Protocol {
        code: error_codes::BAD_REQUEST,
        message: "sendTransaction missing params[0]".into(),
    })?;
    match first {
        serde_json::Value::String(s) => Ok(serde_json::from_str(s)?),
        other => Ok(serde_json::from_value(other.clone())?),
    }
}

fn parse_sign_data_params(req: &AppRequest) -> Result<SignDataParams> {
    let first = req.params.first().ok_or_else(|| CoreError::Protocol {
        code: error_codes::BAD_REQUEST,
        message: "signData missing params[0]".into(),
    })?;
    match first {
        serde_json::Value::String(s) => Ok(serde_json::from_str(s)?),
        other => Ok(serde_json::from_value(other.clone())?),
    }
}
