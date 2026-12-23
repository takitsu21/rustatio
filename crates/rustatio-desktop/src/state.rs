use rustatio_core::faker::FakerStats;
use rustatio_core::grid::InstanceSummary;
use rustatio_core::peer_listener::desired_peer_port;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinSet;

use crate::error::AppError;
use crate::persistence;
use crate::persistence::{
    CustomPreset, DefaultPreset, McpSettings, PersistedInstance, PersistedState, WatchSettings,
};

type PeerListenerHandle = Arc<Mutex<rustatio_core::peer_listener::PeerListenerService>>;

struct PersistedMetadata {
    default_config: Option<rustatio_core::faker::FakerConfig>,
    default_preset: Option<DefaultPreset>,
    custom_presets: Vec<CustomPreset>,
    workflows: rustatio_core::workflow::Library,
    watch_settings: Option<WatchSettings>,
    proxy_settings: Option<rustatio_core::proxy::ProxySettings>,
    mcp: McpSettings,
}

pub struct FakerInstance {
    pub faker: Arc<rustatio_core::faker::RatioFakerHandle>,
    pub torrent: Arc<rustatio_core::torrent::TorrentInfo>,
    pub summary: Arc<rustatio_core::torrent::TorrentSummary>,
    pub config: rustatio_core::faker::FakerConfig,
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub tags: Vec<String>,
    pub created_at: u64,
    pub source: rustatio_watch::types::InstanceSource,
}

pub const fn source_label(source: rustatio_watch::types::InstanceSource) -> &'static str {
    rustatio_core::faker::source_label(matches!(
        source,
        rustatio_watch::types::InstanceSource::WatchFolder
    ))
}

