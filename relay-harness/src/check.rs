// standard library
use std::time::Instant;
// external crates
use bcr_ebill_api::service::transport_service::transport_client::TransportClientApi;
use nostr::{event::Kind, filter::Filter};
// local imports
use crate::client::TestClient;
use crate::metrics::Timings;

// end imports

pub async fn check_relay_lists(
    clients: &[TestClient],
    timings: &mut Timings,
    failures: &mut Vec<String>,
) -> usize {
    let authors: Vec<_> = clients.iter().map(|c| c.node_id.npub()).collect();
    let filter = Filter::new().authors(authors).kind(Kind::RelayList);
    let Some(reader) = clients.first() else {
        failures.push("relay list check: no clients".to_string());
        return 0;
    };
    let t = Instant::now();
    let events = match reader.nostr.resolve_events(filter).await {
        Ok(events) => {
            timings.add("query_relay_lists", t.elapsed());
            events
        }
        Err(e) => {
            failures.push(format!("relay list query: {e}"));
            return 0;
        }
    };
    let mut found = 0;
    for c in clients {
        if events.iter().any(|e| c.node_id.equals_npub(&e.pubkey)) {
            found += 1;
        } else {
            failures.push(format!("{} relay list not found", c.name));
        }
    }
    found
}

pub async fn check_events(
    clients: &[TestClient],
    run_id: &str,
    expected: usize,
    timings: &mut Timings,
    failures: &mut Vec<String>,
) -> usize {
    let authors: Vec<_> = clients.iter().map(|c| c.node_id.npub()).collect();
    let filter = Filter::new()
        .authors(authors)
        .kind(Kind::TextNote)
        .hashtag(run_id);
    let Some(reader) = clients.first() else {
        failures.push("public event check: no clients".to_string());
        return 0;
    };
    let t = Instant::now();
    match reader.nostr.resolve_events(filter).await {
        Ok(events) => {
            timings.add("query_events", t.elapsed());
            if events.len() != expected {
                failures.push(format!(
                    "expected {expected} public events, got {}",
                    events.len()
                ));
            }
            events.len()
        }
        Err(e) => {
            failures.push(format!("public event query: {e}"));
            0
        }
    }
}

pub async fn check_dms(
    clients: &[TestClient],
    dms_per_client: usize,
    timings: &mut Timings,
    failures: &mut Vec<String>,
) -> usize {
    let mut received = 0;
    for (i, c) in clients.iter().enumerate() {
        let sender = if i == 0 {
            &clients[clients.len() - 1]
        } else {
            &clients[i - 1]
        };
        let t = Instant::now();
        let wraps = match c
            .nostr
            .resolve_events(Filter::new().kind(Kind::GiftWrap).pubkey(c.node_id.npub()))
            .await
        {
            Ok(w) => w,
            Err(e) => {
                failures.push(format!("{} DM query: {e}", c.name));
                continue;
            }
        };
        let mut from_sender = 0;
        for wrap in &wraps {
            match c.nostr.try_decrypt_private_event(wrap).await {
                Ok(Some((_, _, from))) if sender.node_id.equals_npub(&from) => from_sender += 1,
                Ok(Some(_)) => {}
                Ok(None) => failures.push(format!("{} could not decrypt DM {}", c.name, wrap.id)),
                Err(e) => failures.push(format!("{} DM decrypt error {}: {e}", c.name, wrap.id)),
            }
        }
        timings.add("read_dms", t.elapsed());
        if from_sender == dms_per_client {
            received += 1;
        } else {
            failures.push(format!(
                "{} received {from_sender}/{dms_per_client} DMs from {}",
                c.name, sender.name
            ));
        }
    }
    received
}
