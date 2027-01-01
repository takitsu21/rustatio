use super::instance::FakerInstance;
use super::persistence::InstanceSource;
use super::state::AppState;
use super::watch::WatchService;
use rustatio_core::faker::{
    FakerState, FakerStats, RatioFakerHandle, should_delete_instance, stats_dirty,
};
use rustatio_core::logger::{InstanceContext, with_instance_context};
use rustatio_core::retry::{RetryQueue, should_log_retry_failure};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{RwLock, mpsc};

#[derive(Default)]
struct Batch {
    dirty: bool,
    updated: Vec<String>,
    deletions: Vec<String>,
    verified_deletions: Vec<String>,
}

/// Attach the instance to a line logged outside its handle.
fn log_for(id: &str, log: impl FnOnce()) {
    with_instance_context(&Arc::new(InstanceContext::new(id, "")), log);
}

fn log_file_delete_error(attempt: u32, id: &str, error: &str) {
    log_for(id, || {
        if should_log_retry_failure(attempt) {
            tracing::warn!("Workflow could not delete torrent file for instance {id}: {error}");
        } else {
            tracing::debug!("Workflow could not delete torrent file for instance {id}: {error}");
        }
    });
}

struct Scheduled {
    id: String,
    faker: Arc<RatioFakerHandle>,
    can_delete: bool,
    watch_folder: bool,
    info_hash: [u8; 20],
}

pub struct Scheduler {
    interval: Duration,
    shutdown_tx: Option<mpsc::Sender<()>>,
    task_handle: Option<tokio::task::JoinHandle<()>>,
}

#[tokio::test]
async fn timeout_joins_stuck_worker_before_returning() {
    let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        let _tx = tx;
        std::future::pending::<()>().await;
    });
    rustatio_core::worker::finish(handle, Duration::ZERO).await;
    assert!(matches!(rx.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Closed)));
}

impl Scheduler {
    pub fn new() -> Self {
        Self::with_interval(update_interval())
    }

    pub const fn with_interval(interval: Duration) -> Self {
        Self { interval, shutdown_tx: None, task_handle: None }
    }

    pub fn start(
        &mut self,
        state: AppState,
        pending: Vec<String>,
        watch: Arc<RwLock<WatchService>>,
    ) {
        if self.task_handle.is_some() {
            return;
        }

        let (shutdown_tx, mut shutdown_rx) = mpsc::channel(1);
        let interval = self.interval;
        let handle = tokio::spawn(async move {
            tokio::select! {
                _ = shutdown_rx.recv() => return,
                () = state.resume_saved(pending) => {}
            }
            let mut retries = RetryQueue::default();
            scheduler_loop(interval, state, watch, &mut retries, shutdown_rx).await;
        });

        self.shutdown_tx = Some(shutdown_tx);
        self.task_handle = Some(handle);

        tracing::info!("Centralized scheduler started");
    }

    pub async fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(()).await;
        }
        if let Some(handle) = self.task_handle.take() {
            rustatio_core::worker::finish(handle, Duration::from_secs(5)).await;
        }
        tracing::info!("Centralized scheduler stopped");
    }
}

const DEFAULT_UPDATE_INTERVAL: Duration = Duration::from_secs(5);

fn update_interval_from(value: Option<&str>) -> Duration {
    value
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|millis| *millis > 0)
        .map_or(DEFAULT_UPDATE_INTERVAL, Duration::from_millis)
}

fn update_interval() -> Duration {
    update_interval_from(std::env::var("SCHEDULER_INTERVAL_MS").ok().as_deref())
}

async fn scheduler_loop(
    update_interval: Duration,
    state: AppState,
    watch: Arc<RwLock<WatchService>>,
    retries: &mut RetryQueue<String>,
    mut shutdown_rx: mpsc::Receiver<()>,
) {
    let save_interval = Duration::from_secs(30);
    let mut last_save = std::time::Instant::now();

    tracing::info!("Scheduler loop started");

    loop {
        tokio::select! {
            _ = shutdown_rx.recv() => {
                tracing::info!("Scheduler received shutdown signal");
                break;
            }
            () = tokio::time::sleep(update_interval) => {
                let (dirty, updated) =
                    update_instances(&state, &state.instances, Some(&watch), retries).await;

                if !updated.is_empty() {
                    state.emit_instance_summaries(&updated).await;
                }

                if dirty && let Err(e) = state.save_state().await {
                    tracing::warn!("Scheduler: failed to save state after runtime change: {}", e);
                }

                if last_save.elapsed() >= save_interval {
                    if let Err(e) = state.save_state().await {
                        tracing::warn!("Scheduler: failed to save state: {}", e);
                    }
                    last_save = std::time::Instant::now();
                }
            }
        }
    }

    tracing::info!("Scheduler loop stopped");
}

