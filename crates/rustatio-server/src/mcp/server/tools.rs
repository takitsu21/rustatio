//! MCP tool implementations.

use super::McpServer;
use crate::mcp::ops;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use rustatio_core::ClientType;
use rustatio_mcp::{
    list_value, log_value, normalize_ids, AddTorrentInput, BatchAction, BatchInput,
    BrowsePathsInput, DeleteInstancesInput, DeletePresetInput, DeleteWatchFileInput,
    GetInstanceInput, GetLogsInput, ListInstancesInput, PresetInput, SetDefaultPresetInput,
    UpdateDefaultConfigInput, UpdateInstancesInput, WatchConfigInput, WatchFileInput,
};

#[tool_router(router = tools, vis = "pub(crate)")]
impl McpServer {
    #[tool(
        name = "list_instances",
        description = "List Rustatio instances with compact status. Supports state, name, and tag filters plus pagination.",
        annotations(title = "List instances", read_only_hint = true)
    )]
    async fn list_instances(
        &self,
        Parameters(input): Parameters<ListInstancesInput>,
    ) -> CallToolResult {
        let instances = self.state.app.list_instance_summaries().await;
        ops::tool_ok(list_value(instances, &input))
    }

    #[tool(
        name = "get_instance",
        description = "Get one instance with its torrent summary, full configuration, and current stats.",
        annotations(title = "Get instance", read_only_hint = true)
    )]
    async fn get_instance(
        &self,
        Parameters(input): Parameters<GetInstanceInput>,
    ) -> CallToolResult {
        let instances = self.state.app.list_instances().await;
        let Some(info) = instances.into_iter().find(|info| info.id == input.id) else {
            return ops::tool_error(format!("Instance {} not found", input.id));
        };

        ops::tool_result(ops::detail_value(&info))
    }

    #[tool(
        name = "add_torrent",
        description = "Add a .torrent from a path on the Rustatio host or from base64 data. Optionally apply settings, tags, and start it."
    )]
    async fn add_torrent(&self, Parameters(input): Parameters<AddTorrentInput>) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::add_torrent(&self.state.app, &input).await
    }

    #[tool(name = "start_instances", description = "Start one or more instances.")]
    async fn start_instances(&self, Parameters(input): Parameters<BatchInput>) -> CallToolResult {
        self.batch(input, BatchAction::Start).await
    }

    #[tool(name = "stop_instances", description = "Stop one or more instances.")]
    async fn stop_instances(&self, Parameters(input): Parameters<BatchInput>) -> CallToolResult {
        self.batch(input, BatchAction::Stop).await
    }

    #[tool(name = "pause_instances", description = "Pause one or more instances.")]
    async fn pause_instances(&self, Parameters(input): Parameters<BatchInput>) -> CallToolResult {
        self.batch(input, BatchAction::Pause).await
    }

    #[tool(name = "resume_instances", description = "Resume one or more paused instances.")]
    async fn resume_instances(&self, Parameters(input): Parameters<BatchInput>) -> CallToolResult {
        self.batch(input, BatchAction::Resume).await
    }

    #[tool(
        name = "recover_tracker",
        description = "Retry tracker recovery for one or more instances."
    )]
    async fn recover_tracker(&self, Parameters(input): Parameters<BatchInput>) -> CallToolResult {
        self.batch(input, BatchAction::Recover).await
    }

    #[tool(
        name = "update_instances",
        description = "Partially update configuration or tags for one or more instances. Omitted settings keep their current values."
    )]
    async fn update_instances(
        &self,
        Parameters(input): Parameters<UpdateInstancesInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        match normalize_ids(&input.ids) {
            Ok(ids) => {
                ops::tool_ok(ops::update_instances(&self.state.app, &ids, &input.settings).await)
            }
            Err(error) => ops::tool_error(error),
        }
    }

    #[tool(
        name = "delete_instances",
        description = "Delete one or more instances. Requires confirm=true; use force=true to delete watch-folder instances."
    )]
    async fn delete_instances(
        &self,
        Parameters(input): Parameters<DeleteInstancesInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        if !input.confirm {
            return ops::tool_error("Deleting instances requires confirm=true");
        }
        match normalize_ids(&input.ids) {
            Ok(ids) => ops::tool_ok(
                ops::delete_instances(&self.state, &ids, input.force.unwrap_or(false)).await,
            ),
            Err(error) => ops::tool_error(error),
        }
    }

    #[tool(
        name = "get_server_status",
        description = "Get server or app version, instance counts, watch-folder status, proxy state, and MCP status.",
        annotations(title = "Get server status", read_only_hint = true)
    )]
    async fn get_server_status(&self) -> CallToolResult {
        ops::tool_ok(ops::server_status(&self.state, self.started_at, self.read_only).await)
    }

    #[tool(
        name = "get_logs",
        description = "Read recent in-memory logs, optionally filtered by level or message text.",
        annotations(title = "Get logs", read_only_hint = true)
    )]
    async fn get_logs(&self, Parameters(input): Parameters<GetLogsInput>) -> CallToolResult {
        ops::tool_ok(log_value(&input))
    }

    #[tool(
        name = "get_watch_status",
        description = "Get watch-folder status, including enabled state, directory, and file counts.",
        annotations(title = "Get watch status", read_only_hint = true)
    )]
    async fn get_watch_status(&self) -> CallToolResult {
        let watch = self.state.watch.read().await.get_status().await;
        ops::tool_ok(serde_json::json!({ "watch": watch }))
    }

    #[tool(
        name = "get_watch_config",
        description = "Get watch-folder configuration, including max depth, auto-start, directory, and enabled state.",
        annotations(title = "Get watch config", read_only_hint = true)
    )]
    async fn get_watch_config(&self) -> CallToolResult {
        ops::tool_result(ops::get_watch_config(&self.state).await)
    }

    #[tool(
        name = "update_watch_config",
        description = "Partially update watch-folder configuration. Omitted settings keep their current values."
    )]
    async fn update_watch_config(
        &self,
        Parameters(input): Parameters<WatchConfigInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::update_watch_config(&self.state, &input).await)
    }

    #[tool(
        name = "list_watch_files",
        description = "List torrent files in the watch folder with their load status.",
        annotations(title = "List watch files", read_only_hint = true)
    )]
    async fn list_watch_files(&self) -> CallToolResult {
        ops::tool_result(ops::list_watch_files(&self.state).await)
    }

    #[tool(
        name = "reload_watch_file",
        description = "Reload one torrent file from the watch folder.",
        annotations(title = "Reload watch file")
    )]
    async fn reload_watch_file(
        &self,
        Parameters(input): Parameters<WatchFileInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::reload_watch_file(&self.state, &input).await)
    }

    #[tool(
        name = "delete_watch_file",
        description = "Delete one torrent file from the watch folder. Requires confirm=true."
    )]
    async fn delete_watch_file(
        &self,
        Parameters(input): Parameters<DeleteWatchFileInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::delete_watch_file(&self.state, &input).await)
    }

    #[tool(
        name = "reload_watch",
        description = "Reload all .torrent files in the watch folder and return how many were loaded.",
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
        name = "list_clients",
        description = "List supported torrent clients and their default versions and ports.",
        annotations(title = "List clients", read_only_hint = true)
    )]
    async fn list_clients(&self) -> CallToolResult {
        ops::tool_ok(serde_json::json!({ "clients": ClientType::all_infos() }))
    }

    #[tool(
        name = "list_presets",
        description = "List custom configuration presets.",
        annotations(title = "List presets", read_only_hint = true)
    )]
    async fn list_presets(&self) -> CallToolResult {
        let presets = self.state.app.list_custom_presets().await;
        ops::tool_ok(serde_json::json!({ "presets": presets }))
    }

    #[tool(name = "save_preset", description = "Create or update a custom configuration preset.")]
    async fn save_preset(&self, Parameters(input): Parameters<PresetInput>) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::save_preset(&self.state, &input).await)
    }

    #[tool(
        name = "delete_preset",
        description = "Delete a custom configuration preset. Requires confirm=true."
    )]
    async fn delete_preset(
        &self,
        Parameters(input): Parameters<DeletePresetInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::delete_preset(&self.state, &input).await)
    }

    #[tool(
        name = "get_default_preset",
        description = "Get the preset currently used as the default.",
        annotations(title = "Get default preset", read_only_hint = true)
    )]
    async fn get_default_preset(&self) -> CallToolResult {
        ops::tool_ok(ops::get_default_preset(&self.state).await)
    }

    #[tool(name = "set_default_preset", description = "Set a saved custom preset as the default.")]
    async fn set_default_preset(
        &self,
        Parameters(input): Parameters<SetDefaultPresetInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::set_default_preset(&self.state, &input).await)
    }

    #[tool(name = "clear_default_preset", description = "Clear the default preset.")]
    async fn clear_default_preset(&self) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::clear_default_preset(&self.state).await)
    }

    #[tool(
        name = "get_preset_guidelines",
        description = "Get safe rate and stop-condition guidance before creating a preset.",
        annotations(title = "Get preset guidelines", read_only_hint = true)
    )]
    async fn get_preset_guidelines(&self) -> CallToolResult {
        ops::tool_ok(ops::preset_guidelines())
    }

    #[tool(
        name = "get_default_config",
        description = "Get the effective default configuration used for new instances.",
        annotations(title = "Get default config", read_only_hint = true)
    )]
    async fn get_default_config(&self) -> CallToolResult {
        ops::tool_ok(ops::get_default_config(&self.state).await)
    }

    #[tool(
        name = "update_default_config",
        description = "Partially update the default configuration used for new instances."
    )]
    async fn update_default_config(
        &self,
        Parameters(input): Parameters<UpdateDefaultConfigInput>,
    ) -> CallToolResult {
        if let Some(error) = self.readonly_error() {
            return error;
        }
        ops::tool_result(ops::update_default_config(&self.state, &input).await)
    }

    #[tool(
        name = "browse_server_paths",
        description = "Browse directories and .torrent files on the Rustatio host.",
        annotations(title = "Browse paths", read_only_hint = true)
    )]
    async fn browse_server_paths(
        &self,
        Parameters(input): Parameters<BrowsePathsInput>,
    ) -> CallToolResult {
        ops::tool_result(ops::browse_server_paths(&input))
    }
}
