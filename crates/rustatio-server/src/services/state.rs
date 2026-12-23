use super::error::ServiceError;
use super::events::{EventBroadcaster, InstanceConfigUpdate, InstanceEvent, LogEvent};
use super::instance::{FakerInstance, InstanceInfo};
use super::persistence::{
    now_timestamp, CustomPreset, DefaultPreset, InstanceSource, PersistedInstance,
    PersistedRuntime, PersistedState, Persistence, WatchSettings,
};
use crate::util::env::env_bool;
use futures::{stream, StreamExt};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Mutex, RwLock};

type PeerListenerHandle = Arc<Mutex<rustatio_core::PeerListenerService>>;
const TRACKER_CONCURRENCY: usize = 16;

#[derive(Clone)]
pub struct AppState {
    pub requests: Arc<RwLock<()>>,
    pub instances: Arc<RwLock<HashMap<String, FakerInstance>>>,
    pub catalog: Arc<rustatio_core::CatalogService>,
    pub log_sender: broadcast::Sender<LogEvent>,
    pub instance_sender: broadcast::Sender<InstanceEvent>,
    persistence: Arc<Persistence>,
    /// Held from snapshot to disk so an older snapshot never overwrites a newer one.
    save_lock: Arc<Mutex<()>>,
    default_config: Arc<RwLock<Option<rustatio_core::FakerConfig>>>,
    default_preset: Arc<RwLock<Option<DefaultPreset>>>,
    watch_settings: Arc<RwLock<Option<WatchSettings>>>,
    custom_presets: Arc<RwLock<Vec<CustomPreset>>>,
    pub workflows: Arc<RwLock<rustatio_core::workflow::Library>>,
    http_client: Arc<RwLock<reqwest::Client>>,
    proxy_settings: Arc<RwLock<Option<rustatio_core::ProxySettings>>>,
    forwarded_port: Arc<AtomicU16>,
    server_vpn_port_sync: bool,
    peer_listener: Arc<RwLock<Option<PeerListenerHandle>>>,
    peer_listener_status: Arc<RwLock<rustatio_core::PeerListenerStatus>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedInstance {
    pub id: String,
    pub source: InstanceSource,
    pub info_hash: [u8; 20],
}

pub struct InstanceBuildContext {
    id: String,
    torrent: Arc<rustatio_core::TorrentInfo>,
    summary: Arc<rustatio_core::TorrentSummary>,
    config: rustatio_core::FakerConfig,
    source: InstanceSource,
}

impl InstanceBuildContext {
    pub fn new(
        id: &str,
        torrent: rustatio_core::TorrentInfo,
        config: rustatio_core::FakerConfig,
        source: InstanceSource,
    ) -> Self {
        let summary = Arc::new(torrent.summary());
        Self { id: id.to_string(), torrent: Arc::new(torrent), summary, config, source }
    }
}

struct ExistingInstanceState {
    cumulative_uploaded: u64,
    cumulative_downloaded: u64,
    created_at: u64,
    source: InstanceSource,
    tags: Vec<String>,
    completion_percent: Option<f64>,
}

fn build_summary(
    id: &str,
    instance: &FakerInstance,
    stats: &rustatio_core::FakerStats,
) -> rustatio_core::InstanceSummary {
    let source =
        rustatio_core::source_label(matches!(instance.source, InstanceSource::WatchFolder));
    let state = rustatio_core::faker_state_label(stats.state, stats.is_idling);

    rustatio_core::InstanceSummary {
        id: id.to_string(),
        name: instance.summary.name.clone(),
        info_hash: hex::encode(instance.torrent_info_hash),
        primary_tracker_host: rustatio_core::primary_tracker_host(&instance.summary.announce),
        state: state.to_string(),
        is_tracker_invalid: stats.tracker_error.is_some(),
        tracker_error: stats.tracker_error.clone(),
        tracker_retry_attempt: stats.tracker_retry_attempt,
        tracker_retry_at_ms: stats.tracker_retry_at_ms,
        tags: instance.tags.clone(),
        total_size: instance.summary.total_size,
        uploaded: stats.uploaded,
        downloaded: stats.downloaded,
        ratio: stats.ratio,
        current_upload_rate: stats.current_upload_rate,
        current_download_rate: stats.current_download_rate,
        seeders: stats.seeders,
        leechers: stats.leechers,
        left: stats.left,
        torrent_completion: stats.torrent_completion,
        source: source.to_string(),
        created_at: instance.created_at,
        is_idling: stats.is_idling,
        idling_reason: stats.idling_reason.clone(),
        stop_condition_met: stats.stop_condition_met,
        post_stop_action: stats.post_stop_action,
        effective_stop_at_ratio: stats.effective_stop_at_ratio,
    }
}

impl AppState {
    pub fn new(data_dir: &str) -> Self {
        let (log_sender, _) = broadcast::channel(256);
        let (instance_sender, _) = broadcast::channel(1024);
        let http_client =
            Arc::new(RwLock::new(rustatio_core::proxy::build_client(None).unwrap_or_default()));
        Self {
            instances: Arc::new(RwLock::new(HashMap::new())),
            catalog: Arc::new(rustatio_core::CatalogService::new_with_client(
                std::path::Path::new(data_dir).join("client-versions.json"),
                None,
                Arc::clone(&http_client),
            )),
            log_sender,
            instance_sender,
            persistence: Arc::new(Persistence::new(data_dir)),
            save_lock: Arc::default(),
            default_config: Arc::new(RwLock::new(None)),
            default_preset: Arc::new(RwLock::new(None)),
            watch_settings: Arc::new(RwLock::new(None)),
            custom_presets: Arc::new(RwLock::new(Vec::new())),
            workflows: Arc::default(),
            http_client,
            proxy_settings: Arc::new(RwLock::new(None)),
            forwarded_port: Arc::new(AtomicU16::new(0)),
            server_vpn_port_sync: env_bool("VPN_PORT_SYNC", false),
            peer_listener: Arc::new(RwLock::new(None)),
            peer_listener_status: Arc::new(RwLock::new(
                rustatio_core::PeerListenerStatus::default(),
            )),
            requests: Arc::default(),
        }
    }

    pub fn current_forwarded_port(&self) -> Option<u16> {
        match self.forwarded_port.load(Ordering::Relaxed) {
            0 => None,
            port => Some(port),
        }
    }

    pub fn set_current_forwarded_port(&self, port: Option<u16>) {
        self.forwarded_port.store(port.unwrap_or(0), Ordering::Relaxed);
    }

    pub const fn vpn_port_sync_enabled(&self) -> bool {
        self.server_vpn_port_sync
    }

    /// Shared HTTP client used for tracker traffic (proxy-aware).
    pub async fn http_client(&self) -> reqwest::Client {
        self.http_client.read().await.clone()
    }

    /// Current proxy settings (defaults to disabled when unset).
    pub async fn proxy_settings(&self) -> rustatio_core::ProxySettings {
        self.proxy_settings.read().await.clone().unwrap_or_default()
    }

    /// Validate, persist and apply new proxy settings to the shared client and
    /// all running instances.
    pub async fn set_proxy_settings(
        &self,
        settings: rustatio_core::ProxySettings,
    ) -> Result<(), ServiceError> {
        settings.validate().map_err(ServiceError::Invalid)?;

        let proxy = settings.is_configured().then_some(&settings);
        let client = rustatio_core::proxy::build_client(proxy).map_err(ServiceError::Invalid)?;

        // Persist first: if saving fails nothing is applied and the previous
        // settings stay active.
        let previous = self.proxy_settings.write().await.replace(settings);
        if let Err(err) = self.save_state().await {
            *self.proxy_settings.write().await = previous;
            return Err(err);
        }

        *self.http_client.write().await = client.clone();
        self.apply_http_client(client).await;

        Ok(())
    }

    async fn apply_http_client(&self, client: reqwest::Client) {
        let fakers: Vec<Arc<rustatio_core::RatioFakerHandle>> = {
            let instances = self.instances.read().await;
            instances.values().map(|instance| Arc::clone(&instance.faker)).collect()
        };

        for faker in fakers {
            if let Err(err) = faker.set_http_client(Some(client.clone())).await {
                tracing::warn!("Failed to apply proxy settings to an instance: {err}");
            }
        }
    }

    pub async fn peer_listener_status(&self) -> rustatio_core::PeerListenerStatus {
        self.peer_listener_status.read().await.clone()
    }

    pub async fn set_peer_listener_status(&self, status: rustatio_core::PeerListenerStatus) {
        *self.peer_listener_status.write().await = status;
    }

    pub async fn attach_peer_listener(&self, listener: PeerListenerHandle) {
        *self.peer_listener.write().await = Some(listener);
        self.refresh_peer_listener_port().await;
    }

    async fn desired_peer_port_from_instances(&self) -> Result<Option<u16>, String> {
        let instances = self.instances.read().await;
        let mut manual_ports = BTreeSet::new();
        let mut has_synced_active = false;

        for instance in instances.values() {
            let state = instance.faker.stats_snapshot().state;
            if matches!(
                state,
                rustatio_core::FakerState::Starting
                    | rustatio_core::FakerState::Running
                    | rustatio_core::FakerState::Paused
            ) {
                if instance.config.vpn_port_sync {
                    has_synced_active = true;
                } else {
                    manual_ports.insert(instance.config.port);
                }
            }
        }

        if has_synced_active {
            if let Some(port) = self.current_forwarded_port() {
                if manual_ports.is_empty() {
                    return Ok(Some(port));
                }

                return Err(format!(
                    "multiple active peer ports configured: {}, {}",
                    port,
                    manual_ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
                ));
            }
        }

        match manual_ports.len() {
            0 => Ok(None),
            1 => Ok(manual_ports.iter().next().copied()),
            _ => Err(format!(
                "multiple active peer ports configured: {}",
                manual_ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
            )),
        }
    }

