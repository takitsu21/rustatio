use rustatio_core::validation;
use rustatio_core::{FakerConfig, FakerStats, RatioFaker, RatioFakerHandle, TorrentInfo};
use rustatio_watch::InstanceSource;
use std::sync::Arc;
use tauri::{AppHandle, State};

use crate::logging::log_and_emit;
use crate::state::{AppState, FakerInstance};

fn validate_config(config: &FakerConfig) -> Result<(), String> {
    validation::validate_rate(config.upload_rate, "upload_rate").map_err(|e| e.to_string())?;
    validation::validate_rate(config.download_rate, "download_rate").map_err(|e| e.to_string())?;
    validation::validate_port(config.port).map_err(|e| e.to_string())?;
    validation::validate_percentage(config.completion_percent, "completion_percent")
        .map_err(|e| e.to_string())?;

    if config.randomize_rates {
        validation::validate_percentage(config.random_range_percent, "random_range_percent")
            .map_err(|e| e.to_string())?;
    }

    if config.randomize_ratio {
        validation::validate_percentage(
            config.random_ratio_range_percent,
            "random_ratio_range_percent",
        )
        .map_err(|e| e.to_string())?;
    }

    Ok(())
}

fn set_instance_label(state: &AppState, instance_id: u32, fallback: Option<&str>) {
    let label = crate::logging::resolve_instance_label(state, instance_id, fallback);
    rustatio_core::logger::set_instance_context_str(Some(&label));
}

async fn faker_handle(state: &AppState, instance_id: u32) -> Result<Arc<RatioFakerHandle>, String> {
    let fakers = state.fakers.read().await;
    let instance =
        fakers.get(&instance_id).ok_or_else(|| format!("Instance {instance_id} not found"))?;
    Ok(Arc::clone(&instance.faker))
}

struct StartSetup {
    config: FakerConfig,
    tags: Vec<String>,
    created_at: u64,
    source: InstanceSource,
}

async fn prepare_start_setup(
    state: &AppState,
    app: &AppHandle,
    instance_id: u32,
    torrent: &TorrentInfo,
    config: &FakerConfig,
) -> StartSetup {
    let mut config_with_cumulative = config.clone();
    let fakers = state.fakers.read().await;

    let (tags, created_at, source) = match fakers.get(&instance_id) {
        Some(existing) if existing.torrent.info_hash == torrent.info_hash => {
            config_with_cumulative.initial_uploaded = existing.cumulative_uploaded;
            config_with_cumulative.initial_downloaded = existing.cumulative_downloaded;
            log_and_emit!(
                app,
                instance_id,
                info,
                "Same torrent detected - continuing with cumulative stats: uploaded={} bytes, downloaded={} bytes, completion={:.1}%",
                existing.cumulative_uploaded,
                existing.cumulative_downloaded,
                config_with_cumulative.completion_percent
            );
            (existing.tags.clone(), existing.created_at, existing.source)
        }
        Some(existing) => {
            log_and_emit!(
                app,
                instance_id,
                info,
                "Different torrent detected - resetting cumulative stats (was: {}, now: {})",
                existing.torrent.name,
                torrent.name
            );
            (existing.tags.clone(), existing.created_at, InstanceSource::Manual)
        }
        None => (vec![], crate::state::now_secs(), InstanceSource::Manual),
    };

    StartSetup { config: config_with_cumulative, tags, created_at, source }
}

async fn build_and_start_faker(
    state: &AppState,
    app: &AppHandle,
    instance_id: u32,
    torrent: &Arc<TorrentInfo>,
    config: FakerConfig,
) -> Result<RatioFaker, String> {
    let mut faker =
        match RatioFaker::new(Arc::clone(torrent), config, Some(state.http_client().await)) {
            Ok(faker) => faker,
            Err(error) => {
                let error_msg = format!("Failed to create faker: {error}");
                log_and_emit!(app, instance_id, error, "{}", error_msg);
                return Err(error_msg);
            }
        };

    if let Err(error) = faker.start().await {
        let error_msg = format!("Failed to start faker: {error}");
        log_and_emit!(app, instance_id, error, "{}", error_msg);
        return Err(error_msg);
    }

    Ok(faker)
}

