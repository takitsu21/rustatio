use rustatio_core::faker::FakerConfig;
use rustatio_core::torrent::{TorrentInfo, TorrentSummary};
use rustatio_core::validation;
use rustatio_watch::types::InstanceSource;
use tauri::{AppHandle, State};

use crate::logging::log_and_emit;
use crate::state::{AppState, InstanceInfo};

#[tauri::command]
pub async fn create_instance(state: State<'_, AppState>, app: AppHandle) -> Result<u32, String> {
    let mut next_id = state.next_instance_id.write().await;
    let instance_id = *next_id;
    *next_id += 1;

    log_and_emit!(&app, info, "Created instance {}", instance_id);
    Ok(instance_id)
}

#[tauri::command]
pub async fn update_instance_config(
    instance_id: u32,
    config: FakerConfig,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.apply_instance_config(instance_id, config).await
}

#[tauri::command]
pub async fn delete_instance(
    instance_id: u32,
    force: Option<bool>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let (deleted, stop_error) = state.delete_instance(instance_id, force.unwrap_or(false)).await?;

    if let Some(error) = stop_error {
        log_and_emit!(&app, warn, "Error stopping faker on delete: {}", error);
    }

    if deleted {
        state.save_applied_change().await;
        log_and_emit!(&app, info, "Deleted instance {}", instance_id);
    } else {
        log::info!("Deleted instance {instance_id} (was not started)");
    }

    Ok(())
}

#[tauri::command]
pub async fn list_instances(state: State<'_, AppState>) -> Result<Vec<InstanceInfo>, String> {
    let fakers = state.fakers.read().await;

    let mut instances: Vec<InstanceInfo> = vec![];
    for (id, instance) in fakers.iter() {
        let stats = instance.faker.stats_snapshot();
        instances.push(InstanceInfo {
            id: id.to_string(),
            torrent: (*instance.summary).clone(),
            config: instance.config.clone(),
            stats,
            created_at: instance.created_at,
            source: crate::state::source_label(instance.source).to_string(),
            tags: instance.tags.clone(),
        });
    }

    instances.sort_by_key(|i| i.id.parse::<u32>().unwrap_or(0));
    Ok(instances)
}

#[tauri::command]
pub async fn load_torrent(path: String, app: AppHandle) -> Result<TorrentInfo, String> {
    let validated_path = validation::validate_torrent_path(&path).map_err(|e| {
        let error_msg = format!("Invalid torrent path: {e}");
        log_and_emit!(&app, error, "{}", error_msg);
        error_msg
    })?;

    log_and_emit!(&app, info, "Loading torrent from: {}", validated_path.display());

    match TorrentInfo::from_file_summary(validated_path.to_str().unwrap_or(&path)) {
        Ok(torrent) => {
            log_and_emit!(
                &app,
                info,
                "Torrent loaded: {} ({} bytes)",
                torrent.name,
                torrent.total_size
            );
            Ok(torrent)
        }
        Err(e) => {
            let error_msg = format!("Failed to load torrent: {e}");
            log_and_emit!(&app, error, "{}", error_msg);
            Err(error_msg)
        }
    }
}

#[tauri::command]
pub async fn load_instance_torrent(
    instance_id: u32,
    path: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<TorrentInfo, String> {
    let validated_path = validation::validate_torrent_path(&path).map_err(|e| {
        let error_msg = format!("Invalid torrent path: {e}");
        log_and_emit!(&app, error, "{}", error_msg);
        error_msg
    })?;

    let torrent = TorrentInfo::from_file_summary(validated_path.to_str().unwrap_or(&path))
        .map_err(|e| {
            let error_msg = format!("Failed to load torrent: {e}");
            log_and_emit!(&app, error, "{}", error_msg);
            error_msg
        })?;

    log_and_emit!(
        &app,
        instance_id,
        info,
        "Loaded torrent: {} ({} bytes)",
        torrent.name,
        torrent.total_size
    );

    let existing_config = {
        let fakers = state.fakers.read().await;
        if fakers.iter().any(|(id, instance)| {
            *id != instance_id && instance.torrent.info_hash == torrent.info_hash
        }) {
            return Err("Duplicate torrent skipped: already imported".to_string());
        }
        fakers.get(&instance_id).map(|instance| instance.config.clone())
    };
    let response_torrent = torrent.clone();

    if let Some(config) = existing_config {
        let (torrent_arc, summary_arc, faker) = state.build_instance_parts(torrent, config).await?;
        let mut fakers = state.fakers.write().await;
        let instance = fakers
            .get_mut(&instance_id)
            .ok_or_else(|| format!("Instance {instance_id} not found"))?;
        instance.torrent = torrent_arc;
        instance.summary = summary_arc;
        instance.faker = faker;
        instance.source = InstanceSource::Manual;
    } else {
        let defaults = state.default_config.read().await.clone().unwrap_or_default();
        let config = state.workflows.read().await.apply(defaults);
        state.create_torrent_instance(instance_id, torrent, config, Vec::new()).await?;
    }

    Ok(response_torrent)
}

#[tauri::command]
pub async fn get_instance_torrent(
    instance_id: u32,
    state: State<'_, AppState>,
) -> Result<TorrentInfo, String> {
    let fakers = state.fakers.read().await;
    let instance =
        fakers.get(&instance_id).ok_or_else(|| format!("Instance {instance_id} not found"))?;
    Ok((*instance.torrent).clone())
}

#[tauri::command]
pub async fn get_instance_summary(
    instance_id: u32,
    state: State<'_, AppState>,
) -> Result<TorrentSummary, String> {
    let fakers = state.fakers.read().await;
    let instance =
        fakers.get(&instance_id).ok_or_else(|| format!("Instance {instance_id} not found"))?;
    Ok((*instance.summary).clone())
}
