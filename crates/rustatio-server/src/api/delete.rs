//! Shared instance deletion helpers that also clean up watch folder hashes.

use crate::api::ServerState;
use crate::services::error::ServiceError;
use crate::services::persistence::InstanceSource;
use crate::services::state::DeletedInstance;
use rustatio_watch::engine::delete_tracked_file;

impl ServerState {
    /// Delete one instance and remove its watch-folder hash when force-deleting a watched torrent.
    pub async fn delete_instance(
        &self,
        id: &str,
        force: bool,
    ) -> Result<Option<DeletedInstance>, ServiceError> {
        let deleted = self.app.delete_instance_with_metadata(id, force).await?;
        if force {
            if let Some(item) = &deleted {
                if item.source == InstanceSource::WatchFolder {
                    self.watch.write().await.remove_info_hash(&item.info_hash).await;
                }
            }
        }
        Ok(deleted)
    }

    /// Delete the watch-folder `.torrent` files of several instances. Returns the ids
    /// that can be deleted and the ones whose file could not be removed.
    pub async fn delete_watch_files(
        &self,
        ids: Vec<String>,
    ) -> (Vec<String>, Vec<(String, ServiceError)>) {
        let mut ready = Vec::new();
        let mut failed = Vec::new();
        for id in ids {
            let hash = self.app.instances.read().await.get(&id).and_then(|instance| {
                (instance.source == InstanceSource::WatchFolder)
                    .then_some(instance.torrent_info_hash)
            });
            if let Some(hash) = hash {
                let watch = self.watch.read().await;
                if let Err(error) = delete_tracked_file(Some(&*watch), &hash).await {
                    failed.push((id, ServiceError::Invalid(error)));
                    continue;
                }
            }
            ready.push(id);
        }
        (ready, failed)
    }

    /// Delete several instances, persist once, and clean up watch-folder hashes.
    pub async fn delete_instances(
        &self,
        ids: &[String],
        force: bool,
    ) -> (Vec<DeletedInstance>, Vec<(String, ServiceError)>) {
        let (deleted, failed) = self.app.delete_instances_with_metadata(ids, force).await;
        if force {
            let hashes: Vec<[u8; 20]> = deleted
                .iter()
                .filter(|item| item.source == InstanceSource::WatchFolder)
                .map(|item| item.info_hash)
                .collect();
            if !hashes.is_empty() {
                let watch = self.watch.write().await;
                for hash in hashes {
                    watch.remove_info_hash(&hash).await;
                }
            }
        }
        (deleted, failed)
    }
}
