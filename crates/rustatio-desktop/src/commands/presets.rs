use tauri::State;

use crate::persistence::{CustomPreset, DefaultPreset};
use crate::state::AppState;

#[tauri::command]
pub async fn get_workflows(
    state: State<'_, AppState>,
) -> Result<rustatio_core::workflow::Library, String> {
    Ok(state.settings.workflows.read().await.clone())
}

#[tauri::command]
pub async fn save_workflows(
    state: State<'_, AppState>,
    library: rustatio_core::workflow::Library,
) -> Result<(), String> {
    Ok(state.save_workflows(library).await?)
}

#[tauri::command]
pub async fn list_custom_presets(state: State<'_, AppState>) -> Result<Vec<CustomPreset>, String> {
    Ok(state.list_custom_presets().await)
}

#[tauri::command]
pub async fn upsert_custom_preset(
    preset: CustomPreset,
    state: State<'_, AppState>,
) -> Result<(), String> {
    Ok(state.upsert_custom_preset(preset).await?)
}

#[tauri::command]
pub async fn delete_custom_preset(id: String, state: State<'_, AppState>) -> Result<(), String> {
    Ok(state.delete_custom_preset(&id).await?)
}

#[tauri::command]
pub async fn get_default_preset(
    state: State<'_, AppState>,
) -> Result<Option<DefaultPreset>, String> {
    Ok(state.get_default_preset().await)
}

#[tauri::command]
pub async fn set_default_preset(
    preset: DefaultPreset,
    state: State<'_, AppState>,
) -> Result<(), String> {
    Ok(state.set_default_preset(Some(preset)).await?)
}

#[tauri::command]
pub async fn clear_default_preset(state: State<'_, AppState>) -> Result<(), String> {
    Ok(state.set_default_preset(None).await?)
}
