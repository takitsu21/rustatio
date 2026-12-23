//! Shared instance deletion helpers that also clean up watch folder hashes.

use crate::api::ServerState;
use crate::services::error::ServiceError;
use crate::services::persistence::InstanceSource;
use crate::services::state::DeletedInstance;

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
