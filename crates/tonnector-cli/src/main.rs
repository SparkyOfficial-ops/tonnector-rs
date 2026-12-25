mod config;

use anyhow::Result;
use clap::Parser;
use tokio::net::TcpListener;
use tonnector_bridge::BridgeHub;
use tonnector_core::WalletEngine;
use tonnector_server::{build_router, AppState};

use crate::config::{resolve_config, CliArgs};

#[tokio::main]
async fn main() -> Result<()> {
    let args = CliArgs::parse();
    let cfg = resolve_config(&args)?;

    let engine = WalletEngine::new(cfg.engine)?;
    let bridge = BridgeHub::new(cfg.bridge);
    bridge.set_chaos(cfg.bridge_chaos);

    let bind_addr = format!("{}:{}", cfg.server.host, cfg.server.port);
    let state = AppState::new(cfg.server, engine, bridge);
    let app = build_router(state);

    let listener = TcpListener::bind(&bind_addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
