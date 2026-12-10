//! HTTP endpoints, one wallet action each.

// standard library
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
// external crates
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use bcr_wallet_api::AppState;
use bcr_wallet_api::config::CreateWalletConfig;
use bcr_wallet_api::error::Error as WalletError;
use bcr_wallet_core::types::{TransactionFilters, TransactionSort, TransactionStatus};
use serde::Deserialize;
use serde_json::{Value, json};
// local imports
use crate::config::Config;
use crate::error::{Error, Result};

// end imports

/// Marks `cash_out` tokens so reclaim leaves them alone.
const LEFTOVER_MEMO: &str = "load-test leftover";

/// Must match Cargo.toml.
const WALLET_CORE: &str = "v0.9.17";

pub struct Service {
    pub wallets: AppState,
    pub cfg: Config,
    /// Saved seeds, so a restart can reopen the wallets.
    pub seeds_dir: PathBuf,
    /// Next wallet number; names must be unique.
    pub created: AtomicUsize,
}

/// Optional mint for create and restore.
#[derive(Deserialize)]
struct MintChoice {
    mint_url: Option<url::Url>,
}

#[derive(Deserialize)]
struct PayByToken {
    amount: u64,
}

#[derive(Deserialize)]
struct Receive {
    token: String,
}

pub fn router(service: Arc<Service>) -> Router {
    Router::new()
        .route("/info", get(info))
        .route("/jobs", post(jobs))
        .route("/wallets", get(list_wallets).post(create_wallet))
        .route("/wallets/{id}/balance", get(balance))
        .route("/wallets/{id}/pay_by_token", post(pay_by_token))
        .route("/wallets/{id}/receive", post(receive))
        .route("/wallets/{id}/pay_all", post(pay_all))
        .route("/wallets/{id}/cash_out", post(cash_out))
        .route("/wallets/{id}/reclaim", post(reclaim))
        .route("/wallets/{id}/restore", post(restore))
        .with_state(service)
}

async fn info(State(s): State<Arc<Service>>) -> Json<Value> {
    Json(json!({
        "mint_url": s.cfg.mint_url,
        "network": s.cfg.network.to_string(),
        "wallet_core": WALLET_CORE,
    }))
}

/// Wallet-Core's regular jobs; they recover failed swaps.
async fn jobs(State(s): State<Arc<Service>>) -> Json<Value> {
    let ok = s.wallets.execute_regular_jobs().await;
    Json(json!({ "ok": ok }))
}

async fn list_wallets(State(s): State<Arc<Service>>) -> Result<Json<Value>> {
    let ids = s.wallets.purse_wallets_ids().await?;
    Ok(Json(json!({ "wallet_ids": ids })))
}

/// Saves the seed first, so the wallet can be reopened.
async fn create_wallet(
    State(s): State<Arc<Service>>,
    body: Option<Json<MintChoice>>,
) -> Result<Json<Value>> {
    let (words, _) = bcr_wallet_api::generate_random_mnemonic(s.cfg.network);
    let mnemonic = bip39::Mnemonic::from_str(&words).map_err(Error::Mnemonic)?;
    let seed_file = s
        .seeds_dir
        .join(bcr_wallet_api::get_wallet_id(&mnemonic, s.cfg.network));
    write_private(&seed_file, &words).map_err(Error::SaveSeed)?;
    let config = wallet_config(&s, mnemonic, body);
    let id = s.wallets.purse_add_wallet(config).await?;
    Ok(Json(json!({ "wallet_id": id })))
}

/// Uses the body's mint, or the configured one.
fn wallet_config(
    s: &Service,
    mnemonic: bip39::Mnemonic,
    body: Option<Json<MintChoice>>,
) -> CreateWalletConfig {
    let number = s.created.fetch_add(1, Ordering::Relaxed);
    CreateWalletConfig {
        name: format!("load-{number}"),
        network: s.cfg.network,
        nostr_relays: s.cfg.nostr_relays.clone(),
        mnemonic,
        default_mint_url: body
            .and_then(|Json(choice)| choice.mint_url)
            .unwrap_or_else(|| s.cfg.mint_url.clone()),
    }
}

/// In sat; Bitcredit tokens are credit.
async fn balance(State(s): State<Arc<Service>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let b = s.wallets.wallet_balance(id).await?;
    Ok(Json(json!({
        "debit": u64::from(b.debit),
        "credit": u64::from(b.credit),
        "total": u64::from(b.total),
    })))
}

