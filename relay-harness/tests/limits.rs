//! Probes that measure the relay's limits. A refusal is a result, not a failure.

// standard library
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
// external crates
use bcr_ebill_api::service::transport_service::transport_client::TransportClientApi;
use bcr_ebill_core::protocol::blockchain::BlockchainType;
use bcr_ebill_core::protocol::crypto::BcrKeys;
use nostr::{
    event::{Event, EventBuilder, EventId, FinalizeEvent, Kind, Tag},
    filter::Filter,
    key::Keys,
    message::{RelayMessage, SubscriptionId},
};
use nostr_sdk::client::ClientNotification;
use nostr_sdk::prelude::StreamExt;
use rand::distr::{Alphanumeric, SampleString};
use relay_harness::error::{Error, Result};
use relay_harness::metrics::Timings;
use relay_harness::probe::{self, Burst, Outcome};
use relay_harness::{client, config, record, report};
use serde::Serialize;
// local imports

// end imports

// Defaults of the env settings with the same names; the README limits were measured with them.
/// Waits after a refusal, in seconds.
const WAITS_S: [usize; 4] = [5, 10, 20, 40];
/// Most writes per burst.
const BURST_CAP: usize = 300;
/// Minutes before retrying a closed chain; one chain each.
const CHAIN_DELAYS_MIN: [usize; 5] = [1, 2, 5, 10, 20];
/// Most blocks per chain.
const CHAIN_CAP: usize = 30;
/// Message size: first size, largest size, and when to stop narrowing.
const SIZE_START: usize = 2 * 1024;
const SIZE_MAX: usize = 16 * 1024 * 1024;
const SIZE_PRECISION: usize = 1024;
/// Total subscriptions open after each step.
const SUBSCRIPTION_STEPS: [usize; 6] = [10, 50, 100, 200, 500, 1_000];
/// How long to wait for subscription replies and events.
const SUBSCRIPTION_WAIT_S: usize = 10;
/// Steady writes at the relay's configured rate of 60 a minute.
const STEADY_WRITES: usize = 200;
const STEADY_EVERY_MS: usize = 1_000;
/// Long chain: one block every 3.5 s stays under 20 per 60 s.
const CHAIN_BLOCK_EVERY_MS: usize = 3_500;
const CHAIN_READ_EVERY: usize = 250;
/// Most connections, and how long each has to connect.
const MAX_CONNECTIONS: usize = 100;
const CONNECTED_WITHIN_S: usize = 5;
/// NIP-01 prefix of a rate-limit refusal.
const RATE_LIMITED: &str = "rate-limited";

/// One write made right after the writer was refused.
#[derive(Serialize)]
struct ScopeCheck {
    sent_by: &'static str,
    accepted: bool,
    reason: Option<String>,
}

/// One message-size attempt.
#[derive(Serialize)]
struct SizeAttempt {
    content_bytes: usize,
    event_bytes: usize,
    accepted: bool,
    reason: Option<String>,
}

/// Replies to one connection's subscriptions.
#[derive(Default)]
struct Subscriptions {
    confirmed: BTreeSet<SubscriptionId>,
    refused: BTreeMap<SubscriptionId, String>,
    notices: Vec<String>,
    /// Subscriptions each event arrived on.
    deliveries: BTreeMap<EventId, BTreeSet<SubscriptionId>>,
}

/// One step of the subscriptions probe.
#[derive(Serialize)]
struct SubscriptionStep {
    open: usize,
    confirmed: usize,
    refused: usize,
    /// Neither confirmed nor refused in time.
    unanswered: usize,
    /// Confirmed subscriptions that got the step's event.
    delivered: usize,
}

/// One read-back of the long chain.
#[derive(Serialize)]
struct ChainRead {
    written: usize,
    returned: usize,
    missing: usize,
    read_ms: f64,
}

/// One chain: filled until closed, then retried after `delay_min`.
#[derive(Serialize)]
struct ChainProbe {
    delay_min: u64,
    filled: Burst,
    reopened: bool,
    reopened_reason: Option<String>,
    /// Blocks accepted after reopening.
    after_reopening: Option<Burst>,
}

