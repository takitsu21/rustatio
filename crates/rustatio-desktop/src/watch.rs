use crate::instance::FakerInstance;
use crate::persistence::WatchSettings;
use crate::state::AppState;
use rustatio_core::faker::FakerConfig;
use rustatio_watch::engine::{InstanceState, NewInstance, WatchEngine, WatchService};
use rustatio_watch::types::{EngineConfig, InstanceSource};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;

pub type DesktopWatchService = WatchService<DesktopWatchEngine>;

pub struct DesktopWatchEngine {
    state: AppState,
    default_config: Arc<RwLock<Option<FakerConfig>>>,
}

impl DesktopWatchEngine {
    pub const fn new(state: AppState, default_config: Arc<RwLock<Option<FakerConfig>>>) -> Self {
        Self { state, default_config }
    }

    async fn build(
        &self,
        id: u32,
        instance: NewInstance,
        proxy_id: Option<String>,
    ) -> Result<FakerInstance, String> {
        let mut built =
            self.state.build_instance(id, instance.info, instance.config, proxy_id).await?;
        built.source = InstanceSource::WatchFolder;
        Ok(built)
    }
}

fn parse_id(id: &str) -> Result<u32, String> {
    id.parse().map_err(|_| "Invalid instance id".to_string())
}

#[async_trait::async_trait]
impl WatchEngine for DesktopWatchEngine {
    async fn list_instances(&self) -> Vec<InstanceState> {
        let fakers = self.state.fakers.read().await;
        fakers
            .iter()
            .map(|(id, instance)| {
                let state = instance.faker.with_stats(InstanceState::label);
                InstanceState {
                    id: id.to_string(),
                    info_hash: instance.summary.info_hash,
                    source: instance.source,
                    state: state.to_string(),
                    name: instance.summary.name.clone(),
                }
            })
            .collect()
    }

    async fn create_instance(&self, instance: NewInstance) -> Result<(), String> {
        let id = parse_id(&instance.id)?;
        let _change = self.state.settings.proxy_changes.lock().await;
        let proxy_id = self.state.proxy_for_start(id).await;
        let created = self.build(id, instance, proxy_id).await?;
        self.state.fakers.write().await.insert(id, created);
        Ok(())
    }

    async fn replace_instance(&self, instance: NewInstance) -> Result<(), String> {
        let id = parse_id(&instance.id)?;
        let (_change, previous) = self.state.stop_to_replace(&instance.info.info_hash).await;
        let (previous_id, proxy_id) = match previous {
            Some((id, proxy_id)) => (Some(id), proxy_id),
            None => (None, self.state.proxy_for_start(id).await),
        };
        let created = self.build(id, instance, proxy_id).await?;
        let mut fakers = self.state.fakers.write().await;
        if let Some(previous_id) = previous_id {
            fakers.remove(&previous_id);
        }
        fakers.insert(id, created);
        Ok(())
    }

    async fn start_instance(&self, id: &str) -> Result<(), String> {
        let faker = self.state.faker(parse_id(id)?).await?;

        faker.start().await.map_err(|e| e.to_string())
    }

    async fn delete_instance_by_info_hash(&self, info_hash: &[u8; 20]) -> Result<(), String> {
        let target = {
            let fakers = self.state.fakers.read().await;
            fakers
                .iter()
                .find(|(_, instance)| instance.summary.info_hash == *info_hash)
                .map(|(id, _)| *id)
        };

        if let Some(id) = target {
            let removed = {
                let mut fakers = self.state.fakers.write().await;
                fakers.remove(&id)
            };

            if let Some(instance) = removed {
                let _ = instance.faker.stop().await;
            }
        }

        Ok(())
    }

    async fn update_instance_source_by_info_hash(
        &self,
        info_hash: &[u8; 20],
        source: InstanceSource,
    ) -> Result<(), String> {
        let mut fakers = self.state.fakers.write().await;
        let entry = fakers
            .iter_mut()
            .find(|(_, instance)| instance.summary.info_hash == *info_hash)
            .map(|(_, instance)| instance);

        let Some(instance) = entry else {
            return Ok(());
        };

        instance.source = source;
        Ok(())
    }

    async fn default_config(&self) -> Option<FakerConfig> {
        let config = self.default_config.read().await.clone();
        self.state.settings.workflows.read().await.defaults(config)
    }

    fn next_instance_id(&self) -> String {
        let next_id = Arc::clone(&self.state.next_instance_id);

        tokio::task::block_in_place(|| {
            let rt = tokio::runtime::Handle::current();
            rt.block_on(async {
                let mut id = next_id.write().await;
                let current = *id;
                *id = id.saturating_add(1);
                current.to_string()
            })
        })
    }
}

pub fn default_watch_dir(settings: Option<&WatchSettings>) -> PathBuf {
    watch_dir_or(settings, std::env::var("WATCH_DIR").ok())
}

/// The folder from the settings, else `fallback`, else `torrents`.
pub fn watch_dir_or(settings: Option<&WatchSettings>, fallback: Option<String>) -> PathBuf {
    if let Some(path) = settings.and_then(|s| s.watch_dir.as_deref()) {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    fallback.map_or_else(|| PathBuf::from("torrents"), PathBuf::from)
}

pub fn build_watch_service(
    state: AppState,
    defaults: Arc<RwLock<Option<FakerConfig>>>,
    settings: Option<WatchSettings>,
) -> DesktopWatchService {
    let watch_dir = default_watch_dir(settings.as_ref());
    let watch_settings = settings.unwrap_or_default();
    let config = EngineConfig {
        watch_dir,
        auto_start: watch_settings.auto_start,
        enabled: true,
        max_depth: watch_settings.max_depth,
    };

    WatchService::new(config, Arc::new(DesktopWatchEngine::new(state, defaults)))
}
