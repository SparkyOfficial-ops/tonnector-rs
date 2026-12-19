use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::error_codes;

/// Category of an incoming wallet interaction governed by policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyTarget {
    Connect,
    Tx,
    SignData,
    Any,
}

/// Base policy mode for a request category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PolicyMode {
    #[default]
    Manual,
    AutoApprove,
    AutoReject,
}

/// One-shot scripted decision rule consumed FIFO when matching requests arrive.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptedRule {
    #[serde(default = "default_target")]
    pub target: PolicyTarget,
    pub action: ScriptedAction,
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default)]
    pub code: Option<i32>,
    #[serde(default)]
    pub message: Option<String>,
}

fn default_target() -> PolicyTarget {
    PolicyTarget::Any
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScriptedAction {
    Approve,
    Reject,
    Manual,
}

/// Resolved decision returned by [`PolicyConfig::evaluate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Manual,
    Approve {
        delay_ms: u64,
    },
    Reject {
        code: i32,
        message: String,
        delay_ms: u64,
    },
}

/// Active wallet automation policy configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyConfig {
    pub connect: PolicyMode,
    pub tx: PolicyMode,
    pub sign_data: PolicyMode,
    pub reject_code: i32,
    pub reject_message: String,
    #[serde(default)]
    pub scripted: VecDeque<ScriptedRule>,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            connect: PolicyMode::Manual,
            tx: PolicyMode::Manual,
            sign_data: PolicyMode::Manual,
            reject_code: error_codes::USER_DECLINED_TX,
            reject_message: "User declined the request".to_string(),
            scripted: VecDeque::new(),
        }
    }
}

impl PolicyConfig {
    /// Convenience constructor setting the same mode across `connect`, `tx`, and `sign_data`.
    pub fn uniform(mode: PolicyMode) -> Self {
        Self {
            connect: mode,
            tx: mode,
            sign_data: mode,
            ..Self::default()
        }
    }

    /// Evaluate and (if matched) consume the next scripted rule or fall back to the category mode.
    pub fn evaluate(&mut self, target: PolicyTarget) -> PolicyDecision {
        // Find the first scripted rule matching this target (or `Any`).
        if let Some(pos) = self
            .scripted
            .iter()
            .position(|rule| rule.target == PolicyTarget::Any || rule.target == target)
        {
            if let Some(rule) = self.scripted.remove(pos) {
                return match rule.action {
                    ScriptedAction::Manual => PolicyDecision::Manual,
                    ScriptedAction::Approve => PolicyDecision::Approve {
                        delay_ms: rule.delay_ms,
                    },
                    ScriptedAction::Reject => PolicyDecision::Reject {
                        code: rule.code.unwrap_or(self.reject_code),
                        message: rule
                            .message
                            .unwrap_or_else(|| self.reject_message.clone()),
                        delay_ms: rule.delay_ms,
                    },
                };
            }
        }

        let mode = match target {
            PolicyTarget::Connect => self.connect,
            PolicyTarget::Tx => self.tx,
            PolicyTarget::SignData => self.sign_data,
            PolicyTarget::Any => self.tx,
        };

        match mode {
            PolicyMode::Manual => PolicyDecision::Manual,
            PolicyMode::AutoApprove => PolicyDecision::Approve { delay_ms: 0 },
            PolicyMode::AutoReject => PolicyDecision::Reject {
                code: self.reject_code,
                message: self.reject_message.clone(),
                delay_ms: 0,
            },
        }
    }

    /// Apply a partial update from Control API (`POST /api/v1/policy`).
    pub fn apply_update(&mut self, update: PolicyUpdate) {
        if let Some(all) = update.mode {
            self.connect = all;
            self.tx = all;
            self.sign_data = all;
        }
        if let Some(c) = update.connect {
            self.connect = c;
        }
        if let Some(t) = update.tx {
            self.tx = t;
        }
        if let Some(s) = update.sign_data {
            self.sign_data = s;
        }
        if let Some(code) = update.reject_code {
            self.reject_code = code;
        }
        if let Some(msg) = update.reject_message {
            self.reject_message = msg;
        }
        if let Some(rules) = update.scripted {
            self.scripted = VecDeque::from(rules);
        }
        if let Some(append) = update.append_scripted {
            self.scripted.extend(append);
        }
    }
}

/// Partial update payload accepted by `POST /api/v1/policy`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyUpdate {
    #[serde(default)]
    pub mode: Option<PolicyMode>,
    #[serde(default)]
    pub connect: Option<PolicyMode>,
    #[serde(default)]
    pub tx: Option<PolicyMode>,
    #[serde(default)]
    pub sign_data: Option<PolicyMode>,
    #[serde(default)]
    pub reject_code: Option<i32>,
    #[serde(default)]
    pub reject_message: Option<String>,
    #[serde(default)]
    pub scripted: Option<Vec<ScriptedRule>>,
    #[serde(default)]
    pub append_scripted: Option<Vec<ScriptedRule>>,
}