/// Measures one connection's DM limit, how it refills, and whether it is per connection, identity
/// or IP.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "limit probe: writes about 100 to 200 DMs; run by hand"]
async fn write_budget() -> Result<()> {
    let cfg = config::from_env("write-budget")?;
    let write_every_ms = config::read_count("WRITE_EVERY_MS", probe::WRITE_EVERY_MS, 1, 10_000)?;
    let waits_s = config::read_list("WAITS_S", &WAITS_S, 1, 600)?;
    let burst_cap = config::read_count("BURST_CAP", BURST_CAP, 1, 100_000)?;
    report::header(
        "write budget",
        &cfg,
        &format!("DMs, one every {write_every_ms} ms  ·  waits {waits_s:?} s"),
    );
    let started = Instant::now();
    let mut failures = Vec::new();
    let mut timings = Timings::default();
    let keys = BcrKeys::new();
    let url = &cfg.relay_url;
    let writer = client::connect_client(url, "writer".into(), keys.clone(), &mut timings).await?;
    let recipient =
        client::connect_client(url, "recipient".into(), BcrKeys::new(), &mut timings).await?;
    // Connect now so they are ready when the writer is refused.
    let same_identity =
        client::connect_client(url, "same identity".into(), keys, &mut timings).await?;
    let new_identity =
        client::connect_client(url, "new identity".into(), BcrKeys::new(), &mut timings).await?;
    let mut pacer = probe::pacer(Duration::from_millis(write_every_ms as u64));
    let mut bursts = Vec::new();
    report::section("bursts");
    let burst =
        probe::dms_until_rejected(&writer, &recipient, url, 0, burst_cap, &mut pacer).await?;
    report_burst(&burst, &mut failures);
    bursts.push(burst);
    for wait in waits_s.iter().map(|&w| w as u64) {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let burst =
            probe::dms_until_rejected(&writer, &recipient, url, wait, burst_cap, &mut pacer)
                .await?;
        report_burst(&burst, &mut failures);
        bursts.push(burst);
    }
    // One write each from the same identity, a new identity, and the writer.
    report::section("who is limited");
    let mut scope = Vec::new();
    for (sent_by, sender) in [
        ("same identity, new connection", &same_identity),
        ("new identity, new connection", &new_identity),
        ("writer again (control)", &writer),
    ] {
        let event = probe::dm(sender, &recipient, url).await?;
        let (accepted, reason) = match probe::send(sender, &event, url).await {
            Outcome::Accepted => (true, None),
            Outcome::Rejected(reason) => (false, Some(reason)),
        };
        let detail = if accepted { "accepted" } else { "rejected" };
        report::step(true, sent_by, detail, Duration::ZERO);
        scope.push(ScopeCheck {
            sent_by,
            accepted,
            reason,
        });
    }
    let settings = serde_json::json!({
        "write_every_ms": write_every_ms,
        "waits_s": waits_s,
        "burst_cap": burst_cap,
    });
    let observations = serde_json::json!({ "bursts": bursts, "who_is_limited": scope });
    finish(
        &cfg,
        "write-budget",
        settings,
        &timings,
        observations,
        &failures,
        started,
    )
}