async fn pay_by_token(
    State(s): State<Arc<Service>>,
    Path(id): Path<String>,
    Json(body): Json<PayByToken>,
) -> Result<Json<Value>> {
    let summary = s
        .wallets
        .wallet_prepare_pay_by_token(id.clone(), body.amount, None)
        .await?;
    let paid = s
        .wallets
        .wallet_pay_by_token(id, summary.request_id.to_string())
        .await?;
    Ok(Json(json!({
        "tx_id": paid.tx_id,
        "token": paid.token.to_string(),
    })))
}

/// The mint swaps the token for new ecash.
async fn receive(
    State(s): State<Arc<Service>>,
    Path(id): Path<String>,
    Json(body): Json<Receive>,
) -> Result<Json<Value>> {
    let tx_id = s.wallets.wallet_receive_token(id, body.token).await?;
    Ok(Json(json!({ "tx_id": tx_id })))
}

/// Deletes the wallet and restores it from its seed.
async fn restore(
    State(s): State<Arc<Service>>,
    Path(id): Path<String>,
    body: Option<Json<MintChoice>>,
) -> Result<Json<Value>> {
    let words = std::fs::read_to_string(s.seeds_dir.join(&id)).map_err(Error::ReadSeeds)?;
    let mnemonic = bip39::Mnemonic::from_str(words.trim()).map_err(Error::Mnemonic)?;
    s.wallets.purse_delete_wallet(id.clone()).await?;
    let config = wallet_config(&s, mnemonic, body);
    let restored = s.wallets.purse_restore_wallet(config).await?;
    let balance = s.wallets.wallet_balance(restored.clone()).await?;
    Ok(Json(
        json!({ "wallet_id": restored, "total": u64::from(balance.total) }),
    ))
}

/// Takes back sent tokens nobody received.
async fn reclaim(State(s): State<Arc<Service>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let filter = TransactionFilters {
        statuses: vec![TransactionStatus::Pending],
        ..Default::default()
    };
    let mut reclaimed = 0;
    let mut tried = 0;
    let mut cursor = None;
    loop {
        let page = s
            .wallets
            .wallet_list_txs(
                id.clone(),
                filter.clone(),
                TransactionSort::TimeDesc,
                100,
                cursor,
            )
            .await?;
        for tx in &page.txs {
            if tx.memo.as_deref() == Some(LEFTOVER_MEMO) {
                continue;
            }
            tried += 1;
            match s
                .wallets
                .wallet_reclaim_tx(id.clone(), &tx.id.to_string())
                .await
            {
                Ok(amount) => reclaimed += u64::from(amount),
                Err(e) => eprintln!("reclaim of {} in {id} skipped: {e}", tx.id),
            }
        }
        if page.next_cursor.is_none() {
            break;
        }
        cursor = page.next_cursor;
    }
    Ok(Json(json!({ "reclaimed": reclaimed, "tried": tried })))
}

/// The whole balance as one token, less the fee.
async fn pay_all(State(s): State<Arc<Service>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let (amount, token) = pay_whole_balance(&s.wallets, &id, None).await?;
    Ok(Json(json!({ "amount": amount, "token": token })))
}

/// Like `pay_all`, but saves the token to a private file.
async fn cash_out(State(s): State<Arc<Service>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let (amount, token) =
        pay_whole_balance(&s.wallets, &id, Some(LEFTOVER_MEMO.to_owned())).await?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let path = s.cfg.data_dir.join(format!("leftover-{now}.txt"));
    write_private(&path, &token).map_err(Error::SaveToken)?;
    eprintln!(
        "saved {amount} sat of leftover test money to {}",
        path.display()
    );
    Ok(Json(json!({ "amount": amount, "file": path })))
}

/// The fee isn't known up front, so tries the balance less 0, 1, 2, 4 … sat until it fits.
async fn pay_whole_balance(
    wallets: &AppState,
    id: &str,
    memo: Option<String>,
) -> Result<(u64, String)> {
    let total = u64::from(wallets.wallet_balance(id.to_owned()).await?.total);
    let mut fee = 0;
    while fee < total {
        let amount = total - fee;
        let prepared = wallets
            .wallet_prepare_pay_by_token(id.to_owned(), amount, memo.clone())
            .await;
        let summary = match prepared {
            Ok(summary) => summary,
            Err(WalletError::InsufficientBalance(_, _)) => {
                fee = (fee * 2).max(1);
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let paid = wallets
            .wallet_pay_by_token(id.to_owned(), summary.request_id.to_string())
            .await?;
        return Ok((amount, paid.token.to_string()));
    }
    Err(Error::NothingToPay(total))
}

/// A new file only this user can read.
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    writeln!(file, "{text}")
}
