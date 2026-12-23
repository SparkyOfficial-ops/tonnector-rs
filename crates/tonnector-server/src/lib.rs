//! Axum HTTP/SSE/WebSocket server for `tonnector-rs`.

pub mod api;
pub mod api_control;
pub mod dispatcher;
pub mod emulate;
pub mod icons;
pub mod state;
pub mod tonconnect;
pub mod ws;

use axum::http::header::{HeaderName, HeaderValue};
use axum::http::Method;
use axum::routing::{get, post};
use axum::Router;
use tower_http::cors::{Any, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;

pub use state::{AppState, EmulationProvider, ServerConfig};

/// Build a permissive CORS layer compatible with `localhost:*`, Telegram WebViews, and Private Network Access.
pub fn cors_layer() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::OPTIONS])
        .allow_headers(Any)
}

/// Build the Axum [`Router`] with CORS, Private Network header, icons, and nested `/bridge`.
pub fn build_base_router(state: AppState) -> Router {
    let pna_header = SetResponseHeaderLayer::overriding(
        HeaderName::from_static("access-control-allow-private-network"),
        HeaderValue::from_static("true"),
    );

    let bridge_hook = dispatcher::create_bridge_dispatcher(state.clone());

    Router::new()
        .route("/icon.svg", get(icons::serve_icon_svg))
        .route("/icon.png", get(icons::serve_icon_png))
        .route("/wallets-list.json", get(tonconnect::handle_wallets_list))
        .route("/wallets-v2.json", get(tonconnect::handle_wallets_list))
        .route("/tc", get(tonconnect::handle_universal_link))
        .route("/ton-connect", get(tonconnect::handle_universal_link))
        .route("/api/v1/ws", get(ws::handle_ws))
        .route("/api/v1/emulate", post(emulate::handle_emulate))
        .nest(
            "/bridge",
            tonnector_bridge::bridge_router(state.bridge.clone(), Some(bridge_hook)),
        )
        .merge(api::core_api_router())
        .merge(api_control::control_api_router())
        .with_state(state)
        .layer(pna_header)
        .layer(cors_layer())
}
