use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use dashmap::DashMap;
use parking_lot::RwLock;
use tokio::sync::{broadcast, mpsc};

use crate::{BridgeConfig, BridgeError, BridgeFrameLog, MessageStore, Result, StoredBridgeMessage};

/// Lightweight chaos settings controlled at runtime for the HTTP Bridge.
#[derive(Debug, Clone, Default)]
pub struct BridgeChaos {
    pub latency_ms: u64,
    pub drop_sse_probability: f64,
}

/// Event yielded by [`BridgeSubscription::next_event`].
pub enum BridgeSubEvent {
    Message(StoredBridgeMessage),
    ForceDrop,
    Closed,
}

/// Active SSE subscriber handle registered for one or more `client_id`s.
pub struct BridgeSubscription {
    pub id: u64,
    pub client_ids: Vec<String>,
    rx: mpsc::UnboundedReceiver<StoredBridgeMessage>,
    drop_rx: broadcast::Receiver<()>,
    hub: BridgeHub,
}

impl BridgeSubscription {
    /// Receive the next live bridge message for this subscription.
    pub async fn recv(&mut self) -> Option<StoredBridgeMessage> {
        self.rx.recv().await
    }

    /// Wait for the next live message or a chaos force-disconnect signal.
    pub async fn next_event(&mut self) -> BridgeSubEvent {
        tokio::select! {
            _ = self.drop_rx.recv() => BridgeSubEvent::ForceDrop,
            maybe_msg = self.rx.recv() => match maybe_msg {
                Some(msg) => BridgeSubEvent::Message(msg),
                None => BridgeSubEvent::Closed,
            }
        }
    }
}

impl Drop for BridgeSubscription {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.id, &self.client_ids);
    }
}

struct SubscriberEntry {
    id: u64,
    tx: mpsc::UnboundedSender<StoredBridgeMessage>,
}

struct BridgeHubInner {
    config: BridgeConfig,
    store: MessageStore,
    next_event_id: AtomicU64,
    next_sub_id: AtomicU64,
    subscribers: DashMap<String, Vec<SubscriberEntry>>,
    frames_tx: broadcast::Sender<BridgeFrameLog>,
    drop_sse_tx: broadcast::Sender<()>,
    chaos: RwLock<BridgeChaos>,
}

/// Thread-safe TonConnect 2.0 HTTP Bridge message hub.
#[derive(Clone)]
pub struct BridgeHub {
    inner: Arc<BridgeHubInner>,
}