#[tauri::command]
pub async fn start_faker(
    instance_id: u32,
    torrent: TorrentInfo,
    config: FakerConfig,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    validate_config(&config)?;

    log_and_emit!(&app, instance_id, info, "Starting faker for torrent: {}", torrent.name);
    log_and_emit!(
        &app,
        instance_id,
        info,
        "Upload: {} KB/s, Download: {} KB/s",
        config.upload_rate,
        config.download_rate
    );

    set_instance_label(&state, instance_id, Some(&torrent.name));

    // Check if instance already exists (restarting) - preserve cumulative stats
    let setup = prepare_start_setup(&state, &app, instance_id, &torrent, &config).await;
    let cumulative_uploaded = setup.config.initial_uploaded;
    let cumulative_downloaded = setup.config.initial_downloaded;

    let torrent_arc = Arc::new(torrent.without_files());
    let summary_arc = Arc::new(torrent_arc.summary());

    // HTTP happens here — no HashMap lock held
    let faker =
        build_and_start_faker(&state, &app, instance_id, &torrent_arc, setup.config).await?;

    // Brief write lock just for the insert
    state.fakers.write().await.insert(
        instance_id,
        FakerInstance {
            faker: Arc::new(RatioFakerHandle::new(faker)),
            torrent: torrent_arc,
            summary: summary_arc,
            config,
            cumulative_uploaded,
            cumulative_downloaded,
            tags: setup.tags,
            created_at: setup.created_at,
            source: setup.source,
        },
    );

    state.refresh_peer_listener_port().await;

    log_and_emit!(&app, instance_id, info, "Faker started successfully");
    Ok(())
}

#[tauri::command]
pub async fn stop_faker(
    instance_id: u32,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    log_and_emit!(&app, instance_id, info, "Stopping faker");
    set_instance_label(&state, instance_id, None);

    // Clone the Arc under read lock, then drop the HashMap lock
    let faker = faker_handle(&state, instance_id).await?;

    // HTTP happens here (announce Stopped) — only this instance is locked
    let final_stats = faker.stats_snapshot();
    faker.stop().await.map_err(|e| {
        let error_msg = format!("Failed to stop faker: {e}");
        log_and_emit!(&app, instance_id, error, "{}", error_msg);
        error_msg
    })?;

    // Brief write lock to update cumulative stats
    {
        let mut fakers = state.fakers.write().await;
        if let Some(instance) = fakers.get_mut(&instance_id) {
            instance.cumulative_uploaded = final_stats.uploaded;
            instance.cumulative_downloaded = final_stats.downloaded;
            instance.config.completion_percent = final_stats.torrent_completion;
        }
    }

    state.refresh_peer_listener_port().await;

    log_and_emit!(
        &app,
        instance_id,
        info,
        "Faker stopped successfully - Cumulative: uploaded={} bytes, downloaded={} bytes",
        final_stats.uploaded,
        final_stats.downloaded
    );

    Ok(())
}

#[tauri::command]
pub async fn update_faker(instance_id: u32, state: State<'_, AppState>) -> Result<(), String> {
    set_instance_label(&state, instance_id, None);

    let faker = faker_handle(&state, instance_id).await?;

    faker.update().await.map_err(|e| format!("Failed to update faker: {e}"))?;

    Ok(())
}

#[tauri::command]
pub async fn update_stats_only(
    instance_id: u32,
    state: State<'_, AppState>,
) -> Result<FakerStats, String> {
    set_instance_label(&state, instance_id, None);

    let faker = faker_handle(&state, instance_id).await?;

    faker.update_stats_only().await.map_err(|e| format!("Failed to update stats: {e}"))?;

    let stats = faker.stats_snapshot();
    Ok(stats)
}

#[tauri::command]
pub async fn get_stats(instance_id: u32, state: State<'_, AppState>) -> Result<FakerStats, String> {
    let faker = faker_handle(&state, instance_id).await?;

    let stats = faker.stats_snapshot();
    Ok(stats)
}

