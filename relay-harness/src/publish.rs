// standard library
use std::time::Instant;
// external crates
use bcr_common::core::BillId;
use bcr_ebill_api::service::transport_service::transport_client::TransportClientApi;
use bcr_ebill_core::protocol::{
    blockchain::bill::participant::{BillAnonParticipant, BillParticipant},
    crypto::BcrKeys,
    event::{Event, EventEnvelope, blockchain_event::ChainInvite},
};
use nostr::{
    event::{EventBuilder, FinalizeEvent, Kind, Tag},
    types::RelayUrl,
};
use rand::distr::{Alphanumeric, SampleString};
// local imports
use crate::client::TestClient;
use crate::error::{Error, Result};
use crate::listen::{DELIVERED_WITHIN, Listener};
use crate::metrics::Timings;

// end imports

/// A chain-invite DM's content size (E-Bill v0.6.1); random content compresses like a DM.
pub const EVENT_PAYLOAD_BYTES: usize = 2140;

pub async fn publish_relay_lists(
    clients: &[TestClient],
    relay_list_url: &RelayUrl,
    timings: &mut Timings,
    failures: &mut Vec<String>,
) {
    for c in clients {
        let t = Instant::now();
        let result = c
            .nostr
            .publish_relay_list(&c.node_id, vec![relay_list_url.clone()])
            .await;
        let elapsed = t.elapsed();
        if let Err(e) = result {
            failures.push(format!("{} publish relay list: {e}", c.name));
            continue;
        }
        timings.add("write_relay_list", elapsed);
    }
}

pub async fn send_dms(
    clients: &[TestClient],
    listeners: &[Listener],
    relay_url: &url::Url,
    dms_per_client: usize,
    timings: &mut Timings,
    failures: &mut Vec<String>,
) -> Result<()> {
    for (i, c) in clients.iter().enumerate() {
        let next = (i + 1) % clients.len();
        let to = &clients[next];
        let recipient = BillParticipant::Anon(BillAnonParticipant {
            node_id: to.node_id.clone(),
            nostr_relays: vec![relay_url.clone()],
        });
        for _ in 0..dms_per_client {
            let envelope = chain_invite()?;
            // Split from the app's single call to learn the id first and time only the send.
            let prepared = c
                .nostr
                .prepare_private_event(&c.node_id, &recipient, envelope)
                .await
                .map_err(Error::PrepareDm)?;
            let id = prepared.event.id;
            let t = Instant::now();
            let result = c
                .nostr
                .send_signed_event_to_relay(&prepared.event, relay_url)
                .await;
            let elapsed = t.elapsed();
            if let Err(e) = result {
                failures.push(format!("{} -> {} DM: {e}", c.name, to.name));
                continue;
            }
            timings.add("write_dm", elapsed);
            match listeners[next].wait_for(id).await {
                Some(at) => timings.add("deliver_dm", at.saturating_duration_since(t)),
                None => failures.push(not_delivered(&c.name, "DM")),
            }
        }
    }
    Ok(())
}

pub async fn publish_events(
    clients: &[TestClient],
    listeners: &[Listener],
    relay_url: &url::Url,
    run_id: &str,
    events_per_client: usize,
    timings: &mut Timings,
    failures: &mut Vec<String>,
) -> Result<()> {
    for (i, c) in clients.iter().enumerate() {
        let listener = &listeners[(i + 1) % clients.len()];
        let keys = c.nostr.get_signer(&c.node_id).map_err(Error::Signer)?;
        for _ in 0..events_per_client {
            let content = Alphanumeric.sample_string(&mut rand::rng(), EVENT_PAYLOAD_BYTES);
            let event = EventBuilder::new(Kind::TextNote, content)
                .tag(Tag::hashtag(run_id))
                .finalize(keys.as_ref())
                .map_err(Error::SignEvent)?;
            let t = Instant::now();
            let result = c.nostr.send_signed_event_to_relay(&event, relay_url).await;
            let elapsed = t.elapsed();
            if let Err(e) = result {
                failures.push(format!("{} public event: {e}", c.name));
                continue;
            }
            timings.add("write_event", elapsed);
            match listener.wait_for(event.id).await {
                Some(at) => timings.add("deliver_event", at.saturating_duration_since(t)),
                None => failures.push(not_delivered(&c.name, "public event")),
            }
        }
    }
    Ok(())
}

pub fn chain_invite() -> Result<EventEnvelope> {
    let bill_keys = BcrKeys::new();
    let bill_id = BillId::new(bill_keys.pub_key(), bitcoin::Network::Testnet);
    let invite = ChainInvite::bill(bill_id.to_string(), bill_keys);
    EventEnvelope::try_from(Event::new_bill_invite(invite)).map_err(Error::Invite)
}

fn not_delivered(writer: &str, what: &str) -> String {
    let secs = DELIVERED_WITHIN.as_secs();
    format!("{writer} {what} acknowledged but not delivered live within {secs} s")
}
