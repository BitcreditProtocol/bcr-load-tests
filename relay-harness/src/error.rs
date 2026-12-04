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
    #[error("CHAIN_TYPE must be bill, company or identity")]
    ChainType,
    #[error("{name} must be a whole number between {min} and {max}")]
    Setting {
        name: &'static str,
        min: usize,
        max: usize,
    },
    #[error("{name} must be a comma-separated list of whole numbers, each between {min} and {max}")]
    SettingList {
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
    #[error("loading a client's signing keys")]
    Signer(#[source] TransportError),
    #[error("building chain invite")]
    Invite(#[source] bcr_ebill_core::protocol::ProtocolError),
    #[error("signing public event")]
    SignEvent(#[source] nostr::error::Error),
    #[error("preparing DM")]
    PrepareDm(#[source] TransportError),
    #[error("opening live subscriptions")]
    Listen(#[source] TransportError),
    #[error(
        "relay confirmed {confirmed} of {expected} subscriptions for {client} in time; refused: {refused:?}"
    )]
    ListenNotReady {
        client: String,
        confirmed: usize,
        expected: usize,
        refused: Vec<String>,
    },
    #[error("writing the result record")]
    Record(#[source] std::io::Error),
}
