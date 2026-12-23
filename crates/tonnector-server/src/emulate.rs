use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tonnector_core::Network;

use crate::{AppState, EmulationProvider};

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

    let network = state
        .engine
        .active_wallet()
        .map(|w| w.network)
        .unwrap_or(Network::Testnet);

    match emulate_boc(&state.http_client, provider, network, &body.boc).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
    }
}

pub async fn emulate_boc(
    client: &reqwest::Client,
    provider: &EmulationProvider,
    network: Network,
    boc_b64: &str,
) -> Result<EmulationResult, String> {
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
            let resp = req
                .send()
                .await
                .map_err(|e| format!("TonAPI request failed: {e}"))?;
            let status = resp.status();
            let raw: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| format!("TonAPI JSON parse failed: {e}"))?;
            let tx = raw.get("transaction");
            let exit_code = tx
                .and_then(|t| t.get("compute_phase"))
                .and_then(|c| c.get("exit_code"))
                .and_then(|v| v.as_i64());
            let total_fee = tx
                .and_then(|t| t.get("total_fees"))
                .and_then(|v| v.as_i64())
                .map(|v| v.to_string());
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
            let resp = req
                .send()
                .await
                .map_err(|e| format!("TonCenter request failed: {e}"))?;
            let status = resp.status();
            let raw: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| format!("TonCenter JSON parse failed: {e}"))?;
            let fee = raw
                .get("source_fees")
                .and_then(|f| {
                    let in_fwd = f.get("in_fwd_fee").and_then(|v| v.as_u64()).unwrap_or(0);
                    let storage = f.get("storage_fee").and_then(|v| v.as_u64()).unwrap_or(0);
                    let gas = f.get("gas_fee").and_then(|v| v.as_u64()).unwrap_or(0);
                    let fwd = f.get("fwd_fee").and_then(|v| v.as_u64()).unwrap_or(0);
                    Some((in_fwd + storage + gas + fwd).to_string())
                });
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
