use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use serde_json::json;
use tonnector_core::{parse_connect_uri, DappManifest, RequestStatus};

use crate::AppState;

/// Fetch and validate a dApp's `manifestUrl`, falling back cleanly to a synthetic manifest
/// derived from the URL host when testing offline or against unreachable dev servers.
pub async fn fetch_manifest(client: &reqwest::Client, manifest_url: &str) -> DappManifest {
    let fallback_host = url::Url::parse(manifest_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| "localhost".to_string());

    let fallback = DappManifest {
        url: format!("http://{fallback_host}"),
        name: fallback_host.clone(),
        icon_url: None,
        terms_of_use_url: None,
        privacy_policy_url: None,
    };

    let Ok(resp) = client.get(manifest_url).send().await else {
        tracing::warn!(
            manifest_url,
            "could not reach manifestUrl; using fallback metadata"
        );
        return fallback;
    };
    if !resp.status().is_success() {
        tracing::warn!(
            manifest_url,
            status = %resp.status(),
            "manifestUrl returned non-2xx; using fallback metadata"
        );
        return fallback;
    }

    match resp.json::<DappManifest>().await {
        Ok(mut m) => {
            if m.url.trim().is_empty() {
                m.url = fallback.url;
            }
            if m.name.trim().is_empty() {
                m.name = fallback.name;
            }
            m
        }
        Err(err) => {
            tracing::warn!(manifest_url, error = %err, "manifestUrl JSON invalid; using fallback");
            fallback
        }
    }
}

/// `GET /wallets-list.json`, ready-to-use JSON snippet for `@tonconnect/ui`
/// `walletsListConfiguration.includeWallets` (and standard wallets-v2 format).
pub async fn handle_wallets_list(State(state): State<AppState>) -> Json<serde_json::Value> {
    let base = state.config.base_url();
    let bridge_url = format!("{base}/bridge");
    let universal_link = format!("{base}/tc");
    let icon_url = format!("{base}/icon.png");

    Json(json!([
        {
            "appName": "tonnector",
            "app_name": "tonnector",
            "name": "Tonnector Mock Wallet",
            "imageUrl": icon_url,
            "image": icon_url,
            "aboutUrl": base,
            "about_url": base,
            "universalLink": universal_link,
            "universal_url": universal_link,
            "bridgeUrl": bridge_url,
            "bridge": [
                {
                    "type": "sse",
                    "url": bridge_url
                }
            ],
            "platforms": [
                "chrome",
                "firefox",
                "safari",
                "macos",
                "windows",
                "linux",
                "ios",
                "android"
            ]
        }
    ]))
}

/// `GET /tc?v=2&id=<client_id>&r=<encoded_connect_request>` (and `/ton-connect` alias).
///
/// Intercepts universal link clicks from `@tonconnect/ui`. In `auto-approve` / `auto-reject`
/// mode it immediately resolves the session and closes the tab; in `manual` mode it renders
/// an instant confirmation page (and broadcasts the pending request to Web UI / TUI / WS).
pub async fn handle_universal_link(
    State(state): State<AppState>,
    RawQuery(raw_query): RawQuery,
) -> Response {
    let Some(query) = raw_query.filter(|q| !q.trim().is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            Html(render_error_page(
                "Missing TonConnect query parameters (?v=2&id=...&r=...)",
            )),
        )
            .into_response();
    };

    let full_uri = format!("{}/tc?{query}", state.config.base_url());
    let parsed = match parse_connect_uri(&full_uri) {
        Ok(p) => p,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Html(render_error_page(&err.to_string())),
            )
                .into_response();
        }
    };

    let manifest = fetch_manifest(&state.http_client, &parsed.request.manifest_url).await;
    let (request, outbound) = match state.engine.open_connect_request(parsed, manifest) {
        Ok(pair) => pair,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Html(render_error_page(&err.to_string())),
            )
                .into_response();
        }
    };

    if let Some(msg) = outbound {
        state.dispatch_outbound(msg);
        state.persist_if_configured().await;
    }

    match request.status {
        RequestStatus::Approved => Html(render_done_page(
            "Connected!",
            "Approved automatically by policy. You can return to the dApp.",
        ))
        .into_response(),
        RequestStatus::Rejected => Html(render_done_page(
            "Declined",
            "Rejected automatically by policy. You can return to the dApp.",
        ))
        .into_response(),
        _ => {
            let domain = request
                .connect
                .as_ref()
                .map(|c| c.domain.as_str())
                .unwrap_or("unknown");
            let has_proof = request
                .connect
                .as_ref()
                .and_then(|c| c.ton_proof_payload.as_ref())
                .is_some();
            Html(render_confirm_page(
                &request.id,
                &request.summary,
                domain,
                has_proof,
            ))
            .into_response()
        }
    }
}

