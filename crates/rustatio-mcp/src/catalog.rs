//! Shared tool metadata and JSON input schemas.

use crate::inputs;
use schemars::JsonSchema;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    None,
    ListInstances,
    GetInstance,
    AddTorrent,
    Batch,
    UpdateInstances,
    DeleteInstances,
    GetLogs,
    WatchFile,
    DeleteWatchFile,
    WatchConfig,
    UpdateDefaultConfig,
    BrowsePaths,
    Preset,
    DeletePreset,
    SetDefaultPreset,
    Workflows,
}

#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub read_only: bool,
    pub input: InputKind,
}

pub const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "list_workflows",
        description: "Get saved workflows, default and revision. Apply a copy via update_instances settings.workflow.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "save_workflows",
        description: "Replace the saved workflow library using the latest list_workflows revision. Include all retained items and default (null to clear). Existing instance copies are independent.",
        read_only: false,
        input: InputKind::Workflows,
    },
    ToolSpec {
        name: "list_instances",
        description: "List Rustatio instances with compact status. Supports state, name, and tag filters plus pagination.",
        read_only: true,
        input: InputKind::ListInstances,
    },
    ToolSpec {
        name: "get_instance",
        description: "Get one instance with its torrent summary, full configuration, and current stats.",
        read_only: true,
        input: InputKind::GetInstance,
    },
    ToolSpec {
        name: "add_torrent",
        description: "Add a .torrent from a path on the Rustatio host or from base64 data. Optionally apply settings, tags, and start it.",
        read_only: false,
        input: InputKind::AddTorrent,
    },
    ToolSpec {
        name: "start_instances",
        description: "Start one or more instances.",
        read_only: false,
        input: InputKind::Batch,
    },
    ToolSpec {
        name: "stop_instances",
        description: "Stop one or more instances.",
        read_only: false,
        input: InputKind::Batch,
    },
    ToolSpec {
        name: "pause_instances",
        description: "Pause one or more instances.",
        read_only: false,
        input: InputKind::Batch,
    },
    ToolSpec {
        name: "resume_instances",
        description: "Resume one or more paused instances.",
        read_only: false,
        input: InputKind::Batch,
    },
    ToolSpec {
        name: "recover_tracker",
        description: "Retry tracker recovery for one or more instances.",
        read_only: false,
        input: InputKind::Batch,
    },
    ToolSpec {
        name: "update_instances",
        description: "Partially update configuration or tags for one or more instances. Omitted settings keep their current values.",
        read_only: false,
        input: InputKind::UpdateInstances,
    },
    ToolSpec {
        name: "delete_instances",
        description: "Delete one or more instances. Requires confirm=true; use force=true to delete watch-folder instances.",
        read_only: false,
        input: InputKind::DeleteInstances,
    },
    ToolSpec {
        name: "get_server_status",
        description: "Get server or app version, instance counts, watch-folder status, proxy state, and MCP status.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "get_watch_status",
        description: "Get watch-folder status, including enabled state, directory, and file counts.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "get_watch_config",
        description: "Get watch-folder configuration, including max depth, auto-start, directory, and enabled state.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "update_watch_config",
        description: "Partially update watch-folder configuration. Omitted settings keep their current values.",
        read_only: false,
        input: InputKind::WatchConfig,
    },
    ToolSpec {
        name: "list_watch_files",
        description: "List torrent files in the watch folder with their load status.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "reload_watch_file",
        description: "Reload one torrent file from the watch folder.",
        read_only: false,
        input: InputKind::WatchFile,
    },
    ToolSpec {
        name: "delete_watch_file",
        description: "Delete one torrent file from the watch folder. Requires confirm=true.",
        read_only: false,
        input: InputKind::DeleteWatchFile,
    },
    ToolSpec {
        name: "reload_watch",
        description: "Reload all .torrent files in the watch folder and return how many were loaded.",
        read_only: false,
        input: InputKind::None,
    },
    ToolSpec {
        name: "list_clients",
        description: "List supported torrent clients and their default versions and ports.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "list_presets",
        description: "List custom configuration presets.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "save_preset",
        description: "Create or update a custom configuration preset.",
        read_only: false,
        input: InputKind::Preset,
    },
    ToolSpec {
        name: "delete_preset",
        description: "Delete a custom configuration preset. Requires confirm=true.",
        read_only: false,
        input: InputKind::DeletePreset,
    },
    ToolSpec {
        name: "get_default_preset",
        description: "Get the preset currently used as the default.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "set_default_preset",
        description: "Set a saved custom preset as the default.",
        read_only: false,
        input: InputKind::SetDefaultPreset,
    },
    ToolSpec {
        name: "clear_default_preset",
        description: "Clear the default preset.",
        read_only: false,
        input: InputKind::None,
    },
    ToolSpec {
        name: "get_preset_guidelines",
        description: "Get safe rate and stop-condition guidance before creating a preset.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "get_default_config",
        description: "Get the effective default configuration used for new instances.",
        read_only: true,
        input: InputKind::None,
    },
    ToolSpec {
        name: "update_default_config",
        description: "Partially update the default configuration used for new instances.",
        read_only: false,
        input: InputKind::UpdateDefaultConfig,
    },
    ToolSpec {
        name: "get_logs",
        description: "Read recent in-memory logs, optionally filtered by level or message text.",
        read_only: true,
        input: InputKind::GetLogs,
    },
    ToolSpec {
        name: "browse_server_paths",
        description: "Browse directories and .torrent files on the Rustatio host.",
        read_only: true,
        input: InputKind::BrowsePaths,
    },
];

