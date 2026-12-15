use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::task::JoinSet;

use crate::logging::{format_instance_message, log_and_emit};
use crate::state::{hex_info_hash, now_secs, AppState, FakerInstance};
use rustatio_watch::InstanceSource;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridActionResponse {
    succeeded: Vec<u32>,
    failed: Vec<GridActionError>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridActionError {
    id: u32,
    error: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridImportResponse {
    imported: Vec<GridImportedInstance>,
    duplicates: Vec<String>,
    errors: Vec<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridImportedInstance {
    id: u32,
    name: String,
    info_hash: String,
}

fn not_found(id: u32) -> GridActionError {
    GridActionError { id, error: format!("Instance {id} not found") }
}

#[derive(Clone, Copy)]
enum GridFakerAction {
    Pause,
    Resume,
}

impl GridFakerAction {
    const fn past_tense(self) -> &'static str {
        match self {
            Self::Pause => "Paused",
            Self::Resume => "Resumed",
        }
    }

    async fn apply(self, faker: &rustatio_core::RatioFakerHandle) -> Result<(), String> {
        let result = match self {
            Self::Pause => faker.pause().await,
            Self::Resume => faker.resume().await,
        };
        result.map_err(|error| error.to_string())
    }
}

async fn run_faker_action(
    ids: Vec<u32>,
    state: &AppState,
    app: &AppHandle,
    action: GridFakerAction,
) -> GridActionResponse {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    let handles: Vec<_> = {
        let fakers = state.fakers.read().await;
        ids.iter().map(|id| (*id, fakers.get(id).map(|item| Arc::clone(&item.faker)))).collect()
    };

    for (id, handle) in handles {
        match handle {
            Some(faker) => match action.apply(&faker).await {
                Ok(()) => {
                    log_and_emit!(app, id, info, "{} via grid action", action.past_tense());
                    succeeded.push(id);
                }
                Err(error) => failed.push(GridActionError { id, error }),
            },
            None => failed.push(not_found(id)),
        }
    }

    GridActionResponse { succeeded, failed }
}

async fn apply_instance_config(
    state: &AppState,
    id: u32,
    config: rustatio_core::FakerConfig,
) -> Result<(), String> {
    let (faker, cumulative_uploaded, cumulative_downloaded) = {
        let fakers = state.fakers.read().await;
        let Some(instance) = fakers.get(&id) else {
            return Err(format!("Instance {id} not found"));
        };
        (Arc::clone(&instance.faker), instance.cumulative_uploaded, instance.cumulative_downloaded)
    };

    let mut new_config = config.clone();
    new_config.initial_uploaded = cumulative_uploaded;
    new_config.initial_downloaded = cumulative_downloaded;

    faker
        .update_config(new_config, Some(state.http_client().await))
        .await
        .map_err(|error| error.to_string())?;

    let mut fakers = state.fakers.write().await;
    let Some(instance) = fakers.get_mut(&id) else {
        return Err(format!("Instance {id} not found"));
    };
    instance.config = config;
    Ok(())
}

async fn update_grid_configs(
    entries: Vec<(u32, rustatio_core::FakerConfig)>,
    state: &AppState,
    app: &AppHandle,
    message: &str,
) -> GridActionResponse {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    for (id, config) in entries {
        match apply_instance_config(state, id, config).await {
            Ok(()) => {
                log_and_emit!(app, id, info, "{}", message);
                succeeded.push(id);
            }
            Err(error) => failed.push(GridActionError { id, error }),
        }
    }

    GridActionResponse { succeeded, failed }
}

async fn import_torrent_files(
    paths: Vec<std::path::PathBuf>,
    config: &rustatio_core::GridImportSettings,
    state: &AppState,
    app: &AppHandle,
) -> GridImportResponse {
    let mut imported = Vec::new();
    let mut duplicates = Vec::new();
    let mut errors = Vec::new();
    let mut auto_start_ids = Vec::new();
    let mut seen_hashes = std::collections::HashSet::new();

    let now = now_secs();

    // Reserve the whole range up front so concurrent imports cannot claim the same ids.
    let count = u32::try_from(paths.len()).unwrap_or(u32::MAX);
    let base_id = {
        let mut next_id = state.next_instance_id.write().await;
        let base_id = *next_id;
        *next_id = (*next_id).saturating_add(count);
        base_id
    };

    let existing_hashes: std::collections::HashSet<[u8; 20]> = {
        let fakers = state.fakers.read().await;
        fakers.values().map(|instance| instance.torrent.info_hash).collect()
    };

    let parsed = tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|path| {
                let result = rustatio_core::TorrentInfo::from_file_summary(&path);
                (path, result)
            })
            .collect::<Vec<_>>()
    })
    .await;

    let parsed = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            return GridImportResponse {
                imported,
                duplicates,
                errors: vec![format!("Failed to read torrent files: {error}")],
            };
        }
    };

    let client = state.http_client().await;
    let mut prepared = Vec::new();

    for (index, (path, result)) in parsed.into_iter().enumerate() {
        let torrent = match result {
            Ok(torrent) => torrent,
            Err(error) => {
                errors.push(format!("{}: {error}", path.display()));
                continue;
            }
        };

        let torrent_name = torrent.name.clone();
        let torrent_info_hash = torrent.info_hash;

        if !seen_hashes.insert(torrent_info_hash) {
            duplicates.push(format!("{}: duplicate in import batch", path.display()));
            continue;
        }

        if existing_hashes.contains(&torrent_info_hash) {
            duplicates.push(format!("{}: already imported", path.display()));
            continue;
        }

        let preset = config.resolve_for_instance();
        let faker_config: rustatio_core::FakerConfig = preset.into();
        let torrent_arc = Arc::new(torrent.without_files());
        let summary_arc = Arc::new(torrent_arc.summary());

        let faker = match rustatio_core::RatioFaker::new(
            Arc::clone(&torrent_arc),
            faker_config.clone(),
            Some(client.clone()),
        ) {
            Ok(faker) => faker,
            Err(error) => {
                errors.push(format!("{torrent_name}: {error}"));
                continue;
            }
        };

        let Ok(offset) = u32::try_from(index) else {
            errors.push(format!("{}: too many torrents in one import", path.display()));
            continue;
        };
        let instance_id = base_id.saturating_add(offset);
        prepared.push((
            instance_id,
            torrent_arc,
            summary_arc,
            faker_config,
            torrent_name,
            torrent_info_hash,
            faker,
        ));
    }

    let mut fakers_lock = state.fakers.write().await;
    let mut current_hashes: std::collections::HashSet<[u8; 20]> =
        fakers_lock.values().map(|instance| instance.torrent.info_hash).collect();

    for (instance_id, torrent, summary, faker_config, torrent_name, hash, faker) in prepared {
        if !current_hashes.insert(hash) {
            duplicates.push(format!("{torrent_name}: already imported"));
            continue;
        }

        fakers_lock.insert(
            instance_id,
            FakerInstance {
                faker: Arc::new(rustatio_core::RatioFakerHandle::new(faker)),
                torrent,
                summary,
                config: faker_config,
                cumulative_uploaded: 0,
                cumulative_downloaded: 0,
                tags: config.tags.clone(),
                created_at: now,
                source: InstanceSource::Manual,
            },
        );

        imported.push(GridImportedInstance {
            id: instance_id,
            name: torrent_name,
            info_hash: hex_info_hash(&hash),
        });

        if config.auto_start {
            auto_start_ids.push(instance_id);
        }
    }

    let max_id = imported.iter().map(|i| i.id).max().unwrap_or(base_id);
    drop(fakers_lock);
    let mut next_id = state.next_instance_id.write().await;
    if max_id >= *next_id {
        *next_id = max_id.saturating_add(1);
    }
    drop(next_id);

    log_and_emit!(
        app,
        info,
        "Imported {} torrent(s) ({} duplicates, {} errors)",
        imported.len(),
        duplicates.len(),
        errors.len()
    );

    if !auto_start_ids.is_empty() {
        let state_fakers = Arc::clone(&state.fakers);
        let app_handle = app.clone();
        let stagger = config.stagger_start_secs.filter(|seconds| *seconds > 0);

        tauri::async_runtime::spawn(async move {
            let faker_arcs: Vec<_> = {
                let fakers = state_fakers.read().await;
                auto_start_ids
                    .iter()
                    .filter_map(|id| fakers.get(id).map(|i| (*id, Arc::clone(&i.faker))))
                    .collect()
            };

            if let Some(delay) = stagger {
                for (i, (id, faker)) in faker_arcs.into_iter().enumerate() {
                    if i > 0 {
                        tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
                    }
                    match faker.start().await {
                        Ok(()) => log_and_emit!(&app_handle, id, info, "Auto-started"),
                        Err(e) => log_and_emit!(&app_handle, id, error, "Auto-start failed: {}", e),
                    };
                }
            } else {
                let mut join_set = JoinSet::new();
                for (id, faker) in faker_arcs {
                    join_set.spawn(async move {
                        let result = faker.start().await;
                        (id, result.map_err(|e| e.to_string()))
                    });
                }
                while let Some(result) = join_set.join_next().await {
                    match result {
                        Ok((id, Ok(()))) => log_and_emit!(&app_handle, id, info, "Auto-started"),
                        Ok((id, Err(e))) => {
                            log_and_emit!(&app_handle, id, error, "Auto-start failed: {}", e);
                        }
                        Err(e) => log::error!("Auto-start join error: {e}"),
                    }
                }
            }

            log_and_emit!(
                &app_handle,
                info,
                "Auto-start complete for {} instance(s)",
                auto_start_ids.len()
            );
        });
    }

    GridImportResponse { imported, duplicates, errors }
}

