//! Local TonConnect 2.0 HTTP Bridge:
//! - `GET /bridge/events?client_id=<id1,id2>&last_event_id=<id>` (SSE stream with heartbeat & replay)
//! - `POST /bridge/message?client_id=<sender>&to=<recipient>&ttl=<sec>&topic=<topic>`
//! - In-memory TTL buffer with background sweeping and Chaos Mode fault injection.

pub mod error;
pub mod http;
pub mod hub;
pub mod sse;
pub mod store;

pub use error::{BridgeError, Result};
pub use http::{bridge_router, handle_bridge_message, BridgeState, MessageHook, MessageQuery};
pub use hub::{BridgeChaos, BridgeHub, BridgeSubscription};
pub use sse::{handle_bridge_events, EventsQuery};
pub use store::{BridgeConfig, BridgeFrameLog, MessageStore, StoredBridgeMessage};
