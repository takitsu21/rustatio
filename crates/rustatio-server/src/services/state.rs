use super::error::ServiceError;
use super::events::{EventBroadcaster, InstanceConfigUpdate, InstanceEvent, LogEvent};
use super::instance::{FakerInstance, InstanceInfo};
use super::peer_port::PeerPort;
use super::persistence::{
    InstanceSource, PersistedInstance, PersistedState, Persistence, now_timestamp,
};
use super::runtime_stats::{runtime_from_stats, stats_from_runtime};
use super::settings::Settings;
use futures::{StreamExt, stream};
use rustatio_core::faker::FakerStats;
use rustatio_core::grid::InstanceSummary;
use rustatio_core::logger::{InstanceContext, with_instance_context};
use rustatio_core::proxy::TrackerHttpClient;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard, RwLock, broadcast};

const TRACKER_CONCURRENCY: usize = 16;

#[derive(Clone)]
pub struct AppState {
    pub requests: Arc<RwLock<()>>,
    pub instances: Arc<RwLock<HashMap<String, FakerInstance>>>,
    pub settings: Arc<Settings>,
    pub(super) peer_port: Arc<PeerPort>,
    pub(super) http_client: Arc<RwLock<TrackerHttpClient>>,
    pub catalog: Arc<rustatio_core::torrent::CatalogService>,
    pub log_sender: broadcast::Sender<LogEvent>,
    pub instance_sender: broadcast::Sender<InstanceEvent>,
    persistence: Arc<Persistence>,
    /// Held from snapshot to disk so an older snapshot never overwrites a newer one.
    save_lock: Arc<Mutex<()>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedInstance {
    pub id: String,
    pub source: InstanceSource,
    pub info_hash: [u8; 20],
}

/// A reloaded torrent can explicitly use the default route even when new
/// torrents are spread across named proxies.
pub enum InitialProxy {
    Auto,
    Assigned(Option<String>),
}

pub struct InstanceBuildContext {
    id: String,
    torrent: Arc<rustatio_core::torrent::TorrentInfo>,
    summary: Arc<rustatio_core::torrent::TorrentSummary>,
    config: rustatio_core::faker::FakerConfig,
    source: InstanceSource,
    pub(super) proxy: InitialProxy,
    /// Id of the instance of the same torrent that this one takes the place of.
    replaces: Option<String>,
}

impl InstanceBuildContext {
    pub fn new(
        id: &str,
        torrent: rustatio_core::torrent::TorrentInfo,
        config: rustatio_core::faker::FakerConfig,
        source: InstanceSource,
    ) -> Self {
        let summary = Arc::new(torrent.summary());
        Self {
            id: id.to_string(),
            torrent: Arc::new(torrent),
            summary,
            config,
            source,
            proxy: InitialProxy::Auto,
            replaces: None,
        }
    }
}

struct ExistingInstanceState {
    cumulative_uploaded: u64,
    cumulative_downloaded: u64,
    created_at: u64,
    source: InstanceSource,
    tags: Vec<String>,
    proxy_id: Option<String>,
    completion_percent: Option<f64>,
    seed_time: Duration,
}

fn build_summary(id: &str, instance: &FakerInstance, stats: &FakerStats) -> InstanceSummary {
    let watch_folder = matches!(instance.source, InstanceSource::WatchFolder);
    InstanceSummary {
        tags: instance.tags.clone(),
        proxy_id: instance.proxy_id.clone(),
        source: rustatio_core::faker::source_label(watch_folder).to_string(),
        created_at: instance.created_at,
        ..InstanceSummary::from_stats(id.to_string(), &instance.summary, stats)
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
            catalog: Arc::new(rustatio_core::torrent::CatalogService::new_with_client(
                std::path::Path::new(data_dir).join("client-versions.json"),
                None,
                Arc::clone(&http_client),
            )),
            log_sender,
            instance_sender,
            persistence: Arc::new(Persistence::new(data_dir)),
            save_lock: Arc::default(),
            settings: Arc::default(),
            http_client,
            peer_port: Arc::new(PeerPort::from_env()),
            requests: Arc::default(),
        }
    }

