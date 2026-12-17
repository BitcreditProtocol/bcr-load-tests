//! Runs Wallet-Core wallets for k6. Seeds are saved per run, so `RESUME` can reopen it.

// standard library
use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::{SystemTime, UNIX_EPOCH};
// external crates
use bcr_wallet_api::config::AppStateConfig;
use bcr_wallet_api::{AppState, MintTimeouts};
use tracing_subscriber::filter::LevelFilter;
// local imports
use crate::error::{Error, Result};
// local modules
mod config;
mod error;
mod routes;

// end imports

/// Wallet-Core's CLI default.
const SWAP_EXPIRY_MINUTES: i64 = 15;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(LevelFilter::WARN)
        .with_writer(std::io::stderr)
        .init();
    let cfg = config::from_env()?;
    let run_dir = match &cfg.resume {
        Some(dir) => dir.clone(),
        None => {
            let started = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            cfg.data_dir.join(format!("run-{started}"))
        }
    };
    let seeds_dir = run_dir.join("seeds");
    std::fs::create_dir_all(&seeds_dir).map_err(Error::DataDir)?;
    let mnemonics = read_seeds(&seeds_dir)?;
    let loaded = mnemonics.len();
    let wallets = AppState::initialize(AppStateConfig {
        db_path: run_dir.join("wallets.redb"),
        mnemonics,
        swap_expiry: time::Duration::minutes(SWAP_EXPIRY_MINUTES),
        esplora_base_urls: cfg.esplora_urls.clone(),
        dev_mode: false.into(),
        mint_timeouts: MintTimeouts::default(),
    })
    .await
    .map_err(Error::Start)?;
    let listener = tokio::net::TcpListener::bind(cfg.listen)
        .await
        .map_err(Error::Bind)?;
    eprintln!(
        "wallet service on http://{}, mint {}, run {} with {loaded} wallets",
        cfg.listen,
        cfg.mint_url,
        run_dir.display()
    );
    let service = Arc::new(routes::Service {
        wallets,
        cfg,
        seeds_dir,
        created: AtomicUsize::new(loaded),
    });
    axum::serve(listener, routes::router(service))
        .await
        .map_err(Error::Serve)
}

/// Saved seeds by wallet ID.
fn read_seeds(dir: &Path) -> Result<HashMap<String, bip39::Mnemonic>> {
    let mut mnemonics = HashMap::new();
    for entry in std::fs::read_dir(dir).map_err(Error::ReadSeeds)? {
        let path = entry.map_err(Error::ReadSeeds)?.path();
        let words = std::fs::read_to_string(&path).map_err(Error::ReadSeeds)?;
        let mnemonic = bip39::Mnemonic::from_str(words.trim()).map_err(Error::Mnemonic)?;
        let id = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        mnemonics.insert(id, mnemonic);
    }
    Ok(mnemonics)
}
