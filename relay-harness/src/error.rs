//! Every error stops the test.

// standard library
// external crates
use bcr_ebill_api::service::transport_service::Error as TransportError;
// local imports

// end imports

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("RELAY_URL is not a valid URL")]
    RelayUrl(#[source] url::ParseError),
    #[error("RELAY_URL is not a valid nostr relay URL (ws:// or wss://)")]
    NostrRelayUrl(#[source] nostr::error::Error),
    #[error("{name} must be a whole number between {min} and {max}")]
    Setting {
        name: &'static str,
        min: usize,
        max: usize,
    },
    #[error("system clock is before 1970")]
    Clock(#[from] std::time::SystemTimeError),
    #[error("creating relay client")]
    CreateClient(#[source] TransportError),
    #[error("connecting to relay")]
    Connect(#[source] TransportError),
    #[error("a connecting task stopped")]
    ConnectTask(#[source] tokio::task::JoinError),
    #[error("writing the result record")]
    Record(#[source] std::io::Error),
}
