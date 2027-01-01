use async_trait::async_trait;
use rustatio_core::logger::{InstanceContext, with_instance_context};
use rustatio_watch::types::InstanceSource;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::Emitter;
use tokio::sync::RwLock;

use crate::instance::FakerInstance;
use crate::logging::log_and_emit;
use crate::persistence;
use crate::state::AppState;

#[derive(Clone)]
pub struct DesktopPeerLookup {
    pub fakers: Arc<RwLock<HashMap<u32, FakerInstance>>>,
}

#[async_trait]
impl rustatio_core::peer_listener::PeerLookup for DesktopPeerLookup {
    async fn snapshot(&self) -> rustatio_core::peer_listener::PeerCatalog {
        let guard = self.fakers.read().await;
        let mut out = rustatio_core::peer_listener::PeerCatalog::new();
        for instance in guard.values() {
            out.entry(instance.torrent.info_hash)
                .and_modify(|entry| {
                    *entry = Err("duplicate active instances for info_hash".to_string());
                })
                .or_insert_with(|| Ok(Arc::clone(&instance.faker)));
        }
        out
    }
}

/// Synchronous save for the exit handler (tokio runtime may be winding down)
pub fn save_state_sync(state: &AppState) {
    let _saving = state.save_lock.blocking_lock();
    let persisted = state.build_persisted_state_blocking();
    let result = persistence::save_state(&persisted);

    match result {
        Ok(()) => log::info!("Final state saved successfully"),
        Err(e) => log::error!("Exit save failed: {e}"),
    }
}

pub fn save_state_blocking(state: AppState) {
    let rt = tokio::runtime::Handle::current();
    let result = rt.block_on(async move { state.save_state().await });
    if let Err(e) = result {
        log::error!("Periodic save failed: {e}");
    }
}

fn restored_config(
    persisted: &persistence::PersistedInstance,
) -> rustatio_core::faker::FakerConfig {
    let mut config = persisted.config.clone();
    config.initial_uploaded = persisted.cumulative_uploaded;
    config.initial_downloaded = persisted.cumulative_downloaded;
    config
}

const fn restored_source(persisted: &persistence::PersistedInstance) -> InstanceSource {
    if persisted.from_watch_folder { InstanceSource::WatchFolder } else { InstanceSource::Manual }
}

const fn restored_state(
    state: rustatio_core::faker::FakerState,
) -> rustatio_core::faker::FakerState {
    match state {
        rustatio_core::faker::FakerState::Starting
        | rustatio_core::faker::FakerState::Running
        | rustatio_core::faker::FakerState::Stopping => rustatio_core::faker::FakerState::Stopped,
        other => other,
    }
}

const fn restored_stats(
    stats: rustatio_core::faker::FakerStats,
    persisted: &persistence::PersistedInstance,
) -> rustatio_core::faker::FakerStats {
    let mut stats = stats;
    stats.state = restored_state(persisted.state);
    stats.total_seed_time = std::time::Duration::from_secs(persisted.seed_time_secs);
    stats
}

const fn should_auto_start(
    persisted: &persistence::PersistedInstance,
    source: InstanceSource,
    watch_auto_start: bool,
) -> bool {
    let was_running = matches!(
        persisted.state,
        rustatio_core::faker::FakerState::Starting | rustatio_core::faker::FakerState::Running
    );
    was_running && matches!(source, InstanceSource::WatchFolder) && watch_auto_start
}

fn restored_instance(
    persisted: &persistence::PersistedInstance,
    torrent: Arc<rustatio_core::torrent::TorrentInfo>,
    summary: Arc<rustatio_core::torrent::TorrentSummary>,
    faker: Arc<rustatio_core::faker::RatioFakerHandle>,
) -> FakerInstance {
    FakerInstance {
        faker,
        torrent,
        summary,
        config: persisted.config.clone(),
        cumulative_uploaded: persisted.cumulative_uploaded,
        cumulative_downloaded: persisted.cumulative_downloaded,
        tags: persisted.tags.clone(),
        created_at: persisted.created_at,
        source: restored_source(persisted),
        proxy_id: persisted.proxy_id.clone(),
    }
}

async fn restore_instance(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    id: u32,
    persisted: &persistence::PersistedInstance,
    watch_auto_start: bool,
) -> bool {
    let summary = Arc::new(persisted.torrent.clone());
    let torrent = Arc::new(persisted.torrent.to_info());
    let config = restored_config(persisted);

    let http_client = match state.client_for(persisted.proxy_id.as_deref()).await {
        Ok(client) => client,
        Err(error) => {
            log_and_emit!(app_handle, error, "Failed to restore instance {}: {}", id, error);
            return false;
        }
    };
    let context = Arc::new(InstanceContext::new(id, &torrent.name));
    let built = with_instance_context(&context, || {
        rustatio_core::faker::RatioFaker::new(Arc::clone(&torrent), config, Some(http_client))
    });
    let faker = match built {
        Ok(faker) => faker,
        Err(error) => {
            log_and_emit!(app_handle, error, "Failed to restore instance {}: {}", id, error);
            return false;
        }
    };

    let handle = Arc::new(rustatio_core::faker::RatioFakerHandle::new(id, faker));
    let stats = restored_stats(handle.stats_snapshot(), persisted);
    handle.restore_snapshot(stats).await;

    let instance = restored_instance(persisted, torrent, summary, handle);
    state.fakers.write().await.insert(id, instance);

    let _ = app_handle.emit("instance-restored", id);
    log_and_emit!(app_handle, id, info, "Restored instance: {}", persisted.torrent.name);

    should_auto_start(persisted, restored_source(persisted), watch_auto_start)
}

