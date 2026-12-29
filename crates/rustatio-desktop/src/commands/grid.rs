use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, State};
use tokio::task::JoinSet;

use crate::error::AppError;
use crate::grid_import::{GridImportResponse, import_files, torrent_files};
use crate::logging::{format_instance_message, log_and_emit};
use crate::state::AppState;
use rustatio_core::faker::RatioFakerHandle;
use rustatio_core::grid::GridImportSettings;
use rustatio_core::proxy_pool::ProxyTarget;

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

fn not_found(id: u32) -> GridActionError {
    GridActionError { id, error: AppError::NotFound(id).to_string() }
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

    async fn apply(self, faker: &RatioFakerHandle) -> Result<(), String> {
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

    state.refresh_peer_listener_port().await;
    GridActionResponse { succeeded, failed }
}

type FakerRef = (u32, Arc<RatioFakerHandle>);

/// Start several instances at once, then listen on their peer port.
async fn start_fakers(state: &AppState, fakers: Vec<FakerRef>) -> Vec<(u32, Result<(), String>)> {
    let mut tasks = JoinSet::new();
    for (id, faker) in fakers {
        tasks.spawn(async move { (id, faker.start().await.map_err(|e| e.to_string())) });
    }

    let mut results = Vec::new();
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(result) => results.push(result),
            Err(e) => log::error!("Grid start join error: {e}"),
        }
    }
    state.refresh_peer_listener_port().await;
    results
}

/// Stop several instances at once, keep their totals, then release their peer port.
async fn stop_fakers(state: &AppState, fakers: Vec<FakerRef>) -> Vec<(u32, Result<(), String>)> {
    let mut tasks = JoinSet::new();
    for (id, faker) in fakers {
        tasks.spawn(async move {
            // Read the totals once stopped: only then do they include a pending tick.
            let result = faker.stop().await.map(|()| faker.stats_snapshot());
            (id, result.map_err(|e| e.to_string()))
        });
    }

    let mut results = Vec::new();
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok((id, Ok(stats))) => {
                if let Some(instance) = state.fakers.write().await.get_mut(&id) {
                    instance.cumulative_uploaded = stats.uploaded;
                    instance.cumulative_downloaded = stats.downloaded;
                }
                results.push((id, Ok(())));
            }
            Ok((id, Err(e))) => results.push((id, Err(e))),
            Err(e) => log::error!("Grid stop join error: {e}"),
        }
    }
    state.refresh_peer_listener_port().await;
    results
}

async fn update_grid_configs(
    entries: Vec<(u32, rustatio_core::faker::FakerConfig)>,
    state: &AppState,
    app: &AppHandle,
    message: &str,
) -> GridActionResponse {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    for (id, config) in entries {
        match state.apply_live_config(id, config).await {
            Ok(()) => {
                log_and_emit!(app, id, info, "{}", message);
                succeeded.push(id);
            }
            Err(error) => failed.push(GridActionError { id, error: error.to_string() }),
        }
    }

    GridActionResponse { succeeded, failed }
}

async fn import_and_start(
    paths: Vec<PathBuf>,
    settings: &GridImportSettings,
    state: &AppState,
    app: &AppHandle,
) -> GridImportResponse {
    let report = import_files(state, paths, settings).await;
    log_and_emit!(
        app,
        info,
        "Imported {} torrent(s) ({} duplicates, {} errors)",
        report.imported.len(),
        report.duplicates.len(),
        report.errors.len()
    );

    if settings.auto_start && !report.imported.is_empty() {
        let ids = report.imported.iter().map(|item| item.id).collect();
        let stagger = settings.stagger_start_secs.filter(|secs| *secs > 0).map(Duration::from_secs);
        tauri::async_runtime::spawn(auto_start(state.clone(), app.clone(), ids, stagger));
    }
    report
}

async fn auto_start(state: AppState, app: AppHandle, ids: Vec<u32>, stagger: Option<Duration>) {
    let fakers: Vec<FakerRef> = {
        let fakers = state.fakers.read().await;
        ids.iter()
            .filter_map(|id| fakers.get(id).map(|item| (*id, Arc::clone(&item.faker))))
            .collect()
    };

    // Without a delay all instances start at once, otherwise one by one.
    let batch_size = if stagger.is_some() { 1 } else { fakers.len().max(1) };
    for (index, batch) in fakers.chunks(batch_size).enumerate() {
        if let Some(delay) = stagger.filter(|_| index > 0) {
            tokio::time::sleep(delay).await;
        }
        for (id, result) in start_fakers(&state, batch.to_vec()).await {
            match result {
                Ok(()) => log_and_emit!(&app, id, info, "Auto-started"),
                Err(e) => log_and_emit!(&app, id, error, "Auto-start failed: {}", e),
            }
        }
    }

    log_and_emit!(&app, info, "Auto-start complete for {} instance(s)", ids.len());
}

