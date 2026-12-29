//! Settings shared by every instance: defaults, presets, workflows, watch folder and proxy.

use super::error::ServiceError;
use super::instance::FakerInstance;
use super::persistence::{CustomPreset, DefaultPreset, PersistedState, WatchSettings};
use super::state::AppState;
use rustatio_core::faker::FakerConfig;
use rustatio_core::proxy;
use rustatio_core::proxy::{ProxySettings, TrackerHttpClient};
use rustatio_core::proxy_pool::{ProxyPool, ProxyRoutes, ProxyTarget};
use rustatio_core::workflow::Library;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};

#[derive(Default)]
pub struct Settings {
    default_config: RwLock<Option<FakerConfig>>,
    default_preset: RwLock<Option<DefaultPreset>>,
    watch: RwLock<Option<WatchSettings>>,
    custom_presets: RwLock<Vec<CustomPreset>>,
    pub workflows: RwLock<Library>,
    proxy: RwLock<Option<ProxySettings>>,
    proxies: RwLock<ProxyRoutes>,
    /// Held while proxies or their assignments change, so that changes apply one by one.
    proxy_changes: Mutex<()>,
}

impl Settings {
    /// Saved state holding the current settings and no instances.
    pub async fn snapshot(&self) -> PersistedState {
        // One statement per field, so each lock is released before taking the next.
        let default_config = self.default_config.read().await.clone();
        let default_preset = self.default_preset.read().await.clone();
        let watch_settings = self.watch.read().await.clone();
        let proxy_settings = self.proxy.read().await.clone();
        let proxy_pool = self.proxies.read().await.pool().clone();
        let custom_presets = self.custom_presets.read().await.clone();
        let workflows = self.workflows.read().await.clone();

        PersistedState {
            default_config,
            default_preset,
            watch_settings,
            proxy_settings,
            proxy_pool,
            custom_presets,
            workflows,
            ..PersistedState::new()
        }
    }
}

impl AppState {
    pub(super) async fn restore_settings(&self, saved: &PersistedState) {
        if let Some(config) = saved.default_config.clone() {
            *self.settings.default_config.write().await = Some(config);
            tracing::info!("Restored default config from saved state");
        }

        if let Some(preset) = saved.default_preset.clone() {
            *self.settings.default_preset.write().await = Some(preset);
        }

        if let Some(settings) = saved.watch_settings.clone() {
            *self.settings.watch.write().await = Some(settings);
            tracing::info!("Restored watch settings from saved state");
        }

        if let Some(settings) = saved.proxy_settings.clone() {
            let configured = settings.is_configured().then_some(&settings);
            match proxy::build_client(configured) {
                Ok(client) => {
                    *self.http_client.write().await = client;
                    *self.settings.proxy.write().await = Some(settings);
                    tracing::info!("Restored proxy settings from saved state");
                }
                Err(err) => {
                    tracing::warn!("Ignoring invalid saved proxy settings: {err}");
                }
            }
        }

        *self.settings.proxies.write().await = ProxyRoutes::restore(saved.proxy_pool.clone());
        *self.settings.workflows.write().await = saved.workflows.clone();
        if !saved.custom_presets.is_empty() {
            *self.settings.custom_presets.write().await = saved.custom_presets.clone();
            tracing::info!(
                "Restored {} custom preset(s) from saved state",
                saved.custom_presets.len()
            );
        }
    }

    /// Shared HTTP client used for tracker traffic (proxy-aware).
    pub async fn http_client(&self) -> TrackerHttpClient {
        self.http_client.read().await.clone()
    }

    /// Current proxy settings (defaults to disabled when unset).
    pub async fn proxy_settings(&self) -> ProxySettings {
        self.settings.proxy.read().await.clone().unwrap_or_default()
    }

    /// Validate, persist and apply new proxy settings to the shared client and
    /// all running instances.
    pub async fn set_proxy_settings(&self, settings: ProxySettings) -> Result<(), ServiceError> {
        let _change = self.settings.proxy_changes.lock().await;
        settings.validate().map_err(ServiceError::Invalid)?;

        let configured = settings.is_configured().then_some(&settings);
        let client = proxy::build_client(configured).map_err(ServiceError::Invalid)?;

        // Persist first: if saving fails nothing is applied and the previous
        // settings stay active.
        let previous = self.settings.proxy.write().await.replace(settings);
        if let Err(err) = self.save_state().await {
            *self.settings.proxy.write().await = previous;
            return Err(err);
        }

        *self.http_client.write().await = client;
        self.refresh_clients(|_, instance| instance.proxy_id.is_none()).await;

        Ok(())
    }

    /// Proxy for a new torrent, or `None` for the default one.
    pub(super) async fn pick_proxy(
        &self,
        instances: &HashMap<String, FakerInstance>,
    ) -> Option<String> {
        let used = instances.values().map(|instance| instance.proxy_id.as_deref());
        self.settings.proxies.read().await.pick_new(used)
    }

    /// Client for a torrent: its own proxy, or the default one.
    pub async fn client_for(
        &self,
        proxy_id: Option<&str>,
    ) -> Result<TrackerHttpClient, ServiceError> {
        match proxy_id {
            Some(id) => {
                self.settings.proxies.read().await.client(id).map_err(ServiceError::Invalid)
            }
            None => Ok(self.http_client().await),
        }
    }

    pub async fn proxy_pool(&self) -> ProxyPool {
        self.settings.proxies.read().await.pool().clone()
    }