    const fn apply_cumulative_totals(
        config: &mut rustatio_core::faker::FakerConfig,
        uploaded: u64,
        downloaded: u64,
    ) {
        config.initial_uploaded = uploaded;
        config.initial_downloaded = downloaded;
    }

    pub(super) async fn resolve_client_version(
        &self,
        config: &mut rustatio_core::faker::FakerConfig,
    ) {
        if config.client_version.is_none() {
            config.client_version = self.catalog.default_version(config.client_type).await;
        }
    }

    pub async fn restore(&self) -> (usize, Vec<String>) {
        let saved = self.persistence.load().await;

        self.restore_settings(&saved).await;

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

            let http_client = match self.client_for(persisted.proxy_id.as_deref()).await {
                Ok(client) => client,
                Err(e) => {
                    tracing::error!("Failed to restore instance {}: {}", id, e);
                    continue;
                }
            };
            let log_context = Arc::new(InstanceContext::new(id, &torrent.name));
            let built = with_instance_context(&log_context, || {
                rustatio_core::faker::RatioFaker::new(
                    Arc::clone(&torrent),
                    faker_config,
                    Some(http_client),
                )
            });
            match built {
                Ok(faker) => {
                    let mut restored_stats = runtime.map_or_else(
                        || rustatio_core::faker::RatioFaker::stats_from_config(&persisted.config),
                        |value| {
                            stats_from_runtime(
                                value,
                                persisted.state,
                                persisted.config.post_stop_action,
                            )
                        },
                    );

                    if matches!(
                        persisted.state,
                        rustatio_core::faker::FakerState::Starting
                            | rustatio_core::faker::FakerState::Running
                    ) {
                        restored_stats.state = rustatio_core::faker::FakerState::Running;
                        auto_start_ids.push(id.clone());
                    }
                    let instance = FakerInstance {
                        faker: Arc::new(rustatio_core::faker::RatioFakerHandle::new(id, faker)),
                        torrent,
                        summary,
                        config: persisted.config.clone(),
                        torrent_info_hash: persisted.torrent.info_hash,
                        cumulative_uploaded: persisted.cumulative_uploaded,
                        cumulative_downloaded: persisted.cumulative_downloaded,
                        created_at: persisted.created_at,
                        source: persisted.source,
                        tags: persisted.tags.clone(),
                        proxy_id: persisted.proxy_id.clone(),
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
                        rustatio_core::faker::FakerState::Running
                            | rustatio_core::faker::FakerState::Starting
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

        let mut persisted = self.settings.snapshot().await;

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
                    proxy_id: instance.proxy_id.clone(),
                    runtime: Some(runtime_from_stats(&stats)),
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

    pub(super) async fn prepare_config(
        &self,
        mut config: rustatio_core::faker::FakerConfig,
    ) -> rustatio_core::faker::FakerConfig {
        self.apply_forwarded_port_to_config(&mut config);
        self.resolve_client_version(&mut config).await;
        config
    }

    fn faker_config_for_instance(
        instance: &FakerInstance,
        config: &rustatio_core::faker::FakerConfig,
    ) -> rustatio_core::faker::FakerConfig {
        let mut faker_config = config.clone();
        Self::apply_cumulative_totals(
            &mut faker_config,
            instance.cumulative_uploaded,
            instance.cumulative_downloaded,
        );
        faker_config
    }

    pub(super) async fn apply_instance_config(
        instance: &mut FakerInstance,
        config: rustatio_core::faker::FakerConfig,
    ) -> Result<(), ServiceError> {
        let faker_config = Self::faker_config_for_instance(instance, &config);
        instance.faker.update_config(faker_config).await?;
        instance.config = config;
        Ok(())
    }

    pub async fn update_instance_config(
        &self,
        id: &str,
        config: rustatio_core::faker::FakerConfig,
    ) -> Result<(), ServiceError> {
        let config = self.prepare_config(config).await;
        {
            let mut instances = self.instances.write().await;
            let instance = instances.get_mut(id).ok_or(ServiceError::NotFound)?;
            Self::apply_instance_config(instance, config).await?;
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
        config: rustatio_core::faker::FakerConfig,
    ) -> Result<(), ServiceError> {
        self.update_instance_config(id, config).await
    }

    pub async fn bulk_update_configs(
        &self,
        entries: Vec<(String, rustatio_core::faker::FakerConfig)>,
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
                    Some(instance) => match Self::apply_instance_config(instance, config).await {
                        Ok(()) => succeeded.push(id),
                        Err(e) => failed.push((id, e)),
                    },
                    None => failed.push((id, ServiceError::NotFound)),
                }
            }
        }

        if !succeeded.is_empty()
            && let Err(e) = self.save_state().await
        {
            tracing::warn!("Failed to save state after bulk config update: {}", e);
        }

        self.refresh_peer_listener_port().await;
        self.emit_config_updates(&succeeded).await;

        (succeeded, failed)
    }

    pub async fn create_instance(
        &self,
        id: &str,
        torrent: rustatio_core::torrent::TorrentInfo,
        config: rustatio_core::faker::FakerConfig,
    ) -> Result<(), ServiceError> {
        let context = InstanceBuildContext::new(id, torrent, config, InstanceSource::Manual);
        self.create_instance_with_tags(context, Vec::new(), false).await
    }

    pub async fn create_idle_instance(
        &self,
        id: &str,
        torrent: rustatio_core::torrent::TorrentInfo,
    ) -> Result<(), ServiceError> {
        let config = self.get_effective_default_config().await;
        let config = self.settings.workflows.read().await.apply(config);
        let context = InstanceBuildContext::new(id, torrent, config, InstanceSource::Manual);
        self.create_instance_with_tags(context, Vec::new(), false).await
    }

    pub async fn create_instance_with_tags(
        &self,
        context: InstanceBuildContext,
        tags: Vec<String>,
        auto_started: bool,
    ) -> Result<(), ServiceError> {
        {
            let _change = self.settings.proxy_changes.lock().await;
            self.insert_instance(context, tags, auto_started).await?;
        }
        if let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after creating instance: {}", e);
        }
        Ok(())
    }

    /// Swap the instance of the same torrent for a new one that keeps its proxy, in one step:
    /// no saved state is ever without the torrent and its proxy.
    pub async fn replace_instance(
        &self,
        mut context: InstanceBuildContext,
        auto_started: bool,
    ) -> Result<(), ServiceError> {
        {
            let (_change, previous) = self.stop_to_replace(&context.torrent.info_hash).await;
            if let Some((id, proxy_id)) = previous {
                context.replaces = Some(id);
                context.proxy = InitialProxy::Assigned(proxy_id);
            }
            self.insert_instance(context, Vec::new(), auto_started).await?;
        }
        if let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after replacing instance: {}", e);
        }
        self.refresh_peer_listener_port().await;
        Ok(())
    }

