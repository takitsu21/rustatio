//! Settings shared by every instance: defaults, presets, workflows, watch folder, proxy and MCP.

use crate::error::AppError;
use crate::instance::FakerInstance;
use crate::persistence::{CustomPreset, DefaultPreset, McpSettings, PersistedState, WatchSettings};
use crate::state::AppState;
use rustatio_core::faker::FakerConfig;
use rustatio_core::proxy;
use rustatio_core::proxy::{ProxySettings, TrackerHttpClient};
use rustatio_core::proxy_pool::{ProxyPool, ProxyRoutes, ProxyTarget};
use rustatio_core::workflow::Library;
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};

#[derive(Clone, Default)]
pub struct Settings {
    pub default_config: Arc<RwLock<Option<FakerConfig>>>,
    pub default_preset: Arc<RwLock<Option<DefaultPreset>>>,
    pub custom_presets: Arc<RwLock<Vec<CustomPreset>>>,
    pub workflows: Arc<RwLock<Library>>,
    pub watch: Arc<RwLock<Option<WatchSettings>>>,
    pub proxy: Arc<RwLock<Option<ProxySettings>>>,
    pub proxies: Arc<RwLock<ProxyRoutes>>,
    /// Held while proxies or their assignments change, so that changes apply one by one.
    pub proxy_changes: Arc<Mutex<()>>,
    pub mcp: Arc<RwLock<McpSettings>>,
}

impl Settings {
    pub fn from_saved(saved: &PersistedState) -> Self {
        Self {
            default_config: Arc::new(RwLock::new(saved.default_config.clone())),
            default_preset: Arc::new(RwLock::new(saved.default_preset.clone())),
            custom_presets: Arc::new(RwLock::new(saved.custom_presets.clone())),
            workflows: Arc::new(RwLock::new(saved.workflows.clone())),
            watch: Arc::new(RwLock::new(saved.watch_settings.clone())),
            proxy: Arc::new(RwLock::new(saved.proxy_settings.clone())),
            proxies: Arc::new(RwLock::new(ProxyRoutes::restore(saved.proxy_pool.clone()))),
            proxy_changes: Arc::default(),
            mcp: Arc::new(RwLock::new(saved.mcp.clone())),
        }
    }

    /// Saved state holding the current settings and no instances.
    pub async fn snapshot(&self) -> PersistedState {
        let default_config = self.default_config.read().await.clone();
        let default_preset = self.default_preset.read().await.clone();
        let custom_presets = self.custom_presets.read().await.clone();
        let workflows = self.workflows.read().await.clone();
        let watch_settings = self.watch.read().await.clone();
        let proxy_settings = self.proxy.read().await.clone();
        let proxy_pool = self.proxies.read().await.pool().clone();
        let mcp = self.mcp.read().await.clone();

        PersistedState {
            default_config,
            default_preset,
            custom_presets,
            workflows,
            watch_settings,
            proxy_settings,
            proxy_pool,
            mcp,
            ..PersistedState::new()
        }
    }

    pub fn snapshot_blocking(&self) -> PersistedState {
        let default_config = self.default_config.blocking_read().clone();
        let default_preset = self.default_preset.blocking_read().clone();
        let custom_presets = self.custom_presets.blocking_read().clone();
        let workflows = self.workflows.blocking_read().clone();
        let watch_settings = self.watch.blocking_read().clone();
        let proxy_settings = self.proxy.blocking_read().clone();
        let proxy_pool = self.proxies.blocking_read().pool().clone();
        let mcp = self.mcp.blocking_read().clone();

        PersistedState {
            default_config,
            default_preset,
            custom_presets,
            workflows,
            watch_settings,
            proxy_settings,
            proxy_pool,
            mcp,
            ..PersistedState::new()
        }
    }
}

impl AppState {
    /// Shared HTTP client used for tracker traffic (proxy-aware).
    pub async fn http_client(&self) -> TrackerHttpClient {
        self.http_client.read().await.clone()
    }

    /// Current proxy settings (defaults to disabled when unset).
    pub async fn proxy_settings(&self) -> ProxySettings {
        self.settings.proxy.read().await.clone().unwrap_or_default()
    }

