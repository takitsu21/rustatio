use rustatio_core::faker::{FakerConfig, FakerStats, RatioFaker, RatioFakerHandle};
use rustatio_core::logger::{InstanceContext, in_instance_context, with_instance_context};
use rustatio_core::torrent::TorrentInfo;
use rustatio_core::validation;
use rustatio_watch::types::InstanceSource;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, State};

use crate::instance::FakerInstance;
use crate::logging::log_and_emit;
use crate::state::AppState;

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

struct StartSetup {
    config: FakerConfig,
    tags: Vec<String>,
    created_at: u64,
    source: InstanceSource,
    seed_time: Duration,
    proxy_id: Option<String>,
}

async fn prepare_start_setup(
    state: &AppState,
    app: &AppHandle,
    instance_id: u32,
    torrent: &TorrentInfo,
    config: &FakerConfig,
) -> StartSetup {
    let mut config_with_cumulative = config.clone();
    let proxy_id = state.proxy_for_start(instance_id).await;
    let fakers = state.fakers.read().await;

    let mut seed_time = Duration::ZERO;
    let (tags, created_at, source) = match fakers.get(&instance_id) {
        Some(existing) if existing.torrent.info_hash == torrent.info_hash => {
            seed_time = existing.faker.with_stats(|stats| stats.total_seed_time);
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

    StartSetup { config: config_with_cumulative, tags, created_at, source, seed_time, proxy_id }
}

async fn build_and_start_faker(
    state: &AppState,
    app: &AppHandle,
    instance_id: u32,
    torrent: &Arc<TorrentInfo>,
    setup: &StartSetup,
) -> Result<RatioFaker, String> {
    let http_client = state.client_for(setup.proxy_id.as_deref()).await?;
    let context = Arc::new(InstanceContext::new(instance_id, &torrent.name));
    let built = with_instance_context(&context, || {
        RatioFaker::new(Arc::clone(torrent), setup.config.clone(), Some(http_client))
    });
    let mut faker = match built {
        Ok(faker) => faker.with_seed_time(setup.seed_time),
        Err(error) => {
            let error_msg = format!("Failed to create faker: {error}");
            log_and_emit!(app, instance_id, error, "{}", error_msg);
            return Err(error_msg);
        }
    };

    if let Err(error) = in_instance_context(&context, faker.start()).await {
        let error_msg = format!("Failed to start faker: {error}");
        log_and_emit!(app, instance_id, error, "{}", error_msg);
        return Err(error_msg);
    }

    Ok(faker)
}

/// The first announce can take seconds. Re-read both the assignment and the
/// client (credentials may have changed) before publishing the running faker.
async fn install_started(
    state: &AppState,
    id: u32,
    mut started: FakerInstance,
) -> Result<(), String> {
    let _change = state.settings.proxy_changes.lock().await;
    if let Some(current) = state.fakers.read().await.get(&id) {
        started.proxy_id.clone_from(&current.proxy_id);
    }
    let client = state.client_for(started.proxy_id.as_deref()).await?;
    started.faker.set_http_client(client).await;
    state.fakers.write().await.insert(id, started);
    Ok(())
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

    // Check if instance already exists (restarting) - preserve cumulative stats
    let setup = prepare_start_setup(&state, &app, instance_id, &torrent, &config).await;
    let cumulative_uploaded = setup.config.initial_uploaded;
    let cumulative_downloaded = setup.config.initial_downloaded;

    let torrent_arc = Arc::new(torrent.without_files());
    let summary_arc = Arc::new(torrent_arc.summary());

    // HTTP happens here — no HashMap lock held
    let faker = build_and_start_faker(&state, &app, instance_id, &torrent_arc, &setup).await?;

    install_started(
        &state,
        instance_id,
        FakerInstance {
            faker: Arc::new(RatioFakerHandle::new(instance_id, faker)),
            torrent: torrent_arc,
            summary: summary_arc,
            config,
            cumulative_uploaded,
            cumulative_downloaded,
            tags: setup.tags,
            created_at: setup.created_at,
            source: setup.source,
            proxy_id: setup.proxy_id,
        },
    )
    .await?;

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
    // Clone the Arc under read lock, then drop the HashMap lock
    let faker = state.faker(instance_id).await?;

    // HTTP happens here (announce Stopped) — only this instance is locked
    faker.stop().await.map_err(|e| {
        let error_msg = format!("Failed to stop faker: {e}");
        log_and_emit!(&app, instance_id, error, "{}", error_msg);
        error_msg
    })?;
    // Read the totals once stopped: only then do they include a pending tick.
    let final_stats = faker.stats_snapshot();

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
    let faker = state.faker(instance_id).await?;

    faker.update().await.map_err(|e| format!("Failed to update faker: {e}"))?;

    Ok(())
}

#[tauri::command]
pub async fn update_stats_only(
    instance_id: u32,
    state: State<'_, AppState>,
) -> Result<FakerStats, String> {
    let faker = state.faker(instance_id).await?;

    faker.update_stats_only().await.map_err(|e| format!("Failed to update stats: {e}"))?;

    let stats = faker.stats_snapshot();
    Ok(stats)
}

#[tauri::command]
pub async fn get_stats(instance_id: u32, state: State<'_, AppState>) -> Result<FakerStats, String> {
    let faker = state.faker(instance_id).await?;

    let stats = faker.stats_snapshot();
    Ok(stats)
}

#[tauri::command]
pub async fn scrape_tracker(
    instance_id: u32,
    state: State<'_, AppState>,
) -> Result<(i64, i64, i64), String> {
    let faker = state.faker(instance_id).await?;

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
    let faker = state.faker(instance_id).await?;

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
    let faker = state.faker(instance_id).await?;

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
    let faker = state.faker(instance_id).await?;

    let stats =
        faker.recover_tracker().await.map_err(|e| format!("Failed to retry tracker: {e}"))?;

    state.refresh_peer_listener_port().await;

    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_state() -> AppState {
        crate::state::test_app_state()
    }

    #[tokio::test]
    async fn proxy_assigned_during_first_announce_handles_the_next_request()
    -> Result<(), Box<dyn std::error::Error>> {
        use rustatio_core::proxy_pool::{NamedProxy, ProxyPool, ProxyTarget};

        let _file = crate::state::StateFile::new().await?;
        let state = app_state();
        state
            .set_proxy_pool(ProxyPool {
                proxies: vec![NamedProxy {
                    id: "local".into(),
                    name: "local".into(),
                    url: "http://proxy.test:8080".into(),
                    ..NamedProxy::default()
                }],
                ..ProxyPool::default()
            })
            .await?;
        let torrent = rustatio_core::torrent::TorrentSummary {
            announce: "http://tracker.test/announce".into(),
            name: "test".into(),
            total_size: 100,
            ..Default::default()
        }
        .to_info();
        let build = || state.build_instance(7, torrent.clone(), FakerConfig::default(), None);
        let existing = build().await?;
        state.fakers.write().await.insert(7, existing);
        let starting = build().await?;

        // The first announce is still pending here
        state.assign_proxy(&[7], &ProxyTarget::Proxy("local".into())).await?;
        install_started(&state, 7, starting).await?;
        assert_eq!(state.proxy_for_start(7).await.as_deref(), Some("local"));
        assert!(state.faker(7).await?.uses_proxy().await, "it would bypass the proxy");
        Ok(())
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
        let result = state.faker(7).await;
        assert!(matches!(result, Err(crate::error::AppError::NotFound(7))));
    }

    #[test]
    fn instance_label_falls_back_to_id() {
        let state = app_state();
        assert_eq!(crate::logging::resolve_instance_label(&state, 7), "7");
    }
}