    /// Stop the instance of a torrent so that a new one can take its place. Returns its id and
    /// proxy, and the lock that keeps them valid until the new instance is inserted.
    async fn stop_to_replace(
        &self,
        info_hash: &[u8; 20],
    ) -> (MutexGuard<'_, ()>, Option<(String, Option<String>)>) {
        let mut stopped: Option<Arc<rustatio_core::faker::RatioFakerHandle>> = None;
        loop {
            let change = self.settings.proxy_changes.lock().await;
            let current = self
                .instances
                .read()
                .await
                .iter()
                .find(|(_, item)| item.torrent_info_hash == *info_hash)
                .map(|(id, item)| (id.clone(), item.proxy_id.clone(), Arc::clone(&item.faker)));
            let Some((id, proxy_id, faker)) = current else { return (change, None) };
            if stopped.is_some_and(|stopped| Arc::ptr_eq(&stopped, &faker)) {
                return (change, Some((id, proxy_id)));
            }
            // Stopping can wait for the tracker. Meanwhile the instance stays listed, so its
            // proxy cannot be removed, but it can be changed or the instance replaced.
            drop(change);
            let _ = faker.stop().await;
            stopped = Some(faker);
        }
    }

    /// Caller holds `proxy_changes` from route selection through insertion and
    /// persists once after the last insertion.
    pub(super) async fn insert_instance(
        &self,
        mut context: InstanceBuildContext,
        tags: Vec<String>,
        auto_started: bool,
    ) -> Result<(), ServiceError> {
        self.apply_forwarded_port_to_config(&mut context.config);
        self.resolve_client_version(&mut context.config).await;

        if let Some(existing_id) = self
            .duplicate_instance_id(&context.id, &context.torrent.info_hash)
            .await
            .filter(|id| context.replaces.as_ref() != Some(id))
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
        let replaces = context.replaces.take();
        let instance = self.build_instance(context, faker_config, existing).await?;
        {
            // Emit under the lock so a concurrent delete cannot announce itself first.
            let mut instances = self.instances.write().await;
            if let Some(previous) = replaces
                && instances.remove(&previous).is_some()
            {
                self.emit_instance_event(InstanceEvent::Deleted { id: previous });
            }
            instances.insert(id.clone(), instance);
            self.emit_instance_event(InstanceEvent::Created {
                id,
                torrent_name,
                info_hash,
                auto_started,
            });
        }

        Ok(())
    }

