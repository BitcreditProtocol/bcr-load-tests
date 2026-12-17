//! Settings from environment variables. Defaults point at wildcat2.

// standard library
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;
// external crates
use nostr::types::RelayUrl;
// local imports
use crate::error::{Error, Result};

// end imports

const DEFAULT_MINT: &str = "https://mint.wildcat2.clowder-dev.minibill.tech";
const DEFAULT_RELAYS: &str = "wss://relay.wildcat2.clowder-dev.minibill.tech";
const DEFAULT_ESPLORA: &str = "https://esplora.minibill.tech";

pub struct Config {
    pub mint_url: url::Url,
    pub network: bitcoin::Network,
    pub nostr_relays: Vec<RelayUrl>,
    /// Only for minting and melting.
    pub esplora_urls: Vec<url::Url>,
    /// Run directories and leftover tokens.
    pub data_dir: PathBuf,
    /// A run directory to reopen.
    pub resume: Option<PathBuf>,
    /// Loopback by default: there is no login.
    pub listen: SocketAddr,
}

/// Lists are comma-separated.
pub fn from_env() -> Result<Config> {
    let mint_url = url::Url::parse(&read("MINT_URL", DEFAULT_MINT)).map_err(Error::MintUrl)?;
    let network =
        bitcoin::Network::from_str(&read("NETWORK", "testnet")).map_err(Error::Network)?;
    let nostr_relays = read("NOSTR_RELAYS", DEFAULT_RELAYS)
        .split(',')
        .map(|part| RelayUrl::parse(part.trim()))
        .collect::<std::result::Result<_, _>>()
        .map_err(Error::RelayUrl)?;
    let esplora_urls = read("ESPLORA_URLS", DEFAULT_ESPLORA)
        .split(',')
        .map(|part| url::Url::parse(part.trim()))
        .collect::<std::result::Result<_, _>>()
        .map_err(Error::EsploraUrl)?;
    let listen = read("LISTEN", "127.0.0.1:8080")
        .parse()
        .map_err(Error::Listen)?;
    Ok(Config {
        mint_url,
        network,
        nostr_relays,
        esplora_urls,
        data_dir: PathBuf::from(read("DATA_DIR", "data")),
        resume: std::env::var("RESUME").ok().map(PathBuf::from),
        listen,
    })
}

fn read(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}
