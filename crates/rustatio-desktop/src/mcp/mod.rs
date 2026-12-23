mod ops;

use crate::portable;
use crate::state::AppState;
use rustatio_mcp::catalog::{input_schema, ToolSpec, TOOLS};
use serde_json::Value;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_mcp_commands::{Builder, McpServer, ToolAnnotations, ToolDef};

fn tool(spec: &ToolSpec) -> ToolDef<Wry> {
    let name = spec.name;
    ToolDef::manual(name, input_schema(spec.input), move |app, args| async move {
        ops::call(&app, name, Value::Object(args)).await
    })
    .with_description(spec.description)
    .with_annotations(ToolAnnotations {
        title: Some(spec.name.to_string()),
        read_only: spec.read_only.then_some(true),
        ..ToolAnnotations::default()
    })
}

fn tools() -> Vec<ToolDef<Wry>> {
    TOOLS.iter().map(tool).collect()
}

pub fn plugin() -> TauriPlugin<Wry> {
    let mut builder = Builder::<Wry>::new()
        .server_info("Rustatio", env!("CARGO_PKG_VERSION"))
        .tools(tools())
        .preferred_port(43123)
        .autostart(false)
        .require_approval(true);

    if let Some(dir) = portable::data_dir() {
        builder = builder.data_dir(dir.join("mcp-commands"));
    }

    builder.build()
}

pub async fn autostart(app: AppHandle<Wry>) {
    let enabled = { app.state::<AppState>().settings.mcp.read().await.enabled };
    if !enabled {
        return;
    }

    let Some(server) = app.try_state::<McpServer<Wry>>() else {
        log::error!("MCP server is not available; cannot start it");
        return;
    };

    match server.start().await {
        Ok(status) => log::info!(
            "MCP server started at {}",
            status.url.unwrap_or_else(|| "unknown address".to_string())
        ),
        Err(error) => log::error!("Failed to start MCP server: {error}"),
    }
}

#[cfg(test)]
mod tests;