    pub async fn refresh_peer_listener_port(&self) {
        let listener = self.peer_listener.read().await.clone();
        let Some(listener) = listener else {
            return;
        };

        match self.desired_peer_port_from_instances().await {
            Ok(port) => {
                listener.lock().await.set_desired_port(port);
            }
            Err(err) => {
                tracing::warn!("Peer listener disabled: {err}");
                listener.lock().await.set_desired_port(None);
                let current = self.peer_listener_status().await;
                self.set_peer_listener_status(rustatio_core::PeerListenerStatus {
                    enabled: true,
                    desired_port: None,
                    bound_port: None,
                    active_torrents: current.active_torrents,
                    last_error: Some(err),
                })
                .await;
            }
        }
    }

    fn apply_forwarded_port_to_config(&self, config: &mut rustatio_core::FakerConfig) {
        if config.vpn_port_sync {
            if let Some(port) = self.current_forwarded_port() {
                config.port = port;
            }
        }
    }

    const fn apply_cumulative_totals(
        config: &mut rustatio_core::FakerConfig,
        uploaded: u64,
        downloaded: u64,
    ) {
        config.initial_uploaded = uploaded;
        config.initial_downloaded = downloaded;
    }

    pub async fn get_default_config(&self) -> Option<rustatio_core::FakerConfig> {
        self.default_config.read().await.clone()
    }

    pub async fn get_default_preset(&self) -> Option<DefaultPreset> {
        self.default_preset.read().await.clone()
    }

    pub async fn get_effective_default_config(&self) -> rustatio_core::FakerConfig {
        let mut config =
            self.get_default_config().await.unwrap_or_else(|| rustatio_core::FakerConfig {
                vpn_port_sync: self.server_vpn_port_sync,
                ..rustatio_core::FakerConfig::default()
            });
        self.apply_forwarded_port_to_config(&mut config);
        self.resolve_client_version(&mut config).await;
        config
    }

    async fn resolve_client_version(&self, config: &mut rustatio_core::FakerConfig) {
        if config.client_version.is_none() {
            config.client_version = self.catalog.default_version(config.client_type).await;
        }
    }

    pub async fn set_default_config(
        &self,
        config: Option<rustatio_core::FakerConfig>,
    ) -> Result<(), ServiceError> {
        *self.default_config.write().await = config.clone();
        *self.default_preset.write().await = None;
        self.save_state().await
    }

    pub async fn set_default_preset(
        &self,
        preset: Option<DefaultPreset>,
    ) -> Result<(), ServiceError> {
        *self.default_preset.write().await = preset.clone();
        *self.default_config.write().await = preset.clone().map(|value| value.settings.into());
        self.save_state().await
    }

    pub async fn get_watch_settings_optional(&self) -> Option<WatchSettings> {
        self.watch_settings.read().await.clone()
    }

    pub async fn save_workflows(
        &self,
        library: rustatio_core::workflow::Library,
    ) -> Result<(), ServiceError> {
        let revision = library.revision.wrapping_add(1);
        let previous =
            self.workflows.write().await.replace(library).map_err(ServiceError::Invalid)?;
        if let Err(error) = self.save_state().await {
            let mut current = self.workflows.write().await;
            if current.revision == revision {
                *current = previous;
            }
            return Err(error);
        }
        Ok(())
    }

    pub async fn list_custom_presets(&self) -> Vec<CustomPreset> {
        self.custom_presets.read().await.clone()
    }

    pub async fn upsert_custom_preset(&self, preset: CustomPreset) -> Result<(), ServiceError> {
        let mut presets = self.custom_presets.write().await;

        if let Some(existing) = presets.iter_mut().find(|item| item.id == preset.id) {
            *existing = preset;
        } else {
            presets.push(preset);
        }

        drop(presets);
        self.save_state().await
    }

    pub async fn delete_custom_preset(&self, id: &str) -> Result<(), ServiceError> {
        let mut presets = self.custom_presets.write().await;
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
        *self.watch_settings.write().await = Some(settings.clone());
        self.save_state().await
    }

    pub async fn restore(&self) -> (usize, Vec<String>) {
        let saved = self.persistence.load().await;

        if let Some(config) = saved.default_config.clone() {
            *self.default_config.write().await = Some(config);
            tracing::info!("Restored default config from saved state");
        }

        if let Some(preset) = saved.default_preset.clone() {
            *self.default_preset.write().await = Some(preset);
        }

        if let Some(settings) = saved.watch_settings.clone() {
            *self.watch_settings.write().await = Some(settings);
            tracing::info!("Restored watch settings from saved state");
        }

        if let Some(settings) = saved.proxy_settings.clone() {
            let proxy = settings.is_configured().then_some(&settings);
            match rustatio_core::proxy::build_client(proxy) {
                Ok(client) => {
                    *self.http_client.write().await = client;
                    *self.proxy_settings.write().await = Some(settings);
                    tracing::info!("Restored proxy settings from saved state");
                }
                Err(err) => {
                    tracing::warn!("Ignoring invalid saved proxy settings: {err}");
                }
            }
        }

        *self.workflows.write().await = saved.workflows.clone();
        if !saved.custom_presets.is_empty() {
            *self.custom_presets.write().await = saved.custom_presets.clone();
            tracing::info!(
                "Restored {} custom preset(s) from saved state",
                saved.custom_presets.len()
            );
        }

        let mut restored_count = 0;
        let mut auto_start_ids = Vec::new();

        // First pass: insert all instances so they appear immediately in the UI
        for (id, persisted) in &saved.instances {
            tracing::info!(
                "Restoring instance {} ({}) - state: {:?}",
                id,
                persisted.torrent.name,
                persisted.state
            );

            let mut faker_config = persisted.config.clone();
            let runtime = persisted.runtime.as_ref();
            faker_config.initial_uploaded =
                runtime.map_or(persisted.cumulative_uploaded, |rt| rt.uploaded);
            faker_config.initial_downloaded =
                runtime.map_or(persisted.cumulative_downloaded, |rt| rt.downloaded);

            let summary = Arc::new(persisted.torrent.clone());
            let torrent = Arc::new(persisted.torrent.to_info());

            match rustatio_core::RatioFaker::new(
                Arc::clone(&torrent),
                faker_config,
                Some(self.http_client().await),
            ) {
                Ok(faker) => {
                    let mut restored_stats = runtime.map_or_else(
                        || Self::default_runtime_stats(&persisted.config),
                        |value| {
                            Self::stats_from_runtime(
                                value,
                                persisted.state,
                                persisted.config.post_stop_action,
                            )
                        },
                    );

                    if matches!(
                        persisted.state,
                        rustatio_core::FakerState::Starting | rustatio_core::FakerState::Running
                    ) {
                        restored_stats.state = rustatio_core::FakerState::Running;
                        auto_start_ids.push(id.clone());
                    }
                    let instance = FakerInstance {
                        faker: Arc::new(rustatio_core::RatioFakerHandle::new(faker)),
                        torrent,
                        summary,
                        config: persisted.config.clone(),
                        torrent_info_hash: persisted.torrent.info_hash,
                        cumulative_uploaded: persisted.cumulative_uploaded,
                        cumulative_downloaded: persisted.cumulative_downloaded,
                        created_at: persisted.created_at,
                        source: persisted.source,
                        tags: persisted.tags.clone(),
                    };

                    instance.faker.restore_snapshot(restored_stats).await;

                    self.instances.write().await.insert(id.clone(), instance);

                    self.emit_instance_event(InstanceEvent::Created {
                        id: id.clone(),
                        torrent_name: persisted.torrent.name.clone(),
                        info_hash: hex::encode(persisted.torrent.info_hash),
                        auto_started: false,
                    });

                    restored_count += 1;
                }
                Err(e) => {
                    tracing::error!("Failed to restore instance {}: {}", id, e);
                }
            }
        }

        if restored_count > 0 {
            tracing::info!("Restored {} instances from saved state", restored_count);
        }

        (restored_count, auto_start_ids)
    }

