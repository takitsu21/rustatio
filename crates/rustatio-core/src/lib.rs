pub mod config;
pub mod faker;
pub mod grid;
pub mod logger;
pub mod mcp;
#[cfg(not(target_arch = "wasm32"))]
pub mod peer_listener;
#[cfg(not(target_arch = "wasm32"))]
pub mod persistence;
pub mod protocol;
pub mod proxy;
#[cfg(not(target_arch = "wasm32"))]
pub mod proxy_pool;
#[cfg(not(target_arch = "wasm32"))]
pub mod retry;
#[cfg(any(test, feature = "test-util"))]
pub mod test_util;
pub mod torrent;
pub mod validation;
#[cfg(not(target_arch = "wasm32"))]
pub mod worker;
pub mod workflow;

// Re-export reqwest::Client for downstream crates that need shared HTTP clients
#[cfg(any(feature = "native", feature = "wasm"))]
pub use reqwest;