#[tauri::command]
pub async fn grid_import_folder(
    path: String,
    config: rustatio_core::GridImportSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridImportResponse, String> {
    log_and_emit!(&app, info, "Grid importing from folder: {}", path);

    let dir = std::path::Path::new(&path);
    if !dir.is_dir() {
        return Err(format!("Not a directory: {path}"));
    }

    let mut torrent_paths = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("Failed to read directory: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read entry: {e}"))?;
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("torrent") {
            torrent_paths.push(p);
        }
    }

    if torrent_paths.is_empty() {
        return Ok(GridImportResponse {
            imported: vec![],
            duplicates: vec![],
            errors: vec!["No .torrent files found in directory".to_string()],
        });
    }

    torrent_paths.sort();
    log_and_emit!(&app, info, "Found {} .torrent files", torrent_paths.len());

    let result = import_torrent_files(torrent_paths, &config, &state, &app).await;
    log_and_emit!(
        &app,
        info,
        "Grid import complete: {} imported, {} errors",
        result.imported.len(),
        result.errors.len()
    );

    Ok(result)
}

#[tauri::command]
pub async fn grid_import_files(
    paths: Vec<String>,
    config: rustatio_core::GridImportSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridImportResponse, String> {
    log_and_emit!(&app, info, "Grid importing {} files", paths.len());

    let torrent_paths: Vec<std::path::PathBuf> =
        paths.iter().map(std::path::PathBuf::from).collect();
    let result = import_torrent_files(torrent_paths, &config, &state, &app).await;
    log_and_emit!(
        &app,
        info,
        "Grid import complete: {} imported, {} errors",
        result.imported.len(),
        result.errors.len()
    );

    Ok(result)
}

#[tauri::command]
pub async fn grid_start(
    ids: Vec<u32>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    let mut to_start = Vec::new();
    {
        let fakers = state.fakers.read().await;
        for id in &ids {
            match fakers.get(id) {
                Some(instance) => {
                    to_start.push((*id, Arc::clone(&instance.faker)));
                    succeeded.push(*id);
                }
                None => failed.push(not_found(*id)),
            }
        }
    }

    // Spawn HTTP announces in background — return immediately
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut join_set = JoinSet::new();
        for (id, faker) in to_start {
            join_set.spawn(async move {
                let result = faker.start().await;
                (id, result.map_err(|e| e.to_string()))
            });
        }

        while let Some(result) = join_set.join_next().await {
            match result {
                Ok((id, Ok(()))) => log::info!(
                    "{}",
                    format_instance_message(&app_handle, id, "Started via grid action")
                ),
                Ok((id, Err(e))) => {
                    let msg = format!("Grid start failed: {e}");
                    log::error!("{}", format_instance_message(&app_handle, id, &msg));
                }
                Err(e) => log::error!("Grid start join error: {e}"),
            }
        }
    });

    Ok(GridActionResponse { succeeded, failed })
}

