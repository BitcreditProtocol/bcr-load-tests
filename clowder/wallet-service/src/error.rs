//! Start errors stop the service; request errors become an HTTP status and code.

// standard library
// external crates
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bcr_wallet_api::error::Error as WalletError;
// local imports

// end imports

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("MINT_URL is not a valid URL")]
    MintUrl(#[source] url::ParseError),
    #[error("NETWORK must be bitcoin, testnet, testnet4, signet or regtest")]
    Network(#[source] bitcoin::network::ParseNetworkError),
    #[error("NOSTR_RELAYS holds an invalid relay URL (ws:// or wss://)")]
    RelayUrl(#[source] nostr::error::Error),
    #[error("ESPLORA_URLS holds an invalid URL")]
    EsploraUrl(#[source] url::ParseError),
    #[error("LISTEN is not a valid address, such as 127.0.0.1:8080")]
    Listen(#[source] std::net::AddrParseError),
    #[error("system clock is before 1970")]
    Clock(#[from] std::time::SystemTimeError),
    #[error("creating the data directory")]
    DataDir(#[source] std::io::Error),
    #[error("opening the wallet database")]
    Start(#[source] WalletError),
    #[error("listening for HTTP")]
    Bind(#[source] std::io::Error),
    #[error("serving HTTP")]
    Serve(#[source] std::io::Error),
    #[error("reading a mnemonic")]
    Mnemonic(#[source] bip39::Error),
    #[error("wallet")]
    Wallet(#[from] WalletError),
    #[error("a balance of {0} sat cannot pay out anything after the fee")]
    NothingToPay(u64),
    #[error("saving the leftover token")]
    SaveToken(#[source] std::io::Error),
    #[error("saving a wallet's seed")]
    SaveSeed(#[source] std::io::Error),
    #[error("reading the saved seeds")]
    ReadSeeds(#[source] std::io::Error),
}

/// Details are logged; the client gets only the code.
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        eprintln!("request failed: {self:?}");
        let (status, code) = match &self {
            Error::Wallet(WalletError::WalletNotFound(_)) => {
                (StatusCode::NOT_FOUND, "wallet_not_found")
            }
            Error::Wallet(WalletError::InsufficientBalance(_, _)) | Error::NothingToPay(_) => {
                (StatusCode::CONFLICT, "insufficient_balance")
            }
            Error::Wallet(
                WalletError::InvalidToken(_)
                | WalletError::EmptyToken(_)
                | WalletError::TokenTooLarge(_, _),
            ) => (StatusCode::BAD_REQUEST, "invalid_token"),
            Error::Wallet(WalletError::Mint(_)) => (StatusCode::BAD_GATEWAY, "mint_error"),
            Error::Wallet(_) => (StatusCode::INTERNAL_SERVER_ERROR, "wallet_error"),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "service_error"),
        };
        let body = axum::Json(serde_json::json!({ "error": code }));
        (status, body).into_response()
    }
}