/// Look up the metadata for a tool by its stable MCP name.
pub fn tool(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|spec| spec.name == name)
}

/// Description for a tool, sourced from the shared catalog.
pub fn tool_description(name: &str) -> &'static str {
    tool(name).map_or("", |spec| spec.description)
}

/// JSON input schema for a named tool, sourced from the shared input types.
pub fn tool_schema(name: &str) -> Value {
    tool(name).map_or_else(|| input_schema(InputKind::None), |spec| input_schema(spec.input))
}

pub fn input_schema(kind: InputKind) -> Value {
    match kind {
        InputKind::None => json!({"type": "object", "properties": {}}),
        InputKind::Workflows => schema::<inputs::WorkflowsInput>(),
        InputKind::ListInstances => schema::<inputs::ListInstancesInput>(),
        InputKind::GetInstance => schema::<inputs::GetInstanceInput>(),
        InputKind::AddTorrent => schema::<inputs::AddTorrentInput>(),
        InputKind::Batch => schema::<inputs::BatchInput>(),
        InputKind::UpdateInstances => schema::<inputs::UpdateInstancesInput>(),
        InputKind::DeleteInstances => schema::<inputs::DeleteInstancesInput>(),
        InputKind::GetLogs => schema::<inputs::GetLogsInput>(),
        InputKind::WatchFile => schema::<inputs::WatchFileInput>(),
        InputKind::DeleteWatchFile => schema::<inputs::DeleteWatchFileInput>(),
        InputKind::WatchConfig => schema::<inputs::WatchConfigInput>(),
        InputKind::UpdateDefaultConfig => schema::<inputs::UpdateDefaultConfigInput>(),
        InputKind::BrowsePaths => schema::<inputs::BrowsePathsInput>(),
        InputKind::Preset => schema::<inputs::PresetInput>(),
        InputKind::DeletePreset => schema::<inputs::DeletePresetInput>(),
        InputKind::SetDefaultPreset => schema::<inputs::SetDefaultPresetInput>(),
    }
}

fn schema<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or_else(|_| json!({"type": "object"}))
}

#[cfg(test)]
mod tests {
    use super::{input_schema, tool, tool_description, tool_schema, InputKind, TOOLS};

    #[test]
    fn catalog_contains_unique_named_tools() {
        let mut names: Vec<&str> = TOOLS.iter().map(|tool| tool.name).collect();
        names.sort_unstable();
        names.dedup();

        assert_eq!(names.len(), TOOLS.len());
        assert_eq!(TOOLS.len(), 32);
        assert!(TOOLS.iter().all(|tool| !tool.description.is_empty()));
    }

    #[test]
    fn every_input_schema_is_an_object() {
        for tool in TOOLS {
            let schema = input_schema(tool.input);
            assert_eq!(schema.get("type"), Some(&serde_json::json!("object")));
        }
        assert_eq!(input_schema(InputKind::None).get("type"), Some(&serde_json::json!("object")));
    }

    #[test]
    fn catalog_lookups_match_tool_specs() {
        for spec in TOOLS {
            let found = tool(spec.name);
            assert!(found.is_some_and(|found| found.name == spec.name));
            assert_eq!(tool_description(spec.name), spec.description);
            assert_eq!(tool_schema(spec.name), input_schema(spec.input));
        }
        assert!(tool("missing_tool").is_none());
        assert_eq!(tool_description("missing_tool"), "");
    }
}