    pub async fn pending_restores(&self) -> Vec<String> {
        self.instances
            .read()
            .await
            .iter()
            .filter(|(_, instance)| {
                instance.faker.with_stats(|stats| {
                    matches!(
                        stats.state,
                        rustatio_core::FakerState::Running | rustatio_core::FakerState::Starting
                    ) && stats.next_announce.is_none()
                })
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub async fn resume_saved(&self, pending: Vec<String>) {
        stream::iter(pending)
            .for_each_concurrent(TRACKER_CONCURRENCY, |id| async move {
                let faker = self.instances.read().await.get(&id).map(|i| Arc::clone(&i.faker));
                let Some(faker) = faker else { return };
                if let Err(error) = faker.restore_running().await {
                    tracing::warn!("Failed to restore {id}: {error}");
                }
                self.emit_instance_summaries(&[id]).await;
            })
            .await;
        self.refresh_peer_listener_port().await;
    }

    pub async fn save_state(&self) -> Result<(), ServiceError> {
        let _saving = self.save_lock.lock().await;
        let persisted = self.build_persisted_state().await;
        self.persistence.save(&persisted).await.map_err(ServiceError::Persistence)
    }

    async fn build_persisted_state(&self) -> PersistedState {
        let instances = self.instances.read().await;

        let default_config = self.default_config.read().await.clone();
        let default_preset = self.default_preset.read().await.clone();
        let watch_settings = self.watch_settings.read().await.clone();
        let proxy_settings = self.proxy_settings.read().await.clone();
        let custom_presets = self.custom_presets.read().await.clone();
        let workflows = self.workflows.read().await.clone();

        let mut persisted = PersistedState {
            default_config,
            default_preset,
            watch_settings,
            proxy_settings,
            custom_presets,
            workflows,
            ..PersistedState::new()
        };

        for (id, instance) in instances.iter() {
            let stats = instance.faker.stats_snapshot();
            let mut config = instance.config.clone();
            config.completion_percent = stats.torrent_completion;

            persisted.instances.insert(
                id.clone(),
                PersistedInstance {
                    id: String::new(),
                    torrent: (*instance.summary).clone(),
                    config,
                    cumulative_uploaded: stats.uploaded,
                    cumulative_downloaded: stats.downloaded,
                    state: stats.state,
                    created_at: instance.created_at,
                    updated_at: 0,
                    source: instance.source,
                    tags: instance.tags.clone(),
                    runtime: Some(Self::runtime_from_stats(&stats)),
                },
            );
        }

        persisted
    }

    #[allow(clippy::unused_self)]
    pub fn next_instance_id(&self) -> String {
        nanoid::nanoid!(10)
    }

    pub async fn instance_exists(&self, id: &str) -> bool {
        self.instances.read().await.contains_key(id)
    }

    async fn prepare_config(
        &self,
        mut config: rustatio_core::FakerConfig,
    ) -> rustatio_core::FakerConfig {
        self.apply_forwarded_port_to_config(&mut config);
        self.resolve_client_version(&mut config).await;
        config
    }

    fn faker_config_for_instance(
        instance: &FakerInstance,
        config: &rustatio_core::FakerConfig,
    ) -> rustatio_core::FakerConfig {
        let mut faker_config = config.clone();
        Self::apply_cumulative_totals(
            &mut faker_config,
            instance.cumulative_uploaded,
            instance.cumulative_downloaded,
        );
        faker_config
    }

    async fn apply_instance_config(
        &self,
        instance: &mut FakerInstance,
        config: rustatio_core::FakerConfig,
    ) -> Result<(), ServiceError> {
        let faker_config = Self::faker_config_for_instance(instance, &config);
        instance.faker.update_config(faker_config, Some(self.http_client().await)).await?;
        instance.config = config;
        Ok(())
    }

    pub async fn update_instance_config(
        &self,
        id: &str,
        config: rustatio_core::FakerConfig,
    ) -> Result<(), ServiceError> {
        let config = self.prepare_config(config).await;
        {
            let mut instances = self.instances.write().await;
            let instance = instances.get_mut(id).ok_or(ServiceError::NotFound)?;
            self.apply_instance_config(instance, config).await?;
        }

        if let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after updating instance config: {}", e);
        }

        self.refresh_peer_listener_port().await;
        self.emit_config_updates(&[id.to_string()]).await;

        Ok(())
    }

    pub async fn update_instance_config_only(
        &self,
        id: &str,
        config: rustatio_core::FakerConfig,
    ) -> Result<(), ServiceError> {
        self.update_instance_config(id, config).await
    }

    pub async fn bulk_update_configs(
        &self,
        entries: Vec<(String, rustatio_core::FakerConfig)>,
    ) -> (Vec<String>, Vec<(String, ServiceError)>) {
        let mut prepared = Vec::with_capacity(entries.len());
        for (id, config) in entries {
            prepared.push((id, self.prepare_config(config).await));
        }

        let mut succeeded = Vec::new();
        let mut failed = Vec::new();
        {
            let mut instances = self.instances.write().await;
            for (id, config) in prepared {
                match instances.get_mut(&id) {
                    Some(instance) => match self.apply_instance_config(instance, config).await {
                        Ok(()) => succeeded.push(id),
                        Err(e) => failed.push((id, e)),
                    },
                    None => failed.push((id, ServiceError::NotFound)),
                }
            }
        }

        if !succeeded.is_empty() {
            if let Err(e) = self.save_state().await {
                tracing::warn!("Failed to save state after bulk config update: {}", e);
            }
        }

        self.refresh_peer_listener_port().await;
        self.emit_config_updates(&succeeded).await;

        (succeeded, failed)
    }

    pub async fn create_instance(
        &self,
        id: &str,
        torrent: rustatio_core::TorrentInfo,
        config: rustatio_core::FakerConfig,
    ) -> Result<(), ServiceError> {
        let context = InstanceBuildContext::new(id, torrent, config, InstanceSource::Manual);
        self.create_instance_internal(context, Vec::new(), false).await
    }

    pub async fn create_idle_instance(
        &self,
        id: &str,
        torrent: rustatio_core::TorrentInfo,
    ) -> Result<(), ServiceError> {
        let config = self.get_effective_default_config().await;
        let config = self.workflows.read().await.apply(config);
        let context = InstanceBuildContext::new(id, torrent, config, InstanceSource::Manual);
        self.create_instance_internal(context, Vec::new(), false).await
    }

    pub async fn create_instance_with_event(
        &self,
        id: &str,
        torrent: rustatio_core::TorrentInfo,
        config: rustatio_core::FakerConfig,
        auto_started: bool,
    ) -> Result<(), ServiceError> {
        let context = InstanceBuildContext::new(id, torrent, config, InstanceSource::WatchFolder);
        self.create_instance_internal(context, Vec::new(), auto_started).await
    }

    async fn create_instance_internal(
        &self,
        mut context: InstanceBuildContext,
        tags: Vec<String>,
        auto_started: bool,
    ) -> Result<(), ServiceError> {
        rustatio_core::logger::set_instance_context_str(Some(context.summary.name.as_str()));
        self.apply_forwarded_port_to_config(&mut context.config);
        self.resolve_client_version(&mut context.config).await;

        if let Some(existing_id) =
            self.duplicate_instance_id(&context.id, &context.torrent.info_hash).await
        {
            return Err(ServiceError::Duplicate { existing_id });
        }

        let id = context.id.clone();
        let torrent_name = context.summary.name.clone();
        let info_hash = hex::encode(context.torrent.info_hash);
        let mut existing = self.collect_existing_instance_state(&context).await;
        if !tags.is_empty() {
            existing.tags = tags;
        }
        let faker_config = Self::build_faker_config(&context, &existing);
        let instance = self.build_instance(context, faker_config, existing).await?;
        {
            // Emit under the lock so a concurrent delete cannot announce itself first.
            let mut instances = self.instances.write().await;
            instances.insert(id.clone(), instance);
            self.emit_instance_event(InstanceEvent::Created {
                id,
                torrent_name,
                info_hash,
                auto_started,
            });
        }

        if let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after creating instance: {}", e);
        }

        Ok(())
    }

    pub async fn get_stats(&self, id: &str) -> Result<rustatio_core::FakerStats, ServiceError> {
        let faker = {
            let instances = self.instances.read().await;
            let instance = instances.get(id).ok_or(ServiceError::NotFound)?;
            Arc::clone(&instance.faker)
        };
        let stats = faker.stats_snapshot();
        Ok(stats)
    }

    pub async fn get_instance_torrent(
        &self,
        id: &str,
    ) -> Result<rustatio_core::TorrentInfo, ServiceError> {
        let instances = self.instances.read().await;
        let instance = instances.get(id).ok_or(ServiceError::NotFound)?;
        Ok((*instance.torrent).clone())
    }

    pub async fn get_instance_summary(
        &self,
        id: &str,
    ) -> Result<rustatio_core::TorrentSummary, ServiceError> {
        let instances = self.instances.read().await;
        let instance = instances.get(id).ok_or(ServiceError::NotFound)?;
        Ok((*instance.summary).clone())
    }

    #[allow(dead_code)] // Kept for callers that only need success/failure.
    pub async fn delete_instance(&self, id: &str, force: bool) -> Result<(), ServiceError> {
        self.delete_instance_with_metadata(id, force).await.map(|_| ())
    }

    /// Delete one instance and return metadata about what was removed.
    pub async fn delete_instance_with_metadata(
        &self,
        id: &str,
        force: bool,
    ) -> Result<Option<DeletedInstance>, ServiceError> {
        let deleted = self.remove_instance_inner(id, force).await?;

        if let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after deleting instance: {}", e);
        }

        self.refresh_peer_listener_port().await;

        Ok(deleted)
    }

    /// Delete several instances and persist once, after all removals.
    ///
    /// A bulk delete used to call [`Self::delete_instance`] per id, which
    /// persisted on every removal and produced hundreds of concurrent writes to
    /// the same file. Removing first and saving once keeps the write cost
    /// constant and avoids the `#166` state-file corruption.
    #[allow(dead_code)] // Kept for callers that only need ids.
    pub async fn delete_instances(
        &self,
        ids: &[String],
        force: bool,
    ) -> (Vec<String>, Vec<(String, ServiceError)>) {
        let (deleted, failed) = self.delete_instances_with_metadata(ids, force).await;
        (deleted.into_iter().map(|item| item.id).collect(), failed)
    }

