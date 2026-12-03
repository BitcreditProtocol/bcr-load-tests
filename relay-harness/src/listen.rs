// standard library
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
// external crates
use nostr::{
    event::{EventId, Kind},
    filter::Filter,
    key::Keys,
    message::RelayMessage,
};
use nostr_sdk::client::ClientNotification;
use nostr_sdk::prelude::StreamExt;
use tokio::task::JoinHandle;
// local imports
use crate::client::TestClient;
use crate::error::{Error, Result};

// end imports

pub const DELIVERED_WITHIN: Duration = Duration::from_secs(30);
const READY_WITHIN: Duration = Duration::from_secs(10);
/// Arrivals are timestamped as they come in, so this is not the timing precision.
const CHECK_EVERY: Duration = Duration::from_millis(5);

#[derive(Default)]
struct Seen {
    arrivals: BTreeMap<EventId, Instant>,
    /// One per subscription, once the relay has set it up.
    eose: usize,
    refused: Vec<String>,
}

pub struct Listener {
    seen: Arc<Mutex<Seen>>,
    task: JoinHandle<()>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Listener {
    pub async fn wait_for(&self, id: EventId) -> Option<Instant> {
        let start = Instant::now();
        loop {
            if let Some(at) = self.arrived(id) {
                return Some(at);
            }
            if start.elapsed() >= DELIVERED_WITHIN {
                return None;
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    }

    fn arrived(&self, id: EventId) -> Option<Instant> {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.arrivals.get(&id).copied()
    }

    fn eose(&self) -> usize {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).eose
    }

    fn refused(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .refused
            .clone()
    }
}

/// `limit(0)` asks for new events only. Returns once the relay has confirmed every subscription,
/// so no write goes out too early.
pub async fn start(
    clients: &[TestClient],
    run_id: &str,
    contacts: usize,
    broadcast: bool,
) -> Result<Vec<Listener>> {
    let n = clients.len();
    let mut listeners = Vec::new();
    for (i, c) in clients.iter().enumerate() {
        let events = Filter::new().kind(Kind::TextNote).hashtag(run_id).limit(0);
        let events = if broadcast {
            events
        } else {
            events.author(clients[(i + n - 1) % n].node_id.npub())
        };
        let mut filters = vec![
            Filter::new()
                .pubkey(c.node_id.npub())
                .kind(Kind::GiftWrap)
                .limit(0),
            events,
        ];
        for _ in 0..contacts {
            filters.push(Filter::new().author(Keys::generate().public_key()));
        }
        let n_filters = filters.len();
        // Take the notification stream before subscribing, so nothing pushed in between is missed.
        let mut notifications = c
            .nostr
            .client()
            .await
            .map_err(Error::Listen)?
            .notifications();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let task_seen = seen.clone();
        let task = tokio::spawn(async move {
            while let Some(notification) = notifications.next().await {
                let at = Instant::now();
                let mut seen = task_seen.lock().unwrap_or_else(|e| e.into_inner());
                match notification {
                    ClientNotification::Event { event, .. } => {
                        seen.arrivals.insert(event.id, at);
                    }
                    ClientNotification::Message { message, .. } => match *message {
                        RelayMessage::EndOfStoredEvents(_) => seen.eose += 1,
                        RelayMessage::Closed { message, .. } => {
                            seen.refused.push(message.into_owned());
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        });
        let listener = Listener { seen, task };
        for filter in filters {
            c.nostr.subscribe(filter).await.map_err(Error::Listen)?;
        }
        let start = Instant::now();
        while listener.eose() < n_filters {
            if start.elapsed() >= READY_WITHIN {
                return Err(Error::ListenNotReady {
                    client: c.name.clone(),
                    confirmed: listener.eose(),
                    expected: n_filters,
                    refused: listener.refused(),
                });
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
        listeners.push(listener);
    }
    Ok(listeners)
}
