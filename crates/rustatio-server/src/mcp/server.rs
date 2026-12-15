//! MCP server state and protocol handler.

#[cfg(test)]
mod tests;
mod tools;

use crate::api::ServerState;
use crate::mcp::ops;
use crate::mcp::{McpClients, McpConfig};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{CallToolResult, ServerCapabilities, ServerConfig};
use rmcp::{tool_handler, ServerHandler};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
pub(super) struct McpServer {
    state: ServerState,
    read_only: bool,
    started_at: Instant,
    clients: Arc<McpClients>,
    tool_router: ToolRouter<Self>,
}

impl McpServer {
    pub(super) fn new(state: ServerState, config: McpConfig, clients: Arc<McpClients>) -> Self {
        Self {
            state,
            read_only: config.read_only,
            started_at: config.started_at,
            clients,
            tool_router: Self::tools(),
        }
    }

    fn readonly_error(&self) -> Option<CallToolResult> {
        self.read_only
            .then(|| ops::tool_error("MCP is running in read-only mode (MCP_READ_ONLY=true)"))
    }

    async fn batch(
        &self,
        input: rustatio_mcp::BatchInput,
        action: rustatio_mcp::BatchAction,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        match rustatio_mcp::normalize_ids(&input.ids) {
            Ok(ids) => ops::tool_ok(ops::run_batch(&self.state.app, &ids, action).await),
            Err(error) => ops::tool_error(error),
        }
    }
}

#[allow(clippy::unused_async_trait_impl)]
#[tool_handler(router = self.tool_router)]
impl ServerHandler for McpServer {
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, rmcp::ErrorData> {
        let Ok(_guard) = self.state.app.requests.try_read() else {
            return Ok(ops::tool_error("Server is restarting").into());
        };
        let call = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        self.tool_router.call(call).await
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "Control Rustatio instances, torrents, watch folders, configuration, logs, clients, and presets.",
        )
    }

    async fn initialize(
        &self,
        request: rmcp::model::InitializeRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::InitializeResult, rmcp::ErrorData> {
        let user_agent = context
            .extensions
            .get::<axum::http::request::Parts>()
            .and_then(|parts| parts.headers.get(axum::http::header::USER_AGENT))
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        self.clients.observe(&request.client_info.name, &request.client_info.version, user_agent);
        context.peer.set_peer_info(request.clone());
        self.negotiate_initialize(&request)
    }
}