    pub async fn get_stats(&self, id: &str) -> Result<FakerStats, ServiceError> {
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
    ) -> Result<rustatio_core::torrent::TorrentInfo, ServiceError> {
        let instances = self.instances.read().await;
        let instance = instances.get(id).ok_or(ServiceError::NotFound)?;
        Ok((*instance.torrent).clone())
    }

    pub async fn get_instance_summary(
        &self,
        id: &str,
    ) -> Result<rustatio_core::torrent::TorrentSummary, ServiceError> {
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

        if !deleted.is_empty()
            && let Err(e) = self.save_state().await
        {
            tracing::warn!("Failed to save state after bulk deleting instances: {}", e);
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

        if changed && let Err(e) = self.save_state().await {
            tracing::warn!("Failed to save state after updating instance sources: {}", e);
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

    pub async fn list_instance_summaries(&self) -> Vec<InstanceSummary> {
        let instances = self.instances.read().await;
        let mut result = Vec::with_capacity(instances.len());

        for (id, instance) in instances.iter() {
            result.push(instance.faker.with_stats(|stats| build_summary(id, instance, stats)));
        }

        result
    }

    // Build summaries for a specific set of ids, without cloning full stats snapshots.
    pub async fn instance_summaries_for(&self, ids: &[String]) -> Vec<InstanceSummary> {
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
    pub(super) async fn emit_config_updates(&self, ids: &[String]) {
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

    async fn collect_existing_instance_state(
        &self,
        context: &InstanceBuildContext,
    ) -> ExistingInstanceState {
        let torrent_info_hash = context.torrent.info_hash;
        let instances = self.instances.read().await;
        if let Some(existing) = instances.get(&context.id)
            && existing.torrent_info_hash == torrent_info_hash
        {
            let stats = existing.faker.stats_snapshot();
            return ExistingInstanceState {
                cumulative_uploaded: existing.cumulative_uploaded,
                cumulative_downloaded: existing.cumulative_downloaded,
                created_at: existing.created_at,
                source: existing.source,
                tags: existing.tags.clone(),
                proxy_id: existing.proxy_id.clone(),
                completion_percent: Some(stats.torrent_completion),
                seed_time: stats.total_seed_time,
            };
        }

        // Loading another torrent into an instance keeps the proxy it was given.
        let proxy_id = match instances.get(&context.id) {
            Some(existing) => existing.proxy_id.clone(),
            None => match &context.proxy {
                InitialProxy::Assigned(id) => id.clone(),
                InitialProxy::Auto => self.pick_proxy(&instances).await,
            },
        };

        ExistingInstanceState {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            created_at: now_timestamp(),
            source: context.source,
            tags: Vec::new(),
            proxy_id,
            completion_percent: None,
            seed_time: Duration::ZERO,
        }
    }

    fn build_faker_config(
        context: &InstanceBuildContext,
        existing: &ExistingInstanceState,
    ) -> rustatio_core::faker::FakerConfig {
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
        faker_config: rustatio_core::faker::FakerConfig,
        existing: ExistingInstanceState,
    ) -> Result<FakerInstance, ServiceError> {
        let torrent_info_hash = context.torrent.info_hash;
        let http_client = self.client_for(existing.proxy_id.as_deref()).await?;
        let log_context = Arc::new(InstanceContext::new(&context.id, &context.torrent.name));
        let faker = with_instance_context(&log_context, || {
            rustatio_core::faker::RatioFaker::new(
                Arc::clone(&context.torrent),
                faker_config,
                Some(http_client),
            )
        })?
        .with_seed_time(existing.seed_time);

        Ok(FakerInstance {
            faker: Arc::new(rustatio_core::faker::RatioFakerHandle::new(&context.id, faker)),
            torrent: context.torrent,
            summary: context.summary,
            config: context.config,
            torrent_info_hash,
            cumulative_uploaded: existing.cumulative_uploaded,
            cumulative_downloaded: existing.cumulative_downloaded,
            created_at: existing.created_at,
            source: existing.source,
            tags: existing.tags,
            proxy_id: existing.proxy_id,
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
                if stats.state.is_active()
                    && let Err(e) = faker.stop().await
                {
                    tracing::warn!("Failed to stop instance {}: {}", id, e);
                }
            })
            .await;

        tracing::info!("All faker instances stopped");
        self.refresh_peer_listener_port().await;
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
    use crate::services::lifecycle::InstanceLifecycle;
    use crate::services::persistence::{CustomPreset, DefaultPreset};
    use rustatio_core::faker::{FakerConfig, PostStopAction, PresetSettings};
    use rustatio_core::proxy::ProxySettings;
    use rustatio_core::proxy_pool::{NamedProxy, ProxyPool, ProxyTarget};
    use rustatio_core::torrent::ClientType;
    use std::collections::BTreeSet;
    use std::time::Duration;

    fn torrent() -> rustatio_core::torrent::TorrentInfo {
        torrent_with_hash(7)
    }

    fn torrent_with_hash(byte: u8) -> rustatio_core::torrent::TorrentInfo {
        rustatio_core::torrent::TorrentInfo {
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
        faker_state: rustatio_core::faker::FakerState,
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
        torrent: rustatio_core::torrent::TorrentInfo,
        source: InstanceSource,
    ) {
        let context = InstanceBuildContext::new(
            id,
            torrent,
            rustatio_core::faker::FakerConfig::default(),
            source,
        );
        let existing = ExistingInstanceState {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            created_at: 0,
            source,
            tags: Vec::new(),
            proxy_id: None,
            completion_percent: None,
            seed_time: Duration::ZERO,
        };
        let instance = state
            .build_instance(context, rustatio_core::faker::FakerConfig::default(), existing)
            .await;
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
        set_instance_state(&state, "active", rustatio_core::faker::FakerState::Running).await;
        state.save_state().await.map_err(anyhow::Error::msg)?;
        set_instance_state(&state, "active", rustatio_core::faker::FakerState::Stopped).await;

        let restored = AppState::new(&path);
        let (_, pending) = restored.restore().await;
        assert_eq!(pending, ["active"]);
        assert_eq!(restored.pending_restores().await, pending);
        set_instance_state(&restored, "active", rustatio_core::faker::FakerState::Stopped).await;
        assert_eq!(restored.pending_restores().await, Vec::<String>::new());
        restored.resume_saved(pending).await;
        let instances = restored.instances.read().await;
        let stats = instances
            .get("active")
            .ok_or_else(|| anyhow::anyhow!("missing"))?
            .faker
            .stats_snapshot();
        assert!(matches!(stats.state, rustatio_core::faker::FakerState::Stopped));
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
                rustatio_core::peer_listener::PeerListenerService::new(),
            )))
            .await;
        for (id, port) in [("a", 5001), ("b", 5002)] {
            insert_test_instance(&state, id, torrent(), InstanceSource::Manual).await;
            set_instance_state(&state, id, rustatio_core::faker::FakerState::Paused).await;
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

        let synced = rustatio_core::faker::FakerConfig {
            vpn_port_sync: true,
            port: 6881,
            ..FakerConfig::default()
        };

        let fixed = rustatio_core::faker::FakerConfig {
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

        let config = rustatio_core::faker::FakerConfig {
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

        let config = rustatio_core::faker::FakerConfig {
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

        let config = rustatio_core::faker::FakerConfig {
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
                rustatio_core::faker::FakerConfig {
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

        let created = state
            .create_instance("synced", torrent(), rustatio_core::faker::FakerConfig::default())
            .await;
        assert!(created.is_ok());

        state.set_current_forwarded_port(Some(51413));

        let updated = state
            .update_instance_config_only(
                "synced",
                rustatio_core::faker::FakerConfig {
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
                rustatio_core::faker::FakerConfig {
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
                rustatio_core::faker::FakerConfig {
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
                rustatio_core::faker::FakerConfig {
                    vpn_port_sync: false,
                    port: 50000,
                    ..FakerConfig::default()
                },
            )
            .await;
        assert!(created_manual.is_ok());

        set_instance_state(&state, "synced", rustatio_core::faker::FakerState::Running).await;
        set_instance_state(&state, "manual", rustatio_core::faker::FakerState::Running).await;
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

        let created = state
            .create_instance("paused", torrent(), rustatio_core::faker::FakerConfig::default())
            .await;
        assert!(created.is_ok());

        {
            let instances = state.instances.read().await;
            let instance = instances.get("paused");
            assert!(instance.is_some());
            if let Some(instance) = instance {
                let mut stats = instance.faker.stats_snapshot();
                stats.state = rustatio_core::faker::FakerState::Paused;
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
        assert!(matches!(stats.state, rustatio_core::faker::FakerState::Paused));
        assert_eq!(stats.uploaded, 7_000);
        assert_eq!(stats.downloaded, 3_000);
        assert_eq!(stats.session_uploaded, 2_000);
        assert_eq!(stats.session_downloaded, 500);
        assert_eq!(stats.elapsed_time.as_secs(), 7200);
        assert_eq!(stats.seed_time_progress, 50.0);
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

        let one = state
            .create_instance("one", torrent(), rustatio_core::faker::FakerConfig::default())
            .await;
        assert!(one.is_ok());

        let same = state.duplicate_instance_id("one", &[7u8; 20]).await;
        assert!(same.is_none());

        let other = state.duplicate_instance_id("two", &[7u8; 20]).await;
        assert_eq!(other.as_deref(), Some("one"));

        let created = state
            .create_instance("two", torrent(), rustatio_core::faker::FakerConfig::default())
            .await;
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
            .create_instance("invalid", torrent(), rustatio_core::faker::FakerConfig::default())
            .await;
        assert!(created.is_ok());

        {
            let instances = state.instances.read().await;
            let instance = instances.get("invalid");
            assert!(instance.is_some());
            if let Some(instance) = instance {
                let mut stats = instance.faker.stats_snapshot();
                stats.state = rustatio_core::faker::FakerState::Stopped;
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
        assert!(matches!(stats.state, rustatio_core::faker::FakerState::Stopped));
        assert_eq!(stats.tracker_error.as_deref(), Some("Torrent not found on tracker"));
    }

    #[tokio::test]
    async fn bulk_update_configs_persists_successful_updates() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| panic!("failed to create tempdir"));
        let state = AppState::new(&temp.path().to_string_lossy());

        let created = state
            .create_instance("bulk", torrent(), rustatio_core::faker::FakerConfig::default())
            .await;
        assert!(created.is_ok());

        let updated = rustatio_core::faker::FakerConfig {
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
                    rustatio_core::faker::FakerConfig::default(),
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
        let settings = rustatio_core::proxy::ProxySettings {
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
    async fn an_unusable_saved_default_proxy_is_kept_and_blocks_traffic() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().to_string_lossy().to_string();
        let settings = ProxySettings {
            enabled: true,
            url: "ftp://proxy:21".to_string(),
            ..ProxySettings::default()
        };
        let state = AppState::new(&dir);
        let saved =
            PersistedState { proxy_settings: Some(settings.clone()), ..PersistedState::new() };
        state.persistence.save(&saved).await.map_err(anyhow::Error::msg)?;

        state.restore().await;
        assert_eq!(state.proxy_settings().await, settings);
        assert!(state.client_for(None).await?.uses_proxy(), "it would connect directly");
        Ok(())
    }

    #[tokio::test]
    async fn proxy_assignment_reports_a_failed_save_and_keeps_the_live_route() -> anyhow::Result<()>
    {
        use rustatio_watch::engine::{NewInstance, WatchEngine};

        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        let pool = ProxyPool {
            proxies: vec![NamedProxy {
                id: "a".into(),
                name: "A".into(),
                url: "http://127.0.0.1:8080".into(),
                ..NamedProxy::default()
            }],
            ..ProxyPool::default()
        };
        state.set_proxy_pool(pool.clone()).await?;
        assert!(state.set_proxy_pool(pool).await.is_err(), "stale edit accepted");
        state.create_instance("one", torrent_with_hash(1), FakerConfig::default()).await?;
        let path = temp.path().join("state.json");
        std::fs::remove_file(&path)?;
        std::fs::create_dir(&path)?;
        let target = ProxyTarget::Proxy("a".into());
        let result = state.assign_proxy(&["one".into()], &target).await;
        assert!(matches!(result, Err(ServiceError::Persistence(e)) if e.contains("active")));
        assert_eq!(state.list_instance_summaries().await[0].proxy_id.as_deref(), Some("a"));
        std::fs::remove_dir(path)?;

        let engine = crate::services::watch::ServerWatchEngine::new(state.clone());
        let new_instance = |id: &str| NewInstance {
            id: id.into(),
            info: torrent_with_hash(1),
            config: FakerConfig::default(),
            auto_start: false,
        };
        // Reloads at the same time must leave one instance
        let (two, three) = tokio::join!(
            engine.replace_instance(new_instance("two")),
            engine.replace_instance(new_instance("three"))
        );
        two.map_err(anyhow::Error::msg)?;
        three.map_err(anyhow::Error::msg)?;
        let summaries = state.list_instance_summaries().await;
        assert_eq!(summaries.len(), 1);
        assert_ne!(summaries[0].id, "one");
        assert_eq!(summaries[0].proxy_id.as_deref(), Some("a"));
        Ok(())
    }

    #[tokio::test]
    async fn a_reload_keeps_the_torrent_and_its_proxy_until_it_is_replaced() -> anyhow::Result<()> {
        use rustatio_watch::engine::{NewInstance, WatchEngine};

        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        let pool = ProxyPool {
            proxies: vec![NamedProxy {
                id: "a".into(),
                name: "A".into(),
                url: "http://proxy.test:8080".into(),
                ..NamedProxy::default()
            }],
            ..ProxyPool::default()
        };
        let revision = state.set_proxy_pool(pool).await?;
        let info = torrent_with_hash(1);
        state.create_instance("one", info.clone(), FakerConfig::default()).await?;
        state.assign_proxy(&["one".into()], &ProxyTarget::Proxy("a".into())).await?;
        let mut events = state.instance_sender.subscribe();

        let (change, stopped) = state.stop_to_replace(&info.info_hash).await;
        assert_eq!(stopped, Some(("one".to_string(), Some("a".to_string()))));
        drop(change);
        let empty = ProxyPool { revision, ..ProxyPool::default() };
        assert!(state.set_proxy_pool(empty).await.is_err(), "the proxy is still in use");
        state.save_state().await?;
        let saved = state.persistence.load().await;
        assert_eq!(saved.instances["one"].proxy_id.as_deref(), Some("a"));

        let engine = crate::services::watch::ServerWatchEngine::new(state.clone());
        let replacement = NewInstance {
            id: "two".into(),
            info,
            config: FakerConfig::default(),
            auto_start: false,
        };
        engine.replace_instance(replacement).await.map_err(anyhow::Error::msg)?;

        let saved = state.persistence.load().await;
        assert_eq!(saved.instances.keys().collect::<Vec<_>>(), ["two"]);
        assert_eq!(saved.instances["two"].proxy_id.as_deref(), Some("a"));
        assert!(matches!(events.try_recv()?, InstanceEvent::Deleted { id } if id == "one"));
        assert!(matches!(events.try_recv()?, InstanceEvent::Created { id, .. } if id == "two"));
        Ok(())
    }

    #[tokio::test]
    async fn torrents_keep_their_proxy_across_restarts() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().to_string_lossy().to_string();
        let proxy = |id: &str| NamedProxy {
            id: id.to_string(),
            name: id.to_string(),
            url: "socks5h://127.0.0.1:1080".to_string(),
            ..NamedProxy::default()
        };
        let mut pool =
            ProxyPool { revision: 0, spread_new: true, proxies: vec![proxy("a"), proxy("b")] };

        let state = AppState::new(&dir);
        pool.revision = state.set_proxy_pool(pool.clone()).await?;
        for (id, hash) in [("one", 1), ("two", 2), ("three", 3)] {
            state.create_instance(id, torrent_with_hash(hash), FakerConfig::default()).await?;
        }
        let target = ProxyTarget::Default;
        assert_eq!(state.assign_proxy(&["three".to_string()], &target).await?, 1);
        // Loading another torrent into an instance keeps its proxy.
        state.create_instance("two", torrent_with_hash(9), FakerConfig::default()).await?;

        let restored = AppState::new(&dir);
        restored.restore().await;
        assert_eq!(restored.proxy_pool().await, pool);
        let mut assigned: Vec<_> = restored
            .list_instance_summaries()
            .await
            .into_iter()
            .map(|item| (item.id, item.proxy_id))
            .collect();
        assigned.sort();
        assert_eq!(
            assigned,
            [
                ("one".to_string(), Some("a".to_string())),
                ("three".to_string(), None),
                ("two".to_string(), Some("b".to_string())),
            ]
        );

        let without_a = ProxyPool { proxies: vec![proxy("b")], ..pool.clone() };
        assert!(restored.set_proxy_pool(without_a).await.is_err());
        assert_eq!(restored.proxy_pool().await, pool);
        Ok(())
    }

    #[tokio::test]
    async fn set_proxy_settings_rejects_unsupported_scheme() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        let temp = temp.unwrap_or_else(|_| unreachable!());
        let state = AppState::new(&temp.path().to_string_lossy());

        let invalid = rustatio_core::proxy::ProxySettings {
            enabled: true,
            url: "ftp://proxy:21".to_string(),
            ..ProxySettings::default()
        };
        assert!(state.set_proxy_settings(invalid).await.is_err());
        assert_eq!(state.proxy_settings().await, rustatio_core::proxy::ProxySettings::default());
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

        let config = rustatio_core::faker::FakerConfig {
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
            rustatio_core::faker::FakerConfig::default(),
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
