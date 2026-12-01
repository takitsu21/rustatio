//! MCP environment configuration.

use crate::api::middleware;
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
    let enabled = std::env::var("MCP_ENABLED")
        .is_ok_and(|value| value.eq_ignore_ascii_case("true") || value == "1");
    if !enabled {
        return None;
    }

    if middleware::get_auth_token().is_none() {
        tracing::error!(
            "MCP_ENABLED is set but AUTH_TOKEN is not; refusing to expose /mcp without authentication"
        );
        return None;
    }

    let read_only = std::env::var("MCP_READ_ONLY")
        .is_ok_and(|value| value.eq_ignore_ascii_case("true") || value == "1");
    tracing::info!("MCP endpoint enabled at /mcp (read_only={})", read_only);

    Some(McpConfig { read_only, started_at: Instant::now() })
}