pub fn build_summary(id: u32, instance: &FakerInstance, stats: &FakerStats) -> InstanceSummary {
    InstanceSummary {
        tags: instance.tags.clone(),
        source: source_label(instance.source).to_string(),
        created_at: instance.created_at,
        ..InstanceSummary::from_stats(id.to_string(), &instance.summary, stats)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub id: String,
    pub torrent: rustatio_core::torrent::TorrentSummary,
    pub config: rustatio_core::faker::FakerConfig,
    pub stats: rustatio_core::faker::FakerStats,
    pub created_at: u64,
    pub source: String,
    pub tags: Vec<String>,
}

#[derive(Clone, Copy)]
enum ConfigRule {
    /// Refuse to change an active instance.
    StoppedOnly,
    /// Allow active instances and pass their totals to the faker.
    KeepTotals,
}

#[derive(Clone)]
pub struct AppState {
    pub fakers: Arc<RwLock<HashMap<u32, FakerInstance>>>,
    pub catalog: Arc<rustatio_core::torrent::CatalogService>,
    pub next_instance_id: Arc<RwLock<u32>>,
    pub config: Arc<RwLock<rustatio_core::config::AppConfig>>,
    pub http_client: Arc<RwLock<rustatio_core::reqwest::Client>>,
    pub proxy_settings: Arc<RwLock<Option<rustatio_core::proxy::ProxySettings>>>,
    pub watch: Arc<RwLock<Option<crate::watch::DesktopWatchService>>>,
    pub default_config: Arc<RwLock<Option<rustatio_core::faker::FakerConfig>>>,
    pub default_preset: Arc<RwLock<Option<DefaultPreset>>>,
    pub custom_presets: Arc<RwLock<Vec<CustomPreset>>>,
    pub workflows: Arc<RwLock<rustatio_core::workflow::Library>>,
    pub watch_settings: Arc<RwLock<Option<WatchSettings>>>,
    pub mcp_settings: Arc<RwLock<McpSettings>>,
    pub should_exit: Arc<AtomicBool>,
    pub close_prompt_open: Arc<AtomicBool>,
    pub peer_listener: Arc<RwLock<Option<PeerListenerHandle>>>,
    /// Held from snapshot to write, so an older snapshot cannot overwrite a newer one.
    pub save_lock: Arc<Mutex<()>>,
    pub peer_listener_status: Arc<RwLock<rustatio_core::peer_listener::PeerListenerStatus>>,
}

impl AppState {
    pub async fn resolve_client_version(&self, config: &mut rustatio_core::faker::FakerConfig) {
        if config.client_version.is_none() {
            config.client_version = self.catalog.default_version(config.client_type).await;
        }
    }

    pub async fn build_instance(
        &self,
        torrent: rustatio_core::torrent::TorrentInfo,
        mut config: rustatio_core::faker::FakerConfig,
        tags: Vec<String>,
        source: rustatio_watch::types::InstanceSource,
    ) -> Result<FakerInstance, AppError> {
        self.resolve_client_version(&mut config).await;
        let torrent = Arc::new(torrent.without_files());
        let summary = Arc::new(torrent.summary());
        let faker = rustatio_core::faker::RatioFaker::new(
            Arc::clone(&torrent),
            config.clone(),
            Some(self.http_client().await),
        )
        .map_err(AppError::Create)?;

        Ok(FakerInstance {
            faker: Arc::new(rustatio_core::faker::RatioFakerHandle::new(faker)),
            torrent,
            summary,
            config,
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            tags,
            created_at: now_secs(),
            source,
        })
    }

    pub async fn create_torrent_instance(
        &self,
        id: u32,
        torrent: rustatio_core::torrent::TorrentInfo,
        config: rustatio_core::faker::FakerConfig,
        tags: Vec<String>,
    ) -> Result<(), AppError> {
        let source = rustatio_watch::types::InstanceSource::Manual;
        let instance = self.build_instance(torrent, config, tags, source).await?;
        self.fakers.write().await.insert(id, instance);

        if let Err(error) = self.save_state().await {
            self.fakers.write().await.remove(&id);
            return Err(error);
        }
        self.refresh_peer_listener_port().await;
        Ok(())
    }

    pub async fn faker(
        &self,
        id: u32,
    ) -> Result<Arc<rustatio_core::faker::RatioFakerHandle>, AppError> {
        let fakers = self.fakers.read().await;
        fakers.get(&id).map(|item| Arc::clone(&item.faker)).ok_or(AppError::NotFound(id))
    }

    pub async fn attach_peer_listener(&self, listener: PeerListenerHandle) {
        *self.peer_listener.write().await = Some(listener);
        self.refresh_peer_listener_port().await;
    }

    pub async fn set_peer_listener_status(
        &self,
        status: rustatio_core::peer_listener::PeerListenerStatus,
    ) {
        *self.peer_listener_status.write().await = status;
    }

    pub async fn peer_listener_status(&self) -> rustatio_core::peer_listener::PeerListenerStatus {
        self.peer_listener_status.read().await.clone()
    }

    /// Shared HTTP client used for tracker traffic (proxy-aware).
    pub async fn http_client(&self) -> rustatio_core::reqwest::Client {
        self.http_client.read().await.clone()
    }

    /// Current proxy settings (defaults to disabled when unset).
    pub async fn proxy_settings(&self) -> rustatio_core::proxy::ProxySettings {
        self.proxy_settings.read().await.clone().unwrap_or_default()
    }

    pub async fn save_workflows(
        &self,
        library: rustatio_core::workflow::Library,
    ) -> Result<(), AppError> {
        let revision = library.revision.wrapping_add(1);
        let previous = self.workflows.write().await.replace(library).map_err(AppError::Invalid)?;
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

    pub async fn upsert_custom_preset(&self, preset: CustomPreset) -> Result<(), AppError> {
        let previous = self.custom_presets.read().await.clone();
        {
            let mut presets = self.custom_presets.write().await;
            if let Some(existing) = presets.iter_mut().find(|item| item.id == preset.id) {
                *existing = preset;
            } else {
                presets.push(preset);
            }
        }

        if let Err(error) = self.save_state().await {
            *self.custom_presets.write().await = previous;
            return Err(error);
        }
        Ok(())
    }

    pub async fn delete_custom_preset(&self, id: &str) -> Result<(), AppError> {
        let previous = self.custom_presets.read().await.clone();
        self.custom_presets.write().await.retain(|preset| preset.id != id);

        if let Err(error) = self.save_state().await {
            *self.custom_presets.write().await = previous;
            return Err(error);
        }
        Ok(())
    }

    pub async fn get_default_preset(&self) -> Option<DefaultPreset> {
        self.default_preset.read().await.clone()
    }

    pub async fn set_default_preset(&self, preset: Option<DefaultPreset>) -> Result<(), AppError> {
        let previous_preset = self.default_preset.read().await.clone();
        let previous_config = self.default_config.read().await.clone();
        *self.default_config.write().await =
            preset.as_ref().map(|value| value.settings.clone().into());
        *self.default_preset.write().await = preset;

        if let Err(error) = self.save_state().await {
            *self.default_preset.write().await = previous_preset;
            *self.default_config.write().await = previous_config;
            return Err(error);
        }
        Ok(())
    }

    /// Validate, persist and apply new proxy settings to the shared client and
    /// all instances.
    pub async fn set_proxy_settings(
        &self,
        settings: rustatio_core::proxy::ProxySettings,
    ) -> Result<(), AppError> {
        settings.validate().map_err(AppError::Invalid)?;

        let proxy = settings.is_configured().then_some(&settings);
        let client = rustatio_core::proxy::build_client(proxy).map_err(AppError::Invalid)?;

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

    async fn apply_http_client(&self, client: rustatio_core::reqwest::Client) {
        let fakers: Vec<Arc<rustatio_core::faker::RatioFakerHandle>> = {
            let instances = self.fakers.read().await;
            instances.values().map(|instance| Arc::clone(&instance.faker)).collect()
        };

        for faker in fakers {
            if let Err(err) = faker.set_http_client(Some(client.clone())).await {
                log::warn!("Failed to apply proxy settings to an instance: {err}");
            }
        }
    }

    async fn desired_peer_port_from_instances(&self) -> Result<Option<u16>, String> {
        let fakers = self.fakers.read().await;
        let ports: BTreeSet<u16> = fakers
            .values()
            .filter(|instance| instance.faker.stats_snapshot().state.is_active())
            .map(|instance| instance.config.port)
            .collect();
        desired_peer_port(None, &ports)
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
                log::warn!("Peer listener disabled: {err}");
                listener.lock().await.set_desired_port(None);
                let current = self.peer_listener_status().await;
                self.set_peer_listener_status(rustatio_core::peer_listener::PeerListenerStatus {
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

    pub async fn build_persisted_state(&self) -> PersistedState {
        let fakers = self.fakers.read().await;
        let next_id = *self.next_instance_id.read().await;
        let meta = PersistedMetadata {
            default_config: self.default_config.read().await.clone(),
            default_preset: self.default_preset.read().await.clone(),
            custom_presets: self.custom_presets.read().await.clone(),
            workflows: self.workflows.read().await.clone(),
            watch_settings: self.watch_settings.read().await.clone(),
            proxy_settings: self.proxy_settings.read().await.clone(),
            mcp: self.mcp_settings.read().await.clone(),
        };
        build_persisted_snapshot(&fakers, next_id, meta, persistence::now_timestamp())
    }

    pub fn build_persisted_state_blocking(&self) -> PersistedState {
        let fakers = self.fakers.blocking_read();
        let next_id = *self.next_instance_id.blocking_read();
        let meta = PersistedMetadata {
            default_config: self.default_config.blocking_read().clone(),
            default_preset: self.default_preset.blocking_read().clone(),
            custom_presets: self.custom_presets.blocking_read().clone(),
            workflows: self.workflows.blocking_read().clone(),
            watch_settings: self.watch_settings.blocking_read().clone(),
            proxy_settings: self.proxy_settings.blocking_read().clone(),
            mcp: self.mcp_settings.blocking_read().clone(),
        };
        build_persisted_snapshot(&fakers, next_id, meta, persistence::now_timestamp())
    }

    pub async fn save_state(&self) -> Result<(), AppError> {
        let _saving = self.save_lock.lock().await;
        let persisted = self.build_persisted_state().await;
        persistence::save_state(&persisted).map_err(AppError::Persistence)
    }

    /// Save a change that is already applied. The periodic save retries on failure.
    pub async fn save_applied_change(&self) {
        if let Err(error) = self.save_state().await {
            log::warn!("Failed to save state, will retry: {error}");
        }
    }

    pub async fn set_tags(&self, id: u32, tags: Vec<String>) -> Result<(), AppError> {
        self.fakers.write().await.get_mut(&id).ok_or(AppError::NotFound(id))?.tags = tags;
        self.save_applied_change().await;
        Ok(())
    }

    /// Remove then add tags on several instances. Returns how many were found.
    pub async fn change_tags(&self, ids: &[u32], add: &[String], remove: &[String]) -> u32 {
        let mut updated = 0;
        {
            let mut fakers = self.fakers.write().await;
            for id in ids {
                let Some(instance) = fakers.get_mut(id) else { continue };
                instance.tags.retain(|tag| !remove.contains(tag));
                for tag in add {
                    if !instance.tags.contains(tag) {
                        instance.tags.push(tag.clone());
                    }
                }
                updated += 1;
            }
        }
        if updated > 0 {
            self.save_applied_change().await;
        }
        updated
    }

    /// Delete several instances at once, including watch folder ones, and save once.
    /// Returns the deleted ids and the ids that were not found.
    pub async fn delete_instances(&self, ids: Vec<u32>) -> (Vec<u32>, Vec<u32>) {
        let mut tasks = JoinSet::new();
        for id in ids {
            let state = self.clone();
            tasks.spawn(async move { (id, state.delete_instance(id, true).await) });
        }

        let mut deleted = Vec::new();
        let mut missing = Vec::new();
        while let Some(result) = tasks.join_next().await {
            match result {
                Ok((id, Ok((true, _)))) => deleted.push(id),
                Ok((id, _)) => missing.push(id),
                Err(error) => log::error!("Grid delete join error: {error}"),
            }
        }
        if !deleted.is_empty() {
            self.save_applied_change().await;
        }
        (deleted, missing)
    }

    /// Change the config of a stopped instance and save it. Restores the old one if saving fails.
    pub async fn apply_instance_config(
        &self,
        id: u32,
        config: rustatio_core::faker::FakerConfig,
    ) -> Result<(), AppError> {
        let old_config = self.replace_config(id, config, ConfigRule::StoppedOnly).await?;

        if let Err(error) = self.save_state().await {
            if let Some(instance) = self.fakers.write().await.get_mut(&id) {
                instance.config = old_config.clone();
                let client = self.http_client().await;
                if let Err(restore) = instance.faker.update_config(old_config, Some(client)).await {
                    return Err(AppError::Persistence(format!(
                        "{error}; rollback failed while restoring previous config: {restore}"
                    )));
                }
            }
            return Err(error);
        }

        self.refresh_peer_listener_port().await;
        Ok(())
    }

    /// Change the config of an instance even while it runs. The caller saves and
    /// refreshes the peer port once for the whole batch.
    pub async fn apply_live_config(
        &self,
        id: u32,
        config: rustatio_core::faker::FakerConfig,
    ) -> Result<(), AppError> {
        self.replace_config(id, config, ConfigRule::KeepTotals).await.map(|_| ())
    }

    /// Returns the previous config.
    async fn replace_config(
        &self,
        id: u32,
        mut config: rustatio_core::faker::FakerConfig,
        rule: ConfigRule,
    ) -> Result<rustatio_core::faker::FakerConfig, AppError> {
        self.resolve_client_version(&mut config).await;
        let client = self.http_client().await;
        let mut fakers = self.fakers.write().await;
        let instance = fakers.get_mut(&id).ok_or(AppError::NotFound(id))?;

        let mut faker_config = config.clone();
        match rule {
            ConfigRule::StoppedOnly => {
                if instance.faker.stats_snapshot().state.is_active() {
                    return Err(AppError::Running);
                }
            }
            ConfigRule::KeepTotals => {
                faker_config.initial_uploaded = instance.cumulative_uploaded;
                faker_config.initial_downloaded = instance.cumulative_downloaded;
            }
        }

        instance
            .faker
            .update_config(faker_config, Some(client))
            .await
            .map_err(AppError::UpdateConfig)?;
        Ok(std::mem::replace(&mut instance.config, config))
    }

    pub async fn delete_instance(
        &self,
        instance_id: u32,
        force: bool,
    ) -> Result<(bool, Option<String>), AppError> {
        let removed = {
            let mut fakers = self.fakers.write().await;
            match fakers.get(&instance_id) {
                Some(instance)
                    if matches!(
                        instance.source,
                        rustatio_watch::types::InstanceSource::WatchFolder
                    ) && !force =>
                {
                    return Err(AppError::WatchProtected);
                }
                Some(_) => fakers.remove(&instance_id),
                None => None,
            }
        };

        let Some(instance) = removed else {
            return Ok((false, None));
        };

        if force && matches!(instance.source, rustatio_watch::types::InstanceSource::WatchFolder) {
            let info_hash = instance.summary.info_hash;
            let watch_guard = self.watch.read().await;
            if let Some(watch) = watch_guard.as_ref() {
                watch.remove_info_hash(&info_hash).await;
            }
        }

        let stop_error = instance.faker.stop().await.err().map(|error| error.to_string());

        self.refresh_peer_listener_port().await;

        Ok((true, stop_error))
    }
}

fn build_persisted_instance(id: u32, instance: &FakerInstance, now: u64) -> PersistedInstance {
    let stats = instance.faker.stats_snapshot();
    let mut config = instance.config.clone();
    config.completion_percent = stats.torrent_completion;

    PersistedInstance {
        id,
        torrent: (*instance.summary).clone(),
        config,
        cumulative_uploaded: stats.uploaded,
        cumulative_downloaded: stats.downloaded,
        state: stats.state,
        created_at: instance.created_at,
        updated_at: now,
        tags: instance.tags.clone(),
        from_watch_folder: matches!(
            instance.source,
            rustatio_watch::types::InstanceSource::WatchFolder
        ),
    }
}

fn build_persisted_snapshot(
    fakers: &HashMap<u32, FakerInstance>,
    next_instance_id: u32,
    meta: PersistedMetadata,
    now: u64,
) -> PersistedState {
    let instances = fakers
        .iter()
        .map(|(id, instance)| (*id, build_persisted_instance(*id, instance, now)))
        .collect();

    PersistedState {
        instances,
        next_instance_id,
        default_config: meta.default_config,
        default_preset: meta.default_preset,
        custom_presets: meta.custom_presets,
        workflows: meta.workflows,
        watch_settings: meta.watch_settings,
        proxy_settings: meta.proxy_settings,
        mcp: meta.mcp,
        version: 1,
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_else(|_| std::time::Duration::from_secs(0))
        .as_secs()
}

#[cfg(test)]
pub fn test_app_state() -> AppState {
    AppState {
        fakers: Arc::new(RwLock::new(HashMap::new())),
        catalog: Arc::new(rustatio_core::torrent::CatalogService::bundled_only()),
        next_instance_id: Arc::new(RwLock::new(1)),
        config: Arc::new(RwLock::new(rustatio_core::config::AppConfig::default())),
        http_client: Arc::new(RwLock::new(rustatio_core::reqwest::Client::new())),
        proxy_settings: Arc::new(RwLock::new(None)),
        watch: Arc::new(RwLock::new(None)),
        default_config: Arc::new(RwLock::new(None)),
        default_preset: Arc::new(RwLock::new(None)),
        custom_presets: Arc::new(RwLock::new(Vec::new())),
        workflows: Arc::new(RwLock::new(rustatio_core::workflow::Library::default())),
        watch_settings: Arc::new(RwLock::new(None)),
        mcp_settings: Arc::new(RwLock::new(McpSettings::default())),
        should_exit: Arc::new(AtomicBool::new(false)),
        close_prompt_open: Arc::new(AtomicBool::new(false)),
        peer_listener: Arc::new(RwLock::new(None)),
        save_lock: Arc::default(),
        peer_listener_status: Arc::new(RwLock::new(
            rustatio_core::peer_listener::PeerListenerStatus::default(),
        )),
    }
}

/// Points the state file at a temporary folder for one test.
#[cfg(test)]
pub struct StateFile {
    _lock: tokio::sync::MutexGuard<'static, ()>,
    _temp: tempfile::TempDir,
}

#[cfg(test)]
impl StateFile {
    pub async fn new() -> std::io::Result<Self> {
        let lock = persistence::test_state_path_lock().lock().await;
        let temp = tempfile::tempdir()?;
        persistence::set_test_state_file_path(Some(temp.path().join("desktop-state.json")));
        Ok(Self { _lock: lock, _temp: temp })
    }
}

#[cfg(test)]
impl Drop for StateFile {
    fn drop(&mut self) {
        persistence::set_test_state_file_path(None);
    }
}

#[cfg(test)]
mod tests {
    use crate::error::AppError;
    use crate::persistence;
    use crate::persistence::{CustomPreset, DefaultPreset};
    use crate::state::{AppState, FakerInstance, InstanceInfo, StateFile};
    use rustatio_core::faker::{FakerConfig, PresetSettings};
    use rustatio_core::proxy::ProxySettings;
    use rustatio_watch::types::InstanceSource;
    use std::sync::Arc;

    fn torrent() -> rustatio_core::torrent::TorrentInfo {
        rustatio_core::torrent::TorrentInfo {
            info_hash: [3u8; 20],
            announce: "https://tracker.test/announce".to_string(),
            announce_list: None,
            name: "saved-torrent".to_string(),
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

    fn app_state() -> AppState {
        crate::state::test_app_state()
    }

    async fn insert_instance(state: &AppState, id: u32, config: rustatio_core::faker::FakerConfig) {
        let info = torrent();
        let torrent = Arc::new(info.clone());
        let summary = Arc::new(info.summary());
        let faker = rustatio_core::faker::RatioFaker::new(
            Arc::clone(&torrent),
            config.clone(),
            Some(state.http_client().await),
        );
        assert!(faker.is_ok());
        let faker = faker.unwrap_or_else(|_| unreachable!());

        state.fakers.write().await.insert(
            id,
            FakerInstance {
                faker: Arc::new(rustatio_core::faker::RatioFakerHandle::new(faker)),
                torrent,
                summary,
                config,
                cumulative_uploaded: 0,
                cumulative_downloaded: 0,
                tags: vec!["alpha".to_string()],
                created_at: 7,
                source: InstanceSource::WatchFolder,
            },
        );
    }

    #[test]
    fn labels_map_states_and_sources() {
        let label = |stats: &rustatio_core::faker::FakerStats| {
            rustatio_core::faker::faker_state_label(stats.state, stats.is_idling)
        };
        let mut stats = rustatio_core::faker::RatioFaker::stats_from_config(
            &rustatio_core::faker::FakerConfig::default(),
        );
        stats.state = rustatio_core::faker::FakerState::Paused;
        stats.is_idling = true;
        assert_eq!(label(&stats), "paused");

        stats.state = rustatio_core::faker::FakerState::Running;
        stats.is_idling = true;
        assert_eq!(label(&stats), "idle");

        stats.state = rustatio_core::faker::FakerState::Running;
        stats.is_idling = false;
        assert_eq!(label(&stats), "running");
        assert_eq!(
            label(&rustatio_core::faker::RatioFaker::stats_from_config(
                &rustatio_core::faker::FakerConfig::default()
            )),
            "stopped"
        );

        assert_eq!(crate::state::source_label(InstanceSource::Manual), "manual");
        assert_eq!(crate::state::source_label(InstanceSource::WatchFolder), "watch_folder");
    }

    #[tokio::test]
    async fn build_summary_exposes_instance_metadata_and_source() {
        let state = app_state();
        insert_instance(&state, 5, rustatio_core::faker::FakerConfig::default()).await;

        let fakers = state.fakers.read().await;
        assert!(fakers.contains_key(&5));
        let Some(instance) = fakers.get(&5) else {
            return;
        };

        let summary =
            instance.faker.with_stats(|stats| crate::state::build_summary(5, instance, stats));

        assert_eq!(summary.id, "5");
        assert_eq!(summary.name, "saved-torrent");
        assert_eq!(summary.info_hash, "0303030303030303030303030303030303030303");
        assert_eq!(summary.primary_tracker_host.as_deref(), Some("tracker.test"));
        assert_eq!(summary.state, "stopped");
        assert_eq!(summary.source, "watch_folder");
        assert_eq!(summary.tags, vec!["alpha".to_string()]);
        assert_eq!(summary.total_size, 1024);
        assert_eq!(summary.created_at, 7);
    }

    #[tokio::test]
    async fn build_persisted_state_keeps_instance_config_as_source_of_truth() {
        let state = app_state();
        let config = rustatio_core::faker::FakerConfig {
            upload_rate: 321.0,
            port: 51413,
            stop_at_ratio: Some(3.5),
            ..FakerConfig::default()
        };

        insert_instance(&state, 5, config.clone()).await;

        let persisted = state.build_persisted_state().await;
        assert_eq!(persisted.instances.len(), 1);

        let saved = persisted.instances.get(&5);
        assert!(saved.is_some());
        let saved = saved.unwrap_or_else(|| unreachable!());
        assert_eq!(saved.config.upload_rate, config.upload_rate);
        assert_eq!(saved.config.port, config.port);
        assert_eq!(saved.config.stop_at_ratio, config.stop_at_ratio);
        assert!(saved.from_watch_folder);
        assert_eq!(saved.tags, vec!["alpha".to_string()]);
    }

    #[tokio::test]
    async fn build_persisted_state_blocking_matches_async_snapshot() {
        let state = app_state();
        let config = rustatio_core::faker::FakerConfig {
            upload_rate: 321.0,
            port: 51413,
            stop_at_ratio: Some(3.5),
            ..FakerConfig::default()
        };

        insert_instance(&state, 5, config).await;

        let async_state = state.build_persisted_state().await;
        let blocking_state = tokio::task::spawn_blocking({
            let state = state.clone();
            move || state.build_persisted_state_blocking()
        })
        .await;
        assert!(blocking_state.is_ok());
        let blocking_state = blocking_state.unwrap_or_else(|_| unreachable!());

        assert_eq!(blocking_state.next_instance_id, async_state.next_instance_id);
        assert_eq!(blocking_state.version, async_state.version);

        let async_default = serde_json::to_value(async_state.default_config);
        assert!(async_default.is_ok());
        let async_default = async_default.unwrap_or_else(|_| unreachable!());

        let blocking_default = serde_json::to_value(blocking_state.default_config);
        assert!(blocking_default.is_ok());
        let blocking_default = blocking_default.unwrap_or_else(|_| unreachable!());
        assert_eq!(blocking_default, async_default);

        let async_watch = serde_json::to_value(async_state.watch_settings);
        assert!(async_watch.is_ok());
        let async_watch = async_watch.unwrap_or_else(|_| unreachable!());

        let blocking_watch = serde_json::to_value(blocking_state.watch_settings);
        assert!(blocking_watch.is_ok());
        let blocking_watch = blocking_watch.unwrap_or_else(|_| unreachable!());
        assert_eq!(blocking_watch, async_watch);

        let async_instance = async_state.instances.get(&5);
        assert!(async_instance.is_some());
        let async_instance = async_instance.unwrap_or_else(|| unreachable!());

        let blocking_instance = blocking_state.instances.get(&5);
        assert!(blocking_instance.is_some());
        let blocking_instance = blocking_instance.unwrap_or_else(|| unreachable!());

        assert_eq!(blocking_instance.id, async_instance.id);
        assert_eq!(blocking_instance.cumulative_uploaded, async_instance.cumulative_uploaded);
        assert_eq!(blocking_instance.cumulative_downloaded, async_instance.cumulative_downloaded);
        assert_eq!(blocking_instance.created_at, async_instance.created_at);
        assert_eq!(blocking_instance.tags, async_instance.tags);
        assert_eq!(blocking_instance.from_watch_folder, async_instance.from_watch_folder);
        assert!(blocking_instance.updated_at >= async_instance.updated_at);
        assert!(blocking_instance.updated_at <= async_instance.updated_at.saturating_add(1));

        let async_torrent = serde_json::to_value(&async_instance.torrent);
        assert!(async_torrent.is_ok());
        let async_torrent = async_torrent.unwrap_or_else(|_| unreachable!());

        let blocking_torrent = serde_json::to_value(&blocking_instance.torrent);
        assert!(blocking_torrent.is_ok());
        let blocking_torrent = blocking_torrent.unwrap_or_else(|_| unreachable!());
        assert_eq!(blocking_torrent, async_torrent);

        let async_config = serde_json::to_value(&async_instance.config);
        assert!(async_config.is_ok());
        let async_config = async_config.unwrap_or_else(|_| unreachable!());

        let blocking_config = serde_json::to_value(&blocking_instance.config);
        assert!(blocking_config.is_ok());
        let blocking_config = blocking_config.unwrap_or_else(|_| unreachable!());
        assert_eq!(blocking_config, async_config);

        let async_state_value = serde_json::to_value(async_instance.state);
        assert!(async_state_value.is_ok());
        let async_state_value = async_state_value.unwrap_or_else(|_| unreachable!());

        let blocking_state_value = serde_json::to_value(blocking_instance.state);
        assert!(blocking_state_value.is_ok());
        let blocking_state_value = blocking_state_value.unwrap_or_else(|_| unreachable!());
        assert_eq!(blocking_state_value, async_state_value);
    }

    #[test]
    fn instance_info_serializes_server_style_shape() {
        let info = InstanceInfo {
            id: "5".to_string(),
            torrent: torrent().summary(),
            config: rustatio_core::faker::FakerConfig::default(),
            stats: rustatio_core::faker::RatioFaker::stats_from_config(
                &rustatio_core::faker::FakerConfig::default(),
            ),
            created_at: 7,
            source: "watch_folder".to_string(),
            tags: vec!["alpha".to_string()],
        };

        let json = serde_json::to_value(info);
        assert!(json.is_ok());
        let json = json.unwrap_or_else(|_| unreachable!());

        assert_eq!(json.get("id").and_then(serde_json::Value::as_str), Some("5"));
        assert!(json.get("torrent").is_some());
        assert!(json.get("config").is_some());
        assert!(json.get("stats").is_some());
        assert_eq!(json.get("source").and_then(serde_json::Value::as_str), Some("watch_folder"));
    }

    #[tokio::test]
    async fn presets_persist_to_state_file() {
        let _guard = persistence::test_state_path_lock().lock().await;
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let path = temp.path().join("desktop-state.json");
        persistence::set_test_state_file_path(Some(path));

        let state = app_state();
        let preset = CustomPreset {
            id: "custom-test".to_string(),
            name: "Safe preset".to_string(),
            description: "Test preset".to_string(),
            icon: "star".to_string(),
            custom: true,
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            settings: PresetSettings { upload_rate: Some(123.0), ..PresetSettings::default() },
        };
        let saved = state.upsert_custom_preset(preset.clone()).await;
        assert!(saved.is_ok());

        let default = DefaultPreset {
            id: preset.id.clone(),
            name: preset.name.clone(),
            settings: preset.settings.clone(),
        };
        let default_saved = state.set_default_preset(Some(default)).await;
        assert!(default_saved.is_ok());

        let persisted = persistence::load_state();
        assert_eq!(persisted.custom_presets.len(), 1);
        assert_eq!(persisted.custom_presets[0].id, "custom-test");
        assert_eq!(
            persisted.default_preset.as_ref().map(|item| item.id.as_str()),
            Some("custom-test")
        );

        persistence::set_test_state_file_path(None);
    }

    #[tokio::test]
    async fn apply_instance_config_saves_updated_state_immediately() {
        let _guard = persistence::test_state_path_lock().lock().await;
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let path = temp.path().join("desktop-state.json");
        persistence::set_test_state_file_path(Some(path));

        let state = app_state();
        insert_instance(&state, 5, rustatio_core::faker::FakerConfig::default()).await;

        let updated = rustatio_core::faker::FakerConfig {
            upload_rate: 444.0,
            download_rate: 222.0,
            port: 51413,
            stop_at_ratio: Some(4.0),
            ..FakerConfig::default()
        };

        let result = state.apply_instance_config(5, updated.clone()).await;
        assert!(result.is_ok());

        let persisted = persistence::load_state();
        let saved = persisted.instances.get(&5);
        assert!(saved.is_some());
        let saved = saved.unwrap_or_else(|| unreachable!());
        assert_eq!(saved.config.upload_rate, updated.upload_rate);
        assert_eq!(saved.config.port, updated.port);
        assert_eq!(saved.config.stop_at_ratio, updated.stop_at_ratio);

        persistence::set_test_state_file_path(None);
    }

    #[tokio::test]
    async fn apply_instance_config_rolls_back_when_save_fails() {
        let _guard = persistence::test_state_path_lock().lock().await;
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let blocker = temp.path().join("blocked-parent");
        let blocker_write = std::fs::write(&blocker, b"not a directory");
        assert!(blocker_write.is_ok());
        let path = blocker.join("desktop-state.json");
        persistence::set_test_state_file_path(Some(path));

        let state = app_state();
        let original = rustatio_core::faker::FakerConfig {
            upload_rate: 111.0,
            port: 40000,
            ..FakerConfig::default()
        };
        insert_instance(&state, 5, original.clone()).await;

        let updated = rustatio_core::faker::FakerConfig {
            upload_rate: 444.0,
            port: 51413,
            ..FakerConfig::default()
        };

        let result = state.apply_instance_config(5, updated).await;
        assert!(result.is_err());

        let fakers = state.fakers.read().await;
        let instance = fakers.get(&5);
        assert!(instance.is_some());
        let instance = instance.unwrap_or_else(|| unreachable!());
        assert_eq!(instance.config.upload_rate, original.upload_rate);
        assert_eq!(instance.config.port, original.port);
        assert_eq!(instance.faker.effective_port().await, original.port);

        persistence::set_test_state_file_path(None);
    }

    #[tokio::test]
    async fn save_state_persists_bulk_style_config_changes() {
        let _guard = persistence::test_state_path_lock().lock().await;
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let path = temp.path().join("desktop-state.json");
        persistence::set_test_state_file_path(Some(path));

        let state = app_state();
        let updated = rustatio_core::faker::FakerConfig {
            upload_rate: 777.0,
            port: 42424,
            stop_at_ratio: Some(5.0),
            ..FakerConfig::default()
        };

        insert_instance(&state, 5, rustatio_core::faker::FakerConfig::default()).await;

        {
            let mut fakers = state.fakers.write().await;
            let instance = fakers.get_mut(&5);
            assert!(instance.is_some());
            let instance = instance.unwrap_or_else(|| unreachable!());
            instance.config = updated.clone();
        }

        let saved = state.save_state().await;
        assert!(saved.is_ok());

        let persisted = persistence::load_state();
        let saved = persisted.instances.get(&5);
        assert!(saved.is_some());
        let saved = saved.unwrap_or_else(|| unreachable!());
        assert_eq!(saved.config.upload_rate, updated.upload_rate);
        assert_eq!(saved.config.port, updated.port);
        assert_eq!(saved.config.stop_at_ratio, updated.stop_at_ratio);

        persistence::set_test_state_file_path(None);
    }

    #[tokio::test]
    async fn tag_changes_are_saved_immediately() -> std::io::Result<()> {
        let _file = StateFile::new().await?;
        let state = app_state();
        insert_instance(&state, 5, FakerConfig::default()).await;

        let updated =
            state.change_tags(&[5, 9], &["beta".to_string()], &["alpha".to_string()]).await;
        assert_eq!(updated, 1);
        assert_eq!(persistence::load_state().instances[&5].tags, ["beta"]);

        assert!(state.set_tags(5, vec!["gamma".to_string()]).await.is_ok());
        assert_eq!(persistence::load_state().instances[&5].tags, ["gamma"]);
        assert!(matches!(state.set_tags(9, vec![]).await, Err(AppError::NotFound(9))));
        Ok(())
    }

    #[tokio::test]
    async fn bulk_deletion_is_saved_immediately() -> std::io::Result<()> {
        let _file = StateFile::new().await?;
        let state = app_state();
        insert_instance(&state, 5, FakerConfig::default()).await;
        insert_instance(&state, 6, FakerConfig::default()).await;
        assert!(state.save_state().await.is_ok());

        assert_eq!(state.delete_instances(vec![5, 9]).await, (vec![5], vec![9]));
        let saved = persistence::load_state();
        assert!(!saved.instances.contains_key(&5));
        assert!(saved.instances.contains_key(&6));
        Ok(())
    }

    #[tokio::test]
    async fn waiting_save_writes_the_latest_state() -> std::io::Result<()> {
        let _file = StateFile::new().await?;
        let state = app_state();
        insert_instance(&state, 5, FakerConfig::default()).await;

        let saving = state.save_lock.lock().await;
        let waiting = tokio::spawn({
            let state = state.clone();
            async move { state.save_state().await }
        });
        tokio::task::yield_now().await;
        if let Some(instance) = state.fakers.write().await.get_mut(&5) {
            instance.tags = vec!["newest".to_string()];
        }
        drop(saving);

        assert!(matches!(waiting.await, Ok(Ok(()))));
        assert_eq!(persistence::load_state().instances[&5].tags, ["newest"]);
        Ok(())
    }

    #[tokio::test]
    async fn proxy_settings_are_included_in_persisted_state() {
        let state = app_state();
        let settings = rustatio_core::proxy::ProxySettings {
            enabled: true,
            url: "socks5h://127.0.0.1:1080".to_string(),
            ..ProxySettings::default()
        };
        *state.proxy_settings.write().await = Some(settings.clone());

        let persisted = state.build_persisted_state().await;
        assert_eq!(persisted.proxy_settings, Some(settings.clone()));

        let blocking = tokio::task::spawn_blocking({
            let state = state.clone();
            move || state.build_persisted_state_blocking()
        })
        .await;
        assert!(blocking.is_ok());
        let blocking = blocking.unwrap_or_else(|_| unreachable!());
        assert_eq!(blocking.proxy_settings, Some(settings));
    }

    #[tokio::test]
    async fn delete_instance_requires_force_for_watch_folder_instances() {
        let state = app_state();
        insert_instance(&state, 5, rustatio_core::faker::FakerConfig::default()).await;

        let result = state.delete_instance(5, false).await;
        assert!(matches!(result, Err(AppError::WatchProtected)));
        assert!(state.fakers.read().await.contains_key(&5));

        let result = state.delete_instance(5, true).await;
        assert!(matches!(result, Ok((true, _))));
        assert!(!state.fakers.read().await.contains_key(&5));
    }

    #[tokio::test]
    async fn mcp_settings_are_included_in_persisted_state() {
        let state = app_state();
        *state.mcp_settings.write().await =
            crate::persistence::McpSettings { enabled: true, read_only: true };

        let persisted = state.build_persisted_state().await;
        assert!(persisted.mcp.enabled);
        assert!(persisted.mcp.read_only);

        let blocking = tokio::task::spawn_blocking({
            let state = state.clone();
            move || state.build_persisted_state_blocking()
        })
        .await;
        assert!(blocking.is_ok());
        let blocking = blocking.unwrap_or_else(|_| unreachable!());
        assert!(blocking.mcp.enabled);
        assert!(blocking.mcp.read_only);
    }

    #[tokio::test]
    async fn set_proxy_settings_rejects_invalid_url() {
        let state = app_state();
        let invalid = rustatio_core::proxy::ProxySettings {
            enabled: true,
            url: "ftp://proxy:21".to_string(),
            ..ProxySettings::default()
        };

        assert!(state.set_proxy_settings(invalid).await.is_err());
        assert_eq!(state.proxy_settings().await, rustatio_core::proxy::ProxySettings::default());
    }
}
