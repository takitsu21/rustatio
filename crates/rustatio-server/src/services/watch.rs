use crate::services::lifecycle::InstanceLifecycle;
use crate::services::state::AppState;
use crate::util::env::{env_bool, parse_bool};
use rustatio_watch::engine::{
    InstanceState, NewInstance, WatchEngine, WatchService as EngineWatchService,
};
use rustatio_watch::types::{EngineConfig, InstanceSource};
use std::path::PathBuf;
use std::sync::Arc;

pub use rustatio_watch::types::{WatchStatus, WatchedFile, WatchedFileStatus};

#[derive(Debug, Clone)]
pub struct WatchConfig {
    pub watch_dir: PathBuf,
    pub auto_start: bool,
    pub enabled: bool,
    pub max_depth: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchDisabledReason {
    ExplicitlyDisabled,
    DirectoryNotFound,
}

impl WatchConfig {
    pub fn from_env() -> (Self, Option<WatchDisabledReason>) {
        let watch_dir = std::env::var("WATCH_DIR").unwrap_or_else(|_| "/torrents".to_string());
        let watch_path = PathBuf::from(&watch_dir);

        let auto_start = env_bool("WATCH_AUTO_START", false);

        let max_depth = std::env::var("WATCH_MAX_DEPTH")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(1);

        let auto_detect = || {
            if watch_path.exists() && watch_path.is_dir() {
                (true, None)
            } else {
                (false, Some(WatchDisabledReason::DirectoryNotFound))
            }
        };

        let (enabled, disabled_reason) = match std::env::var("WATCH_ENABLED") {
            Err(_) => auto_detect(),
            Ok(value) if value.trim().is_empty() => auto_detect(),
            Ok(value) if parse_bool(&value) => (true, None),
            Ok(_) => (false, Some(WatchDisabledReason::ExplicitlyDisabled)),
        };

        (Self { watch_dir: watch_path, auto_start, enabled, max_depth }, disabled_reason)
    }
}

pub struct ServerWatchEngine {
    state: AppState,
}

impl ServerWatchEngine {
    pub const fn new(state: AppState) -> Self {
        Self { state }
    }
}

#[async_trait::async_trait]
impl WatchEngine for ServerWatchEngine {
    async fn list_instances(&self) -> Vec<InstanceState> {
        let instances = self.state.list_instances().await;
        instances
            .into_iter()
            .map(|inst| InstanceState {
                id: inst.id,
                info_hash: inst.torrent.info_hash,
                source: inst.source,
                state: InstanceState::label(&inst.stats).to_string(),
                name: inst.torrent.name.clone(),
            })
            .collect()
    }

    async fn create_instance(&self, instance: NewInstance) -> Result<(), String> {
        self.state
            .create_instance_with_event(
                &instance.id,
                instance.info,
                instance.config,
                instance.auto_start,
            )
            .await
            .map_err(Into::into)
    }

    async fn start_instance(&self, id: &str) -> Result<(), String> {
        self.state.start_instance(id).await.map_err(Into::into)
    }

    async fn delete_instance_by_info_hash(&self, info_hash: &[u8; 20]) -> Result<(), String> {
        self.state.delete_instance_by_info_hash(info_hash).await.map_err(Into::into)
    }

    async fn update_instance_source_by_info_hash(
        &self,
        info_hash: &[u8; 20],
        source: InstanceSource,
    ) -> Result<(), String> {
        self.state.update_instance_source_by_info_hash(info_hash, source).await.map_err(Into::into)
    }

    async fn update_instance_sources_by_info_hash(
        &self,
        info_hashes: &[[u8; 20]],
        source: InstanceSource,
    ) -> Result<(), String> {
        self.state
            .update_instance_sources_by_info_hash(info_hashes, source)
            .await
            .map_err(Into::into)
    }

    async fn default_config(&self) -> Option<rustatio_core::faker::FakerConfig> {
        let config = self.state.get_default_config().await;
        self.state.settings.workflows.read().await.defaults(config)
    }

    fn next_instance_id(&self) -> String {
        self.state.next_instance_id()
    }
}

pub type WatchService = EngineWatchService<ServerWatchEngine>;

pub fn new_watch_service(config: WatchConfig, state: AppState) -> WatchService {
    let engine = Arc::new(ServerWatchEngine::new(state));
    EngineWatchService::new(
        EngineConfig {
            watch_dir: config.watch_dir,
            auto_start: config.auto_start,
            enabled: config.enabled,
            max_depth: config.max_depth,
        },
        engine,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::env::test_env;
    use std::sync::{Mutex, OnceLock};

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    #[test]
    fn watch_enabled_preserves_flag_and_auto_detect_semantics() -> anyhow::Result<()> {
        let guard = env_lock().lock();
        assert!(guard.is_ok(), "failed to acquire env mutex");
        let previous_enabled = std::env::var("WATCH_ENABLED").ok();
        let previous_dir = std::env::var("WATCH_DIR").ok();
        let temp = tempfile::tempdir()?;
        test_env::set_var("WATCH_DIR", temp.path());

        test_env::set_var("WATCH_ENABLED", "off");
        let (config, reason) = WatchConfig::from_env();
        assert!(!config.enabled);
        assert_eq!(reason, Some(WatchDisabledReason::ExplicitlyDisabled));

        test_env::set_var("WATCH_ENABLED", "0");
        let (config, reason) = WatchConfig::from_env();
        assert!(!config.enabled);
        assert_eq!(reason, Some(WatchDisabledReason::ExplicitlyDisabled));

        test_env::set_var("WATCH_ENABLED", "");
        let (config, reason) = WatchConfig::from_env();
        assert!(config.enabled);
        assert_eq!(reason, None);

        test_env::set_var("WATCH_ENABLED", "YES");
        let (config, reason) = WatchConfig::from_env();
        assert!(config.enabled);
        assert_eq!(reason, None);

        test_env::set_var("WATCH_ENABLED", "unexpected");
        let (config, reason) = WatchConfig::from_env();
        assert!(!config.enabled);
        assert_eq!(reason, Some(WatchDisabledReason::ExplicitlyDisabled));

        match previous_enabled {
            Some(value) => test_env::set_var("WATCH_ENABLED", value),
            None => test_env::remove_var("WATCH_ENABLED"),
        }
        match previous_dir {
            Some(value) => test_env::set_var("WATCH_DIR", value),
            None => test_env::remove_var("WATCH_DIR"),
        }
        Ok(())
    }
}
