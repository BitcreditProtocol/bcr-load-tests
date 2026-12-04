# BCR Load Test

Load tests for the nostr relay behind eBills.

## Relay Harness

[`relay-harness/`](relay-harness/README.md) tests the relay directly through the E-Bill crates, without a browser.
It has a smoke test, which CI runs, and probes that measure the relay's limits. How to run each test, its settings
and how the code is laid out: [relay-harness/README.md](relay-harness/README.md).

```bash
cd relay-harness
cargo test --test smoke -- --ignored --nocapture
```

Every run writes a JSON record to `relay-harness/results/` (git-ignored).

## Target Relay and Limits

All tests talk to wildcat2, the relay approved for load tests, unless `RELAY_URL` says otherwise:

```text
wss://relay.wildcat2.clowder-dev.minibill.tech
```

Known relay limits, measured with the limit probes at their default settings and confirmed in the relay's code:

- **All writes, DMs included**: 60 per minute per connection
- **Blocks per chain** (bill, identity or company): 20 per 60 s per connection
- **Message size**: 64 KB; **subscriptions**: 500 per connection

## Playwright Scenarios (deprecated)

The earlier scenarios drive the eBills WASM client in headless Chromium. They are deprecated and no longer
maintained; their guide is in [playwright.md](playwright.md).
