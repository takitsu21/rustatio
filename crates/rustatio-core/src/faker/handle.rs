use super::Result;
use super::config::FakerConfig;
use super::engine::RatioFaker;
use super::stats::{FakerState, FakerStats};
use crate::logger::{InstanceContext, in_instance_context};
use crate::protocol::tracker::ScrapeResponse;
use crate::proxy::TrackerHttpClient;
use instant::Instant;
use std::fmt::Display;
use std::sync::Arc;
use tokio::sync::{Mutex, watch};

#[cfg(not(target_arch = "wasm32"))]
use crate::{
    peer_listener::handle_is_connectable,
    protocol::peer::{PeerProtocolError, peer_id_to_array},
};

#[derive(Clone)]
pub struct RatioFakerHandle {
    /// Put on every log line of this instance.
    context: Arc<InstanceContext>,
    inner: Arc<Mutex<RatioFaker>>,
    stats_tx: watch::Sender<FakerStats>,
    stats_rx: watch::Receiver<FakerStats>,
}

impl RatioFakerHandle {
    pub fn new(id: impl Display, faker: RatioFaker) -> Self {
        let context = Arc::new(InstanceContext::new(id, faker.torrent_name()));
        let stats = faker.stats_snapshot();
        let (stats_tx, stats_rx) = watch::channel(stats);
        Self { context, inner: Arc::new(Mutex::new(faker)), stats_tx, stats_rx }
    }

    pub fn stats_snapshot(&self) -> FakerStats {
        self.stats_rx.borrow().clone()
    }

    /// Stats including transfers of a tick that still waits for the tracker,
    /// which `stats_snapshot` only shows once the tick is done.
    pub async fn current_stats(&self) -> FakerStats {
        self.inner.lock().await.stats_snapshot()
    }

    /// Read the latest stats without cloning the full snapshot (histories included).
    pub fn with_stats<R>(&self, f: impl FnOnce(&FakerStats) -> R) -> R {
        let stats = self.stats_rx.borrow();
        f(&stats)
    }

    pub async fn start(&self) -> Result<()> {
        in_instance_context(&self.context, async {
            let plan = {
                let mut guard = self.inner.lock().await;
                guard.begin_start()
            };

            if let Some(plan) = plan {
                let result = plan.execute().await;
                let mut guard = self.inner.lock().await;
                guard.apply_start_result(result);
                let _ = self.stats_tx.send(guard.stats_snapshot());
            }
            Ok(())
        })
        .await
    }

    pub async fn recover_tracker(&self) -> Result<FakerStats> {
        in_instance_context(&self.context, async {
            let plan = {
                let mut guard = self.inner.lock().await;
                guard.begin_recovery()?
            };

            let result = plan.execute().await;
            let mut guard = self.inner.lock().await;
            guard.apply_start_result(result);
            let stats = guard.stats_snapshot();
            let _ = self.stats_tx.send(stats.clone());
            Ok(stats)
        })
        .await
    }

    pub async fn stop(&self) -> Result<()> {
        in_instance_context(&self.context, async {
            let plan = {
                let mut guard = self.inner.lock().await;
                let plan = guard.begin_stop();
                self.stats_tx.send_replace(guard.stats_snapshot());
                plan
            };

            if let Some(plan) = plan {
                let result = plan.execute().await;
                let mut guard = self.inner.lock().await;
                guard.apply_stop_result(result);
                let _ = self.stats_tx.send(guard.stats_snapshot());
            }
            Ok(())
        })
        .await
    }

    pub async fn pause(&self) -> Result<()> {
        in_instance_context(&self.context, async {
            let mut guard = self.inner.lock().await;
            let result = guard.pause();
            let _ = self.stats_tx.send(guard.stats_snapshot());
            result
        })
        .await
    }

    pub async fn resume(&self) -> Result<()> {
        in_instance_context(&self.context, async {
            let mut guard = self.inner.lock().await;
            let result = guard.resume();
            let _ = self.stats_tx.send(guard.stats_snapshot());
            result
        })
        .await
    }

