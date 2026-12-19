use serde::{Deserialize, Serialize};

/// Chaos Mode settings for resilience and negative E2E testing of dApps and backends.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChaosConfig {
    /// Artificial latency (in milliseconds) injected into bridge deliveries and responses.
    #[serde(default)]
    pub latency_ms: u64,
    /// When enabled, `ton_proof` responses carry an intentionally invalid Ed25519 signature.
    #[serde(default)]
    pub corrupt_ton_proof: bool,
    /// Probability (`0.0..=1.0`) of dropping an active SSE stream on message delivery.
    #[serde(default)]
    pub drop_sse_probability: f64,
    /// Optional forced error code returned instead of signing transactions (e.g. `300`, `400`).
    #[serde(default)]
    pub force_error_code: Option<i32>,
    #[serde(default)]
    pub force_error_message: Option<String>,
}

impl Default for ChaosConfig {
    fn default() -> Self {
        Self {
            latency_ms: 0,
            corrupt_ton_proof: false,
            drop_sse_probability: 0.0,
            force_error_code: None,
            force_error_message: None,
        }
    }
}

impl ChaosConfig {
    pub fn apply_update(&mut self, update: ChaosUpdate) {
        if let Some(v) = update.latency_ms {
            self.latency_ms = v;
        }
        if let Some(v) = update.corrupt_ton_proof {
            self.corrupt_ton_proof = v;
        }
        if let Some(v) = update.drop_sse_probability {
            self.drop_sse_probability = v.clamp(0.0, 1.0);
        }
        if let Some(v) = update.force_error_code {
            self.force_error_code = v;
        }
        if let Some(v) = update.force_error_message {
            self.force_error_message = v;
        }
    }

    pub fn is_active(&self) -> bool {
        self.latency_ms > 0
            || self.corrupt_ton_proof
            || self.drop_sse_probability > 0.0
            || self.force_error_code.is_some()
    }
}

/// Partial update accepted by `POST /api/v1/chaos`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChaosUpdate {
    #[serde(default)]
    pub latency_ms: Option<u64>,
    #[serde(default)]
    pub corrupt_ton_proof: Option<bool>,
    #[serde(default)]
    pub drop_sse_probability: Option<f64>,
    /// Double-Option so callers can explicitly clear `force_error_code` by sending `null`.
    #[serde(default)]
    pub force_error_code: Option<Option<i32>>,
    #[serde(default)]
    pub force_error_message: Option<Option<String>>,
}