#[tauri::command]
pub async fn grid_stop(
    ids: Vec<u32>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    let mut to_stop = Vec::new();
    {
        let fakers = state.fakers.read().await;
        for id in &ids {
            match fakers.get(id) {
                Some(instance) => {
                    to_stop.push((*id, Arc::clone(&instance.faker)));
                    succeeded.push(*id);
                }
                None => failed.push(not_found(*id)),
            }
        }
    }

    // Spawn HTTP stop announces + cumulative stats update in background
    let fakers_arc = Arc::clone(&state.fakers);
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut join_set = JoinSet::new();
        for (id, faker) in to_stop {
            join_set.spawn(async move {
                let final_stats = faker.stats_snapshot();
                let stop_result = faker.stop().await;
                (id, final_stats, stop_result.map_err(|e| e.to_string()))
            });
        }

        let mut stats_updates: Vec<(u32, rustatio_core::FakerStats)> = Vec::new();
        while let Some(result) = join_set.join_next().await {
            match result {
                Ok((id, stats, Ok(()))) => {
                    log::info!(
                        "{}",
                        format_instance_message(&app_handle, id, "Stopped via grid action")
                    );
                    stats_updates.push((id, stats));
                }
                Ok((id, _, Err(e))) => {
                    let msg = format!("Grid stop failed: {e}");
                    log::error!("{}", format_instance_message(&app_handle, id, &msg));
                }
                Err(e) => log::error!("Grid stop join error: {e}"),
            }
        }

        if !stats_updates.is_empty() {
            let mut fakers = fakers_arc.write().await;
            for (id, stats) in stats_updates {
                if let Some(instance) = fakers.get_mut(&id) {
                    instance.cumulative_uploaded = stats.uploaded;
                    instance.cumulative_downloaded = stats.downloaded;
                }
            }
        }
    });

    Ok(GridActionResponse { succeeded, failed })
}

