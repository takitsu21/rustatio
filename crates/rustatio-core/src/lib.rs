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
pub mod retry;
pub mod torrent;
pub mod validation;
#[cfg(not(target_arch = "wasm32"))]
pub mod worker;
pub mod workflow;

// Re-export main types explicitly to avoid ambiguous Result types
pub use config::{AppConfig, ClientSettings, ConfigError, FakerSettings, UiSettings};
#[cfg(not(target_arch = "wasm32"))]
pub use faker::RatioFakerHandle;
pub use faker::{
    apply_runtime_stats, faker_state_label, should_delete_instance, should_retry_tracker,
    source_label, stats_dirty, tracker_error_is_retryable, FakerConfig, FakerError, FakerState,
    FakerStats, PostStopAction, PresetSettings, RatioFaker, TRACKER_NOT_FOUND, TRACKER_UNAVAILABLE,
};
pub use grid::{primary_tracker_host, GridImportSettings, GridMode, InstanceSummary};
pub use mcp::{InstancePatch, PatchError};
#[cfg(not(target_arch = "wasm32"))]
pub use peer_listener::{
    desired_peer_port, PeerCatalog, PeerListenerService, PeerListenerStatus, PeerLookup,
};
pub use proxy::ProxySettings;
pub use torrent::{
    hex_info_hash, CachedCatalog, CatalogCache, CatalogError, ClientCatalog, ClientConfig,
    ClientInfo, ClientType, TorrentError, TorrentFile, TorrentInfo, TorrentSummary, CACHE_TTL_SECS,
    CATALOG_SCHEMA, DEFAULT_CATALOG_URL,
};
#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
pub use torrent::{CatalogService, CatalogStatus};
pub use validation::*;

// Re-export reqwest::Client for downstream crates that need shared HTTP clients
#[cfg(any(feature = "native", feature = "wasm"))]
pub use reqwest;
