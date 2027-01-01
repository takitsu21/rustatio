use crate::services::lifecycle::InstanceLifecycle;
use crate::services::state::{AppState, InstanceBuildContext};
use crate::util::env::{bool_or, env_var, parse_bool};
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
        Self::from_vars(env_var)
    }

    fn from_vars(var: impl Fn(&str) -> Option<String>) -> (Self, Option<WatchDisabledReason>) {
        let watch_dir = var("WATCH_DIR").unwrap_or_else(|| "/torrents".to_string());
        let watch_path = PathBuf::from(&watch_dir);

        let auto_start = bool_or(var("WATCH_AUTO_START").as_deref(), false);

        let max_depth =
            var("WATCH_MAX_DEPTH").and_then(|value| value.parse::<u32>().ok()).unwrap_or(1);

        let auto_detect = || {
            if watch_path.exists() && watch_path.is_dir() {
                (true, None)
            } else {
                (false, Some(WatchDisabledReason::DirectoryNotFound))
            }
        };

        let (enabled, disabled_reason) = match var("WATCH_ENABLED") {
            None => auto_detect(),
            Some(value) if value.trim().is_empty() => auto_detect(),
            Some(value) if parse_bool(&value) => (true, None),
            Some(_) => (false, Some(WatchDisabledReason::ExplicitlyDisabled)),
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

fn build_context(instance: NewInstance) -> InstanceBuildContext {
    InstanceBuildContext::new(
        &instance.id,
        instance.info,
        instance.config,
        InstanceSource::WatchFolder,
    )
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
        let auto_start = instance.auto_start;
        self.state
            .create_instance_with_tags(build_context(instance), Vec::new(), auto_start)
            .await
            .map_err(Into::into)
    }

    async fn replace_instance(&self, instance: NewInstance) -> Result<(), String> {
        let auto_start = instance.auto_start;
        self.state.replace_instance(build_context(instance), auto_start).await.map_err(Into::into)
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

    #[test]
    fn watch_enabled_preserves_flag_and_auto_detect_semantics() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().to_string_lossy().to_string();
        let missing = temp.path().join("missing").to_string_lossy().to_string();
        let config_for = |dir: &str, enabled: Option<&str>| {
            let (config, reason) = WatchConfig::from_vars(|name| match name {
                "WATCH_DIR" => Some(dir.to_string()),
                "WATCH_ENABLED" => enabled.map(str::to_string),
                _ => None,
            });
            (config.enabled, reason)
        };

        for value in ["off", "0", "unexpected"] {
            let expected = (false, Some(WatchDisabledReason::ExplicitlyDisabled));
            assert_eq!(config_for(&dir, Some(value)), expected, "{value}");
        }
        for value in [None, Some(""), Some("YES")] {
            assert_eq!(config_for(&dir, value), (true, None), "{value:?}");
        }
        assert_eq!(
            config_for(&missing, None),
            (false, Some(WatchDisabledReason::DirectoryNotFound))
        );
        Ok(())
    }
}
