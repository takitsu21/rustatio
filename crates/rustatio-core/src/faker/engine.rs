use super::config::{FakerConfig, PostStopAction};
use super::stats::{
    FakerState, FakerStats, PROXY_LOGIN_REFUSED, PROXY_UNAVAILABLE, TRACKER_NOT_FOUND,
    TRACKER_UNAVAILABLE, completion_from_left, should_retry_tracker, tracker_error_is_retryable,
};
use super::{FakerError, Result};
use crate::protocol::tracker::{
    AnnounceRequest, AnnounceResponse, ScrapeResponse, TrackerClient, TrackerError, TrackerEvent,
};
use crate::proxy::TrackerHttpClient;
use crate::torrent::{ClientConfig, TorrentInfo};
use crate::{log_debug, log_error, log_info, log_trace, log_warn};
use instant::Instant;
use rand::RngExt;
use std::sync::Arc;
use std::time::Duration;

#[cfg(test)]
mod tests;

/// Used until the tracker sends a usable interval.
const DEFAULT_ANNOUNCE_INTERVAL: Duration = Duration::from_mins(30);
/// Longest interval accepted from a tracker.
const MAX_ANNOUNCE_INTERVAL: Duration = Duration::from_hours(24);

/// Shortest base and longest wait between scrapes that keep failing.
const MIN_SCRAPE_RETRY_SECS: u64 = 60;
const MAX_SCRAPE_RETRY_SECS: u64 = 3600;

/// Turn the interval sent by a tracker into a safe duration.
fn announce_interval(seconds: i64) -> Duration {
    match u64::try_from(seconds) {
        Ok(seconds) if seconds > 0 => Duration::from_secs(seconds).min(MAX_ANNOUNCE_INTERVAL),
        _ => DEFAULT_ANNOUNCE_INTERVAL,
    }
}

pub struct RatioFaker {
    workflow_revision: u64,
    torrent: Arc<TorrentInfo>,
    config: FakerConfig,
    tracker_client: Arc<TrackerClient>,

    // Runtime state
    stats: FakerStats,

    // Session data
    peer_id: String,
    key: String,
    tracker_id: Option<String>,

    // Timing
    start_time: Instant,
    last_update: Instant,
    announce_interval: Duration,

    // Scrape
    /// `None` when a scrape is due right away.
    last_scrape: Option<Instant>,
    scrape_failures: u32,
}

#[derive(Debug, Clone, Copy)]
struct UpdateOutcome {
    completed: bool,
    stop: bool,
    scrape_due: bool,
    announce_due: bool,
}

pub(super) struct TickPlan {
    completed: Option<AnnouncePlan>,
    scrape: Option<ScrapePlan>,
    announce: Option<AnnouncePlan>,
    /// Workflow revision whose stop condition was met.
    pub(super) stop: Option<u64>,
}

/// Tracker replies gathered for one tick.
pub(super) struct TickResults {
    completed: Option<Result<AnnounceResponse>>,
    scrape: Option<Result<ScrapeResponse>>,
    announce: Option<Result<AnnounceResponse>>,
}

impl TickPlan {
    /// Send the requests of this tick, one after the other.
    pub(super) async fn execute(self) -> TickResults {
        let completed = match self.completed {
            Some(plan) => Some(plan.execute().await),
            None => None,
        };
        let scrape = match self.scrape {
            Some(plan) => Some(plan.execute().await),
            None => None,
        };
        let announce = match self.announce {
            Some(plan) => Some(plan.execute().await),
            None => None,
        };
        TickResults { completed, scrape, announce }
    }
}

struct TickInputs {
    elapsed: Duration,
    elapsed_secs: u64,
    left: u64,
    seeders: i64,
    leechers: i64,
    seeders_known: bool,
    leechers_known: bool,
    torrent_size: u64,
    start_time: Instant,
    config: FakerConfig,
}

const TRACKER_RETRY_SCHEDULE_SECS: [u64; 4] = [30, 60, 120, 300];

pub(super) struct AnnouncePlan {
    tracker_client: Arc<TrackerClient>,
    tracker_url: String,
    request: AnnounceRequest,
}

impl AnnouncePlan {
    pub(super) async fn execute(&self) -> Result<AnnounceResponse> {
        let response = self.tracker_client.announce(&self.tracker_url, &self.request).await?;
        // Some trackers answer normally and only say in a warning that they reject the torrent.
        match response.warning {
            Some(warning) if RatioFaker::is_missing_torrent_message(&warning) => {
                Err(TrackerError::TrackerFailure(warning).into())
            }
            _ => Ok(response),
        }
    }
}

pub(super) struct ScrapePlan {
    tracker_client: Arc<TrackerClient>,
    tracker_url: String,
    info_hash: [u8; 20],
}

impl ScrapePlan {
    pub(super) async fn execute(&self) -> Result<ScrapeResponse> {
        self.tracker_client
            .scrape(&self.tracker_url, &self.info_hash)
            .await
            .map_err(FakerError::from)
    }
}

