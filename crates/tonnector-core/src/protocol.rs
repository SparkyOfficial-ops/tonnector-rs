use serde::{Deserialize, Serialize};
use tonnector_crypto::TonProof;

/// Standard TonConnect 2.0 RPC / Connect error codes.
pub mod error_codes {
    pub const UNKNOWN_ERROR: i32 = 0;
    pub const BAD_REQUEST: i32 = 1;
    pub const MANIFEST_NOT_FOUND: i32 = 2;
    pub const MANIFEST_CONTENT_ERROR: i32 = 3;
    pub const UNKNOWN_APP: i32 = 100;
    pub const USER_DECLINED_CONNECT: i32 = 300;
    pub const USER_DECLINED_TX: i32 = 300;
    pub const METHOD_NOT_SUPPORTED: i32 = 400;
}

/// Connect request payload parsed from the `r` query parameter of `tc://` or universal links.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectRequest {
    pub manifest_url: String,
    pub items: Vec<ConnectItemRequest>,
}

/// Single requested item inside [`ConnectRequest::items`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum ConnectItemRequest {
    TonAddr,
    TonProof {
        payload: String,
    },
    #[serde(other)]
    Unknown,
}

/// Device metadata returned inside a TonConnect 2.0 `connect` event.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub platform: String,
    pub app_name: String,
    pub app_version: String,
    pub max_protocol_version: u32,
    pub features: Vec<serde_json::Value>,
}

impl DeviceInfo {
    pub fn tonnector_default(max_messages: usize) -> Self {
        Self {
            platform: "linux".to_string(),
            app_name: "tonnector".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            max_protocol_version: 2,
            features: vec![
                serde_json::Value::String("SendTransaction".to_string()),
                serde_json::json!({
                    "name": "SendTransaction",
                    "maxMessages": max_messages,
                }),
                serde_json::json!({
                    "name": "SignData",
                    "types": ["text", "binary", "cell"],
                }),
            ],
        }
    }
}

/// Reply items returned in `connect` event payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum ConnectItemReply {
    #[serde(rename_all = "camelCase")]
    TonAddr {
        address: String,
        network: String,
        wallet_state_init: String,
        public_key: String,
    },
    TonProof {
        proof: TonProof,
    },
}

/// Outbound wallet event sent over the encrypted TonConnect 2.0 bridge.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WalletEvent {
    Connect {
        id: u64,
        payload: ConnectEventPayload,
    },
    ConnectError {
        id: u64,
        payload: RpcErrorPayload,
    },
    Disconnect {
        id: u64,
        payload: serde_json::Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectEventPayload {
    pub items: Vec<ConnectItemReply>,
    pub device: DeviceInfo,
}

/// Error object used by both `connect_error` events and RPC error responses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcErrorPayload {
    pub code: i32,
    pub message: String,
}

/// Inbound JSON-RPC request decrypted from a dApp bridge message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRequest {
    pub method: String,
    #[serde(default)]
    pub params: Vec<serde_json::Value>,
    pub id: String,
}

/// Parameters of TonConnect 2.0 `sendTransaction`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendTransactionParams {
    pub valid_until: Option<u64>,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    pub messages: Vec<SendTransactionMessage>,
}

/// Individual outgoing message inside [`SendTransactionParams::messages`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendTransactionMessage {
    pub address: String,
    pub amount: String,
    #[serde(default)]
    pub state_init: Option<String>,
    #[serde(default)]
    pub payload: Option<String>,
}

/// Parameters of TonConnect 2.0 `signData`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SignDataParams {
    Text {
        text: String,
        #[serde(default)]
        network: Option<String>,
        #[serde(default)]
        from: Option<String>,
    },
    Binary {
        bytes: String,
        #[serde(default)]
        network: Option<String>,
        #[serde(default)]
        from: Option<String>,
    },
    Cell {
        schema: String,
        cell: String,
        #[serde(default)]
        network: Option<String>,
        #[serde(default)]
        from: Option<String>,
    },
}

/// Outbound JSON-RPC success/error response sent back to the dApp over the bridge.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WalletRpcResponse {
    Success {
        result: serde_json::Value,
        id: String,
    },
    Error {
        error: RpcErrorPayload,
        id: String,
    },
}

impl WalletRpcResponse {
    pub fn ok(id: impl Into<String>, result: serde_json::Value) -> Self {
        Self::Success {
            result,
            id: id.into(),
        }
    }

    pub fn err(id: impl Into<String>, code: i32, message: impl Into<String>) -> Self {
        Self::Error {
            error: RpcErrorPayload {
                code,
                message: message.into(),
            },
            id: id.into(),
        }
    }
}
