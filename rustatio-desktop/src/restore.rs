use async_trait::async_trait;
use rustatio_core::{FakerState, PeerCatalog, PeerLookup, RatioFaker, RatioFakerHandle};
use rustatio_watch::InstanceSource;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::Emitter;
use tokio::sync::RwLock;

use crate::logging::log_and_emit;
use crate::persistence;
use crate::state::{AppState, FakerInstance};

#[derive(Clone)]
pub struct DesktopPeerLookup {
    pub fakers: Arc<RwLock<HashMap<u32, FakerInstance>>>,
}

#[async_trait]
impl PeerLookup for DesktopPeerLookup {
    async fn snapshot(&self) -> PeerCatalog {
        let guard = self.fakers.read().await;
        let mut out = PeerCatalog::new();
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

pub async fn restore_saved_instances(
    app_handle: tauri::AppHandle,
    state: AppState,
    saved_instances: HashMap<u32, persistence::PersistedInstance>,
    watch_auto_start: bool,
) {
    let mut auto_start_ids: Vec<u32> = Vec::new();

    for (id, persisted) in &saved_instances {
        let mut config = persisted.config.clone();
        config.initial_uploaded = persisted.cumulative_uploaded;
        config.initial_downloaded = persisted.cumulative_downloaded;

        let summary = Arc::new(persisted.torrent.clone());
        let torrent = Arc::new(persisted.torrent.to_info());

        match RatioFaker::new(Arc::clone(&torrent), config, Some(state.http_client().await)) {
            Ok(faker) => {
                let was_running =
                    matches!(persisted.state, FakerState::Starting | FakerState::Running);
                let source = if persisted.from_watch_folder {
                    InstanceSource::WatchFolder
                } else {
                    InstanceSource::Manual
                };

                state.fakers.write().await.insert(
                    *id,
                    FakerInstance {
                        faker: Arc::new(RatioFakerHandle::new(faker)),
                        torrent,
                        summary,
                        config: persisted.config.clone(),
                        cumulative_uploaded: persisted.cumulative_uploaded,
                        cumulative_downloaded: persisted.cumulative_downloaded,
                        tags: persisted.tags.clone(),
                        created_at: persisted.created_at,
                        source,
                    },
                );

                let _ = app_handle.emit("instance-restored", *id);

                if was_running && matches!(source, InstanceSource::WatchFolder) && watch_auto_start
                {
                    auto_start_ids.push(*id);
                }

                log_and_emit!(
                    &app_handle,
                    *id,
                    info,
                    "Restored instance: {}",
                    persisted.torrent.name
                );
            }
            Err(e) => {
                log_and_emit!(&app_handle, error, "Failed to restore instance {}: {}", id, e);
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

    for id in &auto_start_ids {
        let faker = {
            let fakers = state.fakers.read().await;
            match fakers.get(id) {
                Some(instance) => Arc::clone(&instance.faker),
                None => continue,
            }
        };

        match faker.start().await {
            Ok(()) => {
                log_and_emit!(&app_handle, *id, info, "Auto-started (was running before shutdown)");
            }
            Err(e) => {
                log_and_emit!(&app_handle, *id, error, "Auto-start failed: {}", e);
            }
        };
    }

    state.refresh_peer_listener_port().await;
}