    pub async fn save_workflows(&self, library: Library) -> Result<(), AppError> {
        let revision = library.revision.wrapping_add(1);
        let previous =
            self.settings.workflows.write().await.replace(library).map_err(AppError::Invalid)?;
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

    pub async fn upsert_custom_preset(&self, preset: CustomPreset) -> Result<(), AppError> {
        let previous = self.settings.custom_presets.read().await.clone();
        {
            let mut presets = self.settings.custom_presets.write().await;
            if let Some(existing) = presets.iter_mut().find(|item| item.id == preset.id) {
                *existing = preset;
            } else {
                presets.push(preset);
            }
        }

        if let Err(error) = self.save_state().await {
            *self.settings.custom_presets.write().await = previous;
            return Err(error);
        }
        Ok(())
    }

    pub async fn delete_custom_preset(&self, id: &str) -> Result<(), AppError> {
        let previous = self.settings.custom_presets.read().await.clone();
        self.settings.custom_presets.write().await.retain(|preset| preset.id != id);

        if let Err(error) = self.save_state().await {
            *self.settings.custom_presets.write().await = previous;
            return Err(error);
        }
        Ok(())
    }

    pub async fn get_default_preset(&self) -> Option<DefaultPreset> {
        self.settings.default_preset.read().await.clone()
    }

    pub async fn set_default_preset(&self, preset: Option<DefaultPreset>) -> Result<(), AppError> {
        let previous_preset = self.settings.default_preset.read().await.clone();
        let previous_config = self.settings.default_config.read().await.clone();
        *self.settings.default_config.write().await =
            preset.as_ref().map(|value| value.settings.clone().into());
        *self.settings.default_preset.write().await = preset;

        if let Err(error) = self.save_state().await {
            *self.settings.default_preset.write().await = previous_preset;
            *self.settings.default_config.write().await = previous_config;
            return Err(error);
        }
        Ok(())
    }

    /// Validate, persist and apply new proxy settings to the shared client and
    /// all instances.
    pub async fn set_proxy_settings(&self, settings: ProxySettings) -> Result<(), AppError> {
        let _change = self.settings.proxy_changes.lock().await;
        settings.validate().map_err(AppError::Invalid)?;

        let proxy = settings.is_configured().then_some(&settings);
        let client = proxy::build_client(proxy).map_err(AppError::Invalid)?;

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

    /// Proxy for a new torrent, or `None` for the default one. `pending` holds the
    /// instances of the same batch that are not listed yet.
    pub async fn pick_proxy(&self, pending: &[(u32, FakerInstance)]) -> Option<String> {
        let fakers = self.fakers.read().await;
        let instances = fakers.values().chain(pending.iter().map(|(_, instance)| instance));
        let used = instances.map(|instance| instance.proxy_id.as_deref());
        self.settings.proxies.read().await.pick_new(used)
    }

    /// Client for a torrent: its own proxy, or the default one.
    pub async fn client_for(&self, proxy_id: Option<&str>) -> Result<TrackerHttpClient, AppError> {
        match proxy_id {
            Some(id) => self.settings.proxies.read().await.client(id).map_err(AppError::Invalid),
            None => Ok(self.http_client().await),
        }
    }

    pub async fn proxy_pool(&self) -> ProxyPool {
        self.settings.proxies.read().await.pool().clone()
    }

    /// Validate, persist and apply the extra proxies, then reconnect the torrents using them.
    pub async fn set_proxy_pool(&self, pool: ProxyPool) -> Result<(), AppError> {
        let _change = self.settings.proxy_changes.lock().await;
        let routes = ProxyRoutes::new(pool).map_err(AppError::Invalid)?;
        {
            let instances = self.fakers.read().await;
            let used = instances.values().map(|instance| instance.proxy_id.as_deref());
            let current = self.settings.proxies.read().await;
            current.pool().check_removals(routes.pool(), used).map_err(AppError::Invalid)?;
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
    pub async fn assign_proxy(&self, ids: &[u32], target: &ProxyTarget) -> Result<usize, AppError> {
        let _change = self.settings.proxy_changes.lock().await;
        let selected: HashSet<&u32> = ids.iter().collect();
        let updated = {
            let mut instances = self.fakers.write().await;
            let routes = self.settings.proxies.read().await;
            routes.check(target).map_err(AppError::Invalid)?;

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
            self.save_applied_change().await;
        }
        Ok(updated)
    }

    /// Give matching instances the client of their current proxy.
    async fn refresh_clients(&self, matches: impl Fn(&u32, &FakerInstance) -> bool + Send + Sync) {
        let targets: Vec<_> = self
            .fakers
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
                log::warn!("Failed to apply proxy settings to an instance: {err}");
            }
        }
    }
}
