use crate::instance::build_summary;
use crate::state::AppState;
use rustatio_core::faker::{
    apply_runtime_stats, should_delete_instance, stats_dirty, FakerState, FakerStats,
    RatioFakerHandle,
};
use rustatio_core::grid::InstanceSummary;
use rustatio_core::logger::set_instance_context_str;
use rustatio_core::retry::{should_log_retry_failure, RetryQueue};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const TICK: Duration = Duration::from_secs(5);

struct Task {
    id: u32,
    faker: Arc<RatioFakerHandle>,
    name: String,
    interval: u64,
    retry: bool,
    info_hash: [u8; 20],
    watch_folder: bool,
}

fn tracker_retryable(state: FakerState, tracker_error: Option<&str>) -> bool {
    rustatio_core::faker::should_retry_tracker(state, tracker_error)
}

fn should_update(state: FakerState, tracker_error: Option<&str>, retry_due: bool) -> bool {
    matches!(state, FakerState::Running)
        || (rustatio_core::faker::should_retry_tracker(state, tracker_error) && retry_due)
}

fn log_file_delete_error(attempt: u32, id: u32, error: &str) {
    if should_log_retry_failure(attempt) {
        log::warn!("Workflow could not delete torrent file for instance {id}: {error}");
    } else {
        log::debug!("Workflow could not delete torrent file for instance {id}: {error}");
    }
}

pub fn spawn(state: AppState, app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut timer = tokio::time::interval(TICK);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut due = HashMap::new();
        let mut retries = RetryQueue::default();

        loop {
            timer.tick().await;
            tick(&state, &app, &mut due, &mut retries).await;
        }
    });
}

async fn tick(
    state: &AppState,
    app: &AppHandle,
    due: &mut HashMap<u32, Instant>,
    retries: &mut RetryQueue<u32>,
) {
    let mut dirty = false;
    let mut updated = Vec::new();
    let mut deleted = Vec::new();
    let now = Instant::now();

    let instances = snapshot(state).await;
    let ids: HashSet<u32> = instances.iter().map(|item| item.id).collect();

    for task in instances {
        let id = task.id;
        let before = task.faker.stats_snapshot();
        if should_delete_instance(&before)
            || (before.stop_condition_met && before.delete_torrent_file)
        {
            if before.delete_torrent_file && retries.waiting(&id, now) {
                continue;
            }
            if matches!(
                apply_after_run(state, &task, &before, retries, now).await,
                AfterOutcome::Removed
            ) {
                due.remove(&id);
                deleted.push(id);
                dirty = true;
            }
            continue;
        }
        retries.clear(&id);

        let interval = Duration::from_secs(task.interval.max(1));
        let next = *due.entry(id).or_insert(now + interval);
        if !task.retry && now < next {
            continue;
        }

        let Some((before, after)) = run(id, &task.faker, &task.name).await else {
            continue;
        };

        due.insert(id, now + interval);

        match apply_after_run(state, &task, &after, retries, now).await {
            AfterOutcome::Removed => {
                due.remove(&id);
                deleted.push(id);
                dirty = true;
                continue;
            }
            AfterOutcome::Failed => {
                store(state, id, &after).await;
                dirty |= stats_dirty(&before, &after);
                updated.push(id);
                continue;
            }
            AfterOutcome::None => {}
        }

        store(state, id, &after).await;
        dirty |= stats_dirty(&before, &after);
        updated.push(id);
    }

    due.retain(|id, _| ids.contains(id));
    retries.retain(|id| ids.contains(id));
    publish(state, app, dirty, &updated, &deleted).await;
}

enum AfterOutcome {
    None,
    Removed,
    Failed,
}

async fn run_file_delete(
    state: &AppState,
    task: &Task,
    retries: &mut RetryQueue<u32>,
    now: Instant,
) -> bool {
    match handle_file_delete(state, task).await {
        Ok(()) => {
            retries.clear(&task.id);
            true
        }
        Err(error) => {
            let attempt = retries.record(task.id, now);
            log_file_delete_error(attempt, task.id, &error);
            false
        }
    }
}

