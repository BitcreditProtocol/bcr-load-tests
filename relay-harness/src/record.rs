//! The result record: one JSON file per run, holding everything needed to compare or repeat it.

// standard library
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
// external crates
use serde::Serialize;
// local imports
use crate::config::Config;
use crate::error::{Error, Result};
use crate::metrics::Summary;

// end imports

/// The E-Bill release the harness is built against: bcr-ebill-core's tag in Cargo.toml, set by build.rs.
const EBILL_TAG: &str = env!("EBILL_TAG");

#[derive(Serialize)]
struct Record<'a> {
    run_id: &'a str,
    test: &'a str,
    started_unix: u64,
    relay: &'a str,
    /// `None` when git is unavailable.
    harness_commit: Option<String>,
    /// Uncommitted changes in `relay-harness/`: the commit alone does not reproduce the run.
    harness_dirty: Option<bool>,
    ebill_tag: &'static str,
    /// The test's own settings.
    settings: serde_json::Value,
    metrics: &'a BTreeMap<&'static str, Summary>,
    /// Test-specific results beyond timings, such as stored and returned counts; null if none.
    observations: serde_json::Value,
    failures: &'a [String],
    passed: bool,
}

/// Writes the run's record to `relay-harness/results/<run id>.json` and returns its path.
pub fn write(
    cfg: &Config,
    test: &str,
    settings: serde_json::Value,
    metrics: &BTreeMap<&'static str, Summary>,
    observations: serde_json::Value,
    failures: &[String],
) -> Result<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let record = Record {
        run_id: &cfg.run_id,
        test,
        started_unix: cfg.started_unix,
        relay: cfg.relay_url.as_str(),
        harness_commit: git(dir, &["rev-parse", "HEAD"]),
        harness_dirty: git(dir, &["status", "--porcelain", "--", "."]).map(|s| !s.is_empty()),
        ebill_tag: EBILL_TAG,
        settings,
        metrics,
        observations,
        failures,
        passed: failures.is_empty(),
    };
    let json = serde_json::to_string_pretty(&record).map_err(|e| Error::Record(e.into()))?;
    let results = dir.join("results");
    std::fs::create_dir_all(&results).map_err(Error::Record)?;
    let path = results.join(format!("{}.json", cfg.run_id));
    std::fs::write(&path, json).map_err(Error::Record)?;
    Ok(path)
}

/// Runs git in `dir` and returns its trimmed output, or `None` if git is missing or fails.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}