/// Measures how long a full chain stays closed. Each chain is retried only once, so retries cannot
/// keep it closed.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "limit probe: takes about 21 minutes; run by hand"]
async fn chain_window() -> Result<()> {
    let cfg = config::from_env("chain-window")?;
    let write_every_ms = config::read_count("WRITE_EVERY_MS", probe::WRITE_EVERY_MS, 1, 10_000)?;
    let delays_min = config::read_list("CHAIN_DELAYS_MIN", &CHAIN_DELAYS_MIN, 1, 120)?;
    let chain_cap = config::read_count("CHAIN_CAP", CHAIN_CAP, 1, 10_000)?;
    report::header(
        "chain window",
        &cfg,
        &format!("one chain per delay  ·  each tried once after {delays_min:?} min"),
    );
    let started = Instant::now();
    let mut failures = Vec::new();
    let mut timings = Timings::default();
    let url = &cfg.relay_url;
    let mut pacer = probe::pacer(Duration::from_millis(write_every_ms as u64));
    report::section("fill");
    let mut chains = Vec::new();
    for delay in delays_min.iter().map(|&d| d as u64) {
        let name = format!("writer for {delay} min");
        let writer = client::connect_client(url, name, BcrKeys::new(), &mut timings).await?;
        let chain_id =
            bcr_common::core::BillId::new(BcrKeys::new().pub_key(), bitcoin::Network::Testnet)
                .to_string();
        let filled =
            probe::chain_until_rejected(&writer, url, &chain_id, chain_cap, &mut pacer).await?;
        report_burst(&filled, &mut failures);
        chains.push((delay, writer, chain_id, filled, Instant::now()));
    }
    report::section("try again");
    let mut probes = Vec::new();
    for (delay, writer, chain_id, filled, closed_at) in chains {
        let due = closed_at + Duration::from_secs(delay * 60);
        tokio::time::sleep_until(due.into()).await;
        let event = probe::chain_event(&chain_id, BlockchainType::Bill)?;
        let outcome = probe::send(&writer, &event, url).await;
        let (reopened, reopened_reason) = match outcome {
            Outcome::Accepted => (true, None),
            Outcome::Rejected(reason) => (false, Some(reason)),
        };
        let after_reopening = if reopened {
            let more =
                probe::chain_until_rejected(&writer, url, &chain_id, chain_cap, &mut pacer).await?;
            Some(more)
        } else {
            None
        };
        let detail = match &after_reopening {
            Some(more) => format!(
                "after {delay} min: open, {} more accepted",
                more.accepted + 1
            ),
            None => format!("after {delay} min: still closed"),
        };
        report::step(true, "chain", &detail, Duration::ZERO);
        probes.push(ChainProbe {
            delay_min: delay,
            filled,
            reopened,
            reopened_reason,
            after_reopening,
        });
    }
    let settings = serde_json::json!({
        "write_every_ms": write_every_ms,
        "delays_min": delays_min,
        "chain_cap": chain_cap,
    });
    let observations = serde_json::json!({ "chains": probes });
    finish(
        &cfg,
        "chain-window",
        settings,
        &timings,
        observations,
        &failures,
        started,
    )
}

/// Finds the largest event accepted: double until refused, then halve the gap. The largest is read
/// back to check it is whole.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "limit probe: about 20 writes of up to 16 MB; run by hand"]
async fn message_size() -> Result<()> {
    let cfg = config::from_env("message-size")?;
    let size_start = config::read_count("SIZE_START", SIZE_START, 1, 64 * 1024 * 1024)?;
    let size_max = config::read_count("SIZE_MAX", SIZE_MAX, 1, 64 * 1024 * 1024)?;
    let size_precision = config::read_count("SIZE_PRECISION", SIZE_PRECISION, 1, 1024 * 1024)?;
    report::header(
        "message size",
        &cfg,
        &format!(
            "public events from {size_start} B up to {size_max} B, doubling, then halving the gap to {size_precision} B"
        ),
    );
    let started = Instant::now();
    let mut failures = Vec::new();
    let mut timings = Timings::default();
    let mut attempts = Vec::new();
    report::section("attempts");
    // Largest accepted size and event, and smallest refused size.
    let mut accepted: Option<(usize, Event)> = None;
    let mut refused: Option<usize> = None;
    let mut size = size_start;
    while refused.is_none() && size <= size_max {
        let (attempt, event) = try_size(&cfg, size, &mut timings).await?;
        if attempt.accepted {
            accepted = Some((size, event));
            size *= 2;
        } else {
            refused = Some(size);
        }
        attempts.push(attempt);
    }
    if let (Some((low, _)), Some(high)) = (&accepted, refused) {
        let (mut low, mut high) = (*low, high);
        while high - low > size_precision {
            let mid = (low + high) / 2;
            let (attempt, event) = try_size(&cfg, mid, &mut timings).await?;
            if attempt.accepted {
                low = mid;
                accepted = Some((mid, event));
            } else {
                high = mid;
            }
            attempts.push(attempt);
        }
        refused = Some(high);
    }
    report::section("result");
    let read_back = match &accepted {
        Some((largest, event)) => {
            let reader = client::connect_client(
                &cfg.relay_url,
                "reader".into(),
                BcrKeys::new(),
                &mut timings,
            )
            .await?;
            let stored = reader
                .nostr
                .resolve_events(Filter::new().id(event.id))
                .await;
            let whole = matches!(&stored, Ok(events) if events.first().is_some_and(|e| e.content == event.content));
            if !whole {
                failures.push(format!(
                    "largest accepted event ({largest} B of content) did not come back whole"
                ));
            }
            let detail = match refused {
                Some(high) => format!("largest accepted {largest} B, refused at {high} B"),
                None => format!("no refusal up to {largest} B"),
            };
            report::step(whole, "size", &detail, Duration::ZERO);
            whole
        }
        None => {
            failures.push(format!("even {size_start} B of content was refused"));
            false
        }
    };
    let settings = serde_json::json!({
        "start_bytes": size_start,
        "max_bytes": size_max,
        "precision_bytes": size_precision,
    });
    let observations = serde_json::json!({
        "largest_accepted_content_bytes": accepted.as_ref().map(|(size, _)| size),
        "smallest_refused_content_bytes": refused,
        "largest_read_back_whole": read_back,
        "attempts": attempts,
    });
    finish(
        &cfg,
        "message-size",
        settings,
        &timings,
        observations,
        &failures,
        started,
    )
}

