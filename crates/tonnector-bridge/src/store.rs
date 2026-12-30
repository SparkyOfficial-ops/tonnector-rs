use std::collections::VecDeque;
use std::time::Duration;

use chrono::{DateTime, Utc};
use dashmap::DashMap;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

/// Configuration knobs for the local TonConnect 2.0 HTTP Bridge.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub default_ttl_secs: u64,
    pub max_ttl_secs: u64,
    pub heartbeat_secs: u64,
    pub max_frames_log: usize,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            default_ttl_secs: 300,
            max_ttl_secs: 86_400,
            heartbeat_secs: 15,
            max_frames_log: 500,
        }
    }
}

/// Stored encrypted bridge event waiting for delivery or `last_event_id` replay.
#[derive(Debug, Clone)]
pub struct StoredBridgeMessage {
    pub event_id: u64,
    pub from: String,
    pub to: String,
    pub message: String,
    pub topic: Option<String>,
    pub ttl_secs: u64,
    pub created_at: DateTime<Utc>,
    pub expires_at: Instant,
}

/// Public SSE frame log entry exposed via Control API & Web UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeFrameLog {
    pub event_id: u64,
    pub from: String,
    pub to: String,
    pub topic: Option<String>,
    pub ttl_secs: u64,
    pub bytes_len: usize,
    pub preview: String,
    pub timestamp: DateTime<Utc>,
}

/// In-memory per-recipient TTL ring buffer for TonConnect 2.0 bridge messages.
pub struct MessageStore {
    queues: DashMap<String, VecDeque<StoredBridgeMessage>>,
    frame_log: RwLock<VecDeque<BridgeFrameLog>>,
    max_frames_log: usize,
}

impl MessageStore {
    pub fn new(max_frames_log: usize) -> Self {
        Self {
            queues: DashMap::new(),
            frame_log: RwLock::new(VecDeque::with_capacity(max_frames_log)),
            max_frames_log,
        }
    }

    /// Insert a message into the recipient's TTL queue and append to the global frame log.
    pub fn push(&self, msg: StoredBridgeMessage) -> BridgeFrameLog {
        let preview = if msg.message.chars().count() > 48 {
            let truncated: String = msg.message.chars().take(48).collect();
            format!("{truncated}…")
        } else {
            msg.message.clone()
        };
        let log_entry = BridgeFrameLog {
            event_id: msg.event_id,
            from: msg.from.clone(),
            to: msg.to.clone(),
            topic: msg.topic.clone(),
            ttl_secs: msg.ttl_secs,
            bytes_len: msg.message.len(),
            preview,
            timestamp: msg.created_at,
        };

        {
            let mut entry = self.queues.entry(msg.to.clone()).or_default();
            let now = Instant::now();
            while entry.front().is_some_and(|m| m.expires_at <= now) {
                entry.pop_front();
            }
            entry.push_back(msg);
        }

        {
            let mut log = self.frame_log.write();
            if log.len() >= self.max_frames_log {
                log.pop_front();
            }
            log.push_back(log_entry.clone());
        }

        log_entry
    }

    /// Return all non-expired messages for any `client_ids` whose `event_id > last_event_id`,
    /// sorted ascending by `event_id`.
    pub fn missed_since(
        &self,
        client_ids: &[String],
        last_event_id: u64,
    ) -> Vec<StoredBridgeMessage> {
        let now = Instant::now();
        let mut out = Vec::new();
        for cid in client_ids {
            if let Some(mut queue) = self.queues.get_mut(cid) {
                while queue.front().is_some_and(|m| m.expires_at <= now) {
                    queue.pop_front();
                }
                for msg in queue.iter() {
                    if msg.event_id > last_event_id && msg.expires_at > now {
                        out.push(msg.clone());
                    }
                }
            }
        }
        out.sort_by_key(|m| m.event_id);
        out
    }

    /// Sweep expired messages across all recipient queues.
    pub fn purge_expired(&self) -> usize {
        let now = Instant::now();
        let mut removed = 0usize;
        let mut empty_keys = Vec::new();
        for mut entry in self.queues.iter_mut() {
            let before = entry.len();
            entry.retain(|m| m.expires_at > now);
            removed += before - entry.len();
            if entry.is_empty() {
                empty_keys.push(entry.key().clone());
            }
        }
        for key in empty_keys {
            self.queues.remove_if(&key, |_, q| q.is_empty());
        }
        removed
    }

    /// Return recent bridge frames (newest first).
    pub fn recent_frames(&self, limit: usize) -> Vec<BridgeFrameLog> {
        let log = self.frame_log.read();
        log.iter().rev().take(limit).cloned().collect()
    }

    /// Helper to compute an `Instant` deadline from `ttl_secs`.
    pub fn deadline_from_ttl(ttl_secs: u64) -> Instant {
        Instant::now() + Duration::from_secs(ttl_secs)
    }
}
