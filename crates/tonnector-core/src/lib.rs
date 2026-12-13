//! Core domain models, TonConnect 2.0 session & request state machine,
//! automation policies, and Chaos Mode primitives for `tonnector-rs`.

pub mod error;
pub mod network;
pub mod session;
pub mod wallet;

pub use error::{CoreError, Result};
pub use network::Network;
pub use session::{DappManifest, SessionInfo};
pub use wallet::{KeySource, WalletProfile, WalletVersion};
