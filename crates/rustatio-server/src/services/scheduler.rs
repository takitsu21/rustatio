use super::instance::FakerInstance;
use super::state::AppState;
use rustatio_core::{FakerState, RatioFakerHandle};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, RwLock};

pub struct Scheduler {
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
    pub const fn new() -> Self {
        Self { shutdown_tx: None, task_handle: None }
    }

    pub fn start(&mut self, state: AppState, pending: Vec<String>) {
        if self.task_handle.is_some() {
            return;
        }

        let (shutdown_tx, mut shutdown_rx) = mpsc::channel(1);
        let handle = tokio::spawn(async move {
            tokio::select! {
                _ = shutdown_rx.recv() => return,
                () = state.resume_saved(pending) => {}
            }
            let instances = Arc::clone(&state.instances);
            scheduler_loop(state, instances, shutdown_rx).await;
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

async fn scheduler_loop(
    state: AppState,
    instances: Arc<RwLock<HashMap<String, FakerInstance>>>,
    mut shutdown_rx: mpsc::Receiver<()>,
) {
    let update_interval = Duration::from_secs(5);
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
                let (dirty, updated) = update_instances(&state, &instances).await;

                if !updated.is_empty() {
                    state.emit_instance_summaries(&updated).await;
                }

                if dirty {
                    if let Err(e) = state.save_state().await {
                        tracing::warn!("Scheduler: failed to save state after runtime change: {}", e);
                    }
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

async fn update_instances(
    state: &AppState,
    instances: &Arc<RwLock<HashMap<String, FakerInstance>>>,
) -> (bool, Vec<String>) {
    let items: Vec<(String, Arc<RatioFakerHandle>)> = {
        let guard = instances.read().await;
        guard.iter().map(|(id, inst)| (id.clone(), Arc::clone(&inst.faker))).collect()
    };

    let mut dirty = false;
    let mut updated = Vec::new();

    for (id, faker) in items {
        let before = faker.stats_snapshot();
        let should_update = matches!(before.state, FakerState::Running);
        let should_retry = matches!(before.state, FakerState::Stopped)
            && faker.can_retry_tracker().await
            && faker.tracker_retry_due_now().await;

        if !should_update && !should_retry {
            continue;
        }

        let result = if should_retry {
            state.recover_tracker_runtime(&id).await.map(|_| ())
        } else {
            state.update_instance_runtime(&id).await.map(|_| ())
        };
        if let Err(e) = result {
            let action = if should_retry { "tracker recovery" } else { "update" };
            tracing::warn!("Scheduler: {} failed for instance {}: {}", action, id, e);
            continue;
        }
        if should_retry {
            state.refresh_peer_listener_port().await;
        }

        let after = faker.stats_snapshot();
        if std::mem::discriminant(&after.state) != std::mem::discriminant(&before.state)
            || after.stop_condition_met != before.stop_condition_met
            || after.is_idling != before.is_idling
            || after.tracker_error != before.tracker_error
            || after.tracker_retry_attempt != before.tracker_retry_attempt
            || after.tracker_retry_at_ms != before.tracker_retry_at_ms
        {
            dirty = true;
        }

        updated.push(id);
    }

    (dirty, updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::events::EventBroadcaster;
    use rustatio_core::{FakerConfig, TorrentInfo, TRACKER_UNAVAILABLE};

    fn torrent(port: u16) -> TorrentInfo {
        TorrentInfo {
            info_hash: [9; 20],
            announce: format!("http://127.0.0.1:{port}/announce"),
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

    #[tokio::test]
    async fn tracker_retry_leaves_save_and_emit_to_scheduler() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().to_string_lossy().to_string();
        let state = AppState::new(&path);

        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        drop(listener);

        state
            .create_instance("retry", torrent(port), FakerConfig::default())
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

        let (_, updated) = update_instances(&state, &state.instances).await;
        assert_eq!(updated, vec!["retry".to_string()]);
        assert!(!state_file.exists(), "retry update must not persist before scheduler decides");
        assert!(
            matches!(events.try_recv(), Err(tokio::sync::broadcast::error::TryRecvError::Empty)),
            "retry update must not emit before scheduler"
        );
        Ok(())
    }
}
