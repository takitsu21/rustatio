//! MCP environment configuration.

use crate::api::middleware;
use crate::util::env::env_bool;
use std::time::Instant;

/// Runtime options for the MCP endpoint.
#[derive(Clone, Copy)]
pub struct McpConfig {
    pub read_only: bool,
    pub started_at: Instant,
}

/// Read the MCP environment settings.
///
/// Returns `None` when MCP is disabled, or when it is enabled without an
/// authentication token. A token is mandatory because `/mcp` is reachable over
/// the network and exposes control operations.
pub fn config() -> Option<McpConfig> {
    if !env_bool("MCP_ENABLED", false) {
        return None;
    }

    if middleware::get_auth_token().is_none() {
        tracing::error!(
            "MCP_ENABLED is set but AUTH_TOKEN is not; refusing to expose /mcp without authentication"
        );
        return None;
    }

    let read_only = env_bool("MCP_READ_ONLY", false);
    tracing::info!("MCP endpoint enabled at /mcp (read_only={})", read_only);

    Some(McpConfig { read_only, started_at: Instant::now() })
}
