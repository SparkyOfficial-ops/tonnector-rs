use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;
use tonnector_core::Network;

use crate::{AppState, EmulationProvider};

/// Errors returned by [`emulate_boc`].
#[derive(Debug, Error)]
pub enum EmulateError {
    #[error("{provider} request failed: {source}")]
    Request {
        provider: &'static str,
        #[source]
        source: reqwest::Error,
    },

    #[error("{provider} JSON parse failed: {source}")]
    Parse {
        provider: &'static str,
        #[source]
        source: reqwest::Error,
    },
}

#[derive(Debug, Deserialize)]
pub struct EmulateBody {
    pub boc: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmulationResult {
    pub provider: String,
    pub network: String,
    pub success: bool,
    pub exit_code: Option<i64>,
    pub total_fee_nano: Option<String>,
    pub raw: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct TonapiEmulateResponse {
    transaction: Option<TonapiTransaction>,
}

#[derive(Debug, Deserialize)]
struct TonapiTransaction {
    compute_phase: Option<TonapiComputePhase>,
    total_fees: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct TonapiComputePhase {
    exit_code: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ToncenterEstimateResponse {
    source_fees: Option<ToncenterSourceFees>,
}

#[derive(Debug, Deserialize)]
struct ToncenterSourceFees {
    #[serde(default)]
    in_fwd_fee: u64,
    #[serde(default)]
    storage_fee: u64,
    #[serde(default)]
    gas_fee: u64,
    #[serde(default)]
    fwd_fee: u64,
}

/// `POST /api/v1/emulate`, dry-run a signed BoC against TonCenter or TonAPI when `--emulate-via` is configured.
pub async fn handle_emulate(
    State(state): State<AppState>,
    Json(body): Json<EmulateBody>,
) -> Response {
    let Some(ref provider) = state.config.emulation else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": "Dry-run emulation is disabled. Restart tonnector with --emulate-via toncenter|tonapi"
            })),
        )
            .into_response();
    };

    let network = match state.engine.active_wallet() {
        Ok(wallet) => wallet.network,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "failed to read active wallet network for emulation; defaulting to testnet"
            );
            Network::Testnet
        }
    };

    match emulate_boc(&state.http_client, provider, network, &body.boc).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn emulate_boc(
    client: &reqwest::Client,
    provider: &EmulationProvider,
    network: Network,
    boc_b64: &str,
) -> Result<EmulationResult, EmulateError> {
    match provider {
        EmulationProvider::Tonapi { api_key } => {
            let base = if network.is_testnet() {
                "https://testnet.tonapi.io"
            } else {
                "https://tonapi.io"
            };
            let url = format!("{base}/v2/traces/emulate");
            let mut req = client.post(&url).json(&json!({ "boc": boc_b64 }));
            if let Some(key) = api_key {
                req = req.bearer_auth(key);
            }
            let resp = req.send().await.map_err(|source| EmulateError::Request {
                provider: "TonAPI",
                source,
            })?;
            let status = resp.status();
            let raw: serde_json::Value =
                resp.json().await.map_err(|source| EmulateError::Parse {
                    provider: "TonAPI",
                    source,
                })?;
            let parsed = match serde_json::from_value::<TonapiEmulateResponse>(raw.clone()) {
                Ok(p) => Some(p),
                Err(err) => {
                    tracing::debug!(error = %err, "TonAPI emulate response did not match expected schema");
                    None
                }
            };
            let tx = parsed.and_then(|p| p.transaction);
            let exit_code = tx
                .as_ref()
                .and_then(|t| t.compute_phase.as_ref())
                .and_then(|c| c.exit_code);
            let total_fee = tx.and_then(|t| t.total_fees).map(|v| v.to_string());
            let success = status.is_success() && exit_code.unwrap_or(0) == 0;
            Ok(EmulationResult {
                provider: "tonapi".to_string(),
                network: network.as_str().to_string(),
                success,
                exit_code,
                total_fee_nano: total_fee,
                raw,
            })
        }
        EmulationProvider::Toncenter { api_key } => {
            let base = if network.is_testnet() {
                "https://testnet.toncenter.com"
            } else {
                "https://toncenter.com"
            };
            let url = format!("{base}/api/v3/estimateFee");
            let mut req = client.post(&url).json(&json!({
                "address": "",
                "body": boc_b64,
                "ignore_chksig": false,
            }));
            if let Some(key) = api_key {
                req = req.header("X-API-Key", key);
            }
            let resp = req.send().await.map_err(|source| EmulateError::Request {
                provider: "TonCenter",
                source,
            })?;
            let status = resp.status();
            let raw: serde_json::Value =
                resp.json().await.map_err(|source| EmulateError::Parse {
                    provider: "TonCenter",
                    source,
                })?;
            let parsed = match serde_json::from_value::<ToncenterEstimateResponse>(raw.clone()) {
                Ok(p) => Some(p),
                Err(err) => {
                    tracing::debug!(error = %err, "TonCenter estimateFee response did not match expected schema");
                    None
                }
            };
            let fee = parsed
                .and_then(|p| p.source_fees)
                .map(|f| (f.in_fwd_fee + f.storage_fee + f.gas_fee + f.fwd_fee).to_string());
            Ok(EmulationResult {
                provider: "toncenter".to_string(),
                network: network.as_str().to_string(),
                success: status.is_success(),
                exit_code: if status.is_success() { Some(0) } else { None },
                total_fee_nano: fee,
                raw,
            })
        }
    }
}