#[tauri::command]
pub async fn grid_pause(
    ids: Vec<u32>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    Ok(run_faker_action(ids, &state, &app, GridFakerAction::Pause).await)
}

#[tauri::command]
pub async fn grid_resume(
    ids: Vec<u32>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    Ok(run_faker_action(ids, &state, &app, GridFakerAction::Resume).await)
}

#[tauri::command]
pub async fn grid_delete(
    ids: Vec<u32>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    let removed: Vec<_> = {
        let mut fakers = state.fakers.write().await;
        ids.iter().map(|id| (*id, fakers.remove(id))).collect()
    };

    let mut join_set = JoinSet::new();
    for (id, instance_opt) in removed {
        match instance_opt {
            Some(instance) => {
                join_set.spawn(async move {
                    let _ = instance.faker.stop().await;
                    id
                });
            }
            None => failed.push(not_found(id)),
        }
    }

    while let Some(result) = join_set.join_next().await {
        match result {
            Ok(id) => {
                log_and_emit!(&app, id, info, "Deleted via grid action");
                succeeded.push(id);
            }
            Err(e) => log::error!("Grid delete join error: {e}"),
        }
    }

    Ok(GridActionResponse { succeeded, failed })
}

#[tauri::command]
pub async fn grid_update_config(
    ids: Vec<u32>,
    config: rustatio_core::PresetSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    let faker_config: rustatio_core::FakerConfig = config.into();
    let entries = ids.into_iter().map(|id| (id, faker_config.clone())).collect();
    let response =
        update_grid_configs(entries, &state, &app, "Config updated via grid action").await;

    if !response.succeeded.is_empty() {
        state.save_state().await?;
    }

    state.refresh_peer_listener_port().await;
    Ok(response)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkConfigEntry {
    id: u32,
    config: rustatio_core::FakerConfig,
}

#[tauri::command]
pub async fn bulk_update_configs(
    entries: Vec<BulkConfigEntry>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    let entries = entries.into_iter().map(|entry| (entry.id, entry.config)).collect();
    let response =
        update_grid_configs(entries, &state, &app, "Config synced before bulk start").await;
    state.refresh_peer_listener_port().await;
    Ok(response)
}

#[tauri::command]
pub async fn grid_tag(
    ids: Vec<u32>,
    add_tags: Vec<String>,
    remove_tags: Vec<String>,
    state: State<'_, AppState>,
) -> Result<u32, String> {
    let mut fakers = state.fakers.write().await;
    let mut updated = 0u32;

    for id in ids {
        if let Some(instance) = fakers.get_mut(&id) {
            for tag in &remove_tags {
                instance.tags.retain(|t| t != tag);
            }
            for tag in &add_tags {
                if !instance.tags.contains(tag) {
                    instance.tags.push(tag.clone());
                }
            }
            updated += 1;
        }
    }

    drop(fakers);
    Ok(updated)
}

#[tauri::command]
pub async fn set_instance_tags(
    instance_id: u32,
    tags: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut fakers = state.fakers.write().await;

    if let Some(instance) = fakers.get_mut(&instance_id) {
        instance.tags = tags;
        Ok(())
    } else {
        Err(format!("Instance {instance_id} not found"))
    }?;

    drop(fakers);
    Ok(())
}

#[tauri::command]
pub async fn list_summaries(
    state: State<'_, AppState>,
) -> Result<Vec<rustatio_core::InstanceSummary>, String> {
    let mut summaries = {
        let fakers = state.fakers.read().await;
        fakers
            .iter()
            .map(|(id, instance)| {
                instance.faker.with_stats(|stats| crate::state::build_summary(*id, instance, stats))
            })
            .collect::<Vec<_>>()
    };

    summaries.sort_by_key(|summary| summary.id.parse::<u32>().unwrap_or(0));
    Ok(summaries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustatio_core::{
        AppConfig, CatalogService, FakerConfig, PeerListenerStatus, RatioFaker, RatioFakerHandle,
        TorrentInfo,
    };
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;
    use tokio::sync::RwLock;

    fn app_state() -> AppState {
        AppState {
            fakers: Arc::new(RwLock::new(HashMap::new())),
            catalog: Arc::new(CatalogService::bundled_only()),
            next_instance_id: Arc::new(RwLock::new(1)),
            config: Arc::new(RwLock::new(AppConfig::default())),
            http_client: Arc::new(RwLock::new(rustatio_core::reqwest::Client::new())),
            proxy_settings: Arc::new(RwLock::new(None)),
            watch: Arc::new(RwLock::new(None)),
            default_config: Arc::new(RwLock::new(None)),
            default_preset: Arc::new(RwLock::new(None)),
            custom_presets: Arc::new(RwLock::new(Vec::new())),
            watch_settings: Arc::new(RwLock::new(None)),
            mcp_settings: Arc::new(RwLock::new(crate::persistence::McpSettings::default())),
            should_exit: Arc::new(AtomicBool::new(false)),
            close_prompt_open: Arc::new(AtomicBool::new(false)),
            peer_listener: Arc::new(RwLock::new(None)),
            peer_listener_status: Arc::new(RwLock::new(PeerListenerStatus::default())),
        }
    }

    fn torrent() -> TorrentInfo {
        TorrentInfo {
            info_hash: [4u8; 20],
            announce: "https://tracker.test/announce".to_string(),
            announce_list: None,
            name: "grid-torrent".to_string(),
            total_size: 1024,
            piece_length: 256,
            num_pieces: 4,
            creation_date: None,
            comment: None,
            created_by: None,
            is_single_file: true,
            file_count: 1,
            files: Vec::new(),
        }
    }

    async fn insert_instance(state: &AppState, id: u32, config: FakerConfig) {
        let info = torrent();
        let torrent = Arc::new(info.clone());
        let summary = Arc::new(info.summary());
        let faker =
            RatioFaker::new(Arc::clone(&torrent), config.clone(), Some(state.http_client().await));
        assert!(faker.is_ok());
        let faker = faker.unwrap_or_else(|_| unreachable!());

        state.fakers.write().await.insert(
            id,
            FakerInstance {
                faker: Arc::new(RatioFakerHandle::new(faker)),
                torrent,
                summary,
                config,
                cumulative_uploaded: 50,
                cumulative_downloaded: 25,
                tags: vec![],
                created_at: 1,
                source: InstanceSource::Manual,
            },
        );
    }

    #[tokio::test]
    async fn apply_instance_config_updates_instance_and_faker() {
        let state = app_state();
        insert_instance(&state, 5, FakerConfig::default()).await;

        let updated =
            FakerConfig { upload_rate: 333.0, stop_at_ratio: Some(2.5), ..FakerConfig::default() };
        let result = apply_instance_config(&state, 5, updated.clone()).await;
        assert!(result.is_ok());

        let fakers = state.fakers.read().await;
        assert!(fakers.contains_key(&5));
        let Some(instance) = fakers.get(&5) else {
            return;
        };
        assert_eq!(instance.config.upload_rate, 333.0);
        assert_eq!(instance.config.stop_at_ratio, Some(2.5));
        assert_eq!(instance.faker.stats_snapshot().effective_stop_at_ratio, Some(2.5));
    }

    #[tokio::test]
    async fn apply_instance_config_reports_missing_instance() {
        let state = app_state();
        let result = apply_instance_config(&state, 9, FakerConfig::default()).await;
        assert!(
            matches!(result, Err(ref message) if message == "Instance 9 not found"),
            "expected missing instance error, got {result:?}"
        );
    }

    #[test]
    fn not_found_error_keeps_existing_message() {
        let error = not_found(12);
        assert_eq!(error.id, 12);
        assert_eq!(error.error, "Instance 12 not found");
    }
}
