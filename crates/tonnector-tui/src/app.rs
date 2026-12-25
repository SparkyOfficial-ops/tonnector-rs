use tonnector_bridge::{BridgeFrameLog, BridgeHub};
use tonnector_core::{
    error_codes, Network, PolicyMode, PolicyUpdate, RequestStatus, WalletEngine, WalletProfile,
    WalletRequest, WalletVersion,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Requests,
    Frames,
}

/// Interactive state for the `ratatui` terminal UI.
pub struct TuiApp {
    pub base_url: String,
    pub engine: WalletEngine,
    pub bridge: BridgeHub,
    pub active_tab: ActiveTab,
    pub selected_request: usize,
    pub status_message: String,
    pub should_quit: bool,
}

impl TuiApp {
    pub fn new(base_url: String, engine: WalletEngine, bridge: BridgeHub) -> Self {
        Self {
            base_url,
            engine,
            bridge,
            active_tab: ActiveTab::Requests,
            selected_request: 0,
            status_message: "Ready · [a] Approve  [r] Reject  [n] Network  [v] v4r2/W5  [p] Policy  [Tab] Logs  [q] Quit".into(),
            should_quit: false,
        }
    }

    pub fn wallet(&self) -> Option<WalletProfile> {
        self.engine.active_wallet().ok()
    }

    pub fn requests(&self) -> Vec<WalletRequest> {
        self.engine.list_requests()
    }

    pub fn frames(&self) -> Vec<BridgeFrameLog> {
        self.bridge.recent_frames(80)
    }

    pub fn next_item(&mut self) {
        let len = self.requests().len();
        if len > 0 {
            self.selected_request = (self.selected_request + 1) % len;
        }
    }

    pub fn prev_item(&mut self) {
        let len = self.requests().len();
        if len > 0 {
            self.selected_request = (self.selected_request + len - 1) % len;
        }
    }

    pub fn toggle_tab(&mut self) {
        self.active_tab = match self.active_tab {
            ActiveTab::Requests => ActiveTab::Frames,
            ActiveTab::Frames => ActiveTab::Requests,
        };
    }

    pub fn approve_selected(&mut self) {
        let reqs = self.requests();
        let Some(req) = reqs.get(self.selected_request) else {
            self.status_message = "No request selected".into();
            return;
        };
        if req.status != RequestStatus::Pending {
            self.status_message = format!("Request {} already resolved", &req.id[..8]);
            return;
        }
        match self.engine.approve_request(&req.id) {
            Ok((updated, outbound)) => {
                let _ = self.bridge.publish(
                    &outbound.from,
                    &outbound.to,
                    outbound.encrypted_base64,
                    None,
                    Some(outbound.topic),
                );
                self.status_message = format!("Approved: {}", updated.summary);
            }
            Err(err) => {
                self.status_message = format!("Approve error: {err}");
            }
        }
    }

    pub fn reject_selected(&mut self) {
        let reqs = self.requests();
        let Some(req) = reqs.get(self.selected_request) else {
            self.status_message = "No request selected".into();
            return;
        };
        if req.status != RequestStatus::Pending {
            self.status_message = format!("Request {} already resolved", &req.id[..8]);
            return;
        }
        match self
            .engine
            .reject_request(&req.id, error_codes::USER_DECLINED_TX, "Rejected in TUI")
        {
            Ok((updated, outbound)) => {
                let _ = self.bridge.publish(
                    &outbound.from,
                    &outbound.to,
                    outbound.encrypted_base64,
                    None,
                    Some(outbound.topic),
                );
                self.status_message = format!("Rejected (300): {}", updated.summary);
            }
            Err(err) => {
                self.status_message = format!("Reject error: {err}");
            }
        }
    }

    pub fn toggle_network(&mut self) {
        if let Some(w) = self.wallet() {
            let next = match w.network {
                Network::Testnet => Network::Mainnet,
                Network::Mainnet => Network::Testnet,
            };
            if let Ok(updated) = self.engine.select_wallet(None, Some(next), None) {
                self.status_message = format!("Switched network to {}", updated.network);
            }
        }
    }

    pub fn toggle_version(&mut self) {
        if let Some(w) = self.wallet() {
            let next = match w.version {
                WalletVersion::V4R2 => WalletVersion::V5R1,
                WalletVersion::V5R1 => WalletVersion::V4R2,
            };
            if let Ok(updated) = self.engine.select_wallet(None, None, Some(next)) {
                self.status_message = format!("Switched wallet contract to {}", updated.version);
            }
        }
    }

    pub fn cycle_policy(&mut self) {
        let current = self.engine.policy().tx;
        let next = match current {
            PolicyMode::Manual => PolicyMode::AutoApprove,
            PolicyMode::AutoApprove => PolicyMode::AutoReject,
            PolicyMode::AutoReject => PolicyMode::Manual,
        };
        self.engine.update_policy(PolicyUpdate {
            mode: Some(next),
            ..Default::default()
        });
        self.status_message = format!("Policy set to {next:?}");
    }
}
