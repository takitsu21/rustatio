//! HTTP API module - router assembly and shared types.

pub mod common;
pub mod middleware;
pub mod routes;

mod openapi;

pub use openapi::docs_router;

mod delete;

use std::sync::Arc;
use tokio::sync::RwLock;

use axum::Router;

use crate::mcp::McpClients;
use crate::services::state::AppState;
use crate::services::watch::WatchService;

#[derive(Clone)]
pub struct ServerState {
    pub app: AppState,
    pub watch: Arc<RwLock<WatchService>>,
    pub mcp: Option<Arc<McpClients>>,
}

pub fn router() -> Router<ServerState> {
    Router::new()
        .merge(routes::auth::router())
        .merge(routes::instances::router())
        .merge(routes::torrents::router())
        .merge(routes::faker::router())
        .merge(routes::clients::router())
        .merge(routes::network::router())
        .merge(routes::watch::router())
        .merge(routes::config::router())
        .merge(routes::presets::router())
        .merge(routes::mcp::router())
        .merge(routes::events::router())
        .merge(routes::grid::router())
        .merge(routes::browse::router())
}

pub fn public_router() -> Router<ServerState> {
    routes::auth::public_router()
}
