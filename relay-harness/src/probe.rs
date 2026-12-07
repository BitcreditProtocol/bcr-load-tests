//! Helpers for the limit probes. A refusal is a result, not a failure.

// standard library
use std::time::{Duration, Instant};
// external crates
use bcr_ebill_api::service::transport_service::transport_client::TransportClientApi;
use bcr_ebill_core::protocol::blockchain::{
    BlockchainType,
    bill::participant::{BillAnonParticipant, BillParticipant},
};
use bcr_ebill_transport::bcr_nostr_tag;
use nostr::{
    event::{Event, EventBuilder, FinalizeEvent, Kind},
    key::Keys,
};
use rand::distr::{Alphanumeric, SampleString};
use serde::Serialize;
use tokio::time::{Interval, MissedTickBehavior};
// local imports
use crate::client::TestClient;
use crate::error::{Error, Result};
use crate::publish;

// end imports

/// Default pace: 20 writes a second.
pub const WRITE_EVERY_MS: usize = 50;

/// One write every `every`; a late write delays the next instead of bursting.
pub fn pacer(every: Duration) -> Interval {
    let mut pacer = tokio::time::interval(every);
    pacer.set_missed_tick_behavior(MissedTickBehavior::Delay);
    pacer
}

/// How one write ended.
pub enum Outcome {
    Accepted,
    /// The reason E-Bill gives.
    Rejected(String),
}

/// Writes until the first refusal or the cap.
#[derive(Serialize)]
pub struct Burst {
    /// Seconds waited before this burst.
    pub waited_s: u64,
    pub accepted: usize,
    pub seconds: f64,
    /// `None` if the cap was reached.
    pub rejected_with: Option<String>,
}

/// A chain-invite DM from `sender` to `recipient`.
pub async fn dm(
    sender: &TestClient,
    recipient: &TestClient,
    relay_url: &url::Url,
) -> Result<Event> {
    let to = BillParticipant::Anon(BillAnonParticipant {
        node_id: recipient.node_id.clone(),
        nostr_relays: vec![relay_url.clone()],
    });
    let prepared = sender
        .nostr
        .prepare_private_event(&sender.node_id, &to, publish::chain_invite()?)
        .await
        .map_err(Error::PrepareDm)?;
    Ok(prepared.event)
}

/// A block event on `chain_id`, signed by a fresh key so no per-author limit applies.
pub fn chain_event(chain_id: &str, kind: BlockchainType) -> Result<Event> {
    let content = Alphanumeric.sample_string(&mut rand::rng(), publish::EVENT_PAYLOAD_BYTES);
    EventBuilder::new(Kind::TextNote, content)
        .tag(bcr_nostr_tag(chain_id, kind))
        .finalize(&Keys::generate())
        .map_err(Error::SignEvent)
}

/// Sends one event on `writer`'s connection.
pub async fn send(writer: &TestClient, event: &Event, relay_url: &url::Url) -> Outcome {
    match writer
        .nostr
        .send_signed_event_to_relay(event, relay_url)
        .await
    {
        Ok(()) => Outcome::Accepted,
        Err(e) => Outcome::Rejected(e.to_string()),
    }
}

/// Sends DMs until one is refused or `cap` are accepted.
pub async fn dms_until_rejected(
    sender: &TestClient,
    recipient: &TestClient,
    relay_url: &url::Url,
    waited_s: u64,
    cap: usize,
    pacer: &mut Interval,
) -> Result<Burst> {
    let start = Instant::now();
    let mut accepted = 0;
    while accepted < cap {
        let event = dm(sender, recipient, relay_url).await?;
        pacer.tick().await;
        if let Outcome::Rejected(reason) = send(sender, &event, relay_url).await {
            return Ok(burst(waited_s, accepted, start, Some(reason)));
        }
        accepted += 1;
    }
    Ok(burst(waited_s, accepted, start, None))
}

/// Writes blocks to `chain_id` until one is refused or `cap` are accepted.
pub async fn chain_until_rejected(
    writer: &TestClient,
    relay_url: &url::Url,
    chain_id: &str,
    cap: usize,
    pacer: &mut Interval,
) -> Result<Burst> {
    let start = Instant::now();
    let mut accepted = 0;
    while accepted < cap {
        let event = chain_event(chain_id, BlockchainType::Bill)?;
        pacer.tick().await;
        if let Outcome::Rejected(reason) = send(writer, &event, relay_url).await {
            return Ok(burst(0, accepted, start, Some(reason)));
        }
        accepted += 1;
    }
    Ok(burst(0, accepted, start, None))
}

fn burst(waited_s: u64, accepted: usize, start: Instant, rejected_with: Option<String>) -> Burst {
    Burst {
        waited_s,
        accepted,
        seconds: (start.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        rejected_with,
    }
}
