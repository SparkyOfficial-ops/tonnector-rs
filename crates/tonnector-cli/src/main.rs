mod config;

use anyhow::Result;
use clap::Parser;
use tokio::net::TcpListener;
use tonnector_bridge::BridgeHub;
use tonnector_core::WalletEngine;
use tonnector_server::{build_router, AppState};
use tracing_subscriber::EnvFilter;

use crate::config::{resolve_config, CliArgs};

fn init_logging(args: &CliArgs) {
    // Suppress stdout logging when TUI owns the terminal
    if args.tui {
        return;
    }

    let default_level = if args.headless { "warn" } else { "info" };
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_level));

    if args.json_logs {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .with_current_span(false)
            .init();
    } else {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_target(false)
            .compact()
            .init();
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = CliArgs::parse();
    init_logging(&args);

    let cfg = resolve_config(&args)?;
    let engine = WalletEngine::new(cfg.engine)?;

    if let Some(ref state_path) = cfg.server.state_file {
        match engine.load_state_file(state_path) {
            Ok(0) => {}
            Ok(count) => {
                tracing::info!(
                    sessions = count,
                    path = %state_path.display(),
                    "restored persisted TonConnect sessions"
                );
            }
            Err(err) => {
                tracing::warn!(
                    path = %state_path.display(),
                    error = %err,
                    "could not load state file"
                );
            }
        }
    }

    let bridge = BridgeHub::new(cfg.bridge);
    bridge.set_chaos(cfg.bridge_chaos);

    let base_url = cfg.server.base_url();
    let bind_addr = format!("{}:{}", cfg.server.host, cfg.server.port);
    let wallet = engine.active_wallet()?;
    let state_file_for_shutdown = cfg.server.state_file.clone();

    let state = AppState::new(cfg.server, engine.clone(), bridge.clone());
    let app = build_router(state);

    let listener = TcpListener::bind(&bind_addr).await?;

    if args.tui {
        #[cfg(feature = "tui")]
        {
            let server_task = tokio::spawn(async move {
                if let Err(err) = axum::serve(listener, app).await {
                    eprintln!("server error: {err}");
                }
            });
            let tui_result = tokio::task::spawn_blocking(move || {
                tonnector_tui::run_tui(base_url, engine, bridge)
            })
            .await?;
            server_task.abort();
            return tui_result;
        }
        #[cfg(not(feature = "tui"))]
        {
            anyhow::bail!("This binary was compiled without the `tui` feature");
        }
    }

    if args.headless {
        if args.json_logs {
            tracing::info!(
                web_ui = %base_url,
                bridge_url = %format!("{base_url}/bridge"),
                wallets_json = %format!("{base_url}/wallets-list.json"),
                wallet_address = %wallet.address_non_bounceable,
                wallet_version = %wallet.version,
                network = %wallet.network,
                "tonnector ready"
            );
        } else {
            println!(
                "tonnector-rs v{} (headless) listening on {base_url} | wallet={} ({}, {})",
                env!("CARGO_PKG_VERSION"),
                wallet.address_non_bounceable,
                wallet.version,
                wallet.network
            );
        }
    } else {
        println!(
            "\ntonnector-rs v{}\n  -> Web UI:       {base_url}\n  -> Bridge URL:   {base_url}/bridge\n  -> Wallets JSON: {base_url}/wallets-list.json\n  -> Universal:    {base_url}/tc\n  -> Mock Wallet:  {} ({}, {}, {})\n",
            env!("CARGO_PKG_VERSION"),
            wallet.address_non_bounceable,
            wallet.version,
            wallet.network,
            cfg.seed_label,
        );
    }

    let engine_shutdown = engine.clone();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            if let Err(err) = tokio::signal::ctrl_c().await {
                tracing::warn!(error = %err, "failed to listen for Ctrl+C shutdown signal");
            }
            if let Some(ref path) = state_file_for_shutdown {
                if let Err(err) = engine_shutdown.save_state_file_async(path).await {
                    tracing::warn!(
                        path = %path.display(),
                        error = %err,
                        "failed to persist state file on shutdown"
                    );
                }
            }
            tracing::info!("shutting down tonnector");
        })
        .await?;

    Ok(())
}
