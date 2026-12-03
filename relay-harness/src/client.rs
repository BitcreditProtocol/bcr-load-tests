//! Throwaway test identities and their relay connections.

// standard library
use std::time::Instant;
// external crates
use bcr_common::core::NodeId;
use bcr_ebill_api::service::transport_service::NostrConfig;
use bcr_ebill_api::service::transport_service::transport_client::TransportClientApi;
use bcr_ebill_core::protocol::crypto::BcrKeys;
use bcr_ebill_transport::NostrClient;
use nostr::nips::nip19::ToBech32;
// local imports
use crate::error::{Error, Result};
use crate::metrics::Timings;

// end imports

/// One simulated user with its own connection to the relay.
pub struct TestClient {
    pub name: String,
    pub node_id: NodeId,
    pub nostr: NostrClient,
}

/// Connections opened at once, so creating many users is not a login spike.
pub const CONNECT_AT_ONCE: usize = 50;

/// Creates `n_clients` identities, each with its own connection, `at_once` at a time, in order.
pub async fn create_clients(
    relay_url: &url::Url,
    n_clients: usize,
    at_once: usize,
    timings: &mut Timings,
) -> Result<Vec<TestClient>> {
    let mut clients = Vec::new();
    while clients.len() < n_clients {
        let first = clients.len();
        let last = n_clients.min(first + at_once.max(1));
        let mut tasks = Vec::new();
        for i in first..last {
            let url = relay_url.clone();
            tasks.push(tokio::spawn(async move {
                let mut own = Timings::default();
                let client = connect_client(&url, format!("client-{i}"), BcrKeys::new(), &mut own);
                client.await.map(|c| (c, own))
            }));
        }
        for task in tasks {
            let (client, own) = task.await.map_err(Error::ConnectTask)??;
            timings.merge(own);
            clients.push(client);
        }
    }
    Ok(clients)
}

/// Installs ring as rustls's crypto backend, as E-Bill's app does: two are compiled in, so without
/// this every wss:// connection fails. Call it before connecting other than via `connect_client`.
pub fn init_tls() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

/// Connects identity `keys` to the relay, timed as "connect". The same keys may connect twice.
pub async fn connect_client(
    relay_url: &url::Url,
    name: String,
    keys: BcrKeys,
    timings: &mut Timings,
) -> Result<TestClient> {
    init_tls();
    let t = Instant::now();
    let node_id = NodeId::new(keys.pub_key(), bitcoin::Network::Testnet);
    // E-Bill's default single-identity setup; no blossom (file) servers needed.
    let config = NostrConfig::new(keys, vec![relay_url.clone()], vec![], true, node_id.clone());
    let nostr = NostrClient::default(&config)
        .await
        .map_err(Error::CreateClient)?;
    nostr.connect().await.map_err(Error::Connect)?;
    timings.add("connect", t.elapsed());
    Ok(TestClient {
        name,
        node_id,
        nostr,
    })
}

/// The clients' npubs, in client order.
pub fn npubs(clients: &[TestClient]) -> Vec<String> {
    let mut list = Vec::new();
    for c in clients {
        // Encoding a public key as npub cannot fail.
        let Ok(npub) = c.node_id.npub().to_bech32();
        list.push(npub);
    }
    list
}
