use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tokio::sync::{Mutex, RwLock};

use crate::error::AppError;
use crate::instance::FakerInstance;
use crate::peer_port::PeerPort;
use crate::persistence;
use crate::persistence::{PersistedInstance, PersistedState};
use crate::settings::Settings;

#[derive(Clone)]
pub struct AppState {
    pub fakers: Arc<RwLock<HashMap<u32, FakerInstance>>>,
    pub catalog: Arc<rustatio_core::torrent::CatalogService>,
    pub next_instance_id: Arc<RwLock<u32>>,
    pub config: Arc<RwLock<rustatio_core::config::AppConfig>>,
    pub http_client: Arc<RwLock<rustatio_core::proxy::TrackerHttpClient>>,
    pub settings: Settings,
    pub watch: Arc<RwLock<Option<crate::watch::DesktopWatchService>>>,
    pub should_exit: Arc<AtomicBool>,
    pub close_prompt_open: Arc<AtomicBool>,
    pub peer_port: PeerPort,
    /// Held from snapshot to write, so an older snapshot cannot overwrite a newer one.
    pub save_lock: Arc<Mutex<()>>,
}

impl AppState {
    pub async fn build_persisted_state(&self) -> PersistedState {
        let fakers = self.fakers.read().await;
        let next_id = *self.next_instance_id.read().await;
        with_instances(self.settings.snapshot().await, &fakers, next_id)
    }

    pub fn build_persisted_state_blocking(&self) -> PersistedState {
        let fakers = self.fakers.blocking_read();
        let next_id = *self.next_instance_id.blocking_read();
        with_instances(self.settings.snapshot_blocking(), &fakers, next_id)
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
        seed_time_secs: stats.total_seed_time.as_secs(),
        state: stats.state,
        created_at: instance.created_at,
        updated_at: now,
        tags: instance.tags.clone(),
        from_watch_folder: matches!(
            instance.source,
            rustatio_watch::types::InstanceSource::WatchFolder
        ),
        proxy_id: instance.proxy_id.clone(),
    }
}

fn with_instances(
    settings: PersistedState,
    fakers: &HashMap<u32, FakerInstance>,
    next_instance_id: u32,
) -> PersistedState {
    let now = persistence::now_timestamp();
    let instances = fakers
        .iter()
        .map(|(id, instance)| (*id, build_persisted_instance(*id, instance, now)))
        .collect();

    PersistedState { instances, next_instance_id, ..settings }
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
        http_client: Arc::default(),
        settings: Settings::default(),
        watch: Arc::new(RwLock::new(None)),
        should_exit: Arc::new(AtomicBool::new(false)),
        close_prompt_open: Arc::new(AtomicBool::new(false)),
        peer_port: PeerPort::default(),
        save_lock: Arc::default(),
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
    use crate::instance::{FakerInstance, InstanceInfo};
    use crate::persistence;
    use crate::persistence::{CustomPreset, DefaultPreset};
    use crate::state::{AppState, StateFile};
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
                faker: Arc::new(rustatio_core::faker::RatioFakerHandle::new(id, faker)),
                torrent,
                summary,
                config,
                cumulative_uploaded: 0,
                cumulative_downloaded: 0,
                tags: vec!["alpha".to_string()],
                proxy_id: None,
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

        assert_eq!(crate::instance::source_label(InstanceSource::Manual), "manual");
        assert_eq!(crate::instance::source_label(InstanceSource::WatchFolder), "watch_folder");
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
            instance.faker.with_stats(|stats| crate::instance::build_summary(5, instance, stats));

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
    async fn loading_the_same_torrent_again_keeps_its_seed_time() -> Result<(), AppError> {
        let state = app_state();
        insert_instance(&state, 5, FakerConfig::default()).await;
        let faker = state.faker(5).await?;
        let mut stats = faker.stats_snapshot();
        stats.total_seed_time = std::time::Duration::from_secs(7200);
        faker.restore_snapshot(stats).await;

        let other = rustatio_core::torrent::TorrentInfo { info_hash: [8; 20], ..torrent() };
        for (torrent, seconds) in [(torrent(), 7200), (other, 0)] {
            state.replace_torrent(5, torrent, FakerConfig::default()).await?;
            let stats = state.faker(5).await?.stats_snapshot();
            assert_eq!(stats.total_seed_time.as_secs(), seconds);
        }
        Ok(())
    }

    #[tokio::test]
    async fn bulk_deletion_is_saved_immediately() -> std::io::Result<()> {
        let _file = StateFile::new().await?;
        let state = app_state();
        insert_instance(&state, 5, FakerConfig::default()).await;
        insert_instance(&state, 6, FakerConfig::default()).await;
        assert!(state.save_state().await.is_ok());

        assert_eq!(state.delete_instances(vec![5, 9], false).await.0, [5]);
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
        *state.settings.proxy.write().await = Some(settings.clone());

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
        *state.settings.mcp.write().await =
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