/// Finds how many subscriptions one connection holds; each step must be confirmed and get an event.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "limit probe: up to 1,000 subscriptions, one write per step; run by hand"]
async fn subscriptions() -> Result<()> {
    let cfg = config::from_env("subscriptions")?;
    let steps_n = config::read_list("SUBSCRIPTION_STEPS", &SUBSCRIPTION_STEPS, 1, 100_000)?;
    let wait_s = config::read_count("SUBSCRIPTION_WAIT_S", SUBSCRIPTION_WAIT_S, 1, 300)?;
    let subscription_wait = Duration::from_secs(wait_s as u64);
    report::header(
        "subscriptions",
        &cfg,
        &format!("one connection  ·  steps {steps_n:?}"),
    );
    let started = Instant::now();
    let failures = Vec::new();
    let mut timings = Timings::default();
    let url = &cfg.relay_url;
    let subscriber =
        client::connect_client(url, "subscriber".into(), BcrKeys::new(), &mut timings).await?;
    let poster = client::connect_client(url, "poster".into(), BcrKeys::new(), &mut timings).await?;
    let poster_key = poster.node_id.npub();
    let poster_keys = poster
        .nostr
        .get_signer(&poster.node_id)
        .map_err(Error::Signer)?;
    // Take the stream before subscribing so no reply is missed.
    let mut notifications = subscriber
        .nostr
        .client()
        .await
        .map_err(Error::Listen)?
        .notifications();
    let seen = Arc::new(Mutex::new(Subscriptions::default()));
    let task_seen = seen.clone();
    let task = tokio::spawn(async move {
        while let Some(notification) = notifications.next().await {
            let ClientNotification::Message { message, .. } = notification else {
                continue;
            };
            let mut seen = task_seen.lock().unwrap_or_else(|e| e.into_inner());
            match *message {
                RelayMessage::EndOfStoredEvents(id) => {
                    seen.confirmed.insert(id.into_owned());
                }
                RelayMessage::Closed {
                    subscription_id,
                    message,
                } => {
                    seen.refused
                        .insert(subscription_id.into_owned(), message.into_owned());
                }
                RelayMessage::Notice(message) => seen.notices.push(message.into_owned()),
                RelayMessage::Event {
                    subscription_id,
                    event,
                } => {
                    let id = event.id;
                    let delivered = seen.deliveries.entry(id).or_default();
                    delivered.insert(subscription_id.into_owned());
                }
                _ => {}
            }
        }
    });
    let counts = |seen: &Mutex<Subscriptions>| {
        let seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        (seen.confirmed.len(), seen.refused.len())
    };
    report::section("steps");
    let mut steps = Vec::new();
    let mut open = 0;
    for &target in &steps_n {
        let t = Instant::now();
        while open < target {
            let contact = Keys::generate().public_key();
            let filter = Filter::new().authors([contact, poster_key]);
            subscriber
                .nostr
                .subscribe(filter)
                .await
                .map_err(Error::Listen)?;
            open += 1;
        }
        // Wait for a reply to every subscription.
        let waiting = Instant::now();
        while counts(&seen).0 + counts(&seen).1 < open && waiting.elapsed() < subscription_wait {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let (confirmed, refused) = counts(&seen);
        // One event every subscription should get.
        let event = EventBuilder::new(Kind::TextNote, format!("subscriptions probe, {open} open"))
            .tag(Tag::hashtag(&cfg.run_id))
            .finalize(poster_keys.as_ref())
            .map_err(Error::SignEvent)?;
        let _ = probe::send(&poster, &event, url).await;
        let delivered_on = |seen: &Mutex<Subscriptions>| {
            let seen = seen.lock().unwrap_or_else(|e| e.into_inner());
            seen.deliveries.get(&event.id).map_or(0, |subs| subs.len())
        };
        let waiting = Instant::now();
        while delivered_on(&seen) < confirmed && waiting.elapsed() < subscription_wait {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let delivered = delivered_on(&seen);
        let step = SubscriptionStep {
            open,
            confirmed,
            refused,
            unanswered: open - confirmed - refused,
            delivered,
        };
        let detail = format!(
            "{open} open: {confirmed} confirmed, {refused} refused, {} unanswered, {delivered} got the event",
            step.unanswered
        );
        let clean = step.refused == 0 && step.unanswered == 0 && step.delivered == step.confirmed;
        report::step(true, "subscribe", &detail, t.elapsed());
        steps.push(step);
        if !clean {
            break;
        }
    }
    task.abort();
    let (refusals, notices) = {
        let seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut refusals: Vec<String> = seen.refused.values().cloned().collect();
        refusals.sort();
        refusals.dedup();
        (refusals, seen.notices.clone())
    };
    for reason in refusals.iter().chain(notices.iter()) {
        report::note(reason);
    }
    let settings = serde_json::json!({ "steps": steps_n, "wait_s": wait_s });
    let observations = serde_json::json!({
        "steps": steps,
        "refusal_reasons": refusals,
        "notices": notices,
    });
    finish(
        &cfg,
        "subscriptions",
        settings,
        &timings,
        observations,
        &failures,
        started,
    )
}

/// Sends one event of `size` bytes on a fresh connection, in case an oversized one drops it.
async fn try_size(
    cfg: &config::Config,
    size: usize,
    timings: &mut Timings,
) -> Result<(SizeAttempt, Event)> {
    tokio::time::sleep(Duration::from_secs(1)).await;
    let writer = client::connect_client(
        &cfg.relay_url,
        format!("writer {size} B"),
        BcrKeys::new(),
        timings,
    )
    .await?;
    let content = Alphanumeric.sample_string(&mut rand::rng(), size);
    let event = EventBuilder::new(Kind::TextNote, content)
        .tag(Tag::hashtag(&cfg.run_id))
        .finalize(&Keys::generate())
        .map_err(Error::SignEvent)?;
    let event_bytes = serde_json::to_string(&event).map_or(0, |json| json.len());
    let (accepted, reason) = match probe::send(&writer, &event, &cfg.relay_url).await {
        Outcome::Accepted => (true, None),
        Outcome::Rejected(reason) => (false, Some(reason)),
    };
    let detail = match &reason {
        None => format!("{size} B content ({event_bytes} B message): accepted"),
        Some(reason) => format!("{size} B content ({event_bytes} B message): refused, {reason}"),
    };
    report::step(true, "try", &detail, Duration::ZERO);
    let attempt = SizeAttempt {
        content_bytes: size,
        event_bytes,
        accepted,
        reason,
    };
    Ok((attempt, event))
}

/// Finds how many connections one machine can hold. `HOLD_S` keeps them open afterwards.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "limit probe: up to 100 connections; run by hand"]
async fn connections() -> Result<()> {
    let cfg = config::from_env("connections")?;
    let hold_s = config::read_count("HOLD_S", 0, 0, 600)?;
    let max_connections = config::read_count("MAX_CONNECTIONS", MAX_CONNECTIONS, 1, 10_000)?;
    let within_s = config::read_count("CONNECTED_WITHIN_S", CONNECTED_WITHIN_S, 1, 60)?;
    let connected_within = Duration::from_secs(within_s as u64);
    report::header(
        "connections",
        &cfg,
        &format!("up to {max_connections}, one by one, all kept open"),
    );
    let started = Instant::now();
    let failures = Vec::new();
    let mut timings = Timings::default();
    let mut open = Vec::new();
    let mut first_failed: Option<usize> = None;
    report::section("connect");
    let t = Instant::now();
    for i in 0..max_connections {
        let name = format!("client-{i}");
        let client =
            client::connect_client(&cfg.relay_url, name, BcrKeys::new(), &mut timings).await?;
        let waiting = Instant::now();
        while !client.nostr.has_connected_relays().await && waiting.elapsed() < connected_within {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let connected = client.nostr.has_connected_relays().await;
        open.push(client);
        if !connected {
            first_failed = Some(i + 1);
            break;
        }
    }
    let detail = match first_failed {
        Some(n) => format!("connection {n} did not connect; {} were open", n - 1),
        None => format!("all {max_connections} connected"),
    };
    report::step(first_failed.is_none(), "connections", &detail, t.elapsed());
    if hold_s > 0 {
        report::note(&format!(
            "holding {} connections open for {hold_s} s",
            open.len()
        ));
        tokio::time::sleep(Duration::from_secs(hold_s as u64)).await;
    }
    let summaries = timings.summaries();
    report::metrics(&summaries);
    let settings = serde_json::json!({
        "max_connections": max_connections,
        "connected_within_s": within_s,
        "hold_s": hold_s,
    });
    let observations = serde_json::json!({
        "first_failed_connection": first_failed,
        "open_when_stopped": open.len(),
    });
    finish(
        &cfg,
        "connections",
        settings,
        &timings,
        observations,
        &failures,
        started,
    )
}

/// One DM a second, the relay's configured rate; every write must be accepted.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "steady writes at the configured rate: about 3.5 minutes; run by hand"]
async fn steady_writes() -> Result<()> {
    let cfg = config::from_env("steady-writes")?;
    let writes = config::read_count("STEADY_WRITES", STEADY_WRITES, 1, 100_000)?;
    let every_ms = config::read_count("STEADY_EVERY_MS", STEADY_EVERY_MS, 1, 60_000)?;
    report::header(
        "steady writes",
        &cfg,
        &format!("{writes} DMs from one connection, one every {every_ms} ms"),
    );
    let started = Instant::now();
    let mut failures = Vec::new();
    let mut timings = Timings::default();
    let url = &cfg.relay_url;
    let writer = client::connect_client(url, "writer".into(), BcrKeys::new(), &mut timings).await?;
    let recipient =
        client::connect_client(url, "recipient".into(), BcrKeys::new(), &mut timings).await?;
    let mut pacer = tokio::time::interval(Duration::from_millis(every_ms as u64));
    pacer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    report::section("writes");
    let t = Instant::now();
    let mut accepted = 0;
    for i in 0..writes {
        let event = probe::dm(&writer, &recipient, url).await?;
        pacer.tick().await;
        let sent = Instant::now();
        match probe::send(&writer, &event, url).await {
            Outcome::Accepted => {
                timings.add("write_dm", sent.elapsed());
                accepted += 1;
            }
            Outcome::Rejected(reason) => {
                failures.push(format!("write {} of {writes} refused: {reason}", i + 1));
                break;
            }
        }
    }
    let detail = format!("{accepted}/{writes} accepted at one every {every_ms} ms");
    report::step(accepted == writes, "writes", &detail, t.elapsed());
    let settings = serde_json::json!({
        "writes": writes,
        "every_ms": every_ms,
    });
    let observations = serde_json::json!({ "accepted": accepted });
    finish(
        &cfg,
        "steady-writes",
        settings,
        &timings,
        observations,
        &failures,
        started,
    )
}

/// Writes one long chain and reads it back every `CHAIN_READ_EVERY` blocks; every block must come
/// back.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "long chain: about 2 hours for 2,000 blocks; run by hand"]
async fn long_chain() -> Result<()> {
    let cfg = config::from_env("long-chain")?;
    let blocks = config::read_count("CHAIN_BLOCKS", 2_000, 20, 100_000)?;
    let writers_n = config::read_count("CHAIN_WRITERS", 1, 1, 100)?;
    let block_every_ms =
        config::read_count("CHAIN_BLOCK_EVERY_MS", CHAIN_BLOCK_EVERY_MS, 1, 60_000)?;
    let read_every = config::read_count("CHAIN_READ_EVERY", CHAIN_READ_EVERY, 1, 100_000)?;
    let kind = match std::env::var("CHAIN_TYPE").as_deref() {
        Err(_) | Ok("bill") => BlockchainType::Bill,
        Ok("company") => BlockchainType::Company,
        Ok("identity") => BlockchainType::Identity,
        Ok(_) => return Err(Error::ChainType),
    };
    report::header(
        "long chain",
        &cfg,
        &format!(
            "{blocks} blocks on one {kind:?} chain from {writers_n} connections, each one every {block_every_ms} ms, read back every {read_every}"
        ),
    );
    let started = Instant::now();
    let mut failures = Vec::new();
    let mut timings = Timings::default();
    let url = &cfg.relay_url;
    let mut writers = Vec::new();
    for w in 0..writers_n {
        let name = format!("writer-{w}");
        writers.push(client::connect_client(url, name, BcrKeys::new(), &mut timings).await?);
    }
    // Bill chains use a bill ID; company and identity chains a node ID.
    let key = BcrKeys::new().pub_key();
    let chain_id = match kind {
        BlockchainType::Bill => {
            bcr_common::core::BillId::new(key, bitcoin::Network::Testnet).to_string()
        }
        _ => bcr_common::core::NodeId::new(key, bitcoin::Network::Testnet).to_string(),
    };
    // Writers take turns, so they share the pace.
    let mut pacer =
        tokio::time::interval(Duration::from_millis(block_every_ms as u64) / writers_n as u32);
    pacer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    report::section("blocks");
    let mut written = BTreeSet::new();
    let mut reads = Vec::new();
    for i in 1..=blocks {
        let event = probe::chain_event(&chain_id, kind)?;
        pacer.tick().await;
        let sent = Instant::now();
        let writer = &writers[i % writers_n];
        if let Outcome::Rejected(reason) = probe::send(writer, &event, url).await {
            failures.push(format!("block {i} of {blocks} refused: {reason}"));
            break;
        }
        timings.add("write_block", sent.elapsed());
        written.insert(event.id);
        if i % read_every == 0 || i == blocks {
            reads.push(read_chain(&writers[0], &chain_id, kind, &written, &mut failures).await);
        }
    }
    let settings = serde_json::json!({
        "blocks": blocks,
        "chain_type": format!("{kind:?}"),
        "writers": writers_n,
        "block_every_ms": block_every_ms,
        "read_every": read_every,
    });
    let observations = serde_json::json!({
        "chain_id": chain_id,
        "written": written.len(),
        "reads": reads,
    });
    finish(
        &cfg,
        "long-chain",
        settings,
        &timings,
        observations,
        &failures,
        started,
    )
}

/// Reads the chain back and checks every block in `written` is there.
async fn read_chain(
    reader: &client::TestClient,
    chain_id: &str,
    kind: BlockchainType,
    written: &BTreeSet<EventId>,
    failures: &mut Vec<String>,
) -> ChainRead {
    let t = Instant::now();
    let returned = match reader.nostr.resolve_public_chain(chain_id, kind).await {
        Ok(events) => events.iter().map(|e| e.id).collect::<BTreeSet<_>>(),
        Err(e) => {
            failures.push(format!("chain read after {} blocks: {e}", written.len()));
            BTreeSet::new()
        }
    };
    let read_ms = (t.elapsed().as_secs_f64() * 10_000.0).round() / 10.0;
    let missing = written.difference(&returned).count();
    if missing > 0 {
        failures.push(format!(
            "chain read after {} blocks: {missing} missing",
            written.len()
        ));
    }
    let detail = format!(
        "{} written, {} returned, {missing} missing",
        written.len(),
        returned.len()
    );
    report::step(missing == 0, "read", &detail, t.elapsed());
    ChainRead {
        written: written.len(),
        returned: returned.len(),
        missing,
        read_ms,
    }
}

/// Prints a burst; a refusal that is not a rate limit is a problem.
fn report_burst(burst: &Burst, failures: &mut Vec<String>) {
    let ended = match &burst.rejected_with {
        Some(reason) if reason.contains(RATE_LIMITED) => "then rate-limited",
        Some(reason) => {
            failures.push(format!("rejected, but not by a rate limit: {reason}"));
            "then rejected (not a rate limit)"
        }
        None => "no rejection before the cap",
    };
    let detail = format!(
        "after {} s: {} accepted in {} s, {ended}",
        burst.waited_s, burst.accepted, burst.seconds
    );
    report::step(true, "burst", &detail, Duration::ZERO);
}

/// Writes the record, prints the summary, and fails if there were problems.
fn finish(
    cfg: &config::Config,
    test: &str,
    settings: serde_json::Value,
    timings: &Timings,
    observations: serde_json::Value,
    failures: &[String],
    started: Instant,
) -> Result<()> {
    let summaries = timings.summaries();
    let path = record::write(cfg, test, settings, &summaries, observations, failures)?;
    report::section("record");
    report::note(&path.display().to_string());
    report::summary(failures, started.elapsed());
    assert!(
        failures.is_empty(),
        "{} problems, listed above",
        failures.len()
    );
    Ok(())
}