#[tauri::command]
pub async fn grid_import_folder(
    path: String,
    config: GridImportSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridImportResponse, String> {
    log_and_emit!(&app, info, "Grid importing from folder: {}", path);

    let paths = torrent_files(Path::new(&path))?;
    if paths.is_empty() {
        return Ok(GridImportResponse {
            errors: vec!["No .torrent files found in directory".to_string()],
            ..GridImportResponse::default()
        });
    }

    log_and_emit!(&app, info, "Found {} .torrent files", paths.len());
    Ok(import_and_start(paths, &config, &state, &app).await)
}

#[tauri::command]
pub async fn grid_import_files(
    paths: Vec<String>,
    config: GridImportSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridImportResponse, String> {
    log_and_emit!(&app, info, "Grid importing {} files", paths.len());

    let paths = paths.into_iter().map(PathBuf::from).collect();
    Ok(import_and_start(paths, &config, &state, &app).await)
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

    // Announce in the background and return immediately
    let state = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        for (id, result) in start_fakers(&state, to_start).await {
            match result {
                Ok(()) => {
                    log::info!("{}", format_instance_message(&app, id, "Started via grid action"));
                }
                Err(e) => {
                    let msg = format!("Grid start failed: {e}");
                    log::error!("{}", format_instance_message(&app, id, &msg));
                }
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

    // Announce in the background and return immediately
    let state = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        for (id, result) in stop_fakers(&state, to_stop).await {
            match result {
                Ok(()) => {
                    log::info!("{}", format_instance_message(&app, id, "Stopped via grid action"));
                }
                Err(e) => {
                    let msg = format!("Grid stop failed: {e}");
                    log::error!("{}", format_instance_message(&app, id, &msg));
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
    delete_files: bool,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    let (succeeded, failed) = state.delete_instances(ids, delete_files).await;
    for id in &succeeded {
        log_and_emit!(&app, *id, info, "Deleted via grid action");
    }
    let failed = failed
        .into_iter()
        .map(|(id, error)| GridActionError { id, error: error.to_string() })
        .collect();
    Ok(GridActionResponse { succeeded, failed })
}

#[tauri::command]
pub async fn grid_update_config(
    ids: Vec<u32>,
    config: rustatio_core::faker::PresetSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<GridActionResponse, String> {
    let faker_config: rustatio_core::faker::FakerConfig = config.into();
    let entries: Vec<_> = {
        let fakers = state.fakers.read().await;
        ids.into_iter()
            .map(|id| {
                let mut entry = faker_config.clone();
                if let Some(instance) = fakers.get(&id) {
                    entry.workflow.clone_from(&instance.config.workflow);
                }
                (id, entry)
            })
            .collect()
    };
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
    config: rustatio_core::faker::FakerConfig,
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
    Ok(state.change_tags(&ids, &add_tags, &remove_tags).await)
}

#[tauri::command]
pub async fn grid_proxy(
    ids: Vec<u32>,
    proxy: ProxyTarget,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    Ok(state.assign_proxy(&ids, &proxy).await?)
}

#[tauri::command]
pub async fn set_instance_tags(
    instance_id: u32,
    tags: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    Ok(state.set_tags(instance_id, tags).await?)
}

#[tauri::command]
pub async fn list_summaries(
    state: State<'_, AppState>,
) -> Result<Vec<rustatio_core::grid::InstanceSummary>, String> {
    let mut summaries = {
        let fakers = state.fakers.read().await;
        fakers
            .iter()
            .map(|(id, instance)| {
                instance
                    .faker
                    .with_stats(|stats| crate::instance::build_summary(*id, instance, stats))
            })
            .collect::<Vec<_>>()
    };

    summaries.sort_by_key(|summary| summary.id.parse::<u32>().unwrap_or(0));
    Ok(summaries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::FakerInstance;
    use rustatio_core::faker::{FakerConfig, FakerState, RatioFaker};
    use rustatio_core::peer_listener::{PeerListenerService, PeerListenerStatus};
    use rustatio_core::torrent::TorrentInfo;
    use rustatio_watch::types::InstanceSource;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn app_state() -> AppState {
        crate::state::test_app_state()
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
                faker: Arc::new(RatioFakerHandle::new(id, faker)),
                torrent,
                summary,
                config,
                cumulative_uploaded: 50,
                cumulative_downloaded: 25,
                tags: vec![],
                proxy_id: None,
                created_at: 1,
                source: InstanceSource::Manual,
            },
        );
    }

    #[tokio::test]
    async fn live_config_updates_instance_and_faker() {
        let state = app_state();
        insert_instance(&state, 5, FakerConfig::default()).await;

        let updated =
            FakerConfig { upload_rate: 333.0, stop_at_ratio: Some(2.5), ..FakerConfig::default() };
        let result = state.apply_live_config(5, updated.clone()).await;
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
    async fn live_config_reports_missing_instance() {
        let state = app_state();
        let result = state.apply_live_config(9, FakerConfig::default()).await;
        assert!(
            matches!(result, Err(AppError::NotFound(9))),
            "expected missing instance error, got {result:?}"
        );
    }

    #[test]
    fn not_found_error_keeps_existing_message() {
        let error = not_found(12);
        assert_eq!(error.id, 12);
        assert_eq!(error.error, "Instance 12 not found");
    }

    async fn wait_for_port(
        status: &mut tokio::sync::watch::Receiver<PeerListenerStatus>,
        port: Option<u16>,
    ) -> bool {
        let wait = status.wait_for(|status| status.bound_port == port);
        tokio::time::timeout(std::time::Duration::from_secs(5), wait).await.is_ok_and(|r| r.is_ok())
    }

    /// Tracker that answers announces and leaves scrapes pending.
    async fn tracker() -> std::io::Result<String> {
        let tracker = TcpListener::bind("127.0.0.1:0").await?;
        let announce = format!("http://{}/announce", tracker.local_addr()?);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = tracker.accept().await {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request).await;
                if request.starts_with(b"GET /scrape") {
                    tokio::spawn(async move {
                        let _open = stream;
                        std::future::pending::<()>().await;
                    });
                    continue;
                }
                let body = "d8:completei5e10:incompletei3e8:intervali1800ee";
                let head = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length:";
                let _ = stream
                    .write_all(format!("{head} {}\r\n\r\n{body}", body.len()).as_bytes())
                    .await;
            }
        });
        Ok(announce)
    }

    #[tokio::test]
    async fn grid_start_and_stop_update_the_peer_port() -> Result<(), Box<dyn std::error::Error>> {
        let announce = tracker().await?;
        let port = TcpListener::bind("0.0.0.0:0").await?.local_addr()?.port();

        let state = app_state();
        *state.http_client.write().await =
            rustatio_core::reqwest::Client::builder().no_proxy().build()?.into();
        let info = TorrentInfo { announce, ..torrent() };
        let config = FakerConfig { port, ..FakerConfig::default() };
        let instance = state.build_instance(5, info, config, None).await?;
        let faker = Arc::clone(&instance.faker);
        state.fakers.write().await.insert(5, instance);

        let mut listener = PeerListenerService::new();
        let mut status = listener.subscribe();
        listener.start(Arc::new(crate::restore::DesktopPeerLookup {
            fakers: Arc::clone(&state.fakers),
        }));
        let listener = Arc::new(tokio::sync::Mutex::new(listener));
        state.attach_peer_listener(Arc::clone(&listener)).await;

        assert_eq!(start_fakers(&state, vec![(5, Arc::clone(&faker))]).await, [(5, Ok(()))]);
        assert_eq!(faker.stats_snapshot().state, FakerState::Running);
        assert!(wait_for_port(&mut status, Some(port)).await, "should listen after a grid start");

        assert_eq!(stop_fakers(&state, vec![(5, faker)]).await, [(5, Ok(()))]);
        assert!(wait_for_port(&mut status, None).await, "should stop listening after a grid stop");
        listener.lock().await.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn grid_stop_keeps_transfers_of_a_tick_waiting_for_the_tracker()
    -> Result<(), Box<dyn std::error::Error>> {
        let state = app_state();
        let config =
            FakerConfig { upload_rate: 1000.0, scrape_interval: 0, ..FakerConfig::default() };
        insert_instance(&state, 5, config.clone()).await;
        let info = Arc::new(TorrentInfo { announce: tracker().await?, ..torrent() });
        let client = rustatio_core::reqwest::Client::builder().no_proxy().build()?.into();
        let faker =
            Arc::new(RatioFakerHandle::new(5, RatioFaker::new(info, config, Some(client))?));
        if let Some(instance) = state.fakers.write().await.get_mut(&5) {
            instance.faker = Arc::clone(&faker);
        }

        faker.start().await?;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let tick = tokio::spawn({
            let faker = Arc::clone(&faker);
            async move { faker.update_stats_only().await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(!tick.is_finished());

        assert_eq!(stop_fakers(&state, vec![(5, Arc::clone(&faker))]).await, [(5, Ok(()))]);
        tick.abort();
        let kept = state.fakers.read().await.get(&5).map(|instance| instance.cumulative_uploaded);
        assert!(kept > Some(0));
        assert_eq!(kept, Some(faker.stats_snapshot().uploaded));
        Ok(())
    }

    #[tokio::test]
    async fn grid_config_fills_in_the_default_client_version() {
        let state = app_state();
        insert_instance(&state, 5, FakerConfig::default()).await;
        let expected = state.catalog.default_version(FakerConfig::default().client_type).await;
        assert!(expected.is_some());

        assert!(state.apply_live_config(5, FakerConfig::default()).await.is_ok());
        let version =
            state.fakers.read().await.get(&5).and_then(|i| i.config.client_version.clone());
        assert_eq!(version, expected);
    }
}
