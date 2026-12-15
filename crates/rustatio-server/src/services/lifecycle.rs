use super::state::AppState;
use async_trait::async_trait;
use rustatio_core::logger::set_instance_context_str;
use rustatio_core::{FakerState, FakerStats, RatioFakerHandle};
use std::sync::Arc;

fn resolve_label(id: &str, name: &str) -> String {
    if name.is_empty() {
        id.to_string()
    } else {
        name.to_string()
    }
}

#[async_trait]
pub trait InstanceLifecycle {
    async fn start_instance(&self, id: &str) -> Result<(), String>;
    async fn recover_tracker_instance(&self, id: &str) -> Result<FakerStats, String>;
    async fn stop_instance(&self, id: &str) -> Result<FakerStats, String>;
    async fn pause_instance(&self, id: &str) -> Result<(), String>;
    async fn resume_instance(&self, id: &str) -> Result<(), String>;
    async fn update_instance(&self, id: &str) -> Result<FakerStats, String>;
    async fn update_stats_only(&self, id: &str) -> Result<FakerStats, String>;
}

impl AppState {
    async fn context_faker(&self, id: &str) -> Result<(String, Arc<RatioFakerHandle>), String> {
        let instances = self.instances.read().await;
        let instance = instances.get(id).ok_or("Instance not found")?;
        let label = resolve_label(id, &instance.summary.name);
        Ok((label, Arc::clone(&instance.faker)))
    }

    async fn record_runtime(&self, id: &str, stats: &FakerStats) {
        let mut instances = self.instances.write().await;
        if let Some(instance) = instances.get_mut(id) {
            instance.cumulative_uploaded = stats.uploaded;
            instance.cumulative_downloaded = stats.downloaded;
            instance.config.completion_percent = stats.torrent_completion;
        }
    }

    async fn finish_action(&self, id: &str, warning: &str) {
        if let Err(e) = self.save_state().await {
            tracing::warn!("{}: {}", warning, e);
        }
        self.refresh_peer_listener_port().await;
        self.emit_instance_summaries(&[id.to_string()]).await;
    }

    /// Recover a tracker without persisting or emitting; callers batch those side effects.
    pub(crate) async fn recover_tracker_runtime(&self, id: &str) -> Result<FakerStats, String> {
        let (label, faker) = self.context_faker(id).await?;
        set_instance_context_str(Some(&label));

        let stats = faker.recover_tracker().await.map_err(|e| e.to_string())?;
        self.record_runtime(id, &stats).await;
        Ok(stats)
    }

    /// Run an update tick without persisting or emitting; callers batch those side effects.
    pub(crate) async fn update_instance_runtime(&self, id: &str) -> Result<FakerStats, String> {
        let (label, faker) = self.context_faker(id).await?;
        set_instance_context_str(Some(&label));

        faker.update().await.map_err(|e| e.to_string())?;
        let stats = faker.stats_snapshot();
        self.record_runtime(id, &stats).await;
        Ok(stats)
    }
}

#[async_trait]
impl InstanceLifecycle for AppState {
    async fn start_instance(&self, id: &str) -> Result<(), String> {
        let (label, faker, restore) = {
            let instances = self.instances.read().await;
            let instance = instances.get(id).ok_or("Instance not found")?;
            let label = resolve_label(id, &instance.summary.name);
            let restore = instance.faker.with_stats(|stats| {
                matches!(stats.state, FakerState::Running | FakerState::Starting)
                    && stats.elapsed_time.as_secs() > 0
            });
            (label, Arc::clone(&instance.faker), restore)
        };
        set_instance_context_str(Some(&label));

        if restore {
            faker.restore_running().await.map_err(|e| e.to_string())?;
        } else {
            faker.start().await.map_err(|e| e.to_string())?;
        }
        self.finish_action(id, "Failed to save state after starting instance").await;

        Ok(())
    }

    async fn recover_tracker_instance(&self, id: &str) -> Result<FakerStats, String> {
        let stats = self.recover_tracker_runtime(id).await?;
        self.finish_action(id, "Failed to save state after tracker recovery attempt").await;
        Ok(stats)
    }

    async fn stop_instance(&self, id: &str) -> Result<FakerStats, String> {
        let (label, faker) = self.context_faker(id).await?;
        set_instance_context_str(Some(&label));

        faker.stop().await.map_err(|e| e.to_string())?;
        let stats = faker.stats_snapshot();
        self.record_runtime(id, &stats).await;
        self.finish_action(id, "Failed to save state after stopping instance").await;

        Ok(stats)
    }

    async fn pause_instance(&self, id: &str) -> Result<(), String> {
        let (label, faker) = self.context_faker(id).await?;
        set_instance_context_str(Some(&label));

        faker.pause().await.map_err(|e| e.to_string())?;
        self.finish_action(id, "Failed to save state after pausing instance").await;

        Ok(())
    }

    async fn resume_instance(&self, id: &str) -> Result<(), String> {
        let (label, faker) = self.context_faker(id).await?;
        set_instance_context_str(Some(&label));

        faker.resume().await.map_err(|e| e.to_string())?;
        self.finish_action(id, "Failed to save state after resuming instance").await;

        Ok(())
    }

    async fn update_instance(&self, id: &str) -> Result<FakerStats, String> {
        self.update_instance_runtime(id).await
    }

    async fn update_stats_only(&self, id: &str) -> Result<FakerStats, String> {
        let (label, faker) = self.context_faker(id).await?;
        set_instance_context_str(Some(&label));

        faker.update_stats_only().await.map_err(|e| e.to_string())?;
        let stats = faker.stats_snapshot();
        self.record_runtime(id, &stats).await;

        Ok(stats)
    }
}