#[tauri::command]
pub async fn scrape_tracker(
    instance_id: u32,
    state: State<'_, AppState>,
) -> Result<(i64, i64, i64), String> {
    set_instance_label(&state, instance_id, None);

    let faker = faker_handle(&state, instance_id).await?;

    let scrape = faker.scrape().await.map_err(|e| format!("Failed to scrape: {e}"))?;

    Ok((scrape.complete, scrape.incomplete, scrape.downloaded))
}

#[tauri::command]
pub async fn pause_faker(
    instance_id: u32,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    log_and_emit!(&app, instance_id, info, "Pausing faker");
    set_instance_label(&state, instance_id, None);

    let faker = faker_handle(&state, instance_id).await?;

    faker.pause().await.map_err(|e| format!("Failed to pause faker: {e}"))?;

    state.refresh_peer_listener_port().await;

    log_and_emit!(&app, instance_id, info, "Faker paused successfully");
    Ok(())
}

#[tauri::command]
pub async fn resume_faker(
    instance_id: u32,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    log_and_emit!(&app, instance_id, info, "Resuming faker");
    set_instance_label(&state, instance_id, None);

    let faker = faker_handle(&state, instance_id).await?;

    faker.resume().await.map_err(|e| format!("Failed to resume faker: {e}"))?;

    state.refresh_peer_listener_port().await;

    log_and_emit!(&app, instance_id, info, "Faker resumed successfully");
    Ok(())
}

#[tauri::command]
pub async fn recover_tracker_faker(
    instance_id: u32,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<FakerStats, String> {
    log_and_emit!(&app, instance_id, info, "Retrying tracker after temporary failure");
    set_instance_label(&state, instance_id, None);

    let faker = faker_handle(&state, instance_id).await?;

    let stats =
        faker.recover_tracker().await.map_err(|e| format!("Failed to retry tracker: {e}"))?;

    state.refresh_peer_listener_port().await;

    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustatio_core::{AppConfig, CatalogService, PeerListenerStatus};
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

    #[test]
    fn validate_config_matches_existing_error_messages() {
        assert!(validate_config(&FakerConfig::default()).is_ok());

        let rate = FakerConfig { upload_rate: -1.0, ..FakerConfig::default() };
        assert!(matches!(
            validate_config(&rate),
            Err(message) if message.contains("upload_rate must be between")
        ));

        let port = FakerConfig { port: 80, ..FakerConfig::default() };
        assert!(matches!(
            validate_config(&port),
            Err(message) if message == "Invalid port number: 80. Must be between 1024 and 65535"
        ));

        let completion = FakerConfig { completion_percent: 101.0, ..FakerConfig::default() };
        assert!(matches!(
            validate_config(&completion),
            Err(message) if message.contains("completion_percent must be between")
        ));

        let random_rates = FakerConfig {
            randomize_rates: true,
            random_range_percent: 200.0,
            ..FakerConfig::default()
        };
        assert!(matches!(
            validate_config(&random_rates),
            Err(message) if message.contains("random_range_percent must be between")
        ));

        let random_ratio = FakerConfig {
            randomize_ratio: true,
            random_ratio_range_percent: -5.0,
            ..FakerConfig::default()
        };
        assert!(matches!(
            validate_config(&random_ratio),
            Err(message) if message.contains("random_ratio_range_percent must be between")
        ));
    }

    #[tokio::test]
    async fn faker_handle_reports_missing_instance() {
        let state = app_state();
        let result = faker_handle(&state, 7).await;
        assert!(matches!(result, Err(ref message) if message == "Instance 7 not found"));
    }

    #[test]
    fn instance_label_falls_back_to_name_hint_then_id() {
        let state = app_state();
        assert_eq!(crate::logging::resolve_instance_label(&state, 7, Some("torrent")), "torrent");
        assert_eq!(crate::logging::resolve_instance_label(&state, 7, None), "7");
    }
}
