# Relay Harness

Tests for the nostr relay behind eBills: its limits, its speed under load, and whether a whole inbox or a long
chain comes back on restore. Written in Rust on the E-Bill crates, so it sends the same messages, sizes and queries
as the app, without a browser.

## Before You Start

- **Rust:** rustup installs the pinned toolchain (1.94, in `rust-toolchain.toml`) on first use.
- **E-Bill:** pinned to the `v0.6.1` release in `Cargo.toml`. Every record carries it, read from there by
  `build.rs`. Records made before 2026-11-30 used `v0.6.0`.
- **A live relay:** the tests default to `wss://relay.wildcat2.clowder-dev.minibill.tech`, the dev relay approved
  for load tests. `RELAY_URL` points them at another.

## Run a Test

Every test needs a live relay, so all are `#[ignore]`d and run only with `--ignored`. They run one at a time
(`.cargo/config.toml`), so they never add up to more load than intended.

```bash
cd relay-harness
cargo test --test smoke -- --ignored --nocapture                     # smoke test, what CI runs
cargo test --test limits write_budget -- --ignored --nocapture       # probe: per-connection write limit (~2 min)
cargo test --test limits chain_window -- --ignored --nocapture       # probe: per-bill-chain limit (~21 min)
cargo test --test limits message_size -- --ignored --nocapture       # probe: largest message accepted (~15 s)
cargo test --test limits subscriptions -- --ignored --nocapture      # probe: subscriptions per connection (~3 s)
cargo test --test limits connections -- --ignored --nocapture        # probe: connections from one machine (~25 s)
cargo test --test limits steady_writes -- --ignored --nocapture      # one write a second, the configured rate, must all be accepted (~3.5 min)
CHAIN_TYPE=company cargo test --test limits long_chain -- --ignored --nocapture  # 2,000 blocks on one chain, read back every 250 (~2 h)
```

**The smoke test** creates `CLIENTS` throwaway clients (2 to 1,000, default 3). Each one publishes its relay list,
sends `DMS_PER_CLIENT` real chain-invite DMs to the next client, and publishes `EVENTS_PER_CLIENT` public events of
the same size, about 2.5 KB (both 1 to 25, default 1). Every write is timed until the relay acknowledges it; DMs and
events are also timed until the next client receives them live. Everything is then read back and checked. The test
fails if anything is rejected, missing or not delivered within 30 s.

**The limit probes** measure the relay's limits instead of assuming them. By default they write at most 20 times a second
and treat a rate-limit rejection as a measurement, not a failure. `long_chain` takes `CHAIN_BLOCKS` (20 to 100,000, default 2,000),
`CHAIN_WRITERS` (1 to 100, default 1) and `CHAIN_TYPE` (bill, company or identity).

Every other probe setting can be changed with an environment variable too. The defaults are the values the limits
in the [root README](../README.md#target-relay-and-limits) were measured with, and each run's record keeps the
values it used. Lists are comma-separated, such as `WAITS_S=5,30`.

| Variable | Probe | Default | Allowed |
|---|---|---|---|
| `WRITE_EVERY_MS` | `write_budget`, `chain_window` | 50 (20 writes/s) | 1 to 10,000 |
| `WAITS_S` | `write_budget`: waits after a refusal | 5,10,20,40 | each 1 to 600 |
| `BURST_CAP` | `write_budget`: most writes per burst | 300 | 1 to 100,000 |
| `CHAIN_DELAYS_MIN` | `chain_window`: one chain per delay | 1,2,5,10,20 | each 1 to 120 |
| `CHAIN_CAP` | `chain_window`: most blocks per chain | 30 | 1 to 10,000 |
| `SIZE_START` | `message_size`: first size, bytes | 2,048 | 1 to 64 MB |
| `SIZE_MAX` | `message_size`: largest size, bytes | 16,777,216 (16 MB) | 1 to 64 MB |
| `SIZE_PRECISION` | `message_size`: stop narrowing at, bytes | 1,024 | 1 to 1 MB |
| `SUBSCRIPTION_STEPS` | `subscriptions`: total open, rising | 10,50,100,200,500,1000 | each 1 to 100,000 |
| `SUBSCRIPTION_WAIT_S` | `subscriptions`: wait for replies | 10 | 1 to 300 |
| `MAX_CONNECTIONS` | `connections` | 100 | 1 to 10,000 |
| `CONNECTED_WITHIN_S` | `connections`: time to connect | 5 | 1 to 60 |
| `HOLD_S` | `connections`: keep them open after | 0 | 0 to 600 |
| `STEADY_WRITES` | `steady_writes` | 200 | 1 to 100,000 |
| `STEADY_EVERY_MS` | `steady_writes` | 1,000 | 1 to 60,000 |
| `CHAIN_BLOCK_EVERY_MS` | `long_chain`: per writer | 3,500 | 1 to 60,000 |
| `CHAIN_READ_EVERY` | `long_chain`: read back every n blocks | 250 | 1 to 100,000 |

Every run prints a timings table and writes a JSON record to `results/` (git-ignored): the relay, the harness commit,
the E-Bill release, the settings, every timing and every problem.

## How the Code Is Laid Out

`src/` is a library of building blocks; `tests/` holds the tests, one file per area. A test reads its settings,
connects throwaway clients, writes, reads back, and saves a record.

| File | What it does |
|---|---|
| `src/config.rs` | Settings from environment variables |
| `src/client.rs` | Throwaway identities, each with its own connection to the relay |
| `src/publish.rs` | Writes: relay lists, DMs (chain invites) and public events |
| `src/listen.rs` | Live subscriptions, noting when each event arrives |
| `src/check.rs` | Reads back what the clients wrote |
| `src/probe.rs` | Writes until the relay refuses one, for the limit probes |
| `src/metrics.rs` | Timings and their percentiles |
| `src/record.rs` | The JSON record saved for every run |
| `src/report.rs` | Console output |
| `src/error.rs` | The error type |
| `tests/smoke.rs` | Every basic operation once |
| `tests/limits.rs` | The limit probes and the long chain |

Errors come in two kinds. A setup problem, such as a bad setting or a client that cannot connect, returns an `Err`
and stops the test at once. A relay problem, such as a rejected write or a missing event, is added to the test's
list of failures, so one run reports all of them; the test fails at the end if the list is not empty.

## Checks

Before a pull request, from `relay-harness/`:

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
```

**CI** (`.github/workflows/relay-harness.yml`) builds `bcr-wdc-relay` from Wildcat-Auxiliary, starts it with
Postgres, and runs the smoke test against it:

- on pull requests here that touch `relay-harness/`, after both checks above, against Wildcat-Auxiliary `master`;
- from Wildcat-Auxiliary, on pull requests that change `crates/bcr-wdc-relay/`, against that change;
- on demand (Actions, relay-harness, Run workflow), against any Wildcat-Auxiliary branch, tag or commit, for
  example before a release.

A failure shows on the pull request, or reaches whoever started the run. Wildcat-Auxiliary calls it with:

```yaml
on:
  pull_request:
    paths: ["crates/bcr-wdc-relay/**"]
jobs:
  relay-smoke:
    uses: BitcreditProtocol/bcr-load-tests/.github/workflows/relay-harness.yml@master
    with:
      relay_ref: ${{ github.event.pull_request.head.sha }}
```