fn render_confirm_page(id: &str, summary: &str, domain: &str, has_proof: bool) -> String {
    let proof_badge = if has_proof {
        r#"<span class="badge">ton_proof requested</span>"#
    } else {
        ""
    };
    format!(
        r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"/><title>Tonnector · Connect</title>
<link rel="icon" href="/icon.svg"/>
<style>
  body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#0b1120;color:#e2e8f0;font-family:system-ui,-apple-system,sans-serif}}
  .card{{width:min(460px,92vw);background:#111827;border:1px solid #1f2937;border-radius:16px;padding:28px;box-shadow:0 20px 50px rgba(0,0,0,.45)}}
  h1{{margin:0 0 6px;font-size:20px}}
  .muted{{color:#94a3b8;font-size:14px;margin:0 0 18px}}
  .meta{{background:#0b1120;border:1px solid #1e293b;border-radius:10px;padding:12px 14px;margin-bottom:20px;font-size:13px}}
  .badge{{display:inline-block;margin-top:8px;padding:3px 8px;border-radius:999px;background:#0ea5e933;color:#38bdf8;font-size:12px;font-weight:600}}
  .row{{display:flex;gap:10px}}
  button{{flex:1;border:0;border-radius:10px;padding:12px 16px;font-weight:700;cursor:pointer;font-size:14px}}
  .ok{{background:#0098ea;color:#fff}}
  .no{{background:#dc2626;color:#fff}}
  a{{color:#38bdf8;text-decoration:none}}
</style></head>
<body><div class="card">
  <h1>Tonnector Mock Wallet</h1>
  <p class="muted">A dApp wants to connect over the local TonConnect 2.0 bridge.</p>
  <div class="meta"><strong>{summary}</strong><br/>Domain: <code>{domain}</code><br/>{proof_badge}</div>
  <div class="row">
    <button class="ok" onclick="act('approve')">Approve</button>
    <button class="no" onclick="act('reject')">Reject (300)</button>
  </div>
  <p class="muted" style="margin-top:16px;margin-bottom:0">Or manage in the <a href="/">Tonnector Web UI</a>.</p>
</div>
<script>
async function act(op){{
  const url = op==='approve' ? '/api/v1/requests/{id}/approve' : '/api/v1/requests/{id}/reject';
  const body = op==='reject' ? JSON.stringify({{code:300,message:'User declined'}}) : '{{}}';
  await fetch(url,{{method:'POST',headers:{{'Content-Type':'application/json'}},body}});
  document.querySelector('.card').innerHTML = '<h1>'+(op==='approve'?'Connected!':'Rejected')+'</h1><p class="muted">You may return to the dApp.</p>';
  setTimeout(()=>window.close(), 500);
}}
</script></body></html>"##
    )
}

fn render_done_page(title: &str, subtitle: &str) -> String {
    format!(
        r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"/><title>Tonnector · {title}</title>
<style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#0b1120;color:#e2e8f0;font-family:system-ui,sans-serif}}.card{{background:#111827;border:1px solid #1f2937;border-radius:16px;padding:28px;text-align:center}}</style>
</head><body><div class="card"><h1>{title}</h1><p style="color:#94a3b8">{subtitle}</p></div>
<script>setTimeout(()=>window.close(), 450);</script></body></html>"##
    )
}

fn render_error_page(err: &str) -> String {
    format!(
        r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"/><title>Tonnector · Error</title>
<style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#0b1120;color:#fca5a5;font-family:system-ui,sans-serif}}pre{{background:#111827;padding:18px;border-radius:12px;max-width:600px;white-space:pre-wrap}}</style>
</head><body><pre>TonConnect URI Error:\n{err}</pre></body></html>"##
    )
}
