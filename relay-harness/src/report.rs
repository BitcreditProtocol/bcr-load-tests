//! Console output. Colours are plain ANSI codes, left out when `NO_COLOR` is set.

// standard library
use std::collections::BTreeMap;
use std::time::Duration;
// external crates
// local imports
use crate::config::Config;
use crate::metrics::Summary;

// end imports

const BOLD: &str = "1";
const DIM: &str = "2";
const RED: &str = "31";
const GREEN: &str = "32";
const WIDTH: usize = 64;

/// Prints the test's title, relay, `settings` line and run id.
pub fn header(test_name: &str, cfg: &Config, settings: &str) {
    println!();
    println!("{}", paint(BOLD, &rule(&format!("Relay {test_name} test"))));
    println!("  relay    {}", cfg.relay_url);
    println!("  settings {settings}");
    println!("  run id   {}", paint(DIM, &cfg.run_id));
}

/// Starts a group of steps.
pub fn section(title: &str) {
    println!();
    println!("  {}", paint(BOLD, title));
}

/// Prints one step: a tick or a cross, what it did, and how long it took.
pub fn step(ok: bool, name: &str, detail: &str, elapsed: Duration) {
    let mark = if ok {
        paint(GREEN, "✔")
    } else {
        paint(RED, "✘")
    };
    let time = format!("{:>6} ms", elapsed.as_millis());
    println!("  {mark} {name:<12} {detail:<34} {}", paint(DIM, &time));
}

/// Prints a dimmed line of extra detail under a step.
pub fn note(text: &str) {
    println!("      {}", paint(DIM, text));
}

/// Prints each metric's count and percentiles in ms; a dash means too few samples.
pub fn metrics(summaries: &BTreeMap<&'static str, Summary>) {
    section("timings (ms)");
    let head = format!(
        "{:<20} {:>5} {:>8} {:>8} {:>8} {:>8}",
        "metric", "n", "p50", "p95", "p99", "max"
    );
    println!("  {}", paint(DIM, &head));
    for (metric, s) in summaries {
        println!(
            "  {metric:<20} {:>5} {:>8} {:>8} {:>8} {:>8}",
            s.count,
            ms(Some(s.p50_ms)),
            ms(s.p95_ms),
            ms(s.p99_ms),
            ms(Some(s.max_ms))
        );
    }
}

/// Prints PASS or FAIL with the total time and, on failure, every problem collected.
pub fn summary(failures: &[String], elapsed: Duration) {
    let secs = format!("{:.1} s", elapsed.as_secs_f64());
    println!();
    if failures.is_empty() {
        println!("{}", paint(GREEN, &rule(&format!("PASS · {secs}"))));
    } else {
        let problems = if failures.len() == 1 {
            "problem"
        } else {
            "problems"
        };
        let title = format!("FAIL · {} {problems} · {secs}", failures.len());
        println!("{}", paint(RED, &rule(&title)));
        for f in failures {
            println!("  {} {f}", paint(RED, "✘"));
        }
    }
    println!();
}

/// A millisecond value with one decimal, or a dash when there is none.
fn ms(value: Option<f64>) -> String {
    match value {
        Some(v) => format!("{v:.1}"),
        None => "-".to_string(),
    }
}

/// A heavy horizontal line with `title` set into it.
fn rule(title: &str) -> String {
    let fill = WIDTH.saturating_sub(title.chars().count() + 5);
    format!("━━━ {title} {}", "━".repeat(fill))
}

/// Wraps `text` in an ANSI style, unless `NO_COLOR` is set.
fn paint(code: &str, text: &str) -> String {
    if std::env::var_os("NO_COLOR").is_some() {
        return text.to_string();
    }
    format!("\x1b[{code}m{text}\x1b[0m")
}
