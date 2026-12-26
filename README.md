# tonnector-rs

Tonnector is a local TonConnect 2.0 bridge and mock wallet for testing TON dApps.
It combines a wallet engine, transaction decoder, web interface, terminal interface,
and control API in a single Rust binary.

## Features

- TonConnect 2.0 HTTP bridge for `@tonconnect/ui` and `@tonconnect/sdk`
- Mock Wallet v4r2 and W5 (v5r1) profiles
- X25519 session encryption with XSalsa20-Poly1305
- Ed25519 `ton_proof` and `signData` signatures
- Decoding for text comments, TEP-74 jetton transfers and burns, TEP-62 NFT transfers,
  STON.fi and DeDust payloads
- Dry-run emulation through TonCenter or TonAPI
- Manual, automatic, rejection, and scripted request policies
- Web UI, terminal UI, and headless mode
- REST and WebSocket APIs for test automation

---

## Quick Start

### Build & Run Locally

```bash
cargo run --release --bin tonnector -- --port 8080 --network testnet
```

Startup output:

```text
tonnector-rs v0.1.0
  -> Web UI:       http://127.0.0.1:8080
  -> Bridge URL:   http://127.0.0.1:8080/bridge
  -> Wallets JSON: http://127.0.0.1:8080/wallets-list.json
  -> Universal:    http://127.0.0.1:8080/tc
  -> Mock Wallet:  0Q... (v4r2, testnet, deterministic seed #0)
```

### Terminal UI (`tmux`-friendly)

```bash
tonnector --tui --port 8080
```

### Headless CI / Docker Mode

```bash
tonnector --headless --policy auto-approve --json-logs
```

---

## Connecting `@tonconnect/ui`

```ts
import { TonConnectUI } from '@tonconnect/ui';

const tonConnectUI = new TonConnectUI({
  manifestUrl: 'http://localhost:3000/tonconnect-manifest.json',
  walletsListConfiguration: {
    includeWallets: [
      {
        appName: 'tonnector',
        name: 'Tonnector Mock',
        imageUrl: 'http://127.0.0.1:8080/icon.png',
        universalLink: 'http://127.0.0.1:8080/tc',
        bridgeUrl: 'http://127.0.0.1:8080/bridge',
        platforms: ['chrome', 'firefox', 'safari', 'macos', 'windows', 'linux'],
      },
    ],
  },
});
```

---

## Deterministic E2E Testing with Playwright

```ts
test('user logs in with ton_proof and sends 10 USDT', async ({ page, request }) => {
  await request.post('http://127.0.0.1:8080/api/v1/policy', {
    data: { connect: 'auto-approve', tx: 'manual' },
  });

  await page.goto('http://localhost:3000');
  await page.getByText('Connect Wallet').click();
  await page.getByText('Tonnector Mock').click();

  const waitTx = request.post('http://127.0.0.1:8080/api/v1/wait/tx?timeout_ms=5000');
  await page.getByText('Pay 10 USDT').click();

  const tx = await (await waitTx).json();
  expect(tx.decoded[0].kind).toBe('jetton_transfer');
  expect(tx.decoded[0].amount).toBe('10000000');

  await request.post(`http://127.0.0.1:8080/api/v1/requests/${tx.id}/approve`);
  await expect(page.getByText('Payment sent!')).toBeVisible();
});
```

Runnable examples in [`examples/react-tonconnect-demo`](examples/react-tonconnect-demo) and [`examples/playwright-e2e`](examples/playwright-e2e).

---

## Control REST & WebSocket API

| Method | Endpoint | Description |
| --- | --- | --- |
| `GET` | `/bridge/events?client_id=...&last_event_id=...` | TonConnect 2.0 SSE stream |
| `POST` | `/bridge/message?client_id=...&to=...&ttl=...` | TonConnect 2.0 encrypted message publish |
| `GET` | `/wallets-list.json` | `@tonconnect/ui` wallet descriptor JSON |
| `GET` | `/tc?v=2&id=...&r=...` | Universal link handler |
| `GET` | `/api/v1/status` | Server URLs, active wallet, sessions, policy, chaos |
| `GET/POST` | `/api/v1/wallets` | List or import custom wallet profiles (seed / hex / 24-word mnemonic) |
| `POST` | `/api/v1/wallets/select` | Switch active wallet, contract version (`v4r2`/`v5r1`), or network (`mainnet`/`testnet`) |
| `GET` | `/api/v1/sessions` | List connected dApp sessions |
| `POST` | `/api/v1/sessions/{id}/disconnect` | Trigger wallet-side disconnect event |
| `POST` | `/api/v1/connect` | Paste any `tc://` or universal link manually |
| `GET/POST` | `/api/v1/policy` | Configure `manual` / `auto-approve` / `auto-reject` / `scripted` rules |
| `GET/POST` | `/api/v1/chaos` | Configure latency, `corruptTonProof`, `dropSseProbability`, forced error codes |
| `POST` | `/api/v1/chaos/drop-sse` | Force-drop all active SSE streams |
| `GET` | `/api/v1/requests` | List all requests with decoded transaction details |
| `POST` | `/api/v1/requests/{id}/approve` | Approve & sign pending request |
| `POST` | `/api/v1/requests/{id}/reject` | Reject with custom `{ code, message }` |
| `POST` | `/api/v1/wait/connect?timeout_ms=...` | Long-poll until next `connect` request arrives |
| `POST` | `/api/v1/wait/tx?timeout_ms=...` | Long-poll until next `sendTransaction` arrives (returns decoded payloads) |
| `POST` | `/api/v1/wait/sign-data?timeout_ms=...` | Long-poll until next `signData` request arrives |
| `POST` | `/api/v1/emulate` | Dry-run emulate a signed BoC via TonCenter / TonAPI |
| `GET` | `/api/v1/ws` | Real-time WebSocket stream of engine events and raw SSE frames |

---

## Cargo Workspace Architecture

```text
tonnector-rs/
├── Cargo.toml                  # Workspace manifest
├── crates/
│   ├── tonnector-core/         # Domain models, sessions, WalletEngine state machine, policies, chaos
│   ├── tonnector-crypto/       # Rust crypto_box, Ed25519, TON 24-word mnemonic, ton_proof, signData
│   ├── tonnector-ton/          # Rust Address, Cell/BoC codec, Wallet v4r2 & W5, Opcode Decoder
│   ├── tonnector-bridge/       # TonConnect 2.0 HTTP Bridge (SSE /events, POST /message, TTL, heartbeat)
│   ├── tonnector-server/       # Axum router: Bridge + /tc + Control REST/WS API + Emulation + Web UI
│   ├── tonnector-tui/          # Interactive ratatui terminal UI
│   └── tonnector-cli/          # `tonnector` binary (clap + tonnector.toml + headless/TUI/Web modes)
├── web/                        # Zero-build Web UI embedded via rust-embed
├──                 # Documentation
└── examples/
    ├── react-tonconnect-demo/  # Minimal @tonconnect/ui React demo
    └── playwright-e2e/         # Deterministic CI/CD Playwright E2E test suite
```

---

## License

MIT, see [LICENSE](LICENSE).