    /// Delete several instances, persisting once and returning metadata for each removed instance.
    pub async fn delete_instances_with_metadata(
        &self,
        ids: &[String],
        force: bool,
    ) -> (Vec<DeletedInstance>, Vec<(String, ServiceError)>) {
        let mut deleted = Vec::new();
        let mut failed = Vec::new();

        for id in ids {
            match self.remove_instance_inner(id, force).await {
                Ok(Some(item)) => deleted.push(item),
                Ok(None) => failed.push((id.clone(), ServiceError::NotFound)),
                Err(e) => failed.push((id.clone(), e)),
            }
        }

        if !deleted.is_empty() {
            if let Err(e) = self.save_state().await {
                tracing::warn!("Failed to save state after bulk deleting instances: {}", e);
            }
        }

        self.refresh_peer_listener_port().await;

        (deleted, failed)
    }

    /// Remove one instance from memory without persisting. Returns metadata
    /// when present. Callers that need durability must call `save_state` once
    /// after their batch.
    async fn remove_instance_inner(
        &self,
        id: &str,
        force: bool,
    ) -> Result<Option<DeletedInstance>, ServiceError> {
        let existing = {
            let instances = self.instances.read().await;
            instances.get(id).map(|instance| {
                (instance.source, instance.torrent_info_hash, Arc::clone(&instance.faker))
            })
        };
        let Some((source, info_hash, faker)) = existing else {
            return Ok(None);
        };
        if !force && source == InstanceSource::WatchFolder {
            return Err(ServiceError::WatchProtected);
        }

        // Stop the faker if running before removing
        let _ = faker.stop().await;

        {
            // Emit under the lock so events follow the order of the changes.
            let mut instances = self.instances.write().await;
            if instances.remove(id).is_none() {
                return Ok(None);
            }
            self.emit_instance_event(InstanceEvent::Deleted { id: id.to_string() });
        }

        Ok(Some(DeletedInstance { id: id.to_string(), source, info_hash }))
    }

    pub async fn list_instances(&self) -> Vec<InstanceInfo> {
        let instances = self.instances.read().await;
        let mut result = Vec::new();

        for (id, instance) in instances.iter() {
            let stats = instance.faker.stats_snapshot();

            result.push(InstanceInfo {
                id: id.clone(),
                torrent: Arc::clone(&instance.summary),
                config: instance.config.clone(),
                stats,
                created_at: instance.created_at,
                source: instance.source,
                tags: instance.tags.clone(),
            });
        }

        result
    }

    pub async fn apply_vpn_forwarded_port(&self, port: u16) -> Result<usize, ServiceError> {
        self.set_current_forwarded_port(Some(port));

        let mut instances = self.instances.write().await;
        let mut updated = Vec::new();

        for (id, instance) in instances.iter_mut() {
            if !instance.config.vpn_port_sync || instance.config.port == port {
                continue;
            }

            let mut config = instance.config.clone();
            config.port = port;
            let config = self.prepare_config(config).await;

            let state = instance.faker.stats_snapshot().state;
            let is_running = matches!(
                state,
                rustatio_core::FakerState::Starting
                    | rustatio_core::FakerState::Running
                    | rustatio_core::FakerState::Paused
            );

            if is_running {
                instance.faker.set_runtime_port(port).await;
                instance.config = config;
            } else {
                self.apply_instance_config(instance, config).await?;
            }

            updated.push(id.clone());
        }

        drop(instances);
        self.refresh_peer_listener_port().await;
        self.emit_config_updates(&updated).await;

        Ok(updated.len())
    }

    pub async fn find_instance_by_info_hash(&self, info_hash: &[u8; 20]) -> Option<String> {
        let instances = self.instances.read().await;
        for (id, instance) in instances.iter() {
            if &instance.torrent_info_hash == info_hash {
                return Some(id.clone());
            }
        }
        None
    }

    pub async fn duplicate_instance_id(&self, id: &str, info_hash: &[u8; 20]) -> Option<String> {
        let instances = self.instances.read().await;
        for (existing_id, instance) in instances.iter() {
            if existing_id != id && &instance.torrent_info_hash == info_hash {
                return Some(existing_id.clone());
            }
        }
        None
    }

    pub async fn update_instance_source(
        &self,
        id: &str,
        source: InstanceSource,
    ) -> Result<(), ServiceError> {
        {
            let mut instances = self.instances.write().await;
            let instance = instances.get_mut(id).ok_or(ServiceError::NotFound)?;
            if instance.source == source {
                return Ok(());
            }
            instance.source = source;
        }

        if let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after updating instance source: {}", e);
        }

        Ok(())
    }

    pub async fn update_instance_source_by_info_hash(
        &self,
        info_hash: &[u8; 20],
        source: InstanceSource,
    ) -> Result<(), ServiceError> {
        let Some(id) = self.find_instance_by_info_hash(info_hash).await else {
            return Ok(());
        };
        self.update_instance_source(&id, source).await
    }

    /// Update the source of several instances and persist once.
    pub async fn update_instance_sources_by_info_hash(
        &self,
        info_hashes: &[[u8; 20]],
        source: InstanceSource,
    ) -> Result<(), ServiceError> {
        if info_hashes.is_empty() {
            return Ok(());
        }

        let mut changed = false;
        {
            let mut instances = self.instances.write().await;
            for instance in instances.values_mut() {
                if instance.source != source && info_hashes.contains(&instance.torrent_info_hash) {
                    instance.source = source;
                    changed = true;
                }
            }
        }

        if changed {
            if let Err(e) = self.save_state().await {
                tracing::warn!("Failed to save state after updating instance sources: {}", e);
            }
        }

        Ok(())
    }

    pub async fn update_instance_tags(
        &self,
        id: &str,
        tags: Vec<String>,
    ) -> Result<(), ServiceError> {
        let mut instances = self.instances.write().await;
        let instance = instances.get_mut(id).ok_or(ServiceError::NotFound)?;
        instance.tags = tags;
        drop(instances);

        if let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after updating tags: {}", e);
        }
        self.emit_instance_summaries(&[id.to_string()]).await;
        Ok(())
    }

    pub async fn grid_update_tags(
        &self,
        ids: &[String],
        add_tags: &[String],
        remove_tags: &[String],
    ) -> Result<usize, ServiceError> {
        let mut instances = self.instances.write().await;
        let mut updated = 0;
        let mut updated_ids = Vec::new();

        for id in ids {
            if let Some(instance) = instances.get_mut(id) {
                for tag in add_tags {
                    if !instance.tags.contains(tag) {
                        instance.tags.push(tag.clone());
                    }
                }
                instance.tags.retain(|t| !remove_tags.contains(t));
                updated += 1;
                updated_ids.push(id.clone());
            }
        }

        drop(instances);
        if updated > 0 {
            if let Err(e) = self.save_state().await {
                tracing::warn!("Failed to save state after grid tag update: {}", e);
            }
            self.emit_instance_summaries(&updated_ids).await;
        }
        Ok(updated)
    }

    pub async fn list_instance_summaries(&self) -> Vec<rustatio_core::InstanceSummary> {
        let instances = self.instances.read().await;
        let mut result = Vec::with_capacity(instances.len());

        for (id, instance) in instances.iter() {
            result.push(instance.faker.with_stats(|stats| build_summary(id, instance, stats)));
        }

        result
    }

    // Build summaries for a specific set of ids, without cloning full stats snapshots.
    pub async fn instance_summaries_for(
        &self,
        ids: &[String],
    ) -> Vec<rustatio_core::InstanceSummary> {
        let instances = self.instances.read().await;
        ids.iter()
            .filter_map(|id| {
                instances.get(id).map(|instance| {
                    instance.faker.with_stats(|stats| build_summary(id, instance, stats))
                })
            })
            .collect()
    }

    // Push a summaries batch to SSE subscribers; skipped when nobody is listening.
    pub async fn emit_instance_summaries(&self, ids: &[String]) {
        if ids.is_empty() || self.instance_sender.receiver_count() == 0 {
            return;
        }
        let summaries = self.instance_summaries_for(ids).await;
        if !summaries.is_empty() {
            self.emit_instance_event(InstanceEvent::Summaries { instances: summaries });
        }
    }

    // Push changed settings to SSE subscribers; skipped when nobody is listening.
    async fn emit_config_updates(&self, ids: &[String]) {
        if ids.is_empty() || self.instance_sender.receiver_count() == 0 {
            return;
        }
        let updates: Vec<_> = {
            let instances = self.instances.read().await;
            ids.iter()
                .filter_map(|id| {
                    instances.get(id).map(|instance| InstanceConfigUpdate {
                        id: id.clone(),
                        config: instance.config.clone(),
                    })
                })
                .collect()
        };
        if !updates.is_empty() {
            self.emit_instance_event(InstanceEvent::Updated { instances: updates });
        }
    }

    pub async fn create_instance_with_tags(
        &self,
        context: InstanceBuildContext,
        tags: Vec<String>,
        auto_started: bool,
    ) -> Result<(), ServiceError> {
        self.create_instance_internal(context, tags, auto_started).await
    }

    async fn collect_existing_instance_state(
        &self,
        context: &InstanceBuildContext,
    ) -> ExistingInstanceState {
        let torrent_info_hash = context.torrent.info_hash;
        let instances = self.instances.read().await;
        if let Some(existing) = instances.get(&context.id) {
            if existing.torrent_info_hash == torrent_info_hash {
                let stats = existing.faker.stats_snapshot();
                return ExistingInstanceState {
                    cumulative_uploaded: existing.cumulative_uploaded,
                    cumulative_downloaded: existing.cumulative_downloaded,
                    created_at: existing.created_at,
                    source: existing.source,
                    tags: existing.tags.clone(),
                    completion_percent: Some(stats.torrent_completion),
                };
            }
        }

        ExistingInstanceState {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            created_at: now_timestamp(),
            source: context.source,
            tags: Vec::new(),
            completion_percent: None,
        }
    }

    fn build_faker_config(
        context: &InstanceBuildContext,
        existing: &ExistingInstanceState,
    ) -> rustatio_core::FakerConfig {
        let mut faker_config = context.config.clone();
        Self::apply_cumulative_totals(
            &mut faker_config,
            existing.cumulative_uploaded,
            existing.cumulative_downloaded,
        );
        if let Some(completion) = existing.completion_percent {
            faker_config.completion_percent = completion;
        }
        faker_config
    }

    async fn build_instance(
        &self,
        context: InstanceBuildContext,
        faker_config: rustatio_core::FakerConfig,
        existing: ExistingInstanceState,
    ) -> Result<FakerInstance, ServiceError> {
        let torrent_info_hash = context.torrent.info_hash;
        let faker = rustatio_core::RatioFaker::new(
            Arc::clone(&context.torrent),
            faker_config,
            Some(self.http_client().await),
        )?;

        Ok(FakerInstance {
            faker: Arc::new(rustatio_core::RatioFakerHandle::new(faker)),
            torrent: context.torrent,
            summary: context.summary,
            config: context.config,
            torrent_info_hash,
            cumulative_uploaded: existing.cumulative_uploaded,
            cumulative_downloaded: existing.cumulative_downloaded,
            created_at: existing.created_at,
            source: existing.source,
            tags: existing.tags,
        })
    }

    pub async fn delete_instance_by_info_hash(
        &self,
        info_hash: &[u8; 20],
    ) -> Result<(), ServiceError> {
        let Some(id) = self.find_instance_by_info_hash(info_hash).await else {
            return Ok(());
        };

        let deleted = self.remove_instance_inner(&id, true).await?;
        if deleted.is_some() {
            tracing::info!("Deleted instance {} (torrent file removed from watch folder)", id);
        }

        if let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after deleting instance: {}", e);
        }

        self.refresh_peer_listener_port().await;

        Ok(())
    }

    pub async fn shutdown_all(&self) {
        tracing::info!("Stopping all running faker instances...");

        let items: Vec<_> = self
            .instances
            .read()
            .await
            .iter()
            .map(|(id, instance)| (id.clone(), Arc::clone(&instance.faker)))
            .collect();
        stream::iter(items)
            .for_each_concurrent(TRACKER_CONCURRENCY, |(id, faker)| async move {
                let stats = faker.stats_snapshot();
                if matches!(
                    stats.state,
                    rustatio_core::FakerState::Starting
                        | rustatio_core::FakerState::Running
                        | rustatio_core::FakerState::Paused
                ) {
                    if let Err(e) = faker.stop().await {
                        tracing::warn!("Failed to stop instance {}: {}", id, e);
                    }
                }
            })
            .await;

        tracing::info!("All faker instances stopped");
        self.refresh_peer_listener_port().await;
    }
}