async fn snapshot(instances: &Arc<RwLock<HashMap<String, FakerInstance>>>) -> Vec<Scheduled> {
    let guard = instances.read().await;
    guard
        .iter()
        .map(|(id, inst)| {
            let workflow = inst.config.workflow.is_some();
            let watch_folder = inst.source == InstanceSource::WatchFolder;
            Scheduled {
                id: id.clone(),
                faker: Arc::clone(&inst.faker),
                can_delete: workflow,
                watch_folder,
                info_hash: inst.torrent_info_hash,
            }
        })
        .collect()
}

async fn handle_file_delete(
    watch: Option<&Arc<RwLock<WatchService>>>,
    item: &Scheduled,
) -> Result<(), String> {
    let guard = match watch {
        Some(watch) => Some(watch.read().await),
        None => None,
    };
    let service = guard.as_deref();
    rustatio_watch::engine::delete_tracked_file(service, &item.info_hash).await
}

async fn update_one(state: &AppState, item: &Scheduled, before: &FakerStats) -> Option<FakerStats> {
    let should_update = matches!(before.state, FakerState::Running);
    let should_retry = matches!(before.state, FakerState::Stopped)
        && item.faker.can_retry_tracker().await
        && item.faker.tracker_retry_due_now().await;

    if !should_update && !should_retry {
        return None;
    }

    let result = if should_retry {
        state.recover_tracker_runtime(&item.id).await.map(|_| ())
    } else {
        state.update_instance_runtime(&item.id).await.map(|_| ())
    };
    if let Err(error) = result {
        let action = if should_retry { "tracker recovery" } else { "update" };
        log_for(&item.id, || {
            tracing::warn!("Scheduler: {} failed for instance {}: {}", action, item.id, error);
        });
        return None;
    }
    if should_retry {
        state.refresh_peer_listener_port().await;
    }

    Some(item.faker.stats_snapshot())
}

async fn handle_watch_delete(
    watch: Option<&Arc<RwLock<WatchService>>>,
    retries: &mut RetryQueue<String>,
    now: Instant,
    item: &Scheduled,
    batch: &mut Batch,
) {
    if !retries.waiting(&item.id, now) {
        match handle_file_delete(watch, item).await {
            Ok(()) => {
                retries.clear(&item.id);
                batch.verified_deletions.push(item.id.clone());
                batch.dirty = true;
                return;
            }
            Err(error) => {
                let attempt = retries.record(item.id.clone(), now);
                log_file_delete_error(attempt, &item.id, &error);
            }
        }
    }
    batch.dirty = true;
    batch.updated.push(item.id.clone());
}

async fn finish_deletions(
    state: &AppState,
    watch: Option<&Arc<RwLock<WatchService>>>,
    batch: &mut Batch,
) {
    if batch.deletions.is_empty() && batch.verified_deletions.is_empty() {
        return;
    }
    let mut failures = Vec::new();
    for (ids, force) in [(&batch.deletions, false), (&batch.verified_deletions, true)] {
        if ids.is_empty() {
            continue;
        }
        let (deleted, failed) = state.delete_instances_with_metadata(ids, force).await;
        failures.extend(failed);
        if force && let Some(watch) = watch {
            let service = watch.read().await;
            for item in deleted.iter().filter(|item| item.source == InstanceSource::WatchFolder) {
                service.remove_info_hash(&item.info_hash).await;
            }
        }
    }
    for (id, error) in failures {
        log_for(&id, || {
            tracing::warn!("Workflow could not delete instance {id}: {}", error.message_for(&id));
        });
        batch.updated.push(id);
        batch.dirty = true;
    }
}

