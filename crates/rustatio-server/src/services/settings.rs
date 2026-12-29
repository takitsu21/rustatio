//! Settings shared by every instance: defaults, presets, workflows, watch folder and proxy.

use super::error::ServiceError;
use super::persistence::{CustomPreset, DefaultPreset, PersistedState, WatchSettings};
use super::state::AppState;
use rustatio_core::faker::{FakerConfig, RatioFakerHandle};
use rustatio_core::proxy;
use rustatio_core::proxy::{ProxySettings, TrackerHttpClient};
use rustatio_core::workflow::Library;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Default)]
pub struct Settings {
    default_config: RwLock<Option<FakerConfig>>,
    default_preset: RwLock<Option<DefaultPreset>>,
    watch: RwLock<Option<WatchSettings>>,
    custom_presets: RwLock<Vec<CustomPreset>>,
    pub workflows: RwLock<Library>,
    proxy: RwLock<Option<ProxySettings>>,
}

impl Settings {
    /// Saved state holding the current settings and no instances.
    pub async fn snapshot(&self) -> PersistedState {
        // One statement per field, so each lock is released before taking the next.
        let default_config = self.default_config.read().await.clone();
        let default_preset = self.default_preset.read().await.clone();
        let watch_settings = self.watch.read().await.clone();
        let proxy_settings = self.proxy.read().await.clone();
        let custom_presets = self.custom_presets.read().await.clone();
        let workflows = self.workflows.read().await.clone();

        PersistedState {
            default_config,
            default_preset,
            watch_settings,
            proxy_settings,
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

        *self.http_client.write().await = client.clone();
        self.apply_http_client(client).await;

        Ok(())
    }

    async fn apply_http_client(&self, client: TrackerHttpClient) {
        let fakers: Vec<Arc<RatioFakerHandle>> = {
            let instances = self.instances.read().await;
            instances.values().map(|instance| Arc::clone(&instance.faker)).collect()
        };

        for faker in fakers {
            if let Err(err) = faker.set_http_client(Some(client.clone())).await {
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