async fn apply_after_run(
    state: &AppState,
    task: &Task,
    after: &FakerStats,
    retries: &mut RetryQueue<u32>,
    now: Instant,
) -> AfterOutcome {
    if after.stop_condition_met && after.delete_torrent_file {
        return if run_file_delete(state, task, retries, now).await {
            AfterOutcome::Removed
        } else {
            AfterOutcome::Failed
        };
    }
    if should_delete_instance(after) {
        delete(state, task.id).await;
        return AfterOutcome::Removed;
    }
    AfterOutcome::None
}

async fn handle_file_delete(state: &AppState, task: &Task) -> Result<(), String> {
    if !task.watch_folder {
        delete(state, task.id).await;
        return Ok(());
    }
    let guard = state.watch.read().await;
    rustatio_watch::engine::delete_tracked_file(guard.as_ref(), &task.info_hash).await?;
    drop(guard);
    delete(state, task.id).await;
    Ok(())
}

async fn snapshot(state: &AppState) -> Vec<Task> {
    let fakers = state.fakers.read().await;
    fakers
        .iter()
        .map(|(id, instance)| {
            let name = if instance.summary.name.is_empty() {
                id.to_string()
            } else {
                instance.summary.name.clone()
            };
            let retry = instance
                .faker
                .with_stats(|stats| tracker_retryable(stats.state, stats.tracker_error.as_deref()));
            Task {
                id: *id,
                faker: Arc::clone(&instance.faker),
                name,
                interval: instance.config.update_interval_seconds,
                retry,
                info_hash: instance.summary.info_hash,
                watch_folder: matches!(
                    instance.source,
                    rustatio_watch::types::InstanceSource::WatchFolder
                ),
            }
        })
        .collect()
}

async fn run(id: u32, faker: &RatioFakerHandle, name: &str) -> Option<(FakerStats, FakerStats)> {
    let before = faker.stats_snapshot();
    let retry = retry_due(&before, faker).await;

    if !should_update(before.state, before.tracker_error.as_deref(), retry) {
        return None;
    }

    set_instance_context_str(Some(name));
    let result = if retry {
        faker.recover_tracker().await.map(|_| ()).map_err(|error| error.to_string())
    } else {
        faker.update().await.map_err(|error| error.to_string())
    };

    if let Err(error) = result {
        log::warn!("Scheduler update failed for instance {id}: {error}");
        set_instance_context_str(None);
        return None;
    }

    let after = faker.stats_snapshot();
    set_instance_context_str(None);
    Some((before, after))
}

async fn retry_due(stats: &FakerStats, faker: &RatioFakerHandle) -> bool {
    tracker_retryable(stats.state, stats.tracker_error.as_deref())
        && faker.tracker_retry_due_now().await
}

async fn delete(state: &AppState, id: u32) {
    let removed = state.fakers.write().await.remove(&id);
    let Some(instance) = removed else {
        return;
    };

    if matches!(instance.source, rustatio_watch::types::InstanceSource::WatchFolder) {
        remove_hash(state, instance.summary.info_hash).await;
    }

    if let Err(error) = instance.faker.stop().await {
        log::warn!("Scheduler failed to stop deleted instance {id}: {error}");
    }
}

async fn remove_hash(state: &AppState, hash: [u8; 20]) {
    let guard = state.watch.read().await;
    if let Some(watch) = guard.as_ref() {
        watch.remove_info_hash(&hash).await;
    }
}

async fn store(state: &AppState, id: u32, stats: &FakerStats) {
    let mut fakers = state.fakers.write().await;
    if let Some(instance) = fakers.get_mut(&id) {
        instance.cumulative_uploaded = stats.uploaded;
        instance.cumulative_downloaded = stats.downloaded;
        apply_runtime_stats(&mut instance.config, stats);
    }
}

