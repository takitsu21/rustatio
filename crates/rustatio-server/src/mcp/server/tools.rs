//! MCP tool implementations.

use super::McpServer;
use crate::mcp::ops;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use rustatio_core::torrent::ClientType;

#[tool_router(router = tools, vis = "pub(crate)")]
impl McpServer {
    #[tool(
        description = rustatio_mcp::catalog::tool_description("list_instances"),
        annotations(title = "List instances", read_only_hint = true)
    )]
    async fn list_instances(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::ListInstancesInput>,
    ) -> CallToolResult {
        let instances = self.state.app.list_instance_summaries().await;
        ops::tool_ok(rustatio_mcp::view::list_value(instances, &input))
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("get_instance"),
        annotations(title = "Get instance", read_only_hint = true)
    )]
    async fn get_instance(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::GetInstanceInput>,
    ) -> CallToolResult {
        let instances = self.state.app.list_instances().await;
        let Some(info) = instances.into_iter().find(|info| info.id == input.id) else {
            return ops::tool_error(format!("Instance {} not found", input.id));
        };

        ops::tool_result(ops::detail_value(&info))
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("add_torrent")
    )]
    async fn add_torrent(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::AddTorrentInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::add_torrent(&self.state.app, &input).await
    }

    #[tool(description = rustatio_mcp::catalog::tool_description("start_instances"))]
    async fn start_instances(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::BatchInput>,
    ) -> CallToolResult {
        self.batch(input, rustatio_mcp::view::BatchAction::Start).await
    }

    #[tool(description = rustatio_mcp::catalog::tool_description("stop_instances"))]
    async fn stop_instances(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::BatchInput>,
    ) -> CallToolResult {
        self.batch(input, rustatio_mcp::view::BatchAction::Stop).await
    }

    #[tool(description = rustatio_mcp::catalog::tool_description("pause_instances"))]
    async fn pause_instances(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::BatchInput>,
    ) -> CallToolResult {
        self.batch(input, rustatio_mcp::view::BatchAction::Pause).await
    }

    #[tool(description = rustatio_mcp::catalog::tool_description("resume_instances"))]
    async fn resume_instances(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::BatchInput>,
    ) -> CallToolResult {
        self.batch(input, rustatio_mcp::view::BatchAction::Resume).await
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("recover_tracker")
    )]
    async fn recover_tracker(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::BatchInput>,
    ) -> CallToolResult {
        self.batch(input, rustatio_mcp::view::BatchAction::Recover).await
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("update_instances")
    )]
    async fn update_instances(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::UpdateInstancesInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        match rustatio_mcp::inputs::normalize_ids(&input.ids) {
            Ok(ids) => {
                ops::tool_ok(ops::update_instances(&self.state.app, &ids, &input.settings).await)
            }
            Err(error) => ops::tool_error(error),
        }
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("delete_instances")
    )]
    async fn delete_instances(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::DeleteInstancesInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        if !input.confirm {
            return ops::tool_error("Deleting instances requires confirm=true");
        }
        match rustatio_mcp::inputs::normalize_ids(&input.ids) {
            Ok(ids) => ops::tool_ok(
                ops::delete_instances(&self.state, &ids, input.force.unwrap_or(false)).await,
            ),
            Err(error) => ops::tool_error(error),
        }
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("get_server_status"),
        annotations(title = "Get server status", read_only_hint = true)
    )]
    async fn get_server_status(&self) -> CallToolResult {
        ops::tool_ok(ops::server_status(&self.state, self.started_at, self.read_only).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("get_logs"),
        annotations(title = "Get logs", read_only_hint = true)
    )]
    async fn get_logs(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::GetLogsInput>,
    ) -> CallToolResult {
        ops::tool_ok(rustatio_mcp::view::log_value(&input))
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("get_watch_status"),
        annotations(title = "Get watch status", read_only_hint = true)
    )]
    async fn get_watch_status(&self) -> CallToolResult {
        let watch = self.state.watch.read().await.get_status().await;
        ops::tool_ok(serde_json::json!({ "watch": watch }))
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("get_watch_config"),
        annotations(title = "Get watch config", read_only_hint = true)
    )]
    async fn get_watch_config(&self) -> CallToolResult {
        ops::tool_result(ops::get_watch_config(&self.state).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("update_watch_config")
    )]
    async fn update_watch_config(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::WatchConfigInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::update_watch_config(&self.state, &input).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("list_watch_files"),
        annotations(title = "List watch files", read_only_hint = true)
    )]
    async fn list_watch_files(&self) -> CallToolResult {
        ops::tool_result(ops::list_watch_files(&self.state).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("reload_watch_file"),
        annotations(title = "Reload watch file")
    )]
    async fn reload_watch_file(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::WatchFileInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::reload_watch_file(&self.state, &input).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("delete_watch_file")
    )]
    async fn delete_watch_file(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::DeleteWatchFileInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::delete_watch_file(&self.state, &input).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("reload_watch"),
        annotations(title = "Reload watch folder")
    )]
    async fn reload_watch(&self) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        let result = self.state.watch.write().await.reload_all().await;
        ops::tool_result(result.map(|reloaded| serde_json::json!({ "reloaded": reloaded })))
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("list_clients"),
        annotations(title = "List clients", read_only_hint = true)
    )]
    async fn list_clients(&self) -> CallToolResult {
        ops::tool_ok(serde_json::json!({ "clients": ClientType::all_infos() }))
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("list_workflows"),
        annotations(title = "List workflows", read_only_hint = true)
    )]
    async fn list_workflows(&self) -> CallToolResult {
        let library = self.state.app.settings.workflows.read().await;
        ops::tool_ok(serde_json::json!(&*library))
    }

    #[tool(description = rustatio_mcp::catalog::tool_description("save_workflows"))]
    async fn save_workflows(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::WorkflowsInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(
            self.state
                .app
                .save_workflows(input.into())
                .await
                .map(|()| serde_json::json!({"saved": true}))
                .map_err(Into::into),
        )
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("list_presets"),
        annotations(title = "List presets", read_only_hint = true)
    )]
    async fn list_presets(&self) -> CallToolResult {
        let presets = self.state.app.list_custom_presets().await;
        ops::tool_ok(serde_json::json!({ "presets": presets }))
    }

    #[tool(description = rustatio_mcp::catalog::tool_description("save_preset"))]
    async fn save_preset(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::PresetInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::save_preset(&self.state, &input).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("delete_preset")
    )]
    async fn delete_preset(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::DeletePresetInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::delete_preset(&self.state, &input).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("get_default_preset"),
        annotations(title = "Get default preset", read_only_hint = true)
    )]
    async fn get_default_preset(&self) -> CallToolResult {
        ops::tool_ok(ops::get_default_preset(&self.state).await)
    }

    #[tool(description = rustatio_mcp::catalog::tool_description("set_default_preset"))]
    async fn set_default_preset(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::SetDefaultPresetInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::set_default_preset(&self.state, &input).await)
    }

    #[tool(description = rustatio_mcp::catalog::tool_description("clear_default_preset"))]
    async fn clear_default_preset(&self) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::clear_default_preset(&self.state).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("get_preset_guidelines"),
        annotations(title = "Get preset guidelines", read_only_hint = true)
    )]
    async fn get_preset_guidelines(&self) -> CallToolResult {
        ops::tool_ok(ops::preset_guidelines())
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("get_default_config"),
        annotations(title = "Get default config", read_only_hint = true)
    )]
    async fn get_default_config(&self) -> CallToolResult {
        ops::tool_ok(ops::get_default_config(&self.state).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("update_default_config")
    )]
    async fn update_default_config(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::UpdateDefaultConfigInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::update_default_config(&self.state, &input).await)
    }

    #[tool(
        description = rustatio_mcp::catalog::tool_description("browse_server_paths"),
        annotations(title = "Browse paths", read_only_hint = true)
    )]
    async fn browse_server_paths(
        &self,
        Parameters(input): Parameters<rustatio_mcp::inputs::BrowsePathsInput>,
    ) -> CallToolResult {
        ops::tool_result(ops::browse_server_paths(&input))
    }
}
