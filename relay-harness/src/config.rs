//! Per-test settings, read from environment variables.

// standard library
// external crates
use nostr::types::RelayUrl;
// local imports
use crate::error::{Error, Result};

// end imports

const DEFAULT_RELAY: &str = "wss://relay.wildcat2.clowder-dev.minibill.tech";
/// Connections opened at once by default, so creating many users is not a login spike.
const DEFAULT_CONNECT_AT_ONCE: usize = 50;
/// Enough to open a thousand users in one spike.
const MAX_CONNECT_AT_ONCE: usize = 1_000;
const MAX_CLIENTS: usize = 1_000;
/// DMs plus events stay under the relay's 60 writes a minute, with room for E-Bill's own 4.
const MAX_PER_CLIENT: usize = 25;

pub struct Config {
    pub relay_url: url::Url,
    /// `relay_url` in nostr's stricter form (ws:// or wss:// only), checked before connecting.
    pub relay_list_url: RelayUrl,
    /// Connections opened at once when creating clients (`CONNECT_AT_ONCE`).
    pub connect_at_once: usize,
    pub n_clients: usize,
    pub dms_per_client: usize,
    pub events_per_client: usize,
    /// Unique per run, so queries match only what this run wrote.
    pub run_id: String,
    pub started_unix: u64,
}

/// Reads the shared settings from the environment; `test_name` goes into the run id.
pub fn from_env(test_name: &str) -> Result<Config> {
    let relay = std::env::var("RELAY_URL").unwrap_or_else(|_| DEFAULT_RELAY.to_string());
    let relay_url = url::Url::parse(&relay).map_err(Error::RelayUrl)?;
    let relay_list_url = RelayUrl::parse(relay_url.as_str()).map_err(Error::NostrRelayUrl)?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    Ok(Config {
        relay_url,
        relay_list_url,
        connect_at_once: read_count(
            "CONNECT_AT_ONCE",
            DEFAULT_CONNECT_AT_ONCE,
            1,
            MAX_CONNECT_AT_ONCE,
        )?,
        n_clients: read_count("CLIENTS", 3, 2, MAX_CLIENTS)?,
        dms_per_client: read_count("DMS_PER_CLIENT", 1, 1, MAX_PER_CLIENT)?,
        events_per_client: read_count("EVENTS_PER_CLIENT", 1, 1, MAX_PER_CLIENT)?,
        run_id: format!("bcr-relay-harness-{test_name}-{secs}"),
        started_unix: secs,
    })
}

/// Reads a whole-number setting, or `default` when unset, and enforces `min..=max`.
pub fn read_count(name: &'static str, default: usize, min: usize, max: usize) -> Result<usize> {
    let value = match std::env::var(name) {
        Ok(v) => v.parse().map_err(|_| Error::Setting { name, min, max })?,
        Err(_) => default,
    };
    if !(min..=max).contains(&value) {
        return Err(Error::Setting { name, min, max });
    }
    Ok(value)
}

/// Reads a comma-separated list of whole numbers, or `default` when unset.
pub fn read_list(
    name: &'static str,
    default: &[usize],
    min: usize,
    max: usize,
) -> Result<Vec<usize>> {
    let Ok(text) = std::env::var(name) else {
        return Ok(default.to_vec());
    };
    let invalid = Error::SettingList { name, min, max };
    let mut values = Vec::new();
    for part in text.split(',') {
        let Ok(value) = part.trim().parse::<usize>() else {
            return Err(invalid);
        };
        if !(min..=max).contains(&value) {
            return Err(invalid);
        }
        values.push(value);
    }
    Ok(values)
}
