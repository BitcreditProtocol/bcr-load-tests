//! Building blocks for the relay tests in `tests/`, on the E-Bill crates.
//!
//! A setup problem returns an `Err` and stops the test. A relay problem is pushed to `failures`,
//! so one run reports them all; the test fails at the end if there are any.

// standard library
// external crates
// local imports
// local modules
pub mod client;
pub mod config;
pub mod error;
pub mod metrics;
pub mod record;
pub mod report;

// end imports