async fn update_instances(
    state: &AppState,
    instances: &Arc<RwLock<HashMap<String, FakerInstance>>>,
    watch: Option<&Arc<RwLock<WatchService>>>,
    retries: &mut RetryQueue<String>,
) -> (bool, Vec<String>) {
    let items = snapshot(instances).await;
    let ids: HashSet<String> = items.iter().map(|item| item.id.clone()).collect();
    let mut batch = Batch::default();
    let now = Instant::now();

    for item in items {
        let before = item.faker.stats_snapshot();
        if before.stop_condition_met && before.delete_torrent_file {
            if item.watch_folder {
                if retries.waiting(&item.id, now) {
                    continue;
                }
                match handle_file_delete(watch, &item).await {
                    Ok(()) => {
                        retries.clear(&item.id);
                        batch.verified_deletions.push(item.id.clone());
                        batch.dirty = true;
                    }
                    Err(error) => {
                        let attempt = retries.record(item.id.clone(), now);
                        log_file_delete_error(attempt, &item.id, &error);
                    }
                }
            } else {
                retries.clear(&item.id);
                batch.deletions.push(item.id.clone());
            }
            continue;
        }
        retries.clear(&item.id);
        // A manual update can finish the workflow between scheduler ticks.
        if item.can_delete && should_delete_instance(&before) {
            if item.watch_folder {
                batch.verified_deletions.push(item.id.clone());
            } else {
                batch.deletions.push(item.id.clone());
            }
            continue;
        }
        let Some(after) = update_one(state, &item, &before).await else {
            continue;
        };
        if item.can_delete && should_delete_instance(&after) {
            if item.watch_folder && after.delete_torrent_file {
                handle_watch_delete(watch, retries, now, &item, &mut batch).await;
                continue;
            }
            if item.watch_folder {
                batch.verified_deletions.push(item.id.clone());
            } else {
                batch.deletions.push(item.id.clone());
            }
            continue;
        }
        if stats_dirty(&before, &after) {
            batch.dirty = true;
        }
        batch.updated.push(item.id.clone());
    }

    retries.retain(|id| ids.contains(id));
    finish_deletions(state, watch, &mut batch).await;
    (batch.dirty, batch.updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::events::EventBroadcaster;
    use rustatio_core::faker::{FakerConfig, PostStopAction, TRACKER_UNAVAILABLE};
    use rustatio_core::protocol::tracker::TrackerError;
    use rustatio_core::test_util::{ANNOUNCE, fake_tracker, fixed_tracker};
    use rustatio_core::torrent::TorrentInfo;

    fn torrent() -> TorrentInfo {
        TorrentInfo {
            info_hash: [9; 20],
            announce: "http://tracker.test/announce".to_string(),
            announce_list: None,
            name: "retry".to_string(),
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

    fn workflow_config(workflow: serde_json::Value) -> anyhow::Result<FakerConfig> {
        Ok(FakerConfig {
            workflow: Some(Arc::new(serde_json::from_value(workflow)?)),
            ..FakerConfig::default()
        })
    }

    fn delete_stats(faker: &RatioFakerHandle, delete_file: bool) -> FakerStats {
        let mut stats = faker.stats_snapshot();
        stats.state = FakerState::Stopped;
        stats.stop_condition_met = true;
        stats.delete_torrent_file = delete_file;
        stats.post_stop_action = PostStopAction::DeleteInstance;
        stats
    }

    #[test]
    fn scheduler_warnings_carry_their_instance() {
        use tracing_subscriber::layer::SubscriberExt;

        let (sender, mut receiver) = tokio::sync::broadcast::channel(8);
        let layer = crate::util::logging::BroadcastLayer::new(sender);
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            super::log_file_delete_error(1, "a", "denied");
        });

        assert_eq!(receiver.try_recv().ok().and_then(|event| event.instance).as_deref(), Some("a"));
    }

    #[tokio::test]
    async fn tracker_retry_leaves_save_and_emit_to_scheduler() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().to_string_lossy().to_string();
        let state = AppState::new(&path);
        *state.http_client.write().await = fake_tracker(|_| async {
            Err(TrackerError::HttpError("connection refused".to_string()))
        });

        state
            .create_instance("retry", torrent(), FakerConfig::default())
            .await
            .map_err(anyhow::Error::msg)?;
        {
            let instances = state.instances.read().await;
            let instance = instances.get("retry").ok_or_else(|| anyhow::anyhow!("missing"))?;
            let mut stats = instance.faker.stats_snapshot();
            stats.state = FakerState::Stopped;
            stats.tracker_error = Some(TRACKER_UNAVAILABLE.to_string());
            stats.tracker_retry_attempt = 1;
            stats.tracker_retry_at_ms = Some(0);
            instance.faker.restore_snapshot(stats).await;
        }

        let state_file = temp.path().join("state.json");
        tokio::fs::remove_file(&state_file).await?;
        let mut events = state.subscribe_instance_events();

        let (_, updated) =
            update_instances(&state, &state.instances, None, &mut RetryQueue::default()).await;
        assert_eq!(updated, vec!["retry".to_string()]);
        assert!(!state_file.exists(), "retry update must not persist before scheduler decides");
        assert!(
            matches!(events.try_recv(), Err(tokio::sync::broadcast::error::TryRecvError::Empty)),
            "retry update must not emit before scheduler"
        );
        Ok(())
    }

    #[tokio::test]
    async fn workflow_delete_after_manual_tick() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        *state.http_client.write().await = fixed_tracker(ANNOUNCE);
        let config = workflow_config(serde_json::json!({
            "name": "Delete",
            "blocks": [{"kind": "update", "next": 1}, {"kind": "delete"}]
        }))?;
        state.create_instance("manual", torrent(), config).await.map_err(anyhow::Error::msg)?;
        {
            let instances = state.instances.read().await;
            let instance = instances.get("manual").ok_or_else(|| anyhow::anyhow!("missing"))?;
            let mut stats = instance.faker.stats_snapshot();
            stats.state = FakerState::Running;
            instance.faker.restore_snapshot(stats).await;
        }
        let stats = state.update_instance_runtime("manual").await.map_err(anyhow::Error::msg)?;
        assert!(should_delete_instance(&stats));
        update_instances(&state, &state.instances, None, &mut RetryQueue::default()).await;
        assert!(state.instances.read().await.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn workflow_delete_file_retries_when_watch_service_is_unavailable() -> anyhow::Result<()>
    {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().join("data").to_string_lossy());
        let config = workflow_config(serde_json::json!({
            "name": "Remove file",
            "blocks": [{"kind": "update", "next": 1}, {"kind": "delete_file"}]
        }))?;
        state.create_instance("watched", torrent(), config).await.map_err(anyhow::Error::msg)?;
        let faker = {
            let mut instances = state.instances.write().await;
            let instance =
                instances.get_mut("watched").ok_or_else(|| anyhow::anyhow!("missing"))?;
            instance.source = InstanceSource::WatchFolder;
            Arc::clone(&instance.faker)
        };
        faker.restore_snapshot(delete_stats(&faker, true)).await;

        let mut retries = RetryQueue::default();
        update_instances(&state, &state.instances, None, &mut retries).await;
        assert!(state.instances.read().await.contains_key("watched"));
        assert!(retries.waiting(&"watched".to_string(), Instant::now()));
        let before = faker.stats_snapshot();
        assert!(before.stop_condition_met && before.delete_torrent_file);
        update_instances(&state, &state.instances, None, &mut retries).await;
        assert!(state.instances.read().await.contains_key("watched"));

        let mut cleared = faker.stats_snapshot();
        cleared.stop_condition_met = false;
        cleared.delete_torrent_file = false;
        faker.restore_snapshot(cleared).await;
        update_instances(&state, &state.instances, None, &mut retries).await;
        assert!(!retries.waiting(&"watched".to_string(), Instant::now()));
        Ok(())
    }

    #[tokio::test]
    async fn workflow_delete_file_removes_manual_instance() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        let config = workflow_config(serde_json::json!({
            "name": "Remove file",
            "blocks": [{"kind": "update", "next": 1}, {"kind": "delete_file"}]
        }))?;
        state.create_instance("manual", torrent(), config).await.map_err(anyhow::Error::msg)?;
        let faker = {
            let instances = state.instances.read().await;
            Arc::clone(&instances.get("manual").ok_or_else(|| anyhow::anyhow!("missing"))?.faker)
        };
        faker.restore_snapshot(delete_stats(&faker, true)).await;
        update_instances(&state, &state.instances, None, &mut RetryQueue::default()).await;
        assert!(state.instances.read().await.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn update_instances_prunes_removed_retry_entries() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        let mut retries = RetryQueue::default();
        let now = Instant::now();
        retries.record("gone".to_string(), now);
        assert!(retries.waiting(&"gone".to_string(), now));
        update_instances(&state, &state.instances, None, &mut retries).await;
        assert!(!retries.waiting(&"gone".to_string(), now));
        Ok(())
    }

    #[tokio::test]
    async fn normal_delete_batch_keeps_watch_folder_protection() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = AppState::new(&temp.path().to_string_lossy());
        state
            .create_instance("manual", torrent(), FakerConfig::default())
            .await
            .map_err(anyhow::Error::msg)?;
        {
            let mut instances = state.instances.write().await;
            let instance = instances.get_mut("manual").ok_or_else(|| anyhow::anyhow!("missing"))?;
            instance.source = InstanceSource::WatchFolder;
        }
        let mut batch = Batch { deletions: vec!["manual".to_string()], ..Batch::default() };
        finish_deletions(&state, None, &mut batch).await;
        assert!(state.instances.read().await.contains_key("manual"));
        assert_eq!(batch.updated, vec!["manual".to_string()]);
        Ok(())
    }

    #[test]
    fn scheduler_interval_defaults_and_accepts_millisecond_override() {
        assert_eq!(update_interval_from(None), DEFAULT_UPDATE_INTERVAL);
        assert_eq!(update_interval_from(Some("100")), Duration::from_millis(100));
        assert_eq!(update_interval_from(Some("0")), DEFAULT_UPDATE_INTERVAL);
        assert_eq!(update_interval_from(Some("invalid")), DEFAULT_UPDATE_INTERVAL);
    }
}