async fn auto_start_instances(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    auto_start_ids: &[u32],
) {
    for id in auto_start_ids {
        let faker = {
            let fakers = state.fakers.read().await;
            match fakers.get(id) {
                Some(instance) => Arc::clone(&instance.faker),
                None => continue,
            }
        };

        match faker.start().await {
            Ok(()) => {
                log_and_emit!(app_handle, *id, info, "Auto-started (was running before shutdown)");
            }
            Err(error) => {
                log_and_emit!(app_handle, *id, error, "Auto-start failed: {}", error);
            }
        }
    }
}

pub async fn restore_saved_instances(
    app_handle: tauri::AppHandle,
    state: AppState,
    saved_instances: HashMap<u32, persistence::PersistedInstance>,
    watch_auto_start: bool,
) {
    let mut auto_start_ids: Vec<u32> = Vec::new();

    {
        // The window is already usable. A proxy change made before every torrent is listed could
        // remove a proxy still in use, or miss a torrent.
        let _change = state.settings.proxy_changes.lock().await;
        for (id, persisted) in &saved_instances {
            if restore_instance(&app_handle, &state, *id, persisted, watch_auto_start).await {
                auto_start_ids.push(*id);
            }
        }
    }

    if !saved_instances.is_empty() {
        log_and_emit!(
            &app_handle,
            info,
            "Restored {} instance(s), {} to auto-start",
            saved_instances.len(),
            auto_start_ids.len()
        );
    }

    auto_start_instances(&app_handle, &state, &auto_start_ids).await;
    state.refresh_peer_listener_port().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustatio_core::faker::{FakerConfig, FakerState, RatioFaker};
    use rustatio_core::torrent::TorrentSummary;

    fn persisted(state: FakerState, from_watch_folder: bool) -> persistence::PersistedInstance {
        persistence::PersistedInstance {
            id: 3,
            torrent: TorrentSummary::default(),
            config: FakerConfig { upload_rate: 42.0, port: 51413, ..FakerConfig::default() },
            cumulative_uploaded: 1200,
            cumulative_downloaded: 300,
            seed_time_secs: 7200,
            state,
            created_at: 11,
            updated_at: 12,
            tags: vec!["tag".to_string()],
            from_watch_folder,
            proxy_id: None,
        }
    }

    #[test]
    fn restored_config_seeds_cumulative_counters() {
        let saved = persisted(FakerState::Stopped, false);
        let config = restored_config(&saved);
        assert_eq!(config.initial_uploaded, 1200);
        assert_eq!(config.initial_downloaded, 300);
        assert_eq!(config.upload_rate, 42.0);
        assert_eq!(config.port, 51413);
    }

    #[test]
    fn restored_source_uses_watch_folder_flag() {
        assert!(matches!(
            restored_source(&persisted(FakerState::Stopped, true)),
            InstanceSource::WatchFolder
        ));
        assert!(matches!(
            restored_source(&persisted(FakerState::Stopped, false)),
            InstanceSource::Manual
        ));
    }

    #[test]
    fn restored_state_maps_transient_states_to_stopped() {
        assert!(matches!(restored_state(FakerState::Starting), FakerState::Stopped));
        assert!(matches!(restored_state(FakerState::Running), FakerState::Stopped));
        assert!(matches!(restored_state(FakerState::Stopping), FakerState::Stopped));
        assert!(matches!(restored_state(FakerState::Paused), FakerState::Paused));
        assert!(matches!(restored_state(FakerState::Stopped), FakerState::Stopped));
    }

    #[test]
    fn restored_stats_preserves_cumulative_counters_and_restores_state() {
        let saved = persisted(FakerState::Paused, true);
        let config = restored_config(&saved);
        let stats = RatioFaker::stats_from_config(&config);
        let stats = restored_stats(stats, &saved);
        assert!(matches!(stats.state, FakerState::Paused));
        assert_eq!(stats.uploaded, 1200);
        assert_eq!(stats.downloaded, 300);
        assert_eq!(stats.total_seed_time.as_secs(), 7200);
    }

    #[test]
    fn auto_start_only_applies_to_previously_running_watch_instances() {
        let running_watch = persisted(FakerState::Running, true);
        let source = restored_source(&running_watch);
        assert!(should_auto_start(&running_watch, source, true));
        assert!(!should_auto_start(&running_watch, source, false));

        let paused_watch = persisted(FakerState::Paused, true);
        let source = restored_source(&paused_watch);
        assert!(!should_auto_start(&paused_watch, source, true));

        let running_manual = persisted(FakerState::Running, false);
        let source = restored_source(&running_manual);
        assert!(!should_auto_start(&running_manual, source, true));
    }
}
