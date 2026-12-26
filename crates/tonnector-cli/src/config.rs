use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use serde::Deserialize;
use tonnector_bridge::{BridgeChaos, BridgeConfig};
use tonnector_core::{
    ChaosConfig, EngineConfig, KeySource, Network, PolicyConfig, PolicyMode, WalletVersion,
};
use tonnector_server::{EmulationProvider, ServerConfig};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliPolicy {
    Manual,
    AutoApprove,
    AutoReject,
}

impl From<CliPolicy> for PolicyMode {
    fn from(value: CliPolicy) -> Self {
        match value {
            CliPolicy::Manual => PolicyMode::Manual,
            CliPolicy::AutoApprove => PolicyMode::AutoApprove,
            CliPolicy::AutoReject => PolicyMode::AutoReject,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliEmulateProvider {
    Toncenter,
    Tonapi,
}

/// Cross-platform local TonConnect 2.0 bridge, mock wallet, transaction inspector & CI/CD Control API.
#[derive(Debug, Parser)]
#[command(name = "tonnector", version, about)]
pub struct CliArgs {
    /// Path to a TOML config file (e.g. tonnector.toml)
    #[arg(long, env = "TONNECTOR_CONFIG")]
    pub config: Option<PathBuf>,

    /// Bind host address
    #[arg(long, env = "TONNECTOR_HOST")]
    pub host: Option<String>,

    /// Bind HTTP port (Bridge + Web UI + Control API)
    #[arg(short, long, env = "TONNECTOR_PORT")]
    pub port: Option<u16>,

    /// Override public base URL when running behind a reverse proxy or tunnel
    #[arg(long, env = "TONNECTOR_PUBLIC_URL")]
    pub public_url: Option<String>,

    /// TON network: testnet (-3) or mainnet (-239)
    #[arg(short, long, env = "TONNECTOR_NETWORK")]
    pub network: Option<String>,

    /// Wallet contract version: v4r2 or v5r1 (W5)
    #[arg(
        long = "wallet-version",
        alias = "wallet",
        env = "TONNECTOR_WALLET_VERSION"
    )]
    pub wallet_version: Option<String>,

    /// Deterministic mock seed index (default: 0)
    #[arg(long, env = "TONNECTOR_SEED_INDEX")]
    pub seed_index: Option<u32>,

    /// Raw 64-char hex Ed25519 private seed
    #[arg(long, env = "TONNECTOR_PRIVATE_KEY")]
    pub private_key: Option<String>,

    /// 24-word TON mnemonic phrase
    #[arg(long, env = "TONNECTOR_MNEMONIC")]
    pub mnemonic: Option<String>,

    /// Default automation policy for all request types
    #[arg(long, value_enum, env = "TONNECTOR_POLICY")]
    pub policy: Option<CliPolicy>,

    /// Policy override for connect requests
    #[arg(long, value_enum)]
    pub connect_policy: Option<CliPolicy>,

    /// Policy override for sendTransaction requests
    #[arg(long, value_enum)]
    pub tx_policy: Option<CliPolicy>,

    /// Chaos Mode: artificial latency (ms) injected into bridge deliveries
    #[arg(long, env = "TONNECTOR_LATENCY_MS")]
    pub latency_ms: Option<u64>,

    /// Chaos Mode: intentionally corrupt ton_proof Ed25519 signatures
    #[arg(long, default_value_t = false)]
    pub corrupt_ton_proof: bool,

    /// Optional path to persist sessions and seqnos as JSON across restarts
    #[arg(long, env = "TONNECTOR_STATE_FILE")]
    pub state_file: Option<PathBuf>,

    /// Optional dry-run transaction emulator provider (toncenter | tonapi)
    #[arg(long, value_enum, env = "TONNECTOR_EMULATE_VIA")]
    pub emulate_via: Option<CliEmulateProvider>,

    /// Optional API key for the dry-run emulator provider
    #[arg(long, env = "TONNECTOR_EMULATE_API_KEY")]
    pub emulate_api_key: Option<String>,

    /// Launch interactive terminal UI (ratatui)
    #[arg(long, default_value_t = false)]
    pub tui: bool,

    /// Run in headless CI/CD mode (minimal output, clean shutdown)
    #[arg(long, default_value_t = false)]
    pub headless: bool,

    /// Emit structured JSON logs to stdout (ideal for GitHub Actions / Docker)
    #[arg(long, default_value_t = false)]
    pub json_logs: bool,
}

#[derive(Debug, Default, Deserialize)]
pub struct FileConfig {
    #[serde(default)]
    pub server: FileServerSection,
    #[serde(default)]
    pub wallet: FileWalletSection,
    #[serde(default)]
    pub policy: FilePolicySection,
    #[serde(default)]
    pub chaos: FileChaosSection,
    #[serde(default)]
    pub bridge: FileBridgeSection,
    #[serde(default)]
    pub emulation: FileEmulationSection,
}

#[derive(Debug, Default, Deserialize)]
pub struct FileServerSection {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub public_url: Option<String>,
    pub state_file: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FileWalletSection {
    pub network: Option<String>,
    pub version: Option<String>,
    pub workchain: Option<i32>,
    pub seed_index: Option<u32>,
    pub private_key: Option<String>,
    pub mnemonic: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FilePolicySection {
    pub connect: Option<PolicyMode>,
    pub tx: Option<PolicyMode>,
    pub sign_data: Option<PolicyMode>,
    pub reject_code: Option<i32>,
    pub reject_message: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FileChaosSection {
    pub latency_ms: Option<u64>,
    pub corrupt_ton_proof: Option<bool>,
    pub drop_sse_probability: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FileBridgeSection {
    pub default_ttl_secs: Option<u64>,
    pub max_ttl_secs: Option<u64>,
    pub heartbeat_secs: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FileEmulationSection {
    pub provider: Option<String>,
    pub api_key: Option<String>,
}

pub struct ResolvedRuntimeConfig {
    pub server: ServerConfig,
    pub engine: EngineConfig,
    pub bridge: BridgeConfig,
    pub bridge_chaos: BridgeChaos,
    pub seed_label: String,
}

pub fn resolve_config(args: &CliArgs) -> Result<ResolvedRuntimeConfig> {
    let file_cfg = if let Some(ref path) = args.config {
        load_file_config(path)?
    } else if Path::new("tonnector.toml").exists() {
        load_file_config(Path::new("tonnector.toml"))?
    } else {
        FileConfig::default()
    };

    let host = args
        .host
        .clone()
        .or(file_cfg.server.host)
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let port = args.port.or(file_cfg.server.port).unwrap_or(8080);
    let public_url = args.public_url.clone().or(file_cfg.server.public_url);
    let state_file = args.state_file.clone().or(file_cfg.server.state_file);

    let network_str = args
        .network
        .clone()
        .or(file_cfg.wallet.network)
        .unwrap_or_else(|| "testnet".to_string());
    let network: Network = network_str.parse()?;

    let version_str = args
        .wallet_version
        .clone()
        .or(file_cfg.wallet.version)
        .unwrap_or_else(|| "v4r2".to_string());
    let version: WalletVersion = version_str.parse()?;
    let workchain = file_cfg.wallet.workchain.unwrap_or(0);

    let (key_source, seed_label) = if let Some(hex) = args
        .private_key
        .clone()
        .or(file_cfg.wallet.private_key)
        .filter(|s| !s.trim().is_empty())
    {
        (
            KeySource::PrivateKeyHex { hex },
            "custom private key".to_string(),
        )
    } else if let Some(words) = args
        .mnemonic
        .clone()
        .or(file_cfg.wallet.mnemonic)
        .filter(|s| !s.trim().is_empty())
    {
        (
            KeySource::Mnemonic { words },
            "24-word mnemonic".to_string(),
        )
    } else {
        let index = args.seed_index.or(file_cfg.wallet.seed_index).unwrap_or(0);
        (
            KeySource::Deterministic { index },
            format!("deterministic seed #{index}"),
        )
    };

    let mut policy = PolicyConfig::default();
    if let Some(c) = file_cfg.policy.connect {
        policy.connect = c;
    }
    if let Some(t) = file_cfg.policy.tx {
        policy.tx = t;
    }
    if let Some(s) = file_cfg.policy.sign_data {
        policy.sign_data = s;
    }
    if let Some(code) = file_cfg.policy.reject_code {
        policy.reject_code = code;
    }
    if let Some(msg) = file_cfg.policy.reject_message {
        policy.reject_message = msg;
    }
    if let Some(all) = args.policy {
        let m: PolicyMode = all.into();
        policy.connect = m;
        policy.tx = m;
        policy.sign_data = m;
    }
    if let Some(c) = args.connect_policy {
        policy.connect = c.into();
    }
    if let Some(t) = args.tx_policy {
        policy.tx = t.into();
    }

    let latency_ms = args.latency_ms.or(file_cfg.chaos.latency_ms).unwrap_or(0);
    let corrupt_ton_proof =
        args.corrupt_ton_proof || file_cfg.chaos.corrupt_ton_proof.unwrap_or(false);
    let drop_sse_probability = file_cfg.chaos.drop_sse_probability.unwrap_or(0.0);

    let chaos = ChaosConfig {
        latency_ms,
        corrupt_ton_proof,
        drop_sse_probability,
        ..Default::default()
    };

    let bridge_chaos = BridgeChaos {
        latency_ms,
        drop_sse_probability,
    };

    let mut bridge = BridgeConfig::default();
    if let Some(v) = file_cfg.bridge.default_ttl_secs {
        bridge.default_ttl_secs = v;
    }
    if let Some(v) = file_cfg.bridge.max_ttl_secs {
        bridge.max_ttl_secs = v;
    }
    if let Some(v) = file_cfg.bridge.heartbeat_secs {
        bridge.heartbeat_secs = v;
    }

    let api_key = args.emulate_api_key.clone().or(file_cfg.emulation.api_key);
    let emulation = match args.emulate_via {
        Some(CliEmulateProvider::Toncenter) => Some(EmulationProvider::Toncenter { api_key }),
        Some(CliEmulateProvider::Tonapi) => Some(EmulationProvider::Tonapi { api_key }),
        None => match file_cfg.emulation.provider.as_deref() {
            Some("toncenter") => Some(EmulationProvider::Toncenter { api_key }),
            Some("tonapi") => Some(EmulationProvider::Tonapi { api_key }),
            _ => None,
        },
    };

    Ok(ResolvedRuntimeConfig {
        server: ServerConfig {
            host,
            port,
            public_url,
            state_file,
            emulation,
        },
        engine: EngineConfig {
            network,
            version,
            workchain,
            key_source,
            policy,
            chaos,
        },
        bridge,
        bridge_chaos,
        seed_label,
    })
}

fn load_file_config(path: &Path) -> Result<FileConfig> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read config file {}", path.display()))?;
    toml::from_str(&raw).with_context(|| format!("invalid TOML in {}", path.display()))
}
