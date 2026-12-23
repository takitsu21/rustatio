//! Simulates a torrent client: configuration, live stats, and the engine that announces.
//!
//! [`RatioFaker`] owns the logic. [`RatioFakerHandle`] shares one between tasks and
//! never holds its lock while waiting for the tracker.

mod config;
mod engine;
#[cfg(not(target_arch = "wasm32"))]
mod handle;
mod stats;

pub use config::*;
pub use engine::*;
#[cfg(not(target_arch = "wasm32"))]
pub use handle::*;
pub use stats::*;

use crate::protocol::tracker::TrackerError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum FakerError {
    #[error("Tracker error: {0}")]
    TrackerError(#[from] TrackerError),
    #[error("Invalid state: {0}")]
    InvalidState(String),
    #[error("Configuration error: {0}")]
    ConfigError(String),
}

pub type Result<T> = std::result::Result<T, FakerError>;
