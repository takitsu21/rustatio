//! `/mcp` router assembly.

use super::activity::{track_activity, MAX_REQUEST_BYTES};
use super::server::McpServer;
use super::session;
use super::{McpClients, McpConfig};
use crate::api::{middleware, ServerState};
use axum::Router;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use std::sync::Arc;

/// Build the `/mcp` router, including bearer-token authentication.
pub fn router(state: ServerState, config: McpConfig, clients: Arc<McpClients>) -> Router {
    let sessions = Arc::new(session::TrackingSessionManager::new(Arc::clone(&clients)));
    let activity_clients = Arc::clone(&clients);
    let service: StreamableHttpService<McpServer, session::TrackingSessionManager> =
        StreamableHttpService::new(
            move || Ok(McpServer::new(state.clone(), config, Arc::clone(&clients))),
            sessions,
            StreamableHttpServerConfig::default()
                .with_max_request_body_bytes(MAX_REQUEST_BYTES)
                .disable_allowed_hosts(),
        );

    Router::new()
        .nest_service("/mcp", service)
        .layer(axum::middleware::from_fn_with_state(activity_clients, track_activity))
        .layer(axum::middleware::from_fn(middleware::auth_middleware))
}
