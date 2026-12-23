//! MCP status endpoint.

use axum::{extract::State, response::Response, routing::get, Router};
use serde::Serialize;
use utoipa::ToSchema;

use crate::api::{common::ApiSuccess, ServerState};
use crate::mcp::McpClient;

#[derive(Serialize, ToSchema)]
pub struct McpStatusResponse {
    pub enabled: bool,
    pub running: bool,
    pub clients: Vec<McpClient>,
}

#[utoipa::path(
    get,
    path = "/mcp/status",
    tag = "mcp",
    summary = "Get MCP server status",
    description = "Returns whether the MCP endpoint is enabled, the known clients, and when each last made a request.",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "MCP status", body = ApiSuccess<McpStatusResponse>),
        (status = 401, description = "Unauthorized", body = crate::api::common::ApiError)
    )
)]
pub async fn get_mcp_status(State(state): State<ServerState>) -> Response {
    let (enabled, clients) =
        state.mcp.as_ref().map_or((false, Vec::new()), |clients| (true, clients.list()));
    ApiSuccess::response(McpStatusResponse { enabled, running: enabled, clients })
}

pub fn router() -> Router<ServerState> {
    Router::new().route("/mcp/status", get(get_mcp_status))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::state::AppState;
    use crate::services::watch::{new_watch_service, WatchConfig};
    use serde_json::Value;
    use std::error::Error;
    use std::sync::Arc;
    use tokio::sync::RwLock;

    fn state(temp: &tempfile::TempDir, mcp: Option<Arc<crate::mcp::McpClients>>) -> ServerState {
        let app = AppState::new(&temp.path().to_string_lossy());
        let watch = new_watch_service(
            WatchConfig {
                watch_dir: temp.path().join("watch"),
                auto_start: false,
                enabled: false,
                max_depth: 1,
            },
            app.clone(),
        );
        ServerState { app, watch: Arc::new(RwLock::new(watch)), mcp }
    }

    #[tokio::test]
    async fn reports_when_mcp_is_disabled() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let response = get_mcp_status(State(state(&temp, None))).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        let value: Value = serde_json::from_slice(&body)?;

        assert_eq!(value["data"]["enabled"], false);
        assert_eq!(value["data"]["running"], false);
        assert_eq!(value["data"]["clients"].as_array().map(Vec::len), Some(0));
        Ok(())
    }

    #[tokio::test]
    async fn reports_when_mcp_is_enabled() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let clients = Arc::new(crate::mcp::McpClients::default());
        clients.observe("Claude Code", "1.0.0", Some("claude-code/1.0.0".to_string()));
        let response = get_mcp_status(State(state(&temp, Some(clients)))).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        let value: Value = serde_json::from_slice(&body)?;

        assert_eq!(value["data"]["enabled"], true);
        assert_eq!(value["data"]["running"], true);
        let clients = value["data"]["clients"].as_array().ok_or("clients should be an array")?;
        assert_eq!(clients.len(), 1);
        assert_eq!(clients[0]["key"], "name:Claude Code");
        assert_eq!(clients[0]["name"], "Claude Code");
        assert_eq!(clients[0]["version"], "1.0.0");
        assert_eq!(clients[0]["userAgent"], "claude-code/1.0.0");
        assert!(clients[0]["firstSeen"].as_u64().is_some());
        assert!(clients[0]["lastSeen"].as_u64().is_some());
        Ok(())
    }
}
