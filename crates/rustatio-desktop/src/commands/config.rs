use rustatio_core::config::AppConfig;
use rustatio_core::torrent::{ClientInfo, ClientType};
use rustatio_core::validation;
use tauri::State;

use crate::state::AppState;

#[tauri::command]
pub async fn get_config(state: State<'_, AppState>) -> Result<AppConfig, String> {
    let config = state.config.read().await;
    Ok(config.clone())
}

#[tauri::command]
pub async fn update_config(config: AppConfig, state: State<'_, AppState>) -> Result<(), String> {
    validation::validate_rate(config.faker.default_upload_rate, "upload_rate")
        .map_err(|e| format!("{e}"))?;
    validation::validate_rate(config.faker.default_download_rate, "download_rate")
        .map_err(|e| format!("{e}"))?;
    validation::validate_update_interval(config.faker.update_interval)
        .map_err(|e| format!("{e}"))?;
    validation::validate_port(config.client.default_port).map_err(|e| format!("{e}"))?;

    let mut app_config = state.config.write().await;
    *app_config = config.clone();

    let path = crate::portable::config_path();
    config.save(&path).map_err(|e| format!("Failed to save config: {e}"))?;

    log::info!("Configuration updated and saved");
    Ok(())
}

#[tauri::command]
pub async fn get_client_types() -> Vec<String> {
    ClientType::all_ids()
}

#[tauri::command]
pub async fn get_client_infos(state: State<'_, AppState>) -> Result<Vec<ClientInfo>, String> {
    Ok(state.catalog.infos().await)
}

#[tauri::command]
pub async fn refresh_client_infos(
    force: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Vec<ClientInfo>, String> {
    let status = state.catalog.refresh(force.unwrap_or(false)).await;
    if let Some(error) = status.error {
        return Err(error);
    }
    Ok(state.catalog.infos().await)
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn set_log_level(level: String) {
    rustatio_core::logger::set_max_emit_level(&level);
    log::info!("IPC log level set to: {level}");
}

#[tauri::command]
pub async fn write_file(path: String, contents: String) -> Result<(), String> {
    std::fs::write(&path, contents).map_err(|e| format!("Failed to write file: {e}"))?;
    log::info!("File written to: {path}");
    Ok(())
}