impl BridgeHub {
    pub fn new(config: BridgeConfig) -> Self {
        let store = MessageStore::new(config.max_frames_log);
        let (frames_tx, _) = broadcast::channel(512);
        let (drop_sse_tx, _) = broadcast::channel(32);

        let hub = Self {
            inner: Arc::new(BridgeHubInner {
                config,
                store,
                next_event_id: AtomicU64::new(1),
                next_sub_id: AtomicU64::new(1),
                subscribers: DashMap::new(),
                frames_tx,
                drop_sse_tx,
                chaos: RwLock::new(BridgeChaos::default()),
            }),
        };

        // Background TTL sweeper when a Tokio runtime is active.
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let weak = Arc::downgrade(&hub.inner);
            handle.spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(30));
                loop {
                    interval.tick().await;
                    let Some(strong) = weak.upgrade() else {
                        break;
                    };
                    let purged = strong.store.purge_expired();
                    if purged > 0 {
                        tracing::debug!(purged, "swept expired TonConnect bridge messages");
                    }
                }
            });
        }

        hub
    }

    pub fn config(&self) -> &BridgeConfig {
        &self.inner.config
    }

    /// Subscribe to live bridge frame logs (used by Web UI and TUI).
    pub fn subscribe_frames(&self) -> broadcast::Receiver<BridgeFrameLog> {
        self.inner.frames_tx.subscribe()
    }

    /// Fetch recent bridge frame logs (newest first).
    pub fn recent_frames(&self, limit: usize) -> Vec<BridgeFrameLog> {
        self.inner.store.recent_frames(limit)
    }

    /// Count currently active SSE connections across all client IDs.
    pub fn active_subscriber_count(&self) -> usize {
        self.inner.subscribers.iter().map(|e| e.value().len()).sum()
    }

    /// Register a new SSE subscriber for one or more normalized `client_id`s
    /// and immediately return any missed non-expired events after `last_event_id`.
    pub fn subscribe(
        &self,
        raw_client_ids: &[String],
        last_event_id: u64,
    ) -> Result<(BridgeSubscription, Vec<StoredBridgeMessage>)> {
        let client_ids: Vec<String> = raw_client_ids
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if client_ids.is_empty() {
            return Err(BridgeError::MissingClientId);
        }

        let sub_id = self.inner.next_sub_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::unbounded_channel();

        for cid in &client_ids {
            self.inner
                .subscribers
                .entry(cid.clone())
                .or_default()
                .push(SubscriberEntry {
                    id: sub_id,
                    tx: tx.clone(),
                });
        }

        let missed = self.inner.store.missed_since(&client_ids, last_event_id);
        let subscription = BridgeSubscription {
            id: sub_id,
            client_ids,
            rx,
            drop_rx: self.inner.drop_sse_tx.subscribe(),
            hub: self.clone(),
        };

        Ok((subscription, missed))
    }

    fn unsubscribe(&self, sub_id: u64, client_ids: &[String]) {
        for cid in client_ids {
            if let Some(mut list) = self.inner.subscribers.get_mut(cid) {
                list.retain(|entry| entry.id != sub_id);
            }
            self.inner
                .subscribers
                .remove_if(cid, |_, list| list.is_empty());
        }
    }

    /// Store an encrypted message with TTL and fan it out to all connected SSE subscribers for `to`.
    pub fn publish(
        &self,
        from: &str,
        to: &str,
        message: String,
        ttl_secs: Option<u64>,
        topic: Option<String>,
    ) -> Result<StoredBridgeMessage> {
        let from_norm = from.trim().to_ascii_lowercase();
        let to_norm = to.trim().to_ascii_lowercase();
        if from_norm.is_empty() {
            return Err(BridgeError::MissingClientId);
        }
        if to_norm.is_empty() {
            return Err(BridgeError::MissingRecipient);
        }
        let body = message.trim().trim_matches('"').to_string();
        if body.is_empty() {
            return Err(BridgeError::EmptyBody);
        }

        let ttl = ttl_secs.unwrap_or(self.inner.config.default_ttl_secs);
        if ttl == 0 || ttl > self.inner.config.max_ttl_secs {
            return Err(BridgeError::InvalidTtl(ttl, self.inner.config.max_ttl_secs));
        }

        let event_id = self.inner.next_event_id.fetch_add(1, Ordering::SeqCst);
        let stored = StoredBridgeMessage {
            event_id,
            from: from_norm,
            to: to_norm.clone(),
            message: body,
            topic,
            ttl_secs: ttl,
            created_at: Utc::now(),
            expires_at: MessageStore::deadline_from_ttl(ttl),
        };

        let log_entry = self.inner.store.push(stored.clone());
        let _ = self.inner.frames_tx.send(log_entry);

        if let Some(mut subs) = self.inner.subscribers.get_mut(&to_norm) {
            subs.retain(|entry| entry.tx.send(stored.clone()).is_ok());
        }

        Ok(stored)
    }

    /// Purge expired messages immediately (useful in deterministic tests).
    pub fn purge_expired(&self) -> usize {
        self.inner.store.purge_expired()
    }

    /// Read current bridge chaos settings.
    pub fn chaos(&self) -> BridgeChaos {
        self.inner.chaos.read().clone()
    }

    /// Update bridge chaos settings (artificial latency & SSE drop probability).
    pub fn set_chaos(&self, chaos: BridgeChaos) {
        *self.inner.chaos.write() = chaos;
    }

    /// Force-close all currently connected SSE streams (Chaos Mode resilience test).
    pub fn force_drop_all_sse(&self) -> usize {
        self.inner.drop_sse_tx.send(()).unwrap_or(0)
    }
}
