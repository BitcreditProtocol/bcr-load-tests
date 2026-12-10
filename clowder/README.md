# Clowder Load Tests

Load tests for the Clowder mint network, used the way a wallet uses it. k6 can't talk to the mints directly, so it
calls `wallet-service`, which runs real Wallet-Core wallets. The k6 scripts follow in a separate pull request.

```text
k6 script  --HTTP-->  wallet-service  --Wallet-Core v0.9.17-->  mint
```

## Before You Start

- **Rust:** rustup installs the pinned toolchain (`wallet-service/rust-toolchain.toml`) on first use.
- **Wallet-Core:** pinned to `v0.9.17` in `wallet-service/Cargo.toml`. Keep `WALLET_CORE` in `src/routes.rs` the same.
- **Test money:** seeds and leftover tokens are real ecash; they stay in `wallet-service/data/` (git-ignored) and are
  never printed.

## Layout

| File | What it does |
|---|---|
| `wallet-service/src/main.rs` | Starts the service: run directory, wallets, HTTP server |
| `wallet-service/src/config.rs` | Settings from environment variables |
| `wallet-service/src/routes.rs` | One endpoint per wallet action |
| `wallet-service/src/error.rs` | Errors and their HTTP status and code |

The service holds no load logic; the caller decides what to call and how often.

## Run the Service

```bash
cd wallet-service
MINT_URL=https://mint.wildcat0.clowder-dev.minibill.tech cargo run --release
```

## Wallet Service

Each start makes a fresh `data/run-<time>/` with its own database and seeds. `RESUME=data/run-<time>` reopens a run
with its wallets. It listens on loopback only, since it holds real wallets and has no login.

| Setting | Default | Meaning |
|---|---|---|
| `MINT_URL` | `https://mint.wildcat2.clowder-dev.minibill.tech` | Default mint for new wallets |
| `NETWORK` | `testnet` | Bitcoin network |
| `NOSTR_RELAYS` | `wss://relay.wildcat2.clowder-dev.minibill.tech` | Comma-separated |
| `ESPLORA_URLS` | `https://esplora.minibill.tech` | Comma-separated; only for mint and melt |
| `DATA_DIR` | `data` | Run directories and leftover tokens |
| `RESUME` | none | Run directory to reopen |
| `LISTEN` | `127.0.0.1:8080` | HTTP address |

### Endpoints

| Call | Body | Returns |
|---|---|---|
| `GET /info` | | `{"mint_url", "network", "wallet_core"}` |
| `POST /jobs` | | `{"ok"}`: Wallet-Core's regular jobs for every wallet |
| `GET /wallets` | | `{"wallet_ids"}` |
| `POST /wallets` | `{}` or `{"mint_url"}` | `{"wallet_id"}` |
| `GET /wallets/{id}/balance` | | `{"debit", "credit", "total"}` in sat |
| `POST /wallets/{id}/pay_by_token` | `{"amount"}` | `{"tx_id", "token"}` |
| `POST /wallets/{id}/receive` | `{"token"}` | `{"tx_id"}` |
| `POST /wallets/{id}/pay_all` | | `{"amount", "token"}`: whole balance less the fee |
| `POST /wallets/{id}/cash_out` | | `{"amount", "file"}`: like `pay_all`, saved to a file |
| `POST /wallets/{id}/reclaim` | | `{"reclaimed", "tried"}`: takes back unreceived tokens |
| `POST /wallets/{id}/restore` | `{}` or `{"mint_url"}` | `{"wallet_id", "total"}`: restores from the saved seed |

Errors return `{"error": code}`; details go to the service's output.

| Status | Code |
|---|---|
| 400 | `invalid_token` |
| 404 | `wallet_not_found` |
| 409 | `insufficient_balance` |
| 502 | `mint_error` |
| 500 | `wallet_error`, `service_error` |

## Checks

```bash
cd wallet-service && cargo fmt -- --check && cargo clippy --all-targets -- -D warnings
```
