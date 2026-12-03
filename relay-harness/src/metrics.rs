//! Per-operation timings and their summary: count, percentiles and maximum.

// standard library
use std::collections::BTreeMap;
use std::time::Duration;
// external crates
use serde::Serialize;
// local imports

// end imports

/// Below these counts the nearest-rank p95 or p99 is just the slowest sample, so it is left out.
const MIN_SAMPLES_P95: usize = 20;
const MIN_SAMPLES_P99: usize = 100;

/// A run's samples by metric name, sorted so records list metrics in a fixed order.
#[derive(Default)]
pub struct Timings {
    samples: BTreeMap<&'static str, Vec<Duration>>,
}

/// One metric's summary, in milliseconds.
#[derive(Serialize)]
pub struct Summary {
    pub count: usize,
    pub p50_ms: f64,
    /// `None` below 20 samples.
    pub p95_ms: Option<f64>,
    /// `None` below 100 samples.
    pub p99_ms: Option<f64>,
    pub max_ms: f64,
}

impl Timings {
    pub fn add(&mut self, metric: &'static str, elapsed: Duration) {
        self.samples.entry(metric).or_default().push(elapsed);
    }

    /// Adds `other`'s samples to these.
    pub fn merge(&mut self, other: Timings) {
        for (metric, samples) in other.samples {
            self.samples.entry(metric).or_default().extend(samples);
        }
    }

    pub fn summaries(&self) -> BTreeMap<&'static str, Summary> {
        let mut summaries = BTreeMap::new();
        for (metric, samples) in &self.samples {
            let mut sorted = samples.clone();
            sorted.sort();
            let count = sorted.len();
            let summary = Summary {
                count,
                p50_ms: percentile_ms(&sorted, 50),
                p95_ms: (count >= MIN_SAMPLES_P95).then(|| percentile_ms(&sorted, 95)),
                p99_ms: (count >= MIN_SAMPLES_P99).then(|| percentile_ms(&sorted, 99)),
                max_ms: percentile_ms(&sorted, 100),
            };
            summaries.insert(*metric, summary);
        }
        summaries
    }
}

/// Nearest-rank percentile; `sorted` is never empty, as a metric exists only once it has a sample.
fn percentile_ms(sorted: &[Duration], p: usize) -> f64 {
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    let ms = sorted[rank - 1].as_secs_f64() * 1000.0;
    (ms * 10.0).round() / 10.0
}