impl AppState {
    fn default_runtime_stats(config: &rustatio_core::FakerConfig) -> rustatio_core::FakerStats {
        rustatio_core::RatioFaker::stats_from_config(config)
    }

    fn runtime_from_stats(stats: &rustatio_core::FakerStats) -> PersistedRuntime {
        PersistedRuntime {
            uploaded: stats.uploaded,
            downloaded: stats.downloaded,
            ratio: stats.ratio,
            left: stats.left,
            torrent_completion: stats.torrent_completion,
            seeders: stats.seeders,
            leechers: stats.leechers,
            session_uploaded: stats.session_uploaded,
            session_downloaded: stats.session_downloaded,
            session_ratio: stats.session_ratio,
            elapsed_secs: stats.elapsed_time.as_secs(),
            current_upload_rate: stats.current_upload_rate,
            current_download_rate: stats.current_download_rate,
            average_upload_rate: stats.average_upload_rate,
            average_download_rate: stats.average_download_rate,
            upload_progress: stats.upload_progress,
            download_progress: stats.download_progress,
            ratio_progress: stats.ratio_progress,
            seed_time_progress: stats.seed_time_progress,
            effective_stop_at_ratio: stats.effective_stop_at_ratio,
            eta_ratio_secs: stats.eta_ratio.map(|value| value.as_secs()),
            eta_uploaded_secs: stats.eta_uploaded.map(|value| value.as_secs()),
            eta_seed_time_secs: stats.eta_seed_time.map(|value| value.as_secs()),
            eta_download_completion_secs: stats
                .eta_download_completion
                .map(|value| value.as_secs()),
            stop_condition_met: stats.stop_condition_met,
            is_idling: stats.is_idling,
            idling_reason: stats.idling_reason.clone(),
            tracker_error: stats.tracker_error.clone(),
            post_stop_action: Some(stats.post_stop_action),
            delete_torrent_file: stats.delete_torrent_file,
            announce_count: stats.announce_count,
        }
    }

    fn stats_from_runtime(
        runtime: &PersistedRuntime,
        state: rustatio_core::FakerState,
        fallback_post_stop_action: rustatio_core::PostStopAction,
    ) -> rustatio_core::FakerStats {
        rustatio_core::FakerStats {
            uploaded: runtime.uploaded,
            downloaded: runtime.downloaded,
            ratio: runtime.ratio,
            left: runtime.left,
            torrent_completion: runtime.torrent_completion,
            seeders: runtime.seeders,
            leechers: runtime.leechers,
            state,
            is_idling: runtime.is_idling,
            idling_reason: runtime.idling_reason.clone(),
            tracker_error: runtime.tracker_error.clone(),
            tracker_retry_attempt: 0,
            tracker_retry_at_ms: None,
            session_uploaded: runtime.session_uploaded,
            session_downloaded: runtime.session_downloaded,
            session_ratio: runtime.session_ratio,
            elapsed_time: Duration::from_secs(runtime.elapsed_secs),
            current_upload_rate: runtime.current_upload_rate,
            current_download_rate: runtime.current_download_rate,
            average_upload_rate: runtime.average_upload_rate,
            average_download_rate: runtime.average_download_rate,
            upload_progress: runtime.upload_progress,
            download_progress: runtime.download_progress,
            ratio_progress: runtime.ratio_progress,
            seed_time_progress: runtime.seed_time_progress,
            effective_stop_at_ratio: runtime.effective_stop_at_ratio,
            eta_ratio: runtime.eta_ratio_secs.map(Duration::from_secs),
            eta_uploaded: runtime.eta_uploaded_secs.map(Duration::from_secs),
            eta_seed_time: runtime.eta_seed_time_secs.map(Duration::from_secs),
            eta_download_completion: runtime.eta_download_completion_secs.map(Duration::from_secs),
            upload_rate_history: Vec::new(),
            download_rate_history: Vec::new(),
            ratio_history: Vec::new(),
            history_timestamps: Vec::new(),
            last_announce: None,
            next_announce: None,
            announce_count: runtime.announce_count,
            stop_condition_met: runtime.stop_condition_met,
            post_stop_action: runtime.post_stop_action.unwrap_or(fallback_post_stop_action),
            delete_torrent_file: runtime.delete_torrent_file,
        }
    }
}

impl EventBroadcaster for AppState {
    fn subscribe_logs(&self) -> broadcast::Receiver<LogEvent> {
        self.log_sender.subscribe()
    }

    fn subscribe_instance_events(&self) -> broadcast::Receiver<InstanceEvent> {
        self.instance_sender.subscribe()
    }

