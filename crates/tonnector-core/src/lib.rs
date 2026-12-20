//! Core domain models, TonConnect 2.0 session & request state machine,
//! automation policies, and Chaos Mode primitives for `tonnector-rs`.

pub mod chaos;
pub mod engine;
pub mod error;
pub mod network;
pub mod policy;
pub mod protocol;
pub mod session;
pub mod storage;
pub mod uri;
pub mod wallet;

pub use chaos::{ChaosConfig, ChaosUpdate};
pub use engine::{
    ConnectInspection, EngineConfig, EngineEvent, InspectedMessage, OutboundBridgeMessage,
    RequestKind, RequestStatus, SignDataInspection, TransactionInspection, WalletEngine,
    WalletRequest,
};
pub use error::{CoreError, Result};
pub use network::Network;
pub use policy::{
    PolicyConfig, PolicyDecision, PolicyMode, PolicyTarget, PolicyUpdate, ScriptedAction,
    ScriptedRule,
};
pub use protocol::{
    error_codes, AppRequest, ConnectEventPayload, ConnectItemReply, ConnectItemRequest,
    ConnectRequest, DeviceInfo, RpcErrorPayload, SendTransactionMessage, SendTransactionParams,
    SignDataParams, WalletEvent, WalletRpcResponse,
};
pub use session::{DappManifest, SessionInfo};
pub use storage::{PersistedSession, PersistedState};
pub use uri::{parse_connect_uri, ParsedConnectUri};
pub use wallet::{KeySource, WalletProfile, WalletVersion};