async fn summaries(state: &AppState, ids: &[u32]) -> Vec<InstanceSummary> {
    let fakers = state.fakers.read().await;
    ids.iter()
        .filter_map(|id| {
            fakers.get(id).map(|instance| {
                instance.faker.with_stats(|stats| build_summary(*id, instance, stats))
            })
        })
        .collect()
}

async fn publish(state: &AppState, app: &AppHandle, dirty: bool, updated: &[u32], deleted: &[u32]) {
    if !updated.is_empty() {
        let list = summaries(state, updated).await;
        if let Err(error) = app.emit("instance-summaries", list) {
            log::warn!("Failed to emit instance summaries: {error}");
        }
    }

    for id in deleted {
        if let Err(error) = app.emit("instance-deleted", id.to_string()) {
            log::warn!("Failed to emit deleted instance {id}: {error}");
        }
    }

    if !deleted.is_empty() {
        state.refresh_peer_listener_port().await;
    }

    if dirty {
        if let Err(error) = state.save_state().await {
            log::warn!("Scheduler failed to save state: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::FakerInstance;
    use rustatio_core::faker::{FakerConfig, PostStopAction, RatioFaker, TRACKER_UNAVAILABLE};
    use rustatio_core::torrent::TorrentInfo;
    use rustatio_watch::types::InstanceSource;

    fn app_state() -> AppState {
        crate::state::test_app_state()
    }

    async fn insert_instance(
        state: &AppState,
        id: u32,
        source: InstanceSource,
    ) -> Result<Task, String> {
        let info = TorrentInfo {
            info_hash: [5u8; 20],
            announce: "https://tracker.test/announce".to_string(),
            announce_list: None,
            name: "delete-file".to_string(),
            total_size: 1024,
            piece_length: 256,
            num_pieces: 4,
            creation_date: None,
            comment: None,
            created_by: None,
            is_single_file: true,
            file_count: 1,
            files: Vec::new(),
        };
        let summary = info.summary();
        let torrent = Arc::new(info);
        let workflow = serde_json::from_value(serde_json::json!({
            "name": "Remove file",
            "blocks": [{"kind": "update", "next": 1}, {"kind": "delete_file"}]
        }))
        .map_err(|error| error.to_string())?;
        let config = FakerConfig { workflow: Some(Arc::new(workflow)), ..FakerConfig::default() };
        let faker = RatioFaker::new(Arc::clone(&torrent), config.clone(), None)
            .map_err(|error| error.to_string())?;
        let faker = Arc::new(RatioFakerHandle::new(faker));
        state.fakers.write().await.insert(
            id,
            FakerInstance {
                faker: Arc::clone(&faker),
                torrent,
                summary: Arc::new(summary),
                config,
                cumulative_uploaded: 0,
                cumulative_downloaded: 0,
                tags: Vec::new(),
                created_at: 0,
                source,
            },
        );
        Ok(Task {
            id,
            faker,
            name: "delete-file".to_string(),
            interval: 5,
            retry: false,
            info_hash: [5u8; 20],
            watch_folder: matches!(source, InstanceSource::WatchFolder),
        })
    }

    fn delete_stats(task: &Task, delete_file: bool) -> FakerStats {
        let mut stats = task.faker.stats_snapshot();
        stats.stop_condition_met = true;
        stats.delete_torrent_file = delete_file;
        stats.post_stop_action = PostStopAction::DeleteInstance;
        stats
    }

    #[tokio::test]
    async fn delete_file_waits_for_watch_service_and_index() -> Result<(), String> {
        let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
        let state = app_state();
        let task = insert_instance(&state, 2, InstanceSource::WatchFolder).await?;
        let (deleted, failed) = state.delete_instances(vec![2], true).await;
        assert_eq!((deleted.len(), failed.len()), (0, 1));
        let error = handle_file_delete(&state, &task).await.err();
        assert!(
            matches!(error.as_deref(), Some(message) if message.contains("watch service unavailable"))
        );
        assert!(state.fakers.read().await.contains_key(&2));

        let watch = crate::watch::build_watch_service(
            state.clone(),
            Arc::clone(&state.settings.default_config),
            Some(crate::persistence::WatchSettings {
                watch_dir: Some(temp.path().to_string_lossy().to_string()),
                ..crate::persistence::WatchSettings::default()
            }),
        );
        *state.watch.write().await = Some(watch);
        assert!(
            matches!(handle_file_delete(&state, &task).await, Err(message) if message.contains("index unavailable"))
        );
        assert!(state.fakers.read().await.contains_key(&2));
        Ok(())
    }

    #[tokio::test]
    async fn post_workflow_delete_file_uses_watch_path_and_retries() -> Result<(), String> {
        let now = Instant::now();
        let state = app_state();
        let task = insert_instance(&state, 3, InstanceSource::WatchFolder).await?;
        let after = delete_stats(&task, true);
        let mut retries = RetryQueue::default();
        assert!(matches!(
            apply_after_run(&state, &task, &after, &mut retries, now).await,
            AfterOutcome::Failed
        ));
        assert!(state.fakers.read().await.contains_key(&3));
        assert!(retries.waiting(&3, now));
        Ok(())
    }

    #[tokio::test]
    async fn post_workflow_delete_removes_watch_folder_instance() -> Result<(), String> {
        let now = Instant::now();
        let state = app_state();
        let task = insert_instance(&state, 4, InstanceSource::WatchFolder).await?;
        let after = delete_stats(&task, false);
        let mut retries = RetryQueue::default();
        assert!(matches!(
            apply_after_run(&state, &task, &after, &mut retries, now).await,
            AfterOutcome::Removed
        ));
        assert!(!state.fakers.read().await.contains_key(&4));
        Ok(())
    }

    #[tokio::test]
    async fn post_workflow_delete_file_removes_manual_instance() -> Result<(), String> {
        let now = Instant::now();
        let state = app_state();
        let task = insert_instance(&state, 5, InstanceSource::Manual).await?;
        let after = delete_stats(&task, true);
        let mut retries = RetryQueue::default();
        assert!(matches!(
            apply_after_run(&state, &task, &after, &mut retries, now).await,
            AfterOutcome::Removed
        ));
        assert!(!state.fakers.read().await.contains_key(&5));
        Ok(())
    }

    #[test]
    fn only_running_or_due_tracker_retries_are_updated() {
        assert!(should_update(FakerState::Running, None, false));
        assert!(should_update(FakerState::Stopped, Some(TRACKER_UNAVAILABLE), true));
        assert!(!should_update(FakerState::Stopped, Some(TRACKER_UNAVAILABLE), false));
        assert!(!should_update(FakerState::Stopped, Some("Other error"), true));
        assert!(!should_update(FakerState::Paused, None, false));
        assert!(!should_update(FakerState::Idle, None, false));
    }

    #[test]
    fn tracker_retryable_requires_stopped_and_unavailable_error() {
        assert!(tracker_retryable(FakerState::Stopped, Some(TRACKER_UNAVAILABLE)));
        assert!(!tracker_retryable(FakerState::Running, Some(TRACKER_UNAVAILABLE)));
        assert!(!tracker_retryable(FakerState::Stopped, Some("Other error")));
        assert!(!tracker_retryable(FakerState::Stopped, None));
    }

    #[test]
    fn changed_compares_summary_fields() {
        let mut before =
            RatioFaker::stats_from_config(&rustatio_core::faker::FakerConfig::default());
        let mut after = before.clone();
        assert!(!stats_dirty(&before, &after));

        after.state = FakerState::Running;
        assert!(stats_dirty(&before, &after));

        after = before.clone();
        after.tracker_error = Some(TRACKER_UNAVAILABLE.to_string());
        assert!(stats_dirty(&before, &after));

        before.uploaded = 100;
        after = before.clone();
        after.uploaded = 200;
        assert!(!stats_dirty(&before, &after));
    }
}
