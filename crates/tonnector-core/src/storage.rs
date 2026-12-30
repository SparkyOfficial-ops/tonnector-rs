use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tonnector_crypto::{to_hex, SessionCrypto};

use crate::engine::InternalSession;
use crate::{
    CoreError, EngineEvent, RequestKind, RequestStatus, Result, SessionInfo, WalletEngine,
    WalletRequest,
};

/// Serializable snapshot of active TonConnect sessions and wallet seqnos (`--state-file`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedState {
    pub active_wallet_id: String,
    pub next_event_id: u64,
    pub wallet_seqnos: Vec<(String, u32)>,
    pub sessions: Vec<PersistedSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedSession {
    pub info: SessionInfo,
    pub wallet_secret_key_hex: String,
}

// korsai-ignore[impl-away-from-type]: storage module extends WalletEngine with persistence and event-waiting operations
impl WalletEngine {
    /// Block until a matching request (`Connect` / `SendTransaction` / `SignData`) arrives
    /// (or return immediately if an unresolved pending request of that kind already exists).
    pub async fn wait_for_request(
        &self,
        kind: RequestKind,
        timeout_ms: u64,
        include_existing_pending: bool,
    ) -> Result<WalletRequest> {
        let mut rx = self.subscribe();

        if include_existing_pending {
            let guard = self.state.read();
            if let Some(existing) = guard
                .requests
                .iter()
                .rev()
                .find(|r| r.kind == kind && r.status == RequestStatus::Pending)
            {
                return Ok(existing.clone());
            }
        }

        let deadline = Duration::from_millis(timeout_ms.max(1));
        tokio::time::timeout(deadline, async move {
            loop {
                match rx.recv().await {
                    Ok(EngineEvent::RequestCreated { request }) if request.kind == kind => {
                        return Ok(request);
                    }
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => {
                        return Err(CoreError::Timeout(timeout_ms));
                    }
                }
            }
        })
        .await
        .map_err(|_| CoreError::Timeout(timeout_ms))?
    }

    fn build_persisted_state(&self) -> PersistedState {
        let guard = self.state.read();
        let wallet_seqnos = guard
            .wallets
            .iter()
            .map(|w| (w.id.clone(), w.seqno))
            .collect();
        let sessions = guard
            .sessions
            .values()
            .filter(|s| s.info.active)
            .map(|s| PersistedSession {
                info: s.info.clone(),
                wallet_secret_key_hex: to_hex(&s.crypto.secret_key_bytes()),
            })
            .collect();
        PersistedState {
            active_wallet_id: guard.active_wallet_id.clone(),
            next_event_id: guard.next_event_id,
            wallet_seqnos,
            sessions,
        }
    }

    /// Save active sessions and wallet seqnos to a JSON file (`--state-file`).
    pub fn save_state_file(&self, path: &Path) -> Result<()> {
        let snapshot = self.build_persisted_state();

        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&snapshot)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    /// Asynchronously save active sessions and wallet seqnos to a JSON file (`--state-file`).
    pub async fn save_state_file_async(&self, path: &Path) -> Result<()> {
        let snapshot = self.build_persisted_state();

        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(parent).await?;
        }
        let json = serde_json::to_string_pretty(&snapshot)?;
        tokio::fs::write(path, json).await?;
        Ok(())
    }

    /// Restore previously saved sessions and seqnos from `--state-file` if it exists.
    pub fn load_state_file(&self, path: &Path) -> Result<usize> {
        if !path.exists() {
            return Ok(0);
        }
        let raw = std::fs::read_to_string(path)?;
        let snapshot: PersistedState = serde_json::from_str(&raw)?;
        let mut restored = 0usize;

        let mut guard = self.state.write();
        if guard
            .wallets
            .iter()
            .any(|w| w.id == snapshot.active_wallet_id)
        {
            guard.active_wallet_id = snapshot.active_wallet_id;
        }
        guard.next_event_id = guard.next_event_id.max(snapshot.next_event_id);

        for (wid, seqno) in snapshot.wallet_seqnos {
            if let Some(w) = guard.wallets.iter_mut().find(|w| w.id == wid) {
                w.seqno = seqno;
            }
        }

        for ps in snapshot.sessions {
            let Ok(crypto) = SessionCrypto::from_secret_hex(&ps.wallet_secret_key_hex) else {
                continue;
            };
            let wallet_client_id = crypto.session_id();
            let dapp_client_id = ps.info.dapp_client_id.clone();
            guard
                .wallet_to_dapp
                .insert(wallet_client_id, dapp_client_id.clone());
            guard.sessions.insert(
                dapp_client_id,
                InternalSession {
                    info: ps.info,
                    crypto,
                },
            );
            restored += 1;
        }

        Ok(restored)
    }
}