    /// Validate, persist and apply the extra proxies, then reconnect the torrents using them.
    pub async fn set_proxy_pool(&self, pool: ProxyPool) -> Result<(), ServiceError> {
        let _change = self.settings.proxy_changes.lock().await;
        let routes = ProxyRoutes::new(pool).map_err(ServiceError::Invalid)?;
        {
            let instances = self.instances.read().await;
            let used = instances.values().map(|instance| instance.proxy_id.as_deref());
            let current = self.settings.proxies.read().await;
            current.pool().check_removals(routes.pool(), used).map_err(ServiceError::Invalid)?;
        }

        let previous = std::mem::replace(&mut *self.settings.proxies.write().await, routes);
        if let Err(err) = self.save_state().await {
            *self.settings.proxies.write().await = previous;
            return Err(err);
        }

        self.refresh_clients(|_, instance| instance.proxy_id.is_some()).await;
        Ok(())
    }

    /// Give the selected torrents a proxy. Running ones use it from their next request.
    /// Returns how many were found.
    pub async fn assign_proxy(
        &self,
        ids: &[String],
        target: &ProxyTarget,
    ) -> Result<usize, ServiceError> {
        let _change = self.settings.proxy_changes.lock().await;
        let selected: HashSet<&String> = ids.iter().collect();
        let updated = {
            let mut instances = self.instances.write().await;
            let routes = self.settings.proxies.read().await;
            routes.check(target).map_err(ServiceError::Invalid)?;

            // Clear the selection first, so that spreading it again starts even.
            for id in &selected {
                if let Some(instance) = instances.get_mut(*id) {
                    instance.proxy_id = None;
                }
            }
            let mut updated = 0;
            for id in &selected {
                let used = instances.values().map(|instance| instance.proxy_id.as_deref());
                let proxy_id = routes.resolve(target, used);
                if let Some(instance) = instances.get_mut(*id) {
                    instance.proxy_id = proxy_id;
                    updated += 1;
                }
            }
            drop(routes);
            updated
        };

        self.refresh_clients(|id, _| selected.contains(id)).await;
        if updated > 0 {
            if let Err(e) = self.save_state().await {
                tracing::warn!("Failed to save state after assigning a proxy: {}", e);
            }
            self.emit_instance_summaries(ids).await;
        }
        Ok(updated)
    }

    /// Give matching instances the client of their current proxy.
    async fn refresh_clients(
        &self,
        matches: impl Fn(&String, &FakerInstance) -> bool + Send + Sync,
    ) {
        let targets: Vec<_> = self
            .instances
            .read()
            .await
            .iter()
            .filter(|(id, instance)| matches(id, instance))
            .map(|(_, instance)| (Arc::clone(&instance.faker), instance.proxy_id.clone()))
            .collect();

        for (faker, proxy_id) in targets {
            let applied = match self.client_for(proxy_id.as_deref()).await {
                Ok(client) => {
                    faker.set_http_client(Some(client)).await.map_err(|err| err.to_string())
                }
                Err(err) => Err(err.to_string()),
            };
            if let Err(err) = applied {
                tracing::warn!("Failed to apply proxy settings to an instance: {err}");
            }
        }
    }

    pub async fn get_default_config(&self) -> Option<FakerConfig> {
        self.settings.default_config.read().await.clone()
    }

    pub async fn get_default_preset(&self) -> Option<DefaultPreset> {
        self.settings.default_preset.read().await.clone()
    }

    pub async fn get_effective_default_config(&self) -> FakerConfig {
        let mut config = self.get_default_config().await.unwrap_or_else(|| FakerConfig {
            vpn_port_sync: self.vpn_port_sync_enabled(),
            ..FakerConfig::default()
        });
        self.apply_forwarded_port_to_config(&mut config);
        self.resolve_client_version(&mut config).await;
        config
    }

    pub async fn set_default_config(
        &self,
        config: Option<FakerConfig>,
    ) -> Result<(), ServiceError> {
        *self.settings.default_config.write().await = config.clone();
        *self.settings.default_preset.write().await = None;
        self.save_state().await
    }

    pub async fn set_default_preset(
        &self,
        preset: Option<DefaultPreset>,
    ) -> Result<(), ServiceError> {
        *self.settings.default_preset.write().await = preset.clone();
        *self.settings.default_config.write().await =
            preset.clone().map(|value| value.settings.into());
        self.save_state().await
    }

    pub async fn get_watch_settings_optional(&self) -> Option<WatchSettings> {
        self.settings.watch.read().await.clone()
    }

    pub async fn save_workflows(&self, library: Library) -> Result<(), ServiceError> {
        let revision = library.revision.wrapping_add(1);
        let previous = self
            .settings
            .workflows
            .write()
            .await
            .replace(library)
            .map_err(ServiceError::Invalid)?;
        if let Err(error) = self.save_state().await {
            let mut current = self.settings.workflows.write().await;
            if current.revision == revision {
                *current = previous;
            }
            return Err(error);
        }
        Ok(())
    }

    pub async fn list_custom_presets(&self) -> Vec<CustomPreset> {
        self.settings.custom_presets.read().await.clone()
    }

    pub async fn upsert_custom_preset(&self, preset: CustomPreset) -> Result<(), ServiceError> {
        let mut presets = self.settings.custom_presets.write().await;

        if let Some(existing) = presets.iter_mut().find(|item| item.id == preset.id) {
            *existing = preset;
        } else {
            presets.push(preset);
        }

        drop(presets);
        self.save_state().await
    }

    pub async fn delete_custom_preset(&self, id: &str) -> Result<(), ServiceError> {
        let mut presets = self.settings.custom_presets.write().await;
        let original_len = presets.len();
        presets.retain(|preset| preset.id != id);
        let changed = presets.len() != original_len;
        drop(presets);

        if changed {
            self.save_state().await?;
        }

        Ok(())
    }

    pub async fn set_watch_settings(&self, settings: WatchSettings) -> Result<(), ServiceError> {
        *self.settings.watch.write().await = Some(settings.clone());
        self.save_state().await
    }
}
