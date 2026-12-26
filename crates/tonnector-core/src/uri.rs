use serde::{Deserialize, Serialize};
use url::Url;

use crate::{ConnectRequest, CoreError, Result};

/// Parsed TonConnect 2.0 connection URI (`tc://` or universal link).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedConnectUri {
    pub version: u32,
    /// Hex-encoded 32-byte X25519 public key of the dApp.
    pub client_id: String,
    pub request: ConnectRequest,
    pub return_strategy: Option<String>,
    pub raw_uri: String,
}

/// Parse any TonConnect 2.0 URI (`tc://?...`, `http(s)://.../tc?...`, `https://app.tonkeeper.com/ton-connect?...`).
pub fn parse_connect_uri(input: &str) -> Result<ParsedConnectUri> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidUri("empty URI".into()));
    }

    // `tc://?v=2&...` needs a dummy host for `url::Url` if no host is present after `://`
    let normalized = if trimmed.starts_with("tc://?") {
        trimmed.replacen("tc://?", "tc://connect?", 1)
    } else if trimmed.starts_with("?") {
        format!("tc://connect{trimmed}")
    } else {
        trimmed.to_string()
    };

    let url = Url::parse(&normalized)
        .map_err(|e| CoreError::InvalidUri(format!("failed to parse URL: {e}")))?;

    let mut version: Option<u32> = None;
    let mut client_id: Option<String> = None;
    let mut request_raw: Option<String> = None;
    let mut return_strategy: Option<String> = None;

    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "v" => {
                version = Some(
                    v.parse::<u32>()
                        .map_err(|_| CoreError::InvalidUri(format!("invalid v parameter: {v}")))?,
                );
            }
            "id" => {
                client_id = Some(v.trim().to_ascii_lowercase());
            }
            "r" => {
                request_raw = Some(v.into_owned());
            }
            "ret" => {
                return_strategy = Some(v.into_owned());
            }
            _ => {}
        }
    }

    let version = version.unwrap_or(2);
    if version != 2 {
        return Err(CoreError::InvalidUri(format!(
            "unsupported TonConnect protocol version: {version} (expected 2)"
        )));
    }

    let client_id = client_id
        .filter(|id| !id.is_empty())
        .ok_or_else(|| CoreError::InvalidUri("missing `id` (dApp client_id) parameter".into()))?;

    // Validate client_id is a valid 32-byte hex public key
    tonnector_crypto::from_hex_32(&client_id)
        .map_err(|e| CoreError::InvalidUri(format!("invalid `id` hex key: {e}")))?;

    let request_json = request_raw
        .filter(|r| !r.is_empty())
        .ok_or_else(|| CoreError::InvalidUri("missing `r` (connect request) parameter".into()))?;

    let request: ConnectRequest = serde_json::from_str(&request_json)
        .map_err(|e| CoreError::InvalidUri(format!("invalid `r` JSON payload: {e}")))?;

    if request.manifest_url.trim().is_empty() {
        return Err(CoreError::InvalidUri(
            "connect request has empty manifestUrl".into(),
        ));
    }

    Ok(ParsedConnectUri {
        version,
        client_id,
        request,
        return_strategy,
        raw_uri: trimmed.to_string(),
    })
}