    fn emit_instance_event(&self, event: InstanceEvent) {
        let _ = self.instance_sender.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::InstanceLifecycle;
    use rustatio_core::{ClientType, FakerConfig, PostStopAction, PresetSettings, ProxySettings};

    fn torrent() -> rustatio_core::TorrentInfo {
        torrent_with_hash(7)
    }

    fn torrent_with_hash(byte: u8) -> rustatio_core::TorrentInfo {
        rustatio_core::TorrentInfo {
            info_hash: [byte; 20],
            announce: "https://tracker.test/announce".to_string(),
            announce_list: None,
            name: "sample".to_string(),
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

    async fn set_instance_state(
        state: &AppState,
        id: &str,
        faker_state: rustatio_core::FakerState,
    ) {
        let instances = state.instances.read().await;
        let instance = instances.get(id);
        assert!(instance.is_some());
        if let Some(instance) = instance {
            let mut stats = instance.faker.stats_snapshot();
            stats.state = faker_state;
            instance.faker.restore_snapshot(stats).await;
        }
    }

    async fn insert_test_instance(
        state: &AppState,
        id: &str,
        torrent: rustatio_core::TorrentInfo,
        source: InstanceSource,
    ) {
        let context =
            InstanceBuildContext::new(id, torrent, rustatio_core::FakerConfig::default(), source);
        let existing = ExistingInstanceState {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            created_at: 0,
            source,
            tags: Vec::new(),
            completion_percent: None,
        };
        let instance =
            state.build_instance(context, rustatio_core::FakerConfig::default(), existing).await;
        assert!(instance.is_ok());
        if let Ok(instance) = instance {
            state.instances.write().await.insert(id.to_string(), instance);
        }
    }

    #[tokio::test]
    async fn restart_restores_running_state_before_contacting_trackers() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_string_lossy();
        let state = AppState::new(&path);
        insert_test_instance(&state, "active", torrent(), InstanceSource::Manual).await;
        set_instance_state(&state, "active", rustatio_core::FakerState::Running).await;
        state.save_state().await.map_err(anyhow::Error::msg)?;
        set_instance_state(&state, "active", rustatio_core::FakerState::Stopped).await;

        let restored = AppState::new(&path);
        let (_, pending) = restored.restore().await;
        assert_eq!(pending, ["active"]);
        assert_eq!(restored.pending_restores().await, pending);
        set_instance_state(&restored, "active", rustatio_core::FakerState::Stopped).await;
        assert_eq!(restored.pending_restores().await, Vec::<String>::new());
        restored.resume_saved(pending).await;
        let instances = restored.instances.read().await;
        let stats = instances
            .get("active")
            .ok_or_else(|| anyhow::anyhow!("missing"))?
            .faker
            .stats_snapshot();
        assert!(matches!(stats.state, rustatio_core::FakerState::Stopped));
        assert_eq!(stats.announce_count, 0);
        Ok(())
    }

    #[tokio::test]
    async fn slow_saves_do_not_block_instances_or_lose_newer_changes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let state = AppState::new(&dir.path().to_string_lossy());
        insert_test_instance(&state, "first", torrent(), InstanceSource::Manual).await;

        let disk = state.persistence.block_writes().await;
        let spawn_save = || {
            let state = state.clone();
            tokio::spawn(async move { state.save_state().await })
        };
        let older = spawn_save();
        tokio::task::yield_now().await;

        let instances = tokio::time::timeout(Duration::from_secs(1), state.instances.write()).await;
        assert!(instances.is_ok(), "a pending disk write must not hold the instances lock");
        drop(instances);

        insert_test_instance(&state, "second", torrent_with_hash(8), InstanceSource::Manual).await;
        let newer = spawn_save();
        tokio::task::yield_now().await;
        drop(disk);
        older.await?.map_err(anyhow::Error::msg)?;
        newer.await?.map_err(anyhow::Error::msg)?;

        let saved = state.persistence.load().await;
        let ids: BTreeSet<_> = saved.instances.into_keys().collect();
        assert_eq!(ids, BTreeSet::from(["first".to_string(), "second".to_string()]));
        Ok(())
    }

    #[tokio::test]
    async fn deleting_during_a_slow_create_save_keeps_event_order() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let state = AppState::new(&dir.path().to_string_lossy());
        let mut events = state.subscribe_instance_events();

        let disk = state.persistence.block_writes().await;
        let create = state.create_instance("a", torrent(), FakerConfig::default());
        tokio::pin!(create);
        while !state.instance_exists("a").await {
            assert!(futures::poll!(&mut create).is_pending());
            tokio::task::yield_now().await;
        }

        let delete = state.delete_instance("a", true);
        tokio::pin!(delete);
        while state.instance_exists("a").await {
            assert!(futures::poll!(&mut delete).is_pending());
            tokio::task::yield_now().await;
        }

        drop(disk);
        let (created, deleted) = tokio::join!(create, delete);
        created.map_err(anyhow::Error::msg)?;
        deleted.map_err(anyhow::Error::msg)?;

        assert!(matches!(events.try_recv()?, InstanceEvent::Created { id, .. } if id == "a"));
        assert!(matches!(events.try_recv()?, InstanceEvent::Deleted { id } if id == "a"));
        assert!(events.try_recv().is_err());
        Ok(())
    }

    #[tokio::test]
    async fn restore_refreshes_listener_after_port_changes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let state = AppState::new(&dir.path().to_string_lossy());
        state
            .attach_peer_listener(Arc::new(tokio::sync::Mutex::new(
                rustatio_core::PeerListenerService::new(),
            )))
            .await;
        for (id, port) in [("a", 5001), ("b", 5002)] {
            insert_test_instance(&state, id, torrent(), InstanceSource::Manual).await;
            set_instance_state(&state, id, rustatio_core::FakerState::Paused).await;
            let mut instances = state.instances.write().await;
            let instance = instances.get_mut(id).ok_or_else(|| anyhow::anyhow!("missing"))?;
            instance.config.port = port;
            instance.config.vpn_port_sync = false;
        }
        state.resume_saved(vec!["a".into(), "b".into()]).await;
        assert!(state.peer_listener_status().await.last_error.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn apply_vpn_forwarded_port_updates_only_synced_instances() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let synced = rustatio_core::FakerConfig {
            vpn_port_sync: true,
            port: 6881,
            ..FakerConfig::default()
        };

        let fixed = rustatio_core::FakerConfig {
            vpn_port_sync: false,
            port: 60000,
            ..FakerConfig::default()
        };

        let created_synced = state.create_instance("synced", torrent(), synced).await;
        assert!(created_synced.is_ok());
        let created_fixed = state.create_instance("fixed", torrent_with_hash(8), fixed).await;
        assert!(created_fixed.is_ok());

        let applied = state.apply_vpn_forwarded_port(51413).await;
        assert!(applied.is_ok());
        assert_eq!(applied.unwrap_or_default(), 1);

        let instances = state.list_instances().await;
        let synced_inst = instances.iter().find(|inst| inst.id == "synced");
        assert!(synced_inst.is_some());
        assert_eq!(synced_inst.map(|inst| inst.config.port), Some(51413));

        let fixed_inst = instances.iter().find(|inst| inst.id == "fixed");
        assert!(fixed_inst.is_some());
        assert_eq!(fixed_inst.map(|inst| inst.config.port), Some(60000));
    }

    #[tokio::test]
    async fn effective_default_config_uses_forwarded_port_when_sync_enabled() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let config = rustatio_core::FakerConfig {
            vpn_port_sync: true,
            port: 6881,
            ..FakerConfig::default()
        };

        let saved = state.set_default_config(Some(config)).await;
        assert!(saved.is_ok());
        state.set_current_forwarded_port(Some(45123));

