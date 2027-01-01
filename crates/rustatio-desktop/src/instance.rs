//! Instances and the operations that create, change and delete them.

use crate::error::AppError;
use crate::state::{AppState, now_secs};
use rustatio_core::faker::{FakerConfig, FakerStats, RatioFaker, RatioFakerHandle};
use rustatio_core::grid::InstanceSummary;
use rustatio_core::logger::{InstanceContext, with_instance_context};
use rustatio_core::torrent::{TorrentInfo, TorrentSummary};
use rustatio_watch::types::InstanceSource;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::MutexGuard;
use tokio::task::JoinSet;

pub struct FakerInstance {
    pub faker: Arc<RatioFakerHandle>,
    pub torrent: Arc<TorrentInfo>,
    pub summary: Arc<TorrentSummary>,
    pub config: FakerConfig,
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub tags: Vec<String>,
    pub created_at: u64,
    pub source: InstanceSource,
    /// Extra proxy given to this torrent, or none for the default one.
    pub proxy_id: Option<String>,
}

pub const fn source_label(source: InstanceSource) -> &'static str {
    rustatio_core::faker::source_label(matches!(source, InstanceSource::WatchFolder))
}

pub fn build_summary(id: u32, instance: &FakerInstance, stats: &FakerStats) -> InstanceSummary {
    InstanceSummary {
        tags: instance.tags.clone(),
        proxy_id: instance.proxy_id.clone(),
        source: source_label(instance.source).to_string(),
        created_at: instance.created_at,
        ..InstanceSummary::from_stats(id.to_string(), &instance.summary, stats)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub id: String,
    pub torrent: TorrentSummary,
    pub config: FakerConfig,
    pub stats: FakerStats,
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

impl AppState {
    pub async fn resolve_client_version(&self, config: &mut FakerConfig) {
        if config.client_version.is_none() {
            config.client_version = self.catalog.default_version(config.client_type).await;
        }
    }

    pub async fn build_instance(
        &self,
        id: u32,
        torrent: TorrentInfo,
        mut config: FakerConfig,
        proxy_id: Option<String>,
    ) -> Result<FakerInstance, AppError> {
        self.resolve_client_version(&mut config).await;
        let torrent = Arc::new(torrent.without_files());
        let summary = Arc::new(torrent.summary());
        let http_client = self.client_for(proxy_id.as_deref()).await?;
        let context = Arc::new(InstanceContext::new(id, &torrent.name));
        let faker = with_instance_context(&context, || {
            RatioFaker::new(Arc::clone(&torrent), config.clone(), Some(http_client))
        })
        .map_err(AppError::Create)?;

        Ok(FakerInstance {
            faker: Arc::new(RatioFakerHandle::new(id, faker)),
            torrent,
            summary,
            config,
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            tags: Vec::new(),
            created_at: now_secs(),
            source: InstanceSource::Manual,
            proxy_id,
        })
    }

    pub async fn create_torrent_instance(
        &self,
        id: u32,
        torrent: TorrentInfo,
        config: FakerConfig,
        tags: Vec<String>,
    ) -> Result<(), AppError> {
        let change = self.settings.proxy_changes.lock().await;
        let proxy_id = self.proxy_for_start(id).await;
        let mut instance = self.build_instance(id, torrent, config, proxy_id).await?;
        instance.tags = tags;
        self.fakers.write().await.insert(id, instance);
        drop(change);

        if let Err(error) = self.save_state().await {
            self.fakers.write().await.remove(&id);
            return Err(error);
        }
        self.refresh_peer_listener_port().await;
        Ok(())
    }

    /// Stop the instance of a torrent so that a new one can take its place. Returns its id and
    /// proxy, and the lock that keeps them valid until the new instance is inserted.
    pub async fn stop_to_replace(
        &self,
        info_hash: &[u8; 20],
    ) -> (MutexGuard<'_, ()>, Option<(u32, Option<String>)>) {
        let mut stopped: Option<Arc<RatioFakerHandle>> = None;
        loop {
            let change = self.settings.proxy_changes.lock().await;
            let current = self
                .fakers
                .read()
                .await
                .iter()
                .find(|(_, item)| item.summary.info_hash == *info_hash)
                .map(|(id, item)| (*id, item.proxy_id.clone(), Arc::clone(&item.faker)));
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

    /// Load a torrent into an existing instance. The same torrent keeps its seed time.
    pub async fn replace_torrent(
        &self,
        id: u32,
        torrent: TorrentInfo,
        config: FakerConfig,
    ) -> Result<(), AppError> {
        let _change = self.settings.proxy_changes.lock().await;
        let proxy_id =
            self.fakers.read().await.get(&id).ok_or(AppError::NotFound(id))?.proxy_id.clone();
        let built = self.build_instance(id, torrent, config, proxy_id).await?;
        let mut fakers = self.fakers.write().await;
        let instance = fakers.get_mut(&id).ok_or(AppError::NotFound(id))?;
        if instance.torrent.info_hash == built.torrent.info_hash {
            let mut stats = built.faker.stats_snapshot();
            stats.total_seed_time = instance.faker.with_stats(|stats| stats.total_seed_time);
            built.faker.restore_snapshot(stats).await;
        }
        instance.torrent = built.torrent;
        instance.summary = built.summary;
        instance.faker = built.faker;
        instance.source = built.source;
        instance.proxy_id = built.proxy_id;
        drop(fakers);
        Ok(())
    }

    pub async fn faker(&self, id: u32) -> Result<Arc<RatioFakerHandle>, AppError> {
        let fakers = self.fakers.read().await;
        fakers.get(&id).map(|item| Arc::clone(&item.faker)).ok_or(AppError::NotFound(id))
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
    /// With `delete_files`, their `.torrent` files in the watch folder go first, and an
    /// instance whose file cannot be removed is kept. Returns the deleted ids and the failures.
    pub async fn delete_instances(
        &self,
        ids: Vec<u32>,
        delete_files: bool,
    ) -> (Vec<u32>, Vec<(u32, AppError)>) {
        let mut tasks = JoinSet::new();
        for id in ids {
            let state = self.clone();
            tasks.spawn(async move {
                if delete_files && let Err(error) = state.delete_watch_file(id).await {
                    return (id, Err(error));
                }
                (id, state.delete_instance(id, true).await)
            });
        }

        let mut deleted = Vec::new();
        let mut failed = Vec::new();
        while let Some(result) = tasks.join_next().await {
            match result {
                Ok((id, Ok((true, _)))) => deleted.push(id),
                Ok((id, Ok((false, _)))) => failed.push((id, AppError::NotFound(id))),
                Ok((id, Err(error))) => failed.push((id, error)),
                Err(error) => log::error!("Grid delete join error: {error}"),
            }
        }
        if !deleted.is_empty() {
            self.save_applied_change().await;
        }
        (deleted, failed)
    }

    /// Does nothing for instances that do not come from the watch folder.
    async fn delete_watch_file(&self, id: u32) -> Result<(), AppError> {
        let hash = self.fakers.read().await.get(&id).and_then(|instance| {
            matches!(instance.source, InstanceSource::WatchFolder)
                .then_some(instance.summary.info_hash)
        });
        let Some(hash) = hash else { return Ok(()) };
        let watch = self.watch.read().await;
        rustatio_watch::engine::delete_tracked_file(watch.as_ref(), &hash)
            .await
            .map_err(AppError::Invalid)
    }

    /// Change the config of a stopped instance and save it. Restores the old one if saving fails.
    pub async fn apply_instance_config(
        &self,
        id: u32,
        config: FakerConfig,
    ) -> Result<(), AppError> {
        let old_config = self.replace_config(id, config, ConfigRule::StoppedOnly).await?;

        if let Err(error) = self.save_state().await {
            if let Some(instance) = self.fakers.write().await.get_mut(&id) {
                instance.config = old_config.clone();
                if let Err(restore) = instance.faker.update_config(old_config).await {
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
    pub async fn apply_live_config(&self, id: u32, config: FakerConfig) -> Result<(), AppError> {
        self.replace_config(id, config, ConfigRule::KeepTotals).await.map(|_| ())
    }

    /// Returns the previous config.
    async fn replace_config(
        &self,
        id: u32,
        mut config: FakerConfig,
        rule: ConfigRule,
    ) -> Result<FakerConfig, AppError> {
        self.resolve_client_version(&mut config).await;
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

        instance.faker.update_config(faker_config).await.map_err(AppError::UpdateConfig)?;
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
                    if matches!(instance.source, InstanceSource::WatchFolder) && !force =>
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

        if force && matches!(instance.source, InstanceSource::WatchFolder) {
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