    pub async fn restore_running(&self) -> Result<()> {
        in_instance_context(&self.context, async {
            let plan = {
                let mut guard = self.inner.lock().await;
                // A user may have stopped or paused this instance while it was
                // waiting for a background restore slot.
                if !matches!(guard.state(), FakerState::Running | FakerState::Starting) {
                    return Ok(());
                }
                guard.begin_restore_running()
            };

            let result = plan.execute().await;
            let mut guard = self.inner.lock().await;
            if !matches!(guard.state(), FakerState::Running) {
                return Ok(());
            }
            guard.apply_start_result(result);
            let _ = self.stats_tx.send(guard.stats_snapshot());
            Ok(())
        })
        .await
    }

    pub async fn restore_snapshot(&self, stats: FakerStats) {
        let mut guard = self.inner.lock().await;
        guard.restore_runtime(stats);
        let _ = self.stats_tx.send(guard.stats_snapshot());
    }

    async fn tick(&self, include_periodic_announce: bool) -> Result<()> {
        in_instance_context(&self.context, async {
            let now = Instant::now();
            let plan = self.inner.lock().await.plan_tick(now, include_periodic_announce);
            let stop = plan.stop;
            let results = plan.execute().await;
            self.inner.lock().await.apply_tick_results(results, now);

            if let Some(revision) = stop {
                self.apply_post_stop_action(revision).await;
            }

            let guard = self.inner.lock().await;
            self.stats_tx.send_replace(guard.stats_snapshot());
            Ok(())
        })
        .await
    }

    /// Publishes the stop before announcing it, so a slow tracker cannot delay it.
    pub(super) async fn apply_post_stop_action(&self, revision: u64) {
        let plan = {
            let mut guard = self.inner.lock().await;
            let plan = guard.begin_post_stop_action(revision);
            self.stats_tx.send_replace(guard.stats_snapshot());
            plan
        };

        if let Some(plan) = plan {
            let result = plan.execute().await;
            self.inner.lock().await.apply_post_stop_result(&result);
        }
    }

    pub async fn update(&self) -> Result<()> {
        self.tick(true).await
    }

    pub async fn update_stats_only(&self) -> Result<()> {
        self.tick(false).await
    }

    pub async fn scrape(&self) -> Result<ScrapeResponse> {
        in_instance_context(&self.context, async {
            let plan = {
                let guard = self.inner.lock().await;
                guard.build_scrape_plan()
            };
            let result = plan.execute().await;
            let now = Instant::now();
            let mut guard = self.inner.lock().await;
            guard.apply_scrape_result(&result, now);
            let _ = self.stats_tx.send(guard.stats_snapshot());
            result
        })
        .await
    }

    pub async fn update_config(&self, config: FakerConfig) -> Result<()> {
        in_instance_context(&self.context, async {
            let mut guard = self.inner.lock().await;
            let result = guard.update_config(config);
            let _ = self.stats_tx.send(guard.stats_snapshot());
            result
        })
        .await
    }

    /// Replace the HTTP client used for tracker traffic.
    pub async fn set_http_client(&self, http_client: TrackerHttpClient) {
        self.inner.lock().await.set_http_client(http_client);
    }

    /// Whether tracker traffic goes through a proxy from the settings.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn uses_proxy(&self) -> bool {
        self.inner.lock().await.tracker_client.uses_proxy()
    }

    pub async fn can_retry_tracker(&self) -> bool {
        let guard = self.inner.lock().await;
        guard.can_retry_tracker()
    }

    pub async fn tracker_retry_due_now(&self) -> bool {
        let guard = self.inner.lock().await;
        guard.tracker_retry_due_now()
    }

    pub async fn peer_id(&self) -> String {
        let guard = self.inner.lock().await;
        guard.peer_id().to_string()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn peer_id_bytes(&self) -> std::result::Result<[u8; 20], PeerProtocolError> {
        let peer_id = self.peer_id().await;
        peer_id_to_array(&peer_id)
    }

    pub async fn info_hash(&self) -> [u8; 20] {
        let guard = self.inner.lock().await;
        guard.info_hash()
    }

    pub async fn effective_port(&self) -> u16 {
        let guard = self.inner.lock().await;
        guard.port()
    }

    pub async fn set_runtime_port(&self, port: u16) {
        let mut guard = self.inner.lock().await;
        guard.set_port(port);
        let _ = self.stats_tx.send(guard.stats_snapshot());
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn is_peer_connectable(&self) -> bool {
        let guard = self.inner.lock().await;
        handle_is_connectable(guard.state())
    }
}