        let effective = state.get_effective_default_config().await;
        assert!(effective.vpn_port_sync);
        assert_eq!(effective.port, 45123);
    }

    #[tokio::test]
    async fn effective_default_config_sets_client_version_from_catalog() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let Some(temp) = temp.ok() else { return };
        let state = AppState::new(&temp.path().to_string_lossy());

        let config = rustatio_core::FakerConfig {
            client_type: ClientType::QBittorrent,
            client_version: None,
            ..FakerConfig::default()
        };

        let saved = state.set_default_config(Some(config)).await;
        assert!(saved.is_ok());

        let effective = state.get_effective_default_config().await;
        assert_eq!(effective.client_version.as_deref(), Some("5.3.1"));
    }

    #[tokio::test]
    async fn update_instance_config_uses_forwarded_port_when_sync_enabled() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let config = rustatio_core::FakerConfig {
            vpn_port_sync: true,
            port: 6881,
            ..FakerConfig::default()
        };

        let created = state.create_instance("synced", torrent(), config).await;
        assert!(created.is_ok());

        state.set_current_forwarded_port(Some(51413));

        let updated = state
            .update_instance_config(
                "synced",
                rustatio_core::FakerConfig {
                    vpn_port_sync: true,
                    port: 6881,
                    ..FakerConfig::default()
                },
            )
            .await;
        assert!(updated.is_ok());

        let instances = state.list_instances().await;
        let synced_inst = instances.iter().find(|inst| inst.id == "synced");
        assert!(synced_inst.is_some());
        assert_eq!(synced_inst.map(|inst| inst.config.port), Some(51413));
    }

    #[tokio::test]
    async fn update_instance_config_only_persists_vpn_sync_flag() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let created =
            state.create_instance("synced", torrent(), rustatio_core::FakerConfig::default()).await;
        assert!(created.is_ok());

        state.set_current_forwarded_port(Some(51413));

        let updated = state
            .update_instance_config_only(
                "synced",
                rustatio_core::FakerConfig {
                    vpn_port_sync: true,
                    port: 6881,
                    ..FakerConfig::default()
                },
            )
            .await;
        assert!(updated.is_ok());

        let reloaded = state.persistence.load().await;
        let persisted = reloaded.instances.get("synced");
        assert!(persisted.is_some());
        assert_eq!(persisted.map(|inst| inst.config.vpn_port_sync), Some(true));
        assert_eq!(persisted.map(|inst| inst.config.port), Some(51413));
        assert_eq!(persisted.and_then(|inst| inst.config.client_version.as_deref()), Some("5.3.1"));
    }

    #[tokio::test]
    async fn apply_vpn_forwarded_port_updates_running_instance_port_immediately() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let created = state
            .create_instance(
                "synced",
                torrent(),
                rustatio_core::FakerConfig {
                    vpn_port_sync: true,
                    port: 40000,
                    ..FakerConfig::default()
                },
            )
            .await;
        assert!(created.is_ok());

        let started = state.start_instance("synced").await;
        assert!(started.is_ok());

        let applied = state.apply_vpn_forwarded_port(51413).await;
        assert!(applied.is_ok());
        assert_eq!(applied.unwrap_or_default(), 1);

        let instances = state.list_instances().await;
        let synced_inst = instances.iter().find(|inst| inst.id == "synced");
        assert!(synced_inst.is_some());
        assert_eq!(synced_inst.map(|inst| inst.config.port), Some(51413));
    }

    #[tokio::test]
    async fn desired_peer_port_rejects_mixed_forwarded_and_manual_active_ports() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let created_synced = state
            .create_instance(
                "synced",
                torrent(),
                rustatio_core::FakerConfig {
                    vpn_port_sync: true,
                    port: 64429,
                    ..FakerConfig::default()
                },
            )
            .await;
        assert!(created_synced.is_ok());

        let created_manual = state
            .create_instance(
                "manual",
                torrent_with_hash(8),
                rustatio_core::FakerConfig {
                    vpn_port_sync: false,
                    port: 50000,
                    ..FakerConfig::default()
                },
            )
            .await;
        assert!(created_manual.is_ok());

        set_instance_state(&state, "synced", rustatio_core::FakerState::Running).await;
        set_instance_state(&state, "manual", rustatio_core::FakerState::Running).await;
        state.set_current_forwarded_port(Some(53226));

        let desired = state.desired_peer_port_from_instances().await;
        assert!(desired.is_err());
        assert_eq!(
            desired.err(),
            Some("multiple active peer ports configured: 53226, 50000".to_string())
        );
    }

    #[tokio::test]
    async fn save_and_load_restores_paused_runtime_state() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = match temp {
            Ok(value) => value,
            Err(e) => panic!("failed to create tempdir: {e}"),
        };
        let path = temp.path().to_string_lossy().to_string();
        let state = AppState::new(&path);

        let created =
            state.create_instance("paused", torrent(), rustatio_core::FakerConfig::default()).await;
        assert!(created.is_ok());

        {
            let instances = state.instances.read().await;
            let instance = instances.get("paused");
            assert!(instance.is_some());
            if let Some(instance) = instance {
                let mut stats = instance.faker.stats_snapshot();
                stats.state = rustatio_core::FakerState::Paused;
                stats.uploaded = 7_000;
                stats.downloaded = 3_000;
                stats.ratio = 6.8359;
                stats.session_uploaded = 2_000;
                stats.session_downloaded = 500;
                stats.session_ratio = 1.9531;
                stats.elapsed_time = Duration::from_hours(2);
                stats.seed_time_progress = 50.0;
                stats.stop_condition_met = false;
                stats.post_stop_action = PostStopAction::Idle;
                instance.faker.restore_snapshot(stats).await;
            }
        }

        let saved = state.save_state().await;
        assert!(saved.is_ok());

        let restored = AppState::new(&path);
        let (restored_count, _) = restored.restore().await;
        assert_eq!(restored_count, 1);

        let instances = restored.list_instances().await;
        assert_eq!(instances.len(), 1);
        let stats = &instances[0].stats;
        assert!(matches!(stats.state, rustatio_core::FakerState::Paused));
        assert_eq!(stats.uploaded, 7_000);
        assert_eq!(stats.downloaded, 3_000);
        assert_eq!(stats.session_uploaded, 2_000);
        assert_eq!(stats.session_downloaded, 500);
        assert_eq!(stats.elapsed_time.as_secs(), 7200);
        assert_eq!(stats.seed_time_progress, 50.0);
    }

    #[test]
    fn runtime_roundtrip_preserves_workflow_delete_intent() -> anyhow::Result<()> {
        let workflow = serde_json::from_value(serde_json::json!({
            "name": "Remove file",
            "blocks": [{"kind": "update", "next": 1}, {"kind": "delete_file"}]
        }))?;
        let config =
            FakerConfig { workflow: Some(std::sync::Arc::new(workflow)), ..FakerConfig::default() };
        let mut stats = rustatio_core::RatioFaker::stats_from_config(&config);
        stats.state = rustatio_core::FakerState::Stopped;
        stats.stop_condition_met = true;
        stats.post_stop_action = PostStopAction::DeleteInstance;
        stats.delete_torrent_file = true;

        let runtime = AppState::runtime_from_stats(&stats);
        let restored = AppState::stats_from_runtime(&runtime, stats.state, PostStopAction::Idle);
        assert!(restored.stop_condition_met);
        assert!(restored.delete_torrent_file);
        assert_eq!(restored.post_stop_action, PostStopAction::DeleteInstance);

        let legacy = PersistedRuntime { post_stop_action: None, ..runtime };
        let fallback = AppState::stats_from_runtime(&legacy, stats.state, PostStopAction::Idle);
        assert_eq!(fallback.post_stop_action, PostStopAction::Idle);
        Ok(())
    }

    #[tokio::test]
    async fn custom_and_default_presets_persist_to_state_file() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = match temp {
            Ok(value) => value,
            Err(e) => panic!("failed to create tempdir: {e}"),
        };
        let state = AppState::new(&temp.path().to_string_lossy());

        let preset = CustomPreset {
            id: "custom-one".to_string(),
            name: "Custom One".to_string(),
            description: "Saved on server".to_string(),
            icon: "star".to_string(),
            custom: true,
            created_at: "2026-03-24T00:00:00Z".to_string(),
            settings: PresetSettings { upload_rate: Some(123.0), ..PresetSettings::default() },
        };

        let saved_preset = state.upsert_custom_preset(preset.clone()).await;
        assert!(saved_preset.is_ok());

        let default_saved = state
            .set_default_preset(Some(DefaultPreset {
                id: preset.id.clone(),
                name: preset.name.clone(),
                settings: preset.settings.clone(),
            }))
            .await;
        assert!(default_saved.is_ok());

        let persisted = state.persistence.load().await;
        assert_eq!(persisted.custom_presets.len(), 1);
        assert_eq!(persisted.custom_presets[0].id, "custom-one");
        assert_eq!(
            persisted.default_preset.as_ref().map(|item| item.id.as_str()),
            Some("custom-one")
        );
        assert_eq!(
            persisted.default_preset.as_ref().map(|item| item.name.as_str()),
            Some("Custom One")
        );
        assert_eq!(persisted.default_config.as_ref().map(|cfg| cfg.upload_rate), Some(123.0));
    }

    #[tokio::test]
    async fn duplicate_instance_id_ignores_same_id_but_finds_other_instances() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let one =
            state.create_instance("one", torrent(), rustatio_core::FakerConfig::default()).await;
        assert!(one.is_ok());

        let same = state.duplicate_instance_id("one", &[7u8; 20]).await;
        assert!(same.is_none());

        let other = state.duplicate_instance_id("two", &[7u8; 20]).await;
        assert_eq!(other.as_deref(), Some("one"));

        let created =
            state.create_instance("two", torrent(), rustatio_core::FakerConfig::default()).await;
        assert!(
            matches!(created, Err(ServiceError::Duplicate { existing_id }) if existing_id == "one")
        );
    }

    #[tokio::test]
    async fn save_and_load_restores_tracker_error_runtime_state() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = match temp {
            Ok(value) => value,
            Err(e) => panic!("failed to create tempdir: {e}"),
        };
        let path = temp.path().to_string_lossy().to_string();
        let state = AppState::new(&path);

        let created = state
            .create_instance("invalid", torrent(), rustatio_core::FakerConfig::default())
            .await;
        assert!(created.is_ok());

        {
            let instances = state.instances.read().await;
            let instance = instances.get("invalid");
            assert!(instance.is_some());
            if let Some(instance) = instance {
                let mut stats = instance.faker.stats_snapshot();
                stats.state = rustatio_core::FakerState::Stopped;
                stats.tracker_error = Some("Torrent not found on tracker".to_string());
                stats.current_upload_rate = 0.0;
                stats.current_download_rate = 0.0;
                instance.faker.restore_snapshot(stats).await;
            }
        }

        let saved = state.save_state().await;
        assert!(saved.is_ok());

        let restored = AppState::new(&path);
        restored.restore().await;

        let instances = restored.list_instances().await;
        assert_eq!(instances.len(), 1);
        let stats = &instances[0].stats;
        assert!(matches!(stats.state, rustatio_core::FakerState::Stopped));
        assert_eq!(stats.tracker_error.as_deref(), Some("Torrent not found on tracker"));
    }

    #[tokio::test]
    async fn bulk_update_configs_persists_successful_updates() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let created =
            state.create_instance("bulk", torrent(), rustatio_core::FakerConfig::default()).await;
        assert!(created.is_ok());

        let updated = rustatio_core::FakerConfig {
            upload_rate: 333.0,
            port: 51413,
            stop_at_ratio: Some(4.0),
            ..FakerConfig::default()
        };

        let (succeeded, failed) =
            state.bulk_update_configs(vec![("bulk".to_string(), updated.clone())]).await;

        assert_eq!(succeeded, vec!["bulk".to_string()]);
        assert!(failed.is_empty(), "no config updates should fail");

        let persisted = state.persistence.load().await;
        let saved = persisted.instances.get("bulk");
        assert!(saved.is_some());
        let saved = saved.unwrap_or_else(|| unreachable!());
        assert_eq!(saved.config.upload_rate, updated.upload_rate);
        assert_eq!(saved.config.port, updated.port);
        assert_eq!(saved.config.stop_at_ratio, updated.stop_at_ratio);
        assert_eq!(saved.config.client_version.as_deref(), Some("5.3.1"));
    }

    #[tokio::test]
    async fn config_changes_are_pushed_to_subscribers() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        state
            .create_instance("inst", torrent(), FakerConfig::default())
            .await
            .map_err(anyhow::Error::msg)?;
        let mut events = state.subscribe_instance_events();

        let config = FakerConfig { upload_rate: 333.0, ..FakerConfig::default() };
        state
            .update_instance_config_only("inst", config.clone())
            .await
            .map_err(anyhow::Error::msg)?;
        state
            .bulk_update_configs(vec![
                ("inst".to_string(), config.clone()),
                ("missing".to_string(), config),
            ])
            .await;

        for _ in 0..2 {
            let InstanceEvent::Updated { instances } = events.try_recv()? else {
                return Err(anyhow::anyhow!("expected Updated event"));
            };
            assert_eq!(instances.len(), 1);
            assert_eq!(instances[0].id, "inst");
            assert_eq!(instances[0].config.upload_rate, 333.0);
        }
        assert!(events.try_recv().is_err());
        Ok(())
    }

    #[tokio::test]
    async fn bulk_delete_only_removes_selected_instances_after_reload() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok(), "failed to create tempdir");
        let Ok(temp) = temp else {
            return;
        };
        let path = temp.path().to_string_lossy().to_string();
        let state = AppState::new(&path);

        for i in 0..10u8 {
            let created = state
                .create_instance(
                    &format!("inst-{i}"),
                    torrent_with_hash(i + 1),
                    rustatio_core::FakerConfig::default(),
                )
                .await;
            assert!(created.is_ok());
        }

        let ids: Vec<String> = (0..5u8).map(|i| format!("inst-{i}")).collect();
        let (succeeded, failed) = state.delete_instances(&ids, true).await;
        assert_eq!(succeeded.len(), 5, "every selected instance should be deleted");
        assert!(failed.is_empty(), "no delete should fail");

        let restored = AppState::new(&path);
        let (loaded, _) = restored.restore().await;
        assert_eq!(loaded, 5, "only the unselected instances must remain");

        let remaining: BTreeSet<String> =
            restored.list_instances().await.into_iter().map(|inst| inst.id).collect();
        let expected: BTreeSet<String> = (5..10u8).map(|i| format!("inst-{i}")).collect();
        assert_eq!(remaining, expected, "bulk delete must not touch unselected instances");
    }

    #[tokio::test]
    async fn proxy_settings_round_trip_through_saved_state() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let dir = temp.path().to_string_lossy().to_string();

        let state = AppState::new(&dir);
        let settings = rustatio_core::ProxySettings {
            enabled: true,
            url: "socks5h://127.0.0.1:1080".to_string(),
            ..ProxySettings::default()
        };
        assert!(state.set_proxy_settings(settings.clone()).await.is_ok());

        let restored = AppState::new(&dir);
        restored.restore().await;
        assert_eq!(restored.proxy_settings().await, settings);
    }

    #[tokio::test]
    async fn set_proxy_settings_rejects_unsupported_scheme() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let state = AppState::new(&temp.path().to_string_lossy());

        let invalid = rustatio_core::ProxySettings {
            enabled: true,
            url: "ftp://proxy:21".to_string(),
            ..ProxySettings::default()
        };
        assert!(state.set_proxy_settings(invalid).await.is_err());
        assert_eq!(state.proxy_settings().await, rustatio_core::ProxySettings::default());
    }

    #[tokio::test]
    async fn update_instance_source_skips_save_when_source_is_unchanged() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let state = AppState::new(&temp.path().to_string_lossy());
        insert_test_instance(&state, "inst", torrent(), InstanceSource::Manual).await;

        let path = temp.path().join("state.json");
        assert!(!path.exists());

        let updated = state.update_instance_source("inst", InstanceSource::Manual).await;
        assert!(updated.is_ok());
        assert!(!path.exists(), "an unchanged source must not write state");

        let updated = state.update_instance_source("inst", InstanceSource::WatchFolder).await;
        assert!(updated.is_ok());
        assert!(path.exists());

        let saved = state.persistence.load().await;
        assert_eq!(
            saved.instances.get("inst").map(|inst| inst.source),
            Some(InstanceSource::WatchFolder)
        );
    }

    #[tokio::test]
    async fn update_instance_sources_by_info_hash_persists_bulk_change() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let state = AppState::new(&temp.path().to_string_lossy());

        for (id, byte) in [("one", 7), ("two", 8), ("other", 9)] {
            insert_test_instance(&state, id, torrent_with_hash(byte), InstanceSource::Manual).await;
        }

        let updated = state
            .update_instance_sources_by_info_hash(&[[7; 20], [8; 20]], InstanceSource::WatchFolder)
            .await;
        assert!(updated.is_ok());

        let saved = state.persistence.load().await;
        assert_eq!(
            saved.instances.get("one").map(|inst| inst.source),
            Some(InstanceSource::WatchFolder)
        );
        assert_eq!(
            saved.instances.get("two").map(|inst| inst.source),
            Some(InstanceSource::WatchFolder)
        );
        assert_eq!(
            saved.instances.get("other").map(|inst| inst.source),
            Some(InstanceSource::Manual)
        );
    }

    #[tokio::test]
    async fn update_config_paths_resolve_version_and_cumulative_totals() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        insert_test_instance(&state, "inst", torrent(), InstanceSource::Manual).await;
        {
            let mut instances = state.instances.write().await;
            let instance = instances.get_mut("inst").ok_or_else(|| anyhow::anyhow!("missing"))?;
            instance.cumulative_uploaded = 123;
            instance.cumulative_downloaded = 45;
        }

        let config = rustatio_core::FakerConfig {
            client_type: ClientType::QBittorrent,
            client_version: None,
            initial_uploaded: 999,
            initial_downloaded: 888,
            ..FakerConfig::default()
        };
        let prepared = state.prepare_config(config.clone()).await;
        assert_eq!(prepared.client_version.as_deref(), Some("5.3.1"));
        {
            let instances = state.instances.read().await;
            let instance = instances.get("inst").ok_or_else(|| anyhow::anyhow!("missing"))?;
            let faker_config = AppState::faker_config_for_instance(instance, &prepared);
            assert_eq!(faker_config.initial_uploaded, 123);
            assert_eq!(faker_config.initial_downloaded, 45);
        }

        state.update_instance_config_only("inst", config).await.map_err(anyhow::Error::msg)?;
        let instances = state.list_instances().await;
        let updated = instances.first().ok_or_else(|| anyhow::anyhow!("missing"))?;
        assert_eq!(updated.config.client_version.as_deref(), Some("5.3.1"));
        Ok(())
    }

    #[tokio::test]
    async fn create_instance_with_tags_persists_tags_and_emits_created_once() -> anyhow::Result<()>
    {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        let mut events = state.subscribe_instance_events();
        let context = InstanceBuildContext::new(
            "tagged",
            torrent(),
            rustatio_core::FakerConfig::default(),
            InstanceSource::Manual,
        );
        let tags = vec!["one".to_string(), "two".to_string()];
        state
            .create_instance_with_tags(context, tags.clone(), true)
            .await
            .map_err(anyhow::Error::msg)?;

        let event =
            events.try_recv().map_err(|error| anyhow::anyhow!("missing Created event: {error}"))?;
        match event {
            InstanceEvent::Created { id, auto_started, .. } => {
                assert_eq!(id, "tagged");
                assert!(auto_started);
            }
            other => return Err(anyhow::anyhow!("expected Created event, got {other:?}")),
        }
        assert!(matches!(
            events.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        ));

        let raw = std::fs::read_to_string(temp.path().join("state.json"))?;
        let saved: PersistedState = serde_json::from_str(&raw)?;
        let instance =
            saved.instances.get("tagged").ok_or_else(|| anyhow::anyhow!("missing persisted"))?;
        assert_eq!(instance.tags, tags);
        assert_eq!(instance.source, InstanceSource::Manual);
        Ok(())
    }

    #[tokio::test]
    async fn delete_instances_with_metadata_reports_removed_instances() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        insert_test_instance(&state, "manual", torrent_with_hash(1), InstanceSource::Manual).await;
        insert_test_instance(&state, "watch", torrent_with_hash(2), InstanceSource::WatchFolder)
            .await;

        let ids = vec!["manual".to_string(), "watch".to_string(), "missing".to_string()];
        let (deleted, failed) = state.delete_instances_with_metadata(&ids, true).await;
        assert_eq!(deleted.len(), 2);
        assert_eq!(
            deleted[0],
            DeletedInstance {
                id: "manual".to_string(),
                source: InstanceSource::Manual,
                info_hash: [1; 20],
            }
        );
        assert_eq!(
            deleted[1],
            DeletedInstance {
                id: "watch".to_string(),
                source: InstanceSource::WatchFolder,
                info_hash: [2; 20],
            }
        );
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, "missing");

        insert_test_instance(&state, "watch", torrent_with_hash(2), InstanceSource::WatchFolder)
            .await;
        let blocked = state.delete_instance_with_metadata("watch", false).await;
        assert!(matches!(blocked, Err(ServiceError::WatchProtected)));
        assert!(state.instance_exists("watch").await);
        Ok(())
    }
}