impl RatioFaker {
    fn current_timestamp_millis() -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use std::time::{SystemTime, UNIX_EPOCH};
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
        }
        #[cfg(target_arch = "wasm32")]
        {
            js_sys::Date::now() as u64
        }
    }

    fn tracker_retry_delay_secs(attempt: u32) -> u64 {
        let idx = attempt.saturating_sub(1) as usize;
        TRACKER_RETRY_SCHEDULE_SECS
            .get(idx)
            .copied()
            .unwrap_or_else(|| *TRACKER_RETRY_SCHEDULE_SECS.last().unwrap_or(&300))
    }

    fn arm_tracker_retry(&mut self) {
        self.stats.tracker_retry_attempt = self.stats.tracker_retry_attempt.saturating_add(1);
        let delay_secs = Self::tracker_retry_delay_secs(self.stats.tracker_retry_attempt);
        self.stats.tracker_retry_at_ms =
            Some(Self::current_timestamp_millis().saturating_add(delay_secs.saturating_mul(1000)));
    }

    const fn clear_tracker_retry(&mut self) {
        self.stats.tracker_retry_attempt = 0;
        self.stats.tracker_retry_at_ms = None;
    }

    fn seed_tracker_retry_if_needed(&mut self) {
        if self.stats.tracker_retry_at_ms.is_none()
            && self.stats.tracker_error.as_deref().is_some_and(tracker_error_is_retryable)
        {
            self.arm_tracker_retry();
        }
    }

    fn tracker_retry_due(&self, now_ms: u64) -> bool {
        self.stats.tracker_retry_at_ms.is_some_and(|retry_at_ms| now_ms >= retry_at_ms)
    }

    fn tracker_error_message(error: &TrackerError) -> String {
        let message = match error {
            TrackerError::TrackerFailure(reason) | TrackerError::InvalidResponse(reason) => {
                if Self::is_missing_torrent_message(reason) {
                    TRACKER_NOT_FOUND
                } else {
                    TRACKER_UNAVAILABLE
                }
            }
            TrackerError::ProxyError(reason) => {
                if crate::proxy::is_login_failure(reason) {
                    PROXY_LOGIN_REFUSED
                } else {
                    PROXY_UNAVAILABLE
                }
            }
            TrackerError::HttpError(_)
            | TrackerError::BencodeError(_)
            | TrackerError::UrlError(_) => TRACKER_UNAVAILABLE,
        };

        message.to_string()
    }

    fn is_missing_torrent_message(message: &str) -> bool {
        let message = message.to_ascii_lowercase();
        message.contains("torrent not found")
            || message.contains("not registered")
            || message.contains("unregistered torrent")
            || message.contains("unknown torrent")
            || message.contains("torrent deleted")
            || message.contains("torrent does not exist")
            || message.contains("torrent removed")
            || message.contains("torrent has been removed")
            || message.contains("torrent has been deleted")
            || message.contains("info hash is not authorized")
            || message.contains("not authorized for use with this tracker")
    }

    fn rejects_torrent(error: &FakerError) -> bool {
        matches!(error, FakerError::TrackerError(error)
            if Self::tracker_error_message(error) == TRACKER_NOT_FOUND)
    }

    fn mark_tracker_invalid(&mut self, message: &str) {
        self.stats.tracker_error = Some(message.to_string());
        if tracker_error_is_retryable(message) {
            self.arm_tracker_retry();
        } else {
            self.clear_tracker_retry();
        }
        self.stats.state = FakerState::Stopped;
        self.stats.is_idling = false;
        self.stats.idling_reason = None;
        self.stats.current_upload_rate = 0.0;
        self.stats.current_download_rate = 0.0;
        self.stats.next_announce = None;
        self.stats.last_announce = None;
        log_warn!("Stopping faker because tracker issue requires attention: {}", message);
    }

    fn apply_tracker_error(&mut self, error: &FakerError) {
        if let FakerError::TrackerError(tracker_error) = error {
            let message = Self::tracker_error_message(tracker_error);
            self.mark_tracker_invalid(&message);
        }
    }

    fn clear_tracker_error(&mut self) {
        self.stats.tracker_error = None;
        self.clear_tracker_retry();
    }

    fn resolve_stop_ratio(config: &mut FakerConfig) {
        if config.randomize_ratio
            && let Some(base_ratio) = config.stop_at_ratio
        {
            let effective = if let Some(precomputed) = config.effective_stop_at_ratio {
                log_info!(
                    "Using pre-computed stop ratio: base={:.4}, effective={:.4}",
                    base_ratio,
                    precomputed
                );
                precomputed
            } else {
                let range = config.random_ratio_range_percent.clamp(0.0, 100.0) / 100.0;
                let mut rng = rand::rng();
                let variation: f64 = rng.random::<f64>().mul_add(2.0, -1.0).mul_add(range, 1.0);
                let computed = (base_ratio * variation * 10000.0).round() / 10000.0;
                log_info!(
                    "Randomized stop ratio: base={:.4}, range=±{:.0}%, effective={:.4}",
                    base_ratio,
                    config.random_ratio_range_percent,
                    computed
                );
                computed
            };
            config.stop_at_ratio = Some(effective);
        }
    }

    /// Create a new `RatioFaker`.
    ///
    /// * `torrent` — shared torrent metadata (`Arc` avoids duplicating large data per instance).
    /// * `config` — faker configuration (rates, stop conditions, etc.).
    /// * `http_client` — if `Some`, reuses the provided client.
    pub fn new(
        torrent: Arc<TorrentInfo>,
        config: FakerConfig,
        http_client: Option<TrackerHttpClient>,
    ) -> Result<Self> {
        log_debug!(
            "Creating RatioFaker for '{}' (size: {} bytes)",
            torrent.name,
            torrent.total_size
        );
        log_trace!(
            "Config: upload_rate={} KB/s, download_rate={} KB/s, client={:?}",
            config.upload_rate,
            config.download_rate,
            config.client_type
        );

        // Create client configuration
        let client_config = ClientConfig::get(config.client_type, config.client_version.clone());

        // Generate session identifiers
        let peer_id = client_config.generate_peer_id();
        let key = ClientConfig::generate_key();

        log_trace!("Generated peer_id: {}, key: {}", peer_id, key);

        // Create tracker client
        let tracker_client = TrackerClient::new(client_config, http_client)
            .map_err(|e| FakerError::ConfigError(e.to_string()))?;

        let mut config = config;
        Self::resolve_stop_ratio(&mut config);

        let stats = FakerStats::from_config_for_torrent(&config, torrent.total_size);

        Ok(Self {
            workflow_revision: 0,
            torrent,
            config,
            tracker_client: Arc::new(tracker_client),
            stats,
            peer_id,
            key,
            tracker_id: None,
            start_time: Instant::now(),
            last_update: Instant::now(),
            announce_interval: DEFAULT_ANNOUNCE_INTERVAL,
            last_scrape: Some(Instant::now()),
            scrape_failures: 0,
        })
    }

    /// Continue from the seed time of earlier sessions.
    #[must_use]
    pub const fn with_seed_time(mut self, seed_time: Duration) -> Self {
        self.stats.total_seed_time = seed_time;
        self
    }

    /// Start the ratio faking session
    pub async fn start(&mut self) -> Result<()> {
        if let Some(plan) = self.begin_start() {
            let result = plan.execute().await;
            self.apply_start_result(result);
        }
        Ok(())
    }

    pub(super) fn begin_start(&mut self) -> Option<AnnouncePlan> {
        if matches!(self.stats.state, FakerState::Running | FakerState::Starting) {
            return None;
        }

        log_info!("Starting ratio faker for torrent: {}", self.torrent.name);

        self.reset_session_state_for_start(true);
        self.start_time = Instant::now();
        self.last_update = Instant::now();

        Some(self.announce_plan(TrackerEvent::Started))
    }

    fn reset_session_state_for_start(&mut self, clear_tracker_retry: bool) {
        self.stats.session_uploaded = 0;
        self.stats.session_downloaded = 0;
        self.stats.session_ratio = 0.0;
        self.stats.elapsed_time = Duration::from_secs(0);
        self.stats.current_upload_rate = 0.0;
        self.stats.current_download_rate = 0.0;
        self.stats.average_upload_rate = 0.0;
        self.stats.average_download_rate = 0.0;
        self.stats.upload_progress = 0.0;
        self.stats.download_progress = 0.0;
        self.stats.ratio_progress = 0.0;
        self.stats.seed_time_progress = 0.0;
        self.stats.eta_ratio = None;
        self.stats.eta_uploaded = None;
        self.stats.eta_seed_time = None;
        self.stats.eta_download_completion = None;
        self.stats.upload_rate_history.clear();
        self.stats.download_rate_history.clear();
        self.stats.ratio_history.clear();
        self.stats.history_timestamps.clear();
        self.stats.last_announce = None;
        self.stats.next_announce = None;
        self.stats.announce_count = 0;
        self.stats.seeders_known = false;
        self.stats.leechers_known = false;
        self.stats.stop_condition_met = false;
        self.stats.delete_torrent_file = false;
        self.stats.is_idling = false;
        self.stats.idling_reason = None;
        self.stats.tracker_error = None;
        if clear_tracker_retry {
            self.clear_tracker_retry();
        }
        self.stats.state = FakerState::Starting;
    }

    fn rebase_timers_from_elapsed(&mut self, now: Instant) {
        self.start_time = now.checked_sub(self.stats.elapsed_time).unwrap_or(now);
        self.last_update = now;
    }

    pub fn restore_runtime(&mut self, mut stats: FakerStats) {
        let now = Instant::now();

        if self.config.workflow.is_none() {
            stats.post_stop_action = self.config.post_stop_action;
            stats.delete_torrent_file = false;
        } else if stats.stop_condition_met && stats.is_idling {
            stats.post_stop_action = PostStopAction::Idle;
        }
        stats.last_announce = None;
        stats.next_announce = None;

        if matches!(stats.state, FakerState::Starting) {
            stats.state = FakerState::Running;
        }

        self.stats = stats;
        self.seed_tracker_retry_if_needed();
        self.rebase_timers_from_elapsed(now);
        self.tracker_id = None;
        self.announce_interval = DEFAULT_ANNOUNCE_INTERVAL;
        self.last_scrape = Some(now);
        self.scrape_failures = 0;
    }

    pub(super) fn begin_restore_running(&mut self) -> AnnouncePlan {
        log_info!("Restoring active ratio faker for torrent: {}", self.torrent.name);

        self.rebase_timers_from_elapsed(Instant::now());
        self.stats.state = FakerState::Running;

        self.announce_plan(TrackerEvent::Started)
    }

    fn apply_announce_success(&mut self, response: &AnnounceResponse) {
        self.clear_tracker_error();
        self.announce_interval = announce_interval(response.interval);
        let now = Instant::now();
        self.stats.last_announce = Some(now);
        self.stats.next_announce = Some(now + self.announce_interval);
        self.record_announce_peers(response);
    }

    const fn record_announce_peers(&mut self, response: &AnnounceResponse) {
        if let Some(seeders) = response.complete {
            self.stats.seeders = seeders;
            self.stats.seeders_known = true;
        }
        if let Some(leechers) = response.incomplete {
            self.stats.leechers = leechers;
            self.stats.leechers_known = true;
        }
        let peers_known = self.stats.seeders_known && self.stats.leechers_known;
        if !peers_known && self.scrape_failures == 0 {
            // Only a scrape can tell: do not wait for the next one.
            self.last_scrape = None;
        }
        self.stats.announce_count += 1;
    }

    fn note_announce_failure(&mut self, error: &FakerError) {
        // Keep a pause or stop requested while the announce was in flight: a tracker
        // error schedules a retry, which would start the torrent again.
        if matches!(self.stats.state, FakerState::Starting | FakerState::Running) {
            self.apply_tracker_error(error);
        }
        if !matches!(self.stats.state, FakerState::Stopping | FakerState::Stopped) {
            self.stats.next_announce = Some(Instant::now() + Duration::from_secs(30));
        }
    }

    fn apply_completion_result(&mut self, result: Result<AnnounceResponse>) {
        match result {
            Ok(response) => self.record_announce_peers(&response),
            Err(error) => {
                // Only a rejected torrent matters here, the next announce retries the rest.
                if Self::rejects_torrent(&error) {
                    self.note_announce_failure(&error);
                }
                if matches!(self.stats.state, FakerState::Stopped) {
                    log_error!("Completion announce failed, stopping faker: {}", error);
                } else {
                    log_warn!("Completion announce failed, continuing: {}", error);
                }
            }
        }
    }

    pub(super) fn apply_start_result(&mut self, result: Result<AnnounceResponse>) {
        match result {
            Ok(response) => {
                self.apply_announce_success(&response);
                self.tracker_id = response.tracker_id;

                log_info!(
                    "Started successfully. Seeders: {}, Leechers: {}, Interval: {}s",
                    self.stats.seeders,
                    self.stats.leechers,
                    response.interval
                );
            }
            Err(e) => {
                self.note_announce_failure(&e);
                if matches!(self.stats.state, FakerState::Stopped) {
                    log_error!("Initial announce failed, stopping faker: {}", e);
                } else {
                    log_error!("Initial announce failed, will retry on next cycle: {}", e);
                }
            }
        }

        // Keep a pause or stop requested while the announce was in flight.
        if matches!(self.stats.state, FakerState::Starting) {
            self.stats.state = FakerState::Running;
        }
    }

    /// Stop the ratio faking session
    pub async fn stop(&mut self) -> Result<()> {
        if let Some(plan) = self.begin_stop() {
            let result = plan.execute().await;
            self.apply_stop_result(result);
        }
        Ok(())
    }

    pub(super) fn begin_stop(&mut self) -> Option<AnnouncePlan> {
        if matches!(self.stats.state, FakerState::Stopped) {
            log_debug!("Already stopped, skipping stop");
            return None;
        }

        log_info!("Stopping ratio faker");

        self.stats.state = FakerState::Stopping;
        self.stats.is_idling = false;
        self.stats.idling_reason = None;
        self.stats.current_upload_rate = 0.0;
        self.stats.current_download_rate = 0.0;

        Some(self.announce_plan(TrackerEvent::Stopped))
    }

    pub(super) fn apply_stop_result(&mut self, result: Result<AnnounceResponse>) {
        // The torrent may have been started again while the announce was in flight.
        if !matches!(self.stats.state, FakerState::Stopping) {
            log_debug!("Ignoring the stop announce result: no longer stopping");
            return;
        }

        match result {
            Ok(_) => {
                self.stats.announce_count += 1;
                log_info!("Stop announce sent successfully");
            }
            Err(e) => {
                log_warn!("Stop announce failed (tracker will time out peer): {}", e);
            }
        }

        self.stats.state = FakerState::Stopped;
        self.stats.is_idling = false;
        self.stats.idling_reason = None;
        self.stats.current_upload_rate = 0.0;
        self.stats.current_download_rate = 0.0;
    }

    fn mark_idle(&mut self) {
        self.stats.is_idling = true;
        self.stats.idling_reason = Some("stop_condition_met".to_string());
        self.stats.current_upload_rate = 0.0;
        self.stats.current_download_rate = 0.0;
    }

    /// Apply the action of a stop condition met by a tick. Returns the stop announce to send.
    ///
    /// Skipped when the workflow changed after the tick that met the condition.
    pub(super) fn begin_post_stop_action(&mut self, revision: u64) -> Option<AnnouncePlan> {
        if self.workflow_revision != revision || self.stats.stop_condition_met {
            return None;
        }
        self.stats.stop_condition_met = true;
        match self.stats.post_stop_action {
            PostStopAction::Idle => {
                log_info!("Stop condition met, idling (post_stop_action=idle)");
                self.mark_idle();
                None
            }
            PostStopAction::StopSeeding | PostStopAction::DeleteInstance => {
                log_info!("Stop condition met, stopping faker");
                let plan = self.begin_stop();
                // This stop is final even if shutdown cancels the tracker request.
                self.stats.state = FakerState::Stopped;
                plan
            }
        }
    }

    /// Only records the announce: the stop itself is already applied, and the
    /// torrent may have been started again since.
    pub(super) fn apply_post_stop_result(&mut self, result: &Result<AnnounceResponse>) {
        match result {
            Ok(_) => self.stats.announce_count += 1,
            Err(error) => log_warn!("Stop announce failed: {}", error),
        }
    }

    pub(super) fn plan_tick(&mut self, now: Instant, include_periodic_announce: bool) -> TickPlan {
        let outcome = self.tick(now);
        let completed = if outcome.completed {
            Some(self.announce_plan(TrackerEvent::Completed))
        } else {
            None
        };
        // Move the due times now, so a tick that runs while these requests are
        // still pending does not send them again.
        let scrape = if outcome.scrape_due {
            self.last_scrape = Some(now);
            Some(self.build_scrape_plan())
        } else {
            None
        };
        let announce = if include_periodic_announce && outcome.announce_due {
            self.stats.next_announce = Some(now + self.announce_interval);
            Some(self.announce_plan(TrackerEvent::None))
        } else {
            None
        };
        TickPlan {
            completed,
            scrape,
            announce,
            stop: outcome.stop.then_some(self.workflow_revision),
        }
    }

    async fn run_tick(&mut self, now: Instant, include_periodic_announce: bool) -> Result<()> {
        let plan = self.plan_tick(now, include_periodic_announce);
        let stop = plan.stop;
        let results = plan.execute().await;
        self.apply_tick_results(results, now);

        if let Some(plan) = stop.and_then(|revision| self.begin_post_stop_action(revision)) {
            let result = plan.execute().await;
            self.apply_post_stop_result(&result);
        }

        Ok(())
    }

    pub(super) fn apply_tick_results(&mut self, results: TickResults, now: Instant) {
        if let Some(result) = results.completed {
            self.apply_completion_result(result);
        }
        if let Some(result) = results.scrape {
            self.apply_scrape_result(&result, now);
        }
        if let Some(result) = results.announce {
            self.apply_periodic_announce_result(result);
        }
    }

    /// Update the fake stats (call this periodically)
    pub async fn update(&mut self) -> Result<()> {
        self.run_tick(Instant::now(), true).await
    }

    fn tick(&mut self, now: Instant) -> UpdateOutcome {
        let elapsed = now.duration_since(self.last_update);
        self.last_update = now;

        // A scheduler tick can already be queued when a manual stop takes the lock.
        if self.stats.tracker_error.is_some()
            || matches!(self.stats.state, FakerState::Stopping | FakerState::Stopped)
        {
            self.stats.current_upload_rate = 0.0;
            self.stats.current_download_rate = 0.0;
            return UpdateOutcome {
                completed: false,
                stop: false,
                scrape_due: false,
                announce_due: false,
            };
        }

        let decision = self.decide();
        if decision.action.is_some() {
            self.stats.current_upload_rate = 0.0;
            self.stats.current_download_rate = 0.0;
            return UpdateOutcome {
                completed: false,
                stop: true,
                scrape_due: false,
                announce_due: false,
            };
        }

        let inputs = self.build_tick_inputs(elapsed);
        let (base_upload_rate, base_download_rate) = self.calc_base_rates(&inputs);
        let (upload_rate, download_rate) =
            self.apply_randomized_rates(base_upload_rate, base_download_rate, inputs.left);
        let (mut upload_rate, mut download_rate, is_idling, idling_reason) =
            Self::apply_idling_rules(
                &inputs,
                decision.upload.unwrap_or(upload_rate),
                if inputs.left == 0 { 0.0 } else { decision.download.unwrap_or(download_rate) },
            );

        let (paused_time, paused) = self.cycle_pause(&decision, now, elapsed);

        // Preserve idling state if stop condition was met with post_stop_action=Idle
        let (is_idling, idling_reason) = if self.stats.stop_condition_met
            && self.stats.post_stop_action == PostStopAction::Idle
        {
            upload_rate = 0.0;
            download_rate = 0.0;
            (true, Some("stop_condition_met".to_string()))
        } else if paused {
            (true, Some("workflow_cycle".to_string()))
        } else {
            (is_idling, idling_reason)
        };

        self.stats.is_idling = is_idling;
        self.stats.idling_reason = idling_reason;

        let completed = Self::apply_rate_and_transfer_updates(
            &mut self.stats,
            upload_rate,
            download_rate,
            inputs.elapsed.saturating_sub(paused_time),
            paused,
        );

        Self::apply_derived_updates(&mut self.stats, now, &inputs);

        let stop = self.decide().action.is_some();
        self.compute_tick_outcome(now, &inputs, completed, stop)
    }

    fn build_tick_inputs(&self, elapsed: Duration) -> TickInputs {
        let stats = &self.stats;
        let elapsed_secs = stats.elapsed_time.as_secs();

        TickInputs {
            elapsed,
            elapsed_secs,
            left: stats.left,
            seeders: stats.seeders,
            leechers: stats.leechers,
            seeders_known: stats.seeders_known,
            leechers_known: stats.leechers_known,
            torrent_size: self.torrent.total_size,
            start_time: self.start_time,
            config: self.config.clone(),
        }
    }

    fn calc_base_rates(&self, inputs: &TickInputs) -> (f64, f64) {
        let config = &inputs.config;

        let base_upload_rate = if config.progressive_rates {
            self.calculate_progressive_rate(
                config.upload_rate,
                config.target_upload_rate.unwrap_or(config.upload_rate),
                inputs.elapsed_secs,
                config.progressive_duration,
            )
        } else {
            config.upload_rate
        };

        let base_download_rate = if config.progressive_rates {
            self.calculate_progressive_rate(
                config.download_rate,
                config.target_download_rate.unwrap_or(config.download_rate),
                inputs.elapsed_secs,
                config.progressive_duration,
            )
        } else {
            config.download_rate
        };

        (base_upload_rate, base_download_rate)
    }

    fn apply_randomized_rates(
        &self,
        base_upload_rate: f64,
        base_download_rate: f64,
        left: u64,
    ) -> (f64, f64) {
        let upload_rate = self.apply_randomization(base_upload_rate);
        let download_rate =
            if left == 0 { 0.0 } else { self.apply_randomization(base_download_rate) };

        (upload_rate, download_rate)
    }

    fn apply_idling_rules(
        inputs: &TickInputs,
        upload_rate: f64,
        download_rate: f64,
    ) -> (f64, f64, bool, Option<String>) {
        let mut upload = upload_rate;
        let mut download = download_rate;
        let mut is_idling = false;
        let mut idling_reason = None;

        let config = &inputs.config;

        if config.idle_when_no_leechers && inputs.leechers == 0 && inputs.leechers_known {
            log_debug!("Idling: no leechers to upload to");
            upload = 0.0;
            is_idling = true;
            idling_reason = Some("no_leechers".to_string());
        }

        if config.idle_when_no_seeders
            && inputs.seeders == 0
            && inputs.left > 0
            && inputs.seeders_known
        {
            log_debug!("Idling: no seeders to download from (left={})", inputs.left);
            download = 0.0;
            if !is_idling {
                is_idling = true;
                idling_reason = Some("no_seeders".to_string());
            }
        }

        (upload, download, is_idling, idling_reason)
    }

    fn apply_rate_and_transfer_updates(
        stats: &mut FakerStats,
        upload_rate: f64,
        download_rate: f64,
        active: Duration,
        paused: bool,
    ) -> bool {
        // A tick can end in a pause and still owe the transfers made before it.
        let (current_upload, current_download) =
            if paused { (0.0, 0.0) } else { (upload_rate, download_rate) };
        Self::update_rate_stats(stats, current_upload, current_download);

        let upload_delta = (upload_rate * 1024.0 * active.as_secs_f64()) as u64;
        let download_delta = (download_rate * 1024.0 * active.as_secs_f64()) as u64;

        log_trace!(
            "Update: active={:.2}s, upload_rate={:.2} KB/s, download_rate={:.2} KB/s, upload_delta={} bytes",
            active.as_secs_f64(),
            upload_rate,
            download_rate,
            upload_delta
        );

        Self::update_transfer_stats(stats, upload_delta, download_delta)
    }

    fn apply_derived_updates(stats: &mut FakerStats, now: Instant, inputs: &TickInputs) {
        // The tick that completes the torrent was still downloading.
        if inputs.left == 0 {
            let elapsed_time = now.duration_since(inputs.start_time);
            stats.total_seed_time += elapsed_time.saturating_sub(stats.elapsed_time);
        }
        Self::update_derived_stats_with_size(
            stats,
            now,
            inputs.torrent_size,
            &inputs.config,
            inputs.start_time,
        );
    }

    fn compute_tick_outcome(
        &self,
        now: Instant,
        inputs: &TickInputs,
        completed: bool,
        stop: bool,
    ) -> UpdateOutcome {
        let scrape_wait = self.scrape_wait_secs(inputs.config.scrape_interval);
        let scrape_due = self
            .last_scrape
            .is_none_or(|last_scrape| now.duration_since(last_scrape).as_secs() >= scrape_wait);

        let announce_due =
            self.stats.next_announce.is_some_and(|next_announce| now >= next_announce);

        UpdateOutcome { completed, stop, scrape_due, announce_due }
    }

    /// Seconds between scrapes, doubling after each failure in a row.
    fn scrape_wait_secs(&self, interval: u64) -> u64 {
        if self.scrape_failures == 0 {
            return interval;
        }
        let factor = 1 << self.scrape_failures.min(6);
        let wait = interval.max(MIN_SCRAPE_RETRY_SECS).saturating_mul(factor);
        wait.min(MAX_SCRAPE_RETRY_SECS).max(interval)
    }

    fn announce_plan(&self, event: TrackerEvent) -> AnnouncePlan {
        AnnouncePlan {
            tracker_client: Arc::clone(&self.tracker_client),
            tracker_url: self.torrent.get_tracker_url().to_string(),
            request: self.build_announce_request(event),
        }
    }

    pub(super) fn build_scrape_plan(&self) -> ScrapePlan {
        ScrapePlan {
            tracker_client: Arc::clone(&self.tracker_client),
            tracker_url: self.torrent.get_tracker_url().to_string(),
            info_hash: self.torrent.info_hash,
        }
    }

    /// Scrapes only refresh peer counts: many trackers do not support them, so
    /// only announces decide whether the tracker accepts the torrent.
    pub(super) fn apply_scrape_result(&mut self, result: &Result<ScrapeResponse>, now: Instant) {
        match result {
            Ok(scrape_response) => {
                self.stats.seeders = scrape_response.complete;
                self.stats.leechers = scrape_response.incomplete;
                self.stats.seeders_known = true;
                self.stats.leechers_known = true;
                self.last_scrape = Some(now);
                self.scrape_failures = 0;
                log_debug!(
                    "Scrape updated peer counts: seeders={}, leechers={}",
                    scrape_response.complete,
                    scrape_response.incomplete
                );
            }
            Err(e) => {
                self.scrape_failures = self.scrape_failures.saturating_add(1);
                self.last_scrape = Some(now);
                log_warn!(
                    "Scrape failed, next one in {}s at the earliest: {}",
                    self.scrape_wait_secs(self.config.scrape_interval),
                    e
                );
            }
        }
    }

    fn apply_periodic_announce_result(&mut self, result: Result<AnnounceResponse>) {
        match result {
            Ok(response) => {
                self.apply_announce_success(&response);
                log_info!(
                    "Periodic announce complete. Seeders: {}, Leechers: {}",
                    self.stats.seeders,
                    self.stats.leechers
                );
            }
            Err(e) => {
                self.note_announce_failure(&e);
                if matches!(self.stats.state, FakerState::Stopped) {
                    log_error!("Periodic announce failed, stopping faker: {}", e);
                } else {
                    log_error!("Periodic announce failed, will retry next cycle: {}", e);
                }
            }
        }
    }

    pub const fn announce_count(&self) -> u32 {
        self.stats.announce_count
    }

    pub fn tracker_retry_due_now(&self) -> bool {
        self.tracker_retry_due(Self::current_timestamp_millis())
    }

    pub fn can_retry_tracker(&self) -> bool {
        should_retry_tracker(self.stats.state, self.stats.tracker_error.as_deref())
    }

    /// Announce again after a temporary tracker failure.
    pub async fn recover_tracker(&mut self) -> Result<FakerStats> {
        let plan = self.begin_recovery()?;
        let result = plan.execute().await;
        self.apply_start_result(result);
        Ok(self.stats_snapshot())
    }

    pub(super) fn begin_recovery(&mut self) -> Result<AnnouncePlan> {
        if !self.can_retry_tracker() {
            return Err(FakerError::InvalidState("tracker retry not available".to_string()));
        }

        self.reset_session_state_for_start(false);
        self.start_time = Instant::now();
        self.last_update = Instant::now();
        Ok(self.announce_plan(TrackerEvent::None))
    }

    /// Update only the stats without announcing to tracker (for live updates)
    pub async fn update_stats_only(&mut self) -> Result<()> {
        self.run_tick(Instant::now(), false).await
    }

    /// Get current stats
    pub fn get_stats(&self) -> FakerStats {
        self.stats.clone()
    }

    /// Build a stats snapshot from config without cloning runtime stats
    pub fn stats_from_config(config: &FakerConfig) -> FakerStats {
        FakerStats::from_config(config)
    }

    /// Non-async stats snapshot (for synchronous exit-save contexts)
    pub fn stats_snapshot(&self) -> FakerStats {
        self.stats.clone()
    }

    pub fn torrent_name(&self) -> &str {
        &self.torrent.name
    }

    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    pub fn info_hash(&self) -> [u8; 20] {
        self.torrent.info_hash
    }

    pub const fn port(&self) -> u16 {
        self.config.port
    }

    /// Update the faker's configuration in-place without recreating the entire struct.
    ///
    /// This avoids re-allocating the `reqwest::Client` and other internal state.
    /// Only recreates the `TrackerClient` if the `client_type` changed (which changes peer ID / User-Agent).
    pub fn update_config(
        &mut self,
        config: FakerConfig,
        http_client: Option<TrackerHttpClient>,
    ) -> Result<()> {
        let mut config = config;
        let client_type_changed = config.client_type != self.config.client_type
            || config.client_version != self.config.client_version;

        if client_type_changed {
            let client_config =
                ClientConfig::get(config.client_type, config.client_version.clone());
            self.peer_id = client_config.generate_peer_id();
            self.key = ClientConfig::generate_key();
            self.tracker_client = Arc::new(
                TrackerClient::new(client_config, http_client)
                    .map_err(|e| FakerError::ConfigError(e.to_string()))?,
            );
        }

        // Recompute left/torrent_completion from the new completion_percent.
        // This ensures that changing completion_percent in the UI takes effect
        // without having to recreate the faker.
        if self.config.completion_percent != config.completion_percent {
            self.stats.set_completion(self.torrent.total_size, config.completion_percent);
        }

        Self::resolve_stop_ratio(&mut config);
        self.stats.effective_stop_at_ratio = config.stop_at_ratio;

        if self.config.workflow != config.workflow {
            self.workflow_revision = self.workflow_revision.wrapping_add(1);
            self.stats.post_stop_action = config.post_stop_action;
            self.stats.stop_condition_met = false;
            self.stats.delete_torrent_file = false;
        }
        self.config = config;
        Ok(())
    }

    /// Replace the HTTP client used for tracker traffic.
    ///
    /// Used when the global proxy settings change so running instances pick up
    /// the new client without losing their peer id or session state.
    pub fn set_http_client(&mut self, http_client: Option<TrackerHttpClient>) -> Result<()> {
        let client_config =
            ClientConfig::get(self.config.client_type, self.config.client_version.clone());
        self.tracker_client = Arc::new(
            TrackerClient::new(client_config, http_client)
                .map_err(|e| FakerError::ConfigError(e.to_string()))?,
        );
        Ok(())
    }

    fn build_announce_request(&self, event: TrackerEvent) -> AnnounceRequest {
        log_debug!(
            "Preparing announce: event={:?}, uploaded={}, downloaded={}, left={}",
            event,
            self.stats.uploaded,
            self.stats.downloaded,
            self.stats.left
        );

        AnnounceRequest {
            info_hash: self.torrent.info_hash,
            peer_id: self.peer_id.clone(),
            port: self.config.port,
            uploaded: self.stats.uploaded,
            downloaded: self.stats.downloaded,
            left: self.stats.left,
            compact: true,
            no_peer_id: false,
            event,
            ip: None,
            numwant: Some(self.config.num_want),
            key: Some(self.key.clone()),
            tracker_id: self.tracker_id.clone(),
        }
    }

    /// Scrape the tracker for stats
    pub async fn scrape(&self) -> Result<ScrapeResponse> {
        let plan = self.build_scrape_plan();
        let response = plan.execute().await?;
        log_info!(
            "Scrape complete. Seeders: {}, Leechers: {}, Downloaded: {}",
            response.complete,
            response.incomplete,
            response.downloaded
        );
        Ok(response)
    }

    pub(super) const fn state(&self) -> FakerState {
        self.stats.state
    }

    pub(super) const fn set_port(&mut self, port: u16) {
        self.config.port = port;
    }

    /// Pause the faker. Does nothing unless it is starting or running.
    pub fn pause(&mut self) -> Result<()> {
        if !matches!(self.stats.state, FakerState::Starting | FakerState::Running) {
            log_debug!("Not running, skipping pause");
            return Ok(());
        }

        log_info!("Pausing ratio faker");
        self.stats.state = FakerState::Paused;
        self.stats.is_idling = false;
        self.stats.idling_reason = None;
        self.stats.current_upload_rate = 0.0;
        self.stats.current_download_rate = 0.0;
        Ok(())
    }

    /// Resume the faker. Does nothing unless it is paused.
    pub fn resume(&mut self) -> Result<()> {
        if !matches!(self.stats.state, FakerState::Paused) {
            log_debug!("Not paused, skipping resume");
            return Ok(());
        }

        log_info!("Resuming ratio faker");
        let now = Instant::now();
        self.stats.state = FakerState::Running;
        self.rebase_timers_from_elapsed(now);
        if self.stats.next_announce.is_none() {
            self.stats.next_announce = Some(now);
        }
        Ok(())
    }

    /// Apply randomization to a rate if enabled
    fn apply_randomization(&self, base_rate: f64) -> f64 {
        if self.config.randomize_rates {
            let mut rng = rand::rng();
            let range = self.config.random_range_percent / 100.0;
            let variation = 1.0 + rng.random::<f64>().mul_add(range * 2.0, -range);
            base_rate * variation
        } else {
            base_rate
        }
    }

    /// Update rate statistics and history
    fn update_rate_stats(stats: &mut FakerStats, upload_rate: f64, download_rate: f64) {
        stats.current_upload_rate = upload_rate;
        stats.current_download_rate = download_rate;

        // Record timestamp for this data point (Unix millis)
        let timestamp = Self::current_timestamp_millis();
        Self::add_to_history_u64(&mut stats.history_timestamps, timestamp, 60);

        Self::add_to_history(&mut stats.upload_rate_history, upload_rate, 60);
        Self::add_to_history(&mut stats.download_rate_history, download_rate, 60);
    }

    /// Update transfer stats (uploaded, downloaded, left). Returns true if just completed.
    #[allow(clippy::unused_self)]
    fn update_transfer_stats(
        stats: &mut FakerStats,
        upload_delta: u64,
        download_delta: u64,
    ) -> bool {
        stats.uploaded += upload_delta;
        stats.session_uploaded += upload_delta;

        if stats.left > 0 {
            let actual_download = download_delta.min(stats.left);
            stats.downloaded += actual_download;
            stats.session_downloaded += actual_download;
            stats.left = stats.left.saturating_sub(actual_download);

            stats.left == 0
        } else {
            false
        }
    }

    /// Update derived statistics (ratio, elapsed time, average rates, progress)
    fn update_derived_stats_with_size(
        stats: &mut FakerStats,
        now: Instant,
        torrent_size: u64,
        config: &FakerConfig,
        start_time: Instant,
    ) {
        // Cumulative ratio (for display in Total Stats)
        let current_ratio =
            if torrent_size > 0 { stats.uploaded as f64 / torrent_size as f64 } else { 0.0 };
        stats.ratio = current_ratio;
        Self::add_to_history(&mut stats.ratio_history, current_ratio, 60);

        // Session ratio = session_uploaded / torrent_size
        stats.session_ratio = if torrent_size > 0 {
            stats.session_uploaded as f64 / torrent_size as f64
        } else {
            0.0
        };

        stats.elapsed_time = now.duration_since(start_time);

        // Torrent completion percentage
        stats.torrent_completion = completion_from_left(torrent_size, stats.left);

        let elapsed_secs = stats.elapsed_time.as_secs_f64();
        if elapsed_secs > 0.0 {
            stats.average_upload_rate = (stats.session_uploaded as f64 / 1024.0) / elapsed_secs;
            stats.average_download_rate = (stats.session_downloaded as f64 / 1024.0) / elapsed_secs;
        }

        Self::update_progress_and_eta_with_size(stats, config, torrent_size);
    }

    /// Add a value to a history vec, keeping only the last `max_len` items
    fn add_to_history(history: &mut Vec<f64>, value: f64, max_len: usize) {
        history.push(value);
        if history.len() > max_len {
            history.remove(0);
        }
    }

    /// Add a u64 value to a history vec, keeping only the last `max_len` items
    fn add_to_history_u64(history: &mut Vec<u64>, value: u64, max_len: usize) {
        history.push(value);
        if history.len() > max_len {
            history.remove(0);
        }
    }

    fn decide(&mut self) -> crate::workflow::Decision {
        let mut decision = crate::workflow::Decision::default();
        if self.stats.stop_condition_met {
            return decision;
        }
        if let Some(flow) = &self.config.workflow {
            decision = flow.evaluate(&self.stats, &self.config);
        } else if self.check_stop_conditions(&self.stats) {
            decision.action = Some(self.config.post_stop_action);
        }
        if let Some(action) = decision.action {
            self.stats.post_stop_action = action;
        }
        if decision.delete_file {
            self.stats.delete_torrent_file = true;
        }
        decision
    }

    /// Time the cycle paused during a tick, and whether it is paused now.
    /// Unlike a stop condition, a cycle pause ends by itself.
    fn cycle_pause(
        &self,
        decision: &crate::workflow::Decision,
        now: Instant,
        elapsed: Duration,
    ) -> (Duration, bool) {
        let to = now.duration_since(self.start_time);
        decision.cycle.map_or((Duration::ZERO, false), |cycle| {
            cycle.paused_between(to.saturating_sub(elapsed), to, &self.torrent.info_hash)
        })
    }

    fn check_stop_conditions(&self, stats: &FakerStats) -> bool {
        // Don't re-trigger if already met
        if stats.stop_condition_met {
            return false;
        }

        // Check ratio target (cumulative across all sessions)
        if let Some(target_ratio) = self.config.stop_at_ratio
            && stats.ratio >= target_ratio - 0.001
        {
            log_info!(
                "Target ratio reached: {:.3} >= {:.3} (cumulative)",
                stats.ratio,
                target_ratio
            );
            return true;
        }

        // Check uploaded target (cumulative across all sessions)
        if let Some(target_uploaded) = self.config.stop_at_uploaded
            && stats.uploaded >= target_uploaded
        {
            log_info!(
                "Target uploaded reached: {} >= {} bytes (cumulative)",
                stats.uploaded,
                target_uploaded
            );
            return true;
        }

        // Check downloaded target (cumulative across all sessions)
        if let Some(target_downloaded) = self.config.stop_at_downloaded
            && stats.downloaded >= target_downloaded
        {
            log_info!(
                "Target downloaded reached: {} >= {} bytes (cumulative)",
                stats.downloaded,
                target_downloaded
            );
            return true;
        }

        // Check seed time target
        if let Some(target_seed_time) = self.config.stop_at_seed_time
            && stats.elapsed_time.as_secs() >= target_seed_time
        {
            log_info!(
                "Target seed time reached: {}s >= {}s",
                stats.elapsed_time.as_secs(),
                target_seed_time
            );
            return true;
        }

        false
    }

    /// Calculate progressive rate (linear interpolation)
    #[allow(clippy::unused_self)]
    fn calculate_progressive_rate(
        &self,
        start_rate: f64,
        target_rate: f64,
        elapsed_secs: u64,
        duration_secs: u64,
    ) -> f64 {
        if elapsed_secs >= duration_secs {
            return target_rate;
        }

        let progress = elapsed_secs as f64 / duration_secs as f64;
        (target_rate - start_rate).mul_add(progress, start_rate)
    }

    /// Update progress percentages and ETAs
    fn update_progress_and_eta_with_size(
        stats: &mut FakerStats,
        config: &FakerConfig,
        torrent_size: u64,
    ) {
        // Upload progress (cumulative, like the stop condition)
        if let Some(target) = config.stop_at_uploaded {
            stats.upload_progress = ((stats.uploaded as f64 / target as f64) * 100.0).min(100.0);

            // Calculate ETA
            if stats.average_upload_rate > 0.0 {
                let remaining = target.saturating_sub(stats.uploaded);
                let eta_secs = (remaining as f64 / 1024.0) / stats.average_upload_rate;
                stats.eta_uploaded = Some(Duration::from_secs_f64(eta_secs));
            }
        } else {
            stats.upload_progress = 0.0;
            stats.eta_uploaded = None;
        }

        // Download progress (cumulative, like the stop condition)
        if let Some(target) = config.stop_at_downloaded {
            stats.download_progress =
                ((stats.downloaded as f64 / target as f64) * 100.0).min(100.0);
        } else {
            stats.download_progress = 0.0;
        }

        // Ratio progress (use cumulative ratio for progress tracking)
        if let Some(target_ratio) = config.stop_at_ratio {
            stats.ratio_progress = ((stats.ratio / target_ratio) * 100.0).min(100.0);

            // Calculate ETA for ratio (based on cumulative stats)
            if stats.average_upload_rate > 0.0 && torrent_size > 0 {
                let target_total_uploaded = (target_ratio * torrent_size as f64) as u64;
                let remaining = target_total_uploaded.saturating_sub(stats.uploaded);
                let eta_secs = (remaining as f64 / 1024.0) / stats.average_upload_rate;
                stats.eta_ratio = Some(Duration::from_secs_f64(eta_secs));
            }
        } else {
            stats.ratio_progress = 0.0;
            stats.eta_ratio = None;
        }

        // Seed time progress
        if let Some(target_time) = config.stop_at_seed_time {
            let elapsed = stats.elapsed_time.as_secs();
            stats.seed_time_progress = ((elapsed as f64 / target_time as f64) * 100.0).min(100.0);

            let remaining = target_time.saturating_sub(elapsed);
            stats.eta_seed_time = Some(Duration::from_secs(remaining));
        } else {
            stats.seed_time_progress = 0.0;
            stats.eta_seed_time = None;
        }

        // Download completion ETA (time until torrent fully downloaded)
        if stats.left > 0 && stats.average_download_rate > 0.0 {
            let eta_secs = (stats.left as f64 / 1024.0) / stats.average_download_rate;
            stats.eta_download_completion = Some(Duration::from_secs_f64(eta_secs));
        } else {
            stats.eta_download_completion = None;
        }
    }
}
