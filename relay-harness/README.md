# Relay Harness

Tests for the nostr relay behind eBills: its limits, its speed under load, and whether a whole inbox or a long
chain comes back on restore. Written in Rust on the E-Bill crates, so it sends the same messages, sizes and queries
as the app, without a browser.

## Before You Start

- **Rust:** rustup installs the pinned toolchain (1.94, in `rust-toolchain.toml`) on first use.
- **E-Bill:** pinned to the `v0.6.1` release in `Cargo.toml`. `EBILL_TAG` in `src/record.rs` must name the same
  release, since every record carries it. Records made before 2026-11-30 used `v0.6.0`.
- **A live relay:** the tests default to `wss://relay.wildcat2.clowder-dev.minibill.tech`, the dev relay approved
  for load tests. `RELAY_URL` points them at another.

## How the Code Is Laid Out

`src/` is a library of building blocks; `tests/` holds the tests, one file per area. A test reads its settings,
connects throwaway clients, writes, reads back, and saves a record.

| File | What it does |
|---|---|
| `src/config.rs` | Settings from environment variables, with caps that keep the tests light |
| `src/client.rs` | Throwaway identities, each with its own connection to the relay |
| `src/metrics.rs` | Timings and their percentiles |
| `src/record.rs` | The JSON record saved for every run |
| `src/report.rs` | Console output |
| `src/error.rs` | The error type |

Errors come in two kinds. A setup problem, such as a bad setting or a client that cannot connect, returns an `Err`
and stops the test at once. A relay problem, such as a rejected write or a missing event, is added to the test's
list of failures, so one run reports all of them; the test fails at the end if the list is not empty.

## Checks

Before a pull request, from `relay-harness/`:

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
```
