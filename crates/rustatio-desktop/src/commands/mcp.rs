use serde::Serialize;
use tauri::{AppHandle, Manager, State, Wry};
use tauri_plugin_mcp_commands::{ConnectionConfigs, McpServer, Status};

use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatusView {
    pub enabled: bool,
    pub read_only: bool,
    pub status: Status,
}

fn server(app: &AppHandle<Wry>) -> Result<McpServer<Wry>, String> {
    app.try_state::<McpServer<Wry>>()
        .map(|server| server.inner().clone())
        .ok_or_else(|| "MCP server is not initialized".to_string())
}

async fn status_view(app: &AppHandle<Wry>, state: &AppState) -> Result<McpStatusView, String> {
    let settings = state.mcp_settings.read().await.clone();
    let status = server(app)?.status();

    Ok(McpStatusView { enabled: settings.enabled, read_only: settings.read_only, status })
}

#[tauri::command]
pub async fn get_mcp_status(
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<McpStatusView, String> {
    status_view(&app, &state).await
}

#[tauri::command]
pub async fn set_mcp_enabled(
    enabled: bool,
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<McpStatusView, String> {
    let server = server(&app)?;
    let previous = state.mcp_settings.read().await.clone();

    if enabled {
        server.start().await.map_err(|error| format!("Failed to start MCP server: {error}"))?;
    } else {
        server.stop().await;
    }

    state.mcp_settings.write().await.enabled = enabled;

    if let Err(error) = state.save_state().await {
        state.mcp_settings.write().await.enabled = previous.enabled;
        if enabled {
            server.stop().await;
        } else if previous.enabled {
            if let Err(start_error) = server.start().await {
                log::error!("Failed to restore MCP server after save error: {start_error}");
            }
        }
        return Err(error.into());
    }

    status_view(&app, &state).await
}

#[tauri::command]
pub async fn set_mcp_read_only(
    read_only: bool,
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<McpStatusView, String> {
    let previous = state.mcp_settings.read().await.clone();
    state.mcp_settings.write().await.read_only = read_only;

    if let Err(error) = state.save_state().await {
        state.mcp_settings.write().await.read_only = previous.read_only;
        return Err(error.into());
    }

    status_view(&app, &state).await
}

#[tauri::command]
pub async fn get_mcp_connection_configs(
    app: AppHandle<Wry>,
) -> Result<Option<ConnectionConfigs>, String> {
    Ok(server(&app)?.connection_configs())
}

#[tauri::command]
pub async fn rotate_mcp_token(app: AppHandle<Wry>) -> Result<(), String> {
    server(&app)?.rotate_token().map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn respond_mcp_access(id: u64, allow: bool, app: AppHandle<Wry>) -> Result<bool, String> {
    Ok(server(&app)?.respond_access(id, allow))
}
