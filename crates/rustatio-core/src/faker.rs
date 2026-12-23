use crate::protocol::tracker::{
    AnnounceRequest, AnnounceResponse, TrackerClient, TrackerError, TrackerEvent,
};
use crate::torrent::{ClientConfig, ClientType, TorrentInfo};
use crate::{log_debug, log_info, log_trace, log_warn};
#[cfg(not(target_arch = "wasm32"))]
use crate::{peer_listener::handle_is_connectable, protocol::peer::peer_id_to_array};
use instant::Instant;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

#[cfg(not(target_arch = "wasm32"))]
use tokio::sync::{watch, Mutex};

#[cfg(target_arch = "wasm32")]
use js_sys;

#[derive(Debug, Error)]
pub enum FakerError {
    #[error("Tracker error: {0}")]
    TrackerError(#[from] TrackerError),
    #[error("Invalid state: {0}")]
    InvalidState(String),
    #[error("Configuration error: {0}")]
    ConfigError(String),
}

pub type Result<T> = std::result::Result<T, FakerError>;

/// Error message used when a tracker cannot be reached and may be retried.
pub const TRACKER_UNAVAILABLE: &str = "Tracker unavailable";

/// Error message used when the tracker permanently rejects the torrent.
pub const TRACKER_NOT_FOUND: &str = "Torrent not found on tracker";

/// Used until the tracker sends a usable interval.
const DEFAULT_ANNOUNCE_INTERVAL: Duration = Duration::from_mins(30);
/// Longest interval accepted from a tracker.
const MAX_ANNOUNCE_INTERVAL: Duration = Duration::from_hours(24);

const DEFAULT_UPLOAD_RATE: f64 = 50.0;
const DEFAULT_DOWNLOAD_RATE: f64 = 100.0;
const DEFAULT_PORT: u16 = 6881;
const DEFAULT_NUM_WANT: u32 = 50;
const DEFAULT_RANDOMIZE_RATES: bool = true;
const DEFAULT_RANDOM_RANGE_PERCENT: f64 = 20.0;
const DEFAULT_RANDOM_RATIO_RANGE_PERCENT: f64 = 10.0;
const DEFAULT_SCRAPE_INTERVAL: u64 = 60;
const DEFAULT_UPDATE_INTERVAL_SECONDS: u64 = 5;
const DEFAULT_PROGRESSIVE_DURATION: u64 = 3600;
const DEFAULT_PRESET_COMPLETION_PERCENT: f64 = 100.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FakerConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<Arc<crate::workflow::Workflow>>,
    /// Upload rate in KB/s
    pub upload_rate: f64,

    /// Download rate in KB/s
    pub download_rate: f64,

    /// Port to announce
    pub port: u16,

    /// Sync announced port from the VPN forwarded port when available
    #[serde(default)]
    pub vpn_port_sync: bool,

    /// Client to emulate
    pub client_type: ClientType,

    /// Client version (optional, uses default if None)
    pub client_version: Option<String>,

    /// Initial uploaded amount in bytes
    pub initial_uploaded: u64,

    /// Initial downloaded amount in bytes
    pub initial_downloaded: u64,

    /// Percentage already downloaded (0-100)
    pub completion_percent: f64,

    /// Number of peers to request
    pub num_want: u32,

    /// Enable randomization of rates
    #[serde(default = "default_randomize_rates")]
    pub randomize_rates: bool,

    /// Randomization range percentage (e.g., 20 means ±20%)
    #[serde(default = "default_random_range")]
    pub random_range_percent: f64,

    /// Enable randomization of the stop ratio target
    #[serde(default)]
    pub randomize_ratio: bool,

    /// Randomization range percentage for ratio (e.g., 10 means ±10%)
    #[serde(default = "default_random_ratio_range")]
    pub random_ratio_range_percent: f64,

    // Stop conditions
    /// Stop when ratio reaches this value (optional)
    pub stop_at_ratio: Option<f64>,

    /// Pre-computed effective ratio from frontend preview (skips re-randomization if provided)
    #[serde(default)]
    pub effective_stop_at_ratio: Option<f64>,

    /// Stop after uploading this many bytes (optional)
    pub stop_at_uploaded: Option<u64>,

    /// Stop after downloading this many bytes (optional)
    pub stop_at_downloaded: Option<u64>,

    /// Stop after seeding for this many seconds (optional)
    pub stop_at_seed_time: Option<u64>,

    /// Idle (0 KB/s upload) when there are no leechers - stays connected for bonus points (optional, default false)
    #[serde(default)]
    pub idle_when_no_leechers: bool,

    /// Idle (0 KB/s download) when there are no seeders - stays connected for bonus points (optional, default false)
    #[serde(default)]
    pub idle_when_no_seeders: bool,

    /// Interval in seconds between scrape requests for peer count updates (default: 60)
    #[serde(default = "default_scrape_interval")]
    pub scrape_interval: u64,

    /// Interval in seconds between scheduler stats updates (default: 5)
    #[serde(default = "default_update_interval_seconds")]
    pub update_interval_seconds: u64,

    // Progressive rate adjustment
    /// Enable progressive rate adjustment
    #[serde(default)]
    pub progressive_rates: bool,

    /// Target upload rate to reach (KB/s)
    pub target_upload_rate: Option<f64>,

    /// Target download rate to reach (KB/s)
    pub target_download_rate: Option<f64>,

    /// Time in seconds to reach target rates
    #[serde(default = "default_progressive_duration")]
    pub progressive_duration: u64,

    /// What to do when stop conditions are met
    #[serde(default)]
    pub post_stop_action: PostStopAction,
}

/// UI-friendly preset settings format (matches frontend)
/// Uses human-readable units (GB, hours) and enabled flags for optional fields
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct PresetSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<crate::workflow::Workflow>,
    pub upload_rate: Option<f64>,
    pub download_rate: Option<f64>,
    pub port: Option<u16>,
    pub vpn_port_sync: Option<bool>,
    pub selected_client: Option<ClientType>,
    pub selected_client_version: Option<String>,
    pub completion_percent: Option<f64>,
    pub randomize_rates: Option<bool>,
    pub random_range_percent: Option<f64>,
    pub randomize_ratio: Option<bool>,
    pub random_ratio_range_percent: Option<f64>,
    // Stop conditions with enabled flags
    pub stop_at_ratio_enabled: Option<bool>,
    pub stop_at_ratio: Option<f64>,
    pub stop_at_uploaded_enabled: Option<bool>,
    #[serde(alias = "stopAtUploadedGB")]
    pub stop_at_uploaded_gb: Option<f64>,
    pub stop_at_downloaded_enabled: Option<bool>,
    #[serde(alias = "stopAtDownloadedGB")]
    pub stop_at_downloaded_gb: Option<f64>,
    pub stop_at_seed_time_enabled: Option<bool>,
    pub stop_at_seed_time_hours: Option<f64>,
    pub idle_when_no_leechers: Option<bool>,
    pub idle_when_no_seeders: Option<bool>,
    pub update_interval_seconds: Option<u64>,
    pub post_stop_action: Option<String>,
    // Progressive rates
    pub progressive_rates_enabled: Option<bool>,
    pub target_upload_rate: Option<f64>,
    pub target_download_rate: Option<f64>,
    pub progressive_duration_hours: Option<f64>,
}

impl From<PresetSettings> for FakerConfig {
    fn from(p: PresetSettings) -> Self {
        let default = Self::default();
        let stop_at_ratio =
            if p.stop_at_ratio_enabled.unwrap_or(false) { p.stop_at_ratio } else { None };

        let stop_at_uploaded = if p.stop_at_uploaded_enabled.unwrap_or(false) {
            p.stop_at_uploaded_gb.map(|gb| (gb * 1024.0 * 1024.0 * 1024.0) as u64)
        } else {
            None
        };

        let stop_at_downloaded = if p.stop_at_downloaded_enabled.unwrap_or(false) {
            p.stop_at_downloaded_gb.map(|gb| (gb * 1024.0 * 1024.0 * 1024.0) as u64)
        } else {
            None
        };

        let stop_at_seed_time = if p.stop_at_seed_time_enabled.unwrap_or(false) {
            p.stop_at_seed_time_hours.map(|h| (h * 3600.0) as u64)
        } else {
            None
        };

        Self {
            upload_rate: p.upload_rate.unwrap_or(default.upload_rate),
            download_rate: p.download_rate.unwrap_or(default.download_rate),
            port: p.port.unwrap_or(default.port),
            vpn_port_sync: p.vpn_port_sync.unwrap_or(default.vpn_port_sync),
            client_type: p.selected_client.unwrap_or(default.client_type),
            client_version: p.selected_client_version,
            completion_percent: p.completion_percent.unwrap_or(DEFAULT_PRESET_COMPLETION_PERCENT),
            randomize_rates: p.randomize_rates.unwrap_or(default.randomize_rates),
            random_range_percent: p.random_range_percent.unwrap_or(default.random_range_percent),
            randomize_ratio: p.randomize_ratio.unwrap_or(default.randomize_ratio),
            random_ratio_range_percent: p
                .random_ratio_range_percent
                .unwrap_or(default.random_ratio_range_percent),
            stop_at_ratio,
            workflow: p.workflow.map(Arc::new),
            stop_at_uploaded,
            stop_at_downloaded,
            stop_at_seed_time,
            idle_when_no_leechers: p.idle_when_no_leechers.unwrap_or(default.idle_when_no_leechers),
            idle_when_no_seeders: p.idle_when_no_seeders.unwrap_or(default.idle_when_no_seeders),
            update_interval_seconds: p
                .update_interval_seconds
                .unwrap_or(default.update_interval_seconds),
            post_stop_action: match p.post_stop_action.as_deref() {
                Some("stop_seeding") => PostStopAction::StopSeeding,
                Some("delete_instance") => PostStopAction::DeleteInstance,
                _ => default.post_stop_action,
            },
            progressive_rates: p.progressive_rates_enabled.unwrap_or(default.progressive_rates),
            target_upload_rate: p.target_upload_rate,
            target_download_rate: p.target_download_rate,
            progressive_duration: p
                .progressive_duration_hours
                .map_or(default.progressive_duration, |hours| (hours * 3600.0) as u64),
            ..default
        }
    }
}

const fn default_randomize_rates() -> bool {
    DEFAULT_RANDOMIZE_RATES
}

const fn default_progressive_duration() -> u64 {
    DEFAULT_PROGRESSIVE_DURATION
}

const fn default_random_range() -> f64 {
    DEFAULT_RANDOM_RANGE_PERCENT
}

const fn default_random_ratio_range() -> f64 {
    DEFAULT_RANDOM_RATIO_RANGE_PERCENT
}

const fn default_scrape_interval() -> u64 {
    DEFAULT_SCRAPE_INTERVAL
}

const fn default_update_interval_seconds() -> u64 {
    DEFAULT_UPDATE_INTERVAL_SECONDS
}

impl Default for FakerConfig {
    fn default() -> Self {
        Self {
            upload_rate: DEFAULT_UPLOAD_RATE,
            download_rate: DEFAULT_DOWNLOAD_RATE,
            port: DEFAULT_PORT,
            vpn_port_sync: false,
            client_type: ClientType::QBittorrent,
            client_version: None,
            initial_uploaded: 0,
            initial_downloaded: 0,
            completion_percent: 0.0,
            num_want: DEFAULT_NUM_WANT,
            randomize_rates: DEFAULT_RANDOMIZE_RATES,
            random_range_percent: DEFAULT_RANDOM_RANGE_PERCENT,
            randomize_ratio: false,
            random_ratio_range_percent: DEFAULT_RANDOM_RATIO_RANGE_PERCENT,
            stop_at_ratio: None,
            workflow: None,
            effective_stop_at_ratio: None,
            stop_at_uploaded: None,
            stop_at_downloaded: None,
            stop_at_seed_time: None,
            idle_when_no_leechers: false,
            idle_when_no_seeders: false,
            scrape_interval: DEFAULT_SCRAPE_INTERVAL,
            update_interval_seconds: DEFAULT_UPDATE_INTERVAL_SECONDS,
            progressive_rates: false,
            target_upload_rate: None,
            target_download_rate: None,
            progressive_duration: DEFAULT_PROGRESSIVE_DURATION,
            post_stop_action: PostStopAction::Idle,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub enum PostStopAction {
    #[default]
    Idle,
    StopSeeding,
    DeleteInstance,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum FakerState {
    Idle,
    Starting,
    Running,
    Stopping,
    Paused,
    Stopped,
}

impl FakerState {
    /// Whether the instance holds its peer port: starting, running or paused.
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Paused)
    }

    /// Stable lowercase label used by summaries and JSON output.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
        }
    }
}

/// Canonical summary state label, including the idling override.
pub const fn faker_state_label(state: FakerState, is_idling: bool) -> &'static str {
    if matches!(state, FakerState::Paused) {
        "paused"
    } else if is_idling || matches!(state, FakerState::Idle) {
        "idle"
    } else {
        state.label()
    }
}

/// Canonical source label for instance summaries.
pub const fn source_label(is_watch_folder: bool) -> &'static str {
    if is_watch_folder {
        "watch_folder"
    } else {
        "manual"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FakerStats {
    // === CUMULATIVE STATS (lifetime totals for display) ===
    pub uploaded: u64,   // Total uploaded across all sessions
    pub downloaded: u64, // Total downloaded across all sessions
    pub ratio: f64,      // Cumulative ratio: uploaded / torrent_size

    // === TORRENT STATE ===
    pub left: u64,               // Bytes left to download for THIS torrent
    pub torrent_completion: f64, // 0-100% of torrent downloaded
    pub seeders: i64,            // Seeders from tracker
    pub leechers: i64,           // Leechers from tracker
    pub state: FakerState,

    // === IDLE STATE ===
    pub is_idling: bool,               // True when idling due to no peers
    pub idling_reason: Option<String>, // "no_leechers" or "no_seeders"

    // === TRACKER STATE ===
    #[serde(default)]
    pub tracker_error: Option<String>,
    #[serde(default)]
    pub tracker_retry_attempt: u32,
    #[serde(default)]
    pub tracker_retry_at_ms: Option<u64>,

    // === SESSION STATS (current session only) ===
    pub session_uploaded: u64,   // Uploaded in current session
    pub session_downloaded: u64, // Downloaded in current session
    pub session_ratio: f64,      // Session ratio: session_uploaded / torrent_size
    pub elapsed_time: Duration,  // Time since session started

    // === RATES ===
    pub current_upload_rate: f64,   // Current upload rate KB/s
    pub current_download_rate: f64, // Current download rate KB/s
    pub average_upload_rate: f64,   // Average upload rate KB/s (session)
    pub average_download_rate: f64, // Average download rate KB/s (session)

    // === PROGRESS (session-based for stop conditions) ===
    pub upload_progress: f64,    // 0-100% toward stop_at_uploaded
    pub download_progress: f64,  // 0-100% toward stop_at_downloaded
    pub ratio_progress: f64,     // 0-100% toward stop_at_ratio
    pub seed_time_progress: f64, // 0-100% toward stop_at_seed_time

    // === EFFECTIVE TARGETS (after randomization) ===
    pub effective_stop_at_ratio: Option<f64>, // Actual ratio target used by backend (after randomization)

    // === ETA ===
    pub eta_ratio: Option<Duration>,
    pub eta_uploaded: Option<Duration>,
    pub eta_seed_time: Option<Duration>,
    pub eta_download_completion: Option<Duration>,

    // === HISTORY (for graphs) ===
    pub upload_rate_history: Vec<f64>,
    pub download_rate_history: Vec<f64>,
    pub ratio_history: Vec<f64>,
    pub history_timestamps: Vec<u64>, // Unix timestamps in milliseconds

    // === STOP CONDITION STATE ===
    #[serde(default)]
    pub stop_condition_met: bool,
    #[serde(default)]
    pub post_stop_action: PostStopAction,
    /// Workflow requested deleting the instance's watch-folder torrent file.
    #[serde(default)]
    pub delete_torrent_file: bool,

    // === INTERNAL ===
    #[serde(skip)]
    pub last_announce: Option<Instant>,
    #[serde(skip)]
    pub next_announce: Option<Instant>,
    pub announce_count: u32,
}

impl FakerStats {
    /// Build a blank stats snapshot from configuration values.
    pub fn from_config(config: &FakerConfig) -> Self {
        Self {
            uploaded: config.initial_uploaded,
            downloaded: config.initial_downloaded,
            ratio: if config.initial_downloaded > 0 {
                config.initial_uploaded as f64 / config.initial_downloaded as f64
            } else {
                0.0
            },
            left: 0,
            torrent_completion: config.completion_percent.clamp(0.0, 100.0),
            seeders: 0,
            leechers: 0,
            state: FakerState::Stopped,
            is_idling: false,
            idling_reason: None,
            tracker_error: None,
            tracker_retry_attempt: 0,
            tracker_retry_at_ms: None,
            session_uploaded: 0,
            session_downloaded: 0,
            session_ratio: 0.0,
            elapsed_time: Duration::from_secs(0),
            current_upload_rate: 0.0,
            current_download_rate: 0.0,
            average_upload_rate: 0.0,
            average_download_rate: 0.0,
            upload_progress: 0.0,
            download_progress: 0.0,
            ratio_progress: 0.0,
            seed_time_progress: 0.0,
            effective_stop_at_ratio: config.stop_at_ratio,
            eta_ratio: None,
            eta_uploaded: None,
            eta_seed_time: None,
            eta_download_completion: None,
            upload_rate_history: Vec::new(),
            download_rate_history: Vec::new(),
            ratio_history: Vec::new(),
            history_timestamps: Vec::new(),
            last_announce: None,
            next_announce: None,
            announce_count: 0,
            stop_condition_met: false,
            post_stop_action: config.post_stop_action,
            delete_torrent_file: false,
        }
    }

    /// Build a stats snapshot with torrent completion derived from config.
    pub fn from_config_for_torrent(config: &FakerConfig, total_size: u64) -> Self {
        let mut stats = Self::from_config(config);
        stats.ratio = if total_size == 0 { 0.0 } else { stats.uploaded as f64 / total_size as f64 };
        stats.set_completion(total_size, config.completion_percent);
        stats
    }

    fn set_completion(&mut self, total_size: u64, percent: f64) {
        let completion = percent.clamp(0.0, 100.0) / 100.0;
        let downloaded = (total_size as f64 * completion) as u64;
        let left = total_size.saturating_sub(downloaded);
        self.left = left;
        self.torrent_completion = completion_from_left(total_size, left);
    }
}

fn completion_from_left(total_size: u64, left: u64) -> f64 {
    if total_size > 0 {
        (total_size.saturating_sub(left) as f64 / total_size as f64) * 100.0
    } else {
        100.0
    }
}

/// Turn the interval sent by a tracker into a safe duration.
fn announce_interval(seconds: i64) -> Duration {
    match u64::try_from(seconds) {
        Ok(seconds) if seconds > 0 => Duration::from_secs(seconds).min(MAX_ANNOUNCE_INTERVAL),
        _ => DEFAULT_ANNOUNCE_INTERVAL,
    }
}

/// True when a tracker failure message is retryable.
pub fn tracker_error_is_retryable(message: &str) -> bool {
    message == TRACKER_UNAVAILABLE
}

/// True when a stopped faker should retry a transient tracker failure.
pub fn should_retry_tracker(state: FakerState, tracker_error: Option<&str>) -> bool {
    matches!(state, FakerState::Stopped) && tracker_error.is_some_and(tracker_error_is_retryable)
}

/// Compare the runtime fields that require persisting or republishing a summary.
pub fn stats_dirty(before: &FakerStats, after: &FakerStats) -> bool {
    std::mem::discriminant(&before.state) != std::mem::discriminant(&after.state)
        || before.stop_condition_met != after.stop_condition_met
        || before.is_idling != after.is_idling
        || before.tracker_error != after.tracker_error
        || before.tracker_retry_attempt != after.tracker_retry_attempt
        || before.tracker_retry_at_ms != after.tracker_retry_at_ms
}

/// Whether a finished workflow asks for its instance to be deleted.
pub fn should_delete_instance(stats: &FakerStats) -> bool {
    stats.stop_condition_met && stats.post_stop_action == PostStopAction::DeleteInstance
}

/// Apply runtime-visible stats fields back into the persisted config snapshot.
pub const fn apply_runtime_stats(config: &mut FakerConfig, stats: &FakerStats) {
    config.completion_percent = stats.torrent_completion;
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
    last_scrape: Instant,
    scrape_supported: bool,
}

#[derive(Debug, Clone, Copy)]
struct UpdateOutcome {
    completed: bool,
    stop: bool,
    scrape_due: bool,
    announce_due: bool,
}

struct TickPlan {
    completed: Option<AnnouncePlan>,
    scrape: Option<ScrapePlan>,
    announce: Option<AnnouncePlan>,
    stop: Option<u64>,
}

struct TickInputs {
    elapsed: Duration,
    elapsed_secs: u64,
    left: u64,
    seeders: i64,
    leechers: i64,
    announce_count: u32,
    torrent_size: u64,
    start_time: Instant,
    config: FakerConfig,
}

const TRACKER_RETRY_SCHEDULE_SECS: [u64; 4] = [30, 60, 120, 300];

struct AnnouncePlan {
    tracker_client: Arc<TrackerClient>,
    tracker_url: String,
    request: AnnounceRequest,
}

impl AnnouncePlan {
    async fn execute(&self) -> Result<AnnounceResponse> {
        self.tracker_client
            .announce(&self.tracker_url, &self.request)
            .await
            .map_err(FakerError::from)
    }
}

struct ScrapePlan {
    tracker_client: Arc<TrackerClient>,
    tracker_url: String,
    info_hash: [u8; 20],
}

impl ScrapePlan {
    async fn execute(&self) -> Result<crate::protocol::tracker::ScrapeResponse> {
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
        if config.randomize_ratio {
            if let Some(base_ratio) = config.stop_at_ratio {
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
    }

    /// Create a new `RatioFaker`.
    ///
    /// * `torrent` — shared torrent metadata (`Arc` avoids duplicating large data per instance).
    /// * `config` — faker configuration (rates, stop conditions, etc.).
    /// * `http_client` — if `Some`, reuses the provided `reqwest::Client`.
    pub fn new(
        torrent: Arc<TorrentInfo>,
        config: FakerConfig,
        http_client: Option<reqwest::Client>,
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
            last_scrape: Instant::now(),
            scrape_supported: true,
        })
    }

    /// Start the ratio faking session
    pub async fn start(&mut self) -> Result<()> {
        if let Some(plan) = self.begin_start() {
            let result = plan.execute().await;
            self.apply_start_result(result);
        }
        Ok(())
    }

    fn begin_start(&mut self) -> Option<AnnouncePlan> {
        if matches!(self.stats.state, FakerState::Running | FakerState::Starting) {
            return None;
        }

        log_info!("Starting ratio faker for torrent: {}", self.torrent.name);

        self.reset_session_state_for_start(true);
        self.start_time = Instant::now();
        self.last_update = Instant::now();

        let request = self.build_announce_request(TrackerEvent::Started);

        Some(AnnouncePlan {
            tracker_client: Arc::clone(&self.tracker_client),
            tracker_url: self.torrent.get_tracker_url().to_string(),
            request,
        })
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
        self.last_scrape = now;
        self.scrape_supported = true;
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn begin_restore_running(&mut self) -> AnnouncePlan {
        log_info!("Restoring active ratio faker for torrent: {}", self.torrent.name);

        self.rebase_timers_from_elapsed(Instant::now());
        self.stats.state = FakerState::Running;

        AnnouncePlan {
            tracker_client: Arc::clone(&self.tracker_client),
            tracker_url: self.torrent.get_tracker_url().to_string(),
            request: self.build_announce_request(TrackerEvent::Started),
        }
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
        self.stats.seeders = response.complete;
        self.stats.leechers = response.incomplete;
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
            Err(error) => log_warn!("Completion announce failed, continuing: {}", error),
        }
    }

    fn apply_start_result(&mut self, result: Result<AnnounceResponse>) {
        match result {
            Ok(response) => {
                self.apply_announce_success(&response);
                self.tracker_id = response.tracker_id;

                log_info!(
                    "Started successfully. Seeders: {}, Leechers: {}, Interval: {}s",
                    response.complete,
                    response.incomplete,
                    response.interval
                );
            }
            Err(e) => {
                self.note_announce_failure(&e);
                if matches!(self.stats.state, FakerState::Stopped) {
                    log_warn!("Initial announce failed, stopping faker: {}", e);
                } else {
                    log_warn!("Initial announce failed, will retry on next cycle: {}", e);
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

    fn begin_stop(&mut self) -> Option<AnnouncePlan> {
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

        Some(AnnouncePlan {
            tracker_client: Arc::clone(&self.tracker_client),
            tracker_url: self.torrent.get_tracker_url().to_string(),
            request: self.build_announce_request(TrackerEvent::Stopped),
        })
    }

    fn apply_stop_result(&mut self, result: Result<AnnounceResponse>) {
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

    async fn apply_post_stop_action(&mut self) -> Result<()> {
        self.stats.stop_condition_met = true;
        match self.stats.post_stop_action {
            PostStopAction::Idle => {
                log_info!("Stop condition met, idling (post_stop_action=idle)");
                self.mark_idle();
            }
            PostStopAction::StopSeeding | PostStopAction::DeleteInstance => {
                log_info!("Stop condition met, stopping faker");
                self.stop().await?;
            }
        }
        Ok(())
    }

    fn build_completed_plan(&self) -> AnnouncePlan {
        AnnouncePlan {
            tracker_client: Arc::clone(&self.tracker_client),
            tracker_url: self.torrent.get_tracker_url().to_string(),
            request: self.build_announce_request(TrackerEvent::Completed),
        }
    }

    fn plan_tick(&mut self, now: Instant, include_periodic_announce: bool) -> TickPlan {
        let outcome = self.tick(now);
        let completed = if outcome.completed { Some(self.build_completed_plan()) } else { None };
        let scrape = if outcome.scrape_due { Some(self.build_scrape_plan()) } else { None };
        let announce = if include_periodic_announce && outcome.announce_due {
            Some(self.build_periodic_announce_plan())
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
        let TickPlan { completed, scrape, announce, stop } =
            self.plan_tick(now, include_periodic_announce);

        if let Some(plan) = completed {
            let result = plan.execute().await;
            self.apply_completion_result(result);
        }

        if let Some(plan) = scrape {
            let result = plan.execute().await;
            self.apply_scrape_result(&result, now);
        }

        if let Some(plan) = announce {
            let result = plan.execute().await;
            self.apply_periodic_announce_result(result);
        }

        if stop.is_some() {
            self.apply_post_stop_action().await?;
        }

        Ok(())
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
            announce_count: stats.announce_count,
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

        if config.idle_when_no_leechers && inputs.leechers == 0 && inputs.announce_count > 0 {
            log_debug!(
                "Idling: no leechers to upload to (leechers={}, announce_count={})",
                inputs.leechers,
                inputs.announce_count
            );
            upload = 0.0;
            is_idling = true;
            idling_reason = Some("no_leechers".to_string());
        }

        if config.idle_when_no_seeders
            && inputs.seeders == 0
            && inputs.left > 0
            && inputs.announce_count > 0
        {
            log_debug!(
                "Idling: no seeders to download from (seeders={}, left={}, announce_count={})",
                inputs.seeders,
                inputs.left,
                inputs.announce_count
            );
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
        let scrape_due = self.scrape_supported
            && now.duration_since(self.last_scrape).as_secs() >= inputs.config.scrape_interval;

        let announce_due =
            self.stats.next_announce.is_some_and(|next_announce| now >= next_announce);

        UpdateOutcome { completed, stop, scrape_due, announce_due }
    }

    fn build_periodic_announce_plan(&self) -> AnnouncePlan {
        AnnouncePlan {
            tracker_client: Arc::clone(&self.tracker_client),
            tracker_url: self.torrent.get_tracker_url().to_string(),
            request: self.build_announce_request(TrackerEvent::None),
        }
    }

    fn build_scrape_plan(&self) -> ScrapePlan {
        ScrapePlan {
            tracker_client: Arc::clone(&self.tracker_client),
            tracker_url: self.torrent.get_tracker_url().to_string(),
            info_hash: self.torrent.info_hash,
        }
    }

    /// Scrapes only refresh peer counts: many trackers do not support them, so
    /// only announces decide whether the tracker accepts the torrent.
    fn apply_scrape_result(
        &mut self,
        result: &Result<crate::protocol::tracker::ScrapeResponse>,
        now: Instant,
    ) {
        match result {
            Ok(scrape_response) => {
                self.stats.seeders = scrape_response.complete;
                self.stats.leechers = scrape_response.incomplete;
                self.last_scrape = now;
                log_debug!(
                    "Scrape updated peer counts: seeders={}, leechers={}",
                    scrape_response.complete,
                    scrape_response.incomplete
                );
            }
            Err(e) => {
                log_warn!("Scrape failed, disabling periodic scrape: {}", e);
                self.scrape_supported = false;
            }
        }
    }

    fn apply_periodic_announce_result(&mut self, result: Result<AnnounceResponse>) {
        match result {
            Ok(response) => {
                self.apply_announce_success(&response);
                log_info!(
                    "Periodic announce complete. Seeders: {}, Leechers: {}",
                    response.complete,
                    response.incomplete
                );
            }
            Err(e) => {
                self.note_announce_failure(&e);
                log_warn!("Periodic announce failed, will retry next cycle: {}", e);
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

    fn begin_recovery(&mut self) -> Result<AnnouncePlan> {
        if !self.can_retry_tracker() {
            return Err(FakerError::InvalidState("tracker retry not available".to_string()));
        }

        self.reset_session_state_for_start(false);
        self.start_time = Instant::now();
        self.last_update = Instant::now();
        Ok(self.build_periodic_announce_plan())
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
        http_client: Option<reqwest::Client>,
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
    pub fn set_http_client(&mut self, http_client: Option<reqwest::Client>) -> Result<()> {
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
    pub async fn scrape(&self) -> Result<crate::protocol::tracker::ScrapeResponse> {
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
        if let Some(target_ratio) = self.config.stop_at_ratio {
            if stats.ratio >= target_ratio - 0.001 {
                log_info!(
                    "Target ratio reached: {:.3} >= {:.3} (cumulative)",
                    stats.ratio,
                    target_ratio
                );
                return true;
            }
        }

        // Check uploaded target (cumulative across all sessions)
        if let Some(target_uploaded) = self.config.stop_at_uploaded {
            if stats.uploaded >= target_uploaded {
                log_info!(
                    "Target uploaded reached: {} >= {} bytes (cumulative)",
                    stats.uploaded,
                    target_uploaded
                );
                return true;
            }
        }

        // Check downloaded target (cumulative across all sessions)
        if let Some(target_downloaded) = self.config.stop_at_downloaded {
            if stats.downloaded >= target_downloaded {
                log_info!(
                    "Target downloaded reached: {} >= {} bytes (cumulative)",
                    stats.downloaded,
                    target_downloaded
                );
                return true;
            }
        }

        // Check seed time target
        if let Some(target_seed_time) = self.config.stop_at_seed_time {
            if stats.elapsed_time.as_secs() >= target_seed_time {
                log_info!(
                    "Target seed time reached: {}s >= {}s",
                    stats.elapsed_time.as_secs(),
                    target_seed_time
                );
                return true;
            }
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

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct RatioFakerHandle {
    inner: Arc<Mutex<RatioFaker>>,
    stats_tx: watch::Sender<FakerStats>,
    stats_rx: watch::Receiver<FakerStats>,
}

#[cfg(not(target_arch = "wasm32"))]
impl RatioFakerHandle {
    pub fn new(faker: RatioFaker) -> Self {
        let stats = faker.stats_snapshot();
        let (stats_tx, stats_rx) = watch::channel(stats);
        Self { inner: Arc::new(Mutex::new(faker)), stats_tx, stats_rx }
    }

    pub fn stats_snapshot(&self) -> FakerStats {
        self.stats_rx.borrow().clone()
    }

    /// Read the latest stats without cloning the full snapshot (histories included).
    pub fn with_stats<R>(&self, f: impl FnOnce(&FakerStats) -> R) -> R {
        let stats = self.stats_rx.borrow();
        f(&stats)
    }

    pub async fn start(&self) -> Result<()> {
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
    }

    pub async fn recover_tracker(&self) -> Result<FakerStats> {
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
    }

    pub async fn stop(&self) -> Result<()> {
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
    }

    pub async fn pause(&self) -> Result<()> {
        let mut guard = self.inner.lock().await;
        let result = guard.pause();
        let _ = self.stats_tx.send(guard.stats_snapshot());
        result
    }

    pub async fn resume(&self) -> Result<()> {
        let mut guard = self.inner.lock().await;
        let result = guard.resume();
        let _ = self.stats_tx.send(guard.stats_snapshot());
        result
    }

    pub async fn restore_running(&self) -> Result<()> {
        let plan = {
            let mut guard = self.inner.lock().await;
            // A user may have stopped or paused this instance while it was
            // waiting for a background restore slot.
            if !matches!(guard.stats.state, FakerState::Running | FakerState::Starting) {
                return Ok(());
            }
            guard.begin_restore_running()
        };

        let result = plan.execute().await;
        let mut guard = self.inner.lock().await;
        if !matches!(guard.stats.state, FakerState::Running) {
            return Ok(());
        }
        guard.apply_start_result(result);
        let _ = self.stats_tx.send(guard.stats_snapshot());
        Ok(())
    }

    pub async fn restore_snapshot(&self, stats: FakerStats) {
        let mut guard = self.inner.lock().await;
        guard.restore_runtime(stats);
        let _ = self.stats_tx.send(guard.stats_snapshot());
    }

    async fn apply_post_stop_action(&self, revision: u64) -> Result<()> {
        let mut guard = self.inner.lock().await;
        if guard.workflow_revision != revision || guard.stats.stop_condition_met {
            return Ok(());
        }
        guard.stats.stop_condition_met = true;
        match guard.stats.post_stop_action {
            PostStopAction::Idle => {
                log_info!("Stop condition met, idling (post_stop_action=idle)");
                guard.mark_idle();
            }
            PostStopAction::StopSeeding | PostStopAction::DeleteInstance => {
                log_info!("Stop condition met, stopping faker");
                let plan = guard.begin_stop();
                // This stop is final even if shutdown cancels the tracker request.
                guard.stats.state = FakerState::Stopped;
                self.stats_tx.send_replace(guard.stats_snapshot());
                drop(guard);
                if let Some(plan) = plan {
                    match plan.execute().await {
                        Ok(_) => self.inner.lock().await.stats.announce_count += 1,
                        Err(error) => log_warn!("Stop announce failed: {error}"),
                    }
                }
            }
        }
        Ok(())
    }

    async fn tick(&self, include_periodic_announce: bool) -> Result<()> {
        let now = Instant::now();
        let TickPlan { completed, scrape, announce, stop } = {
            let mut guard = self.inner.lock().await;
            guard.plan_tick(now, include_periodic_announce)
        };

        if let Some(plan) = completed {
            let result = plan.execute().await;
            let mut guard = self.inner.lock().await;
            guard.apply_completion_result(result);
        }

        if let Some(plan) = scrape {
            let result = plan.execute().await;
            let mut guard = self.inner.lock().await;
            guard.apply_scrape_result(&result, now);
        }

        if let Some(plan) = announce {
            let result = plan.execute().await;
            let mut guard = self.inner.lock().await;
            guard.apply_periodic_announce_result(result);
        }

        if let Some(revision) = stop {
            self.apply_post_stop_action(revision).await?;
        }

        let guard = self.inner.lock().await;
        let _ = self.stats_tx.send(guard.stats_snapshot());
        Ok(())
    }

    pub async fn update(&self) -> Result<()> {
        self.tick(true).await
    }

    pub async fn update_stats_only(&self) -> Result<()> {
        self.tick(false).await
    }

    pub async fn scrape(&self) -> Result<crate::protocol::tracker::ScrapeResponse> {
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
    }

    pub async fn update_config(
        &self,
        config: FakerConfig,
        http_client: Option<reqwest::Client>,
    ) -> Result<()> {
        let mut guard = self.inner.lock().await;
        let result = guard.update_config(config, http_client);
        let _ = self.stats_tx.send(guard.stats_snapshot());
        result
    }

    /// Replace the HTTP client used for tracker traffic.
    pub async fn set_http_client(&self, http_client: Option<reqwest::Client>) -> Result<()> {
        let mut guard = self.inner.lock().await;
        guard.set_http_client(http_client)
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

    pub async fn peer_id_bytes(
        &self,
    ) -> std::result::Result<[u8; 20], crate::protocol::peer::PeerProtocolError> {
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
        guard.config.port = port;
        let _ = self.stats_tx.send(guard.stats_snapshot());
    }

    pub async fn is_peer_connectable(&self) -> bool {
        let guard = self.inner.lock().await;
        handle_is_connectable(guard.stats.state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torrent_with_announce(hash: [u8; 20], announce: impl Into<String>) -> Arc<TorrentInfo> {
        Arc::new(TorrentInfo {
            info_hash: hash,
            announce: announce.into(),
            announce_list: None,
            name: "sample".into(),
            total_size: 1024,
            piece_length: 256,
            num_pieces: 4,
            creation_date: None,
            comment: None,
            created_by: None,
            is_single_file: true,
            file_count: 1,
            files: Vec::new(),
        })
    }

    fn torrent(hash: [u8; 20]) -> Arc<TorrentInfo> {
        torrent_with_announce(hash, "https://tracker.test/announce")
    }

    #[test]
    fn test_faker_config_default() {
        let config = FakerConfig::default();
        assert_eq!(config.upload_rate, 50.0);
        assert_eq!(config.download_rate, 100.0);
        assert!(!config.vpn_port_sync);
        assert_eq!(config.update_interval_seconds, 5);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn cancelled_stop_announce_leaves_a_stopped_snapshot(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let torrent =
            torrent_with_announce([16; 20], format!("http://{}/announce", listener.local_addr()?));
        let config =
            FakerConfig { post_stop_action: PostStopAction::StopSeeding, ..FakerConfig::default() };
        let mut faker = RatioFaker::new(torrent, config, None)?;
        faker.stats.state = FakerState::Running;
        let handle = RatioFakerHandle::new(faker);
        tokio::select! {
            result = handle.apply_post_stop_action(0) => return Err(format!("unexpected completion: {result:?}").into()),
            connection = tokio::time::timeout(Duration::from_secs(3), listener.accept()) => { connection??; }
        }
        assert!(matches!(handle.stats_snapshot().state, FakerState::Stopped));
        assert!(handle.stats_snapshot().stop_condition_met);
        Ok(())
    }

    #[test]
    fn test_preset_settings_to_faker_config_defaults() {
        let preset = PresetSettings::default();
        let config: FakerConfig = preset.into();

        assert_eq!(config.upload_rate, 50.0);
        assert_eq!(config.download_rate, 100.0);
        assert_eq!(config.port, 6881);
        assert!(!config.vpn_port_sync);
        assert_eq!(config.client_type, ClientType::QBittorrent);
        assert_eq!(config.completion_percent, 100.0);
        assert!(config.randomize_rates);
        assert_eq!(config.random_range_percent, 20.0);
        assert!(!config.randomize_ratio);
        assert_eq!(config.random_ratio_range_percent, 10.0);
        assert!(config.stop_at_ratio.is_none());
        assert!(config.stop_at_uploaded.is_none());
        assert!(!config.progressive_rates);
        assert_eq!(config.update_interval_seconds, 5);
    }

    #[test]
    fn test_preset_settings_to_faker_config_with_values() {
        let preset = PresetSettings {
            upload_rate: Some(100.0),
            download_rate: Some(200.0),
            port: Some(51413),
            vpn_port_sync: Some(true),
            selected_client: Some(ClientType::Transmission),
            completion_percent: Some(50.0),
            randomize_rates: Some(false),
            stop_at_ratio_enabled: Some(true),
            stop_at_ratio: Some(2.5),
            stop_at_uploaded_enabled: Some(true),
            stop_at_uploaded_gb: Some(10.0),
            stop_at_seed_time_enabled: Some(true),
            stop_at_seed_time_hours: Some(24.0),
            progressive_rates_enabled: Some(true),
            target_upload_rate: Some(500.0),
            progressive_duration_hours: Some(2.0),
            update_interval_seconds: Some(30),
            ..Default::default()
        };
        let config: FakerConfig = preset.into();

        assert_eq!(config.upload_rate, 100.0);
        assert_eq!(config.download_rate, 200.0);
        assert_eq!(config.port, 51413);
        assert!(config.vpn_port_sync);
        assert_eq!(config.client_type, ClientType::Transmission);
        assert_eq!(config.completion_percent, 50.0);
        assert!(!config.randomize_rates);
        assert_eq!(config.stop_at_ratio, Some(2.5));
        // 10 GB in bytes
        assert_eq!(config.stop_at_uploaded, Some(10 * 1024 * 1024 * 1024));
        // 24 hours in seconds
        assert_eq!(config.stop_at_seed_time, Some(24 * 3600));
        assert!(config.progressive_rates);
        assert_eq!(config.target_upload_rate, Some(500.0));
        // 2 hours in seconds
        assert_eq!(config.progressive_duration, 2 * 3600);
        assert_eq!(config.update_interval_seconds, 30);
    }

    #[test]
    fn test_preset_settings_disabled_stop_conditions() {
        let preset = PresetSettings {
            stop_at_ratio_enabled: Some(false),
            stop_at_ratio: Some(2.0),
            stop_at_uploaded_enabled: Some(false),
            stop_at_uploaded_gb: Some(50.0),
            ..Default::default()
        };
        let config: FakerConfig = preset.into();

        // Even though values are set, they should be None because enabled is false
        assert!(config.stop_at_ratio.is_none());
        assert!(config.stop_at_uploaded.is_none());
    }

    #[test]
    fn test_faker_config_deserializes_missing_vpn_port_sync_as_false() {
        let json = r#"{
            "upload_rate": 50.0,
            "download_rate": 100.0,
            "port": 6881,
            "client_type": "qbittorrent",
            "client_version": null,
            "initial_uploaded": 0,
            "initial_downloaded": 0,
            "completion_percent": 100.0,
            "num_want": 50,
            "randomize_rates": true,
            "random_range_percent": 20.0,
            "randomize_ratio": false,
            "random_ratio_range_percent": 10.0,
            "stop_at_ratio": null,
            "effective_stop_at_ratio": null,
            "stop_at_uploaded": null,
            "stop_at_downloaded": null,
            "stop_at_seed_time": null,
            "idle_when_no_leechers": false,
            "idle_when_no_seeders": false,
            "scrape_interval": 60,
            "progressive_rates": false,
            "target_upload_rate": null,
            "target_download_rate": null,
            "progressive_duration": 3600
        }"#;

        let parsed = serde_json::from_str::<FakerConfig>(json);
        assert!(parsed.is_ok());
        let parsed = parsed.unwrap_or_default();
        assert!(!parsed.vpn_port_sync);
    }

    #[test]
    fn update_config_uses_precomputed_effective_stop_ratio() {
        let torrent = torrent([7u8; 20]);

        let faker = RatioFaker::new(
            torrent,
            FakerConfig {
                stop_at_ratio: Some(2.0),
                randomize_ratio: true,
                effective_stop_at_ratio: Some(1.8689),
                ..FakerConfig::default()
            },
            None,
        );
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        let updated = faker.update_config(
            FakerConfig {
                stop_at_ratio: Some(2.0),
                randomize_ratio: true,
                effective_stop_at_ratio: Some(1.8689),
                ..FakerConfig::default()
            },
            None,
        );
        assert!(updated.is_ok());

        assert_eq!(faker.config.stop_at_ratio, Some(1.8689));
        assert_eq!(faker.stats.effective_stop_at_ratio, Some(1.8689));
    }

    #[test]
    fn start_resets_session_stats_but_keeps_cumulative_ratio_progress() {
        let torrent = torrent([9u8; 20]);

        let faker = RatioFaker::new(
            torrent,
            FakerConfig {
                initial_uploaded: 10 * 1024,
                initial_downloaded: 5 * 1024,
                stop_at_ratio: Some(20.0),
                ..FakerConfig::default()
            },
            None,
        );
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.stats.session_uploaded = 1234;
        faker.stats.session_downloaded = 567;
        faker.stats.session_ratio = 1.5;
        faker.stats.ratio_progress = 42.0;
        faker.stats.announce_count = 9;

        let plan = faker.begin_start();
        assert!(plan.is_some());
        assert_eq!(faker.stats.session_uploaded, 0);
        assert_eq!(faker.stats.session_downloaded, 0);
        assert_eq!(faker.stats.session_ratio, 0.0);
        assert_eq!(faker.stats.ratio_progress, 0.0);
        assert_eq!(faker.stats.announce_count, 0);
        assert!(faker.stats.ratio > 0.0);
        assert!(!faker.check_stop_conditions(&faker.stats));
    }

    #[test]
    fn tick_stops_without_extra_transfer_when_condition_already_met() {
        let torrent = torrent([11u8; 20]);

        let faker = RatioFaker::new(
            torrent,
            FakerConfig {
                stop_at_ratio: Some(1.0),
                initial_uploaded: 2048,
                completion_percent: 100.0,
                ..FakerConfig::default()
            },
            None,
        );
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.stats.state = FakerState::Running;
        faker.stats.ratio = 2.0;
        faker.last_update =
            faker.last_update.checked_sub(Duration::from_secs(5)).unwrap_or_else(Instant::now);

        let uploaded_before = faker.stats.uploaded;
        let downloaded_before = faker.stats.downloaded;

        let outcome = faker.tick(Instant::now());

        assert!(outcome.stop);
        assert_eq!(faker.stats.uploaded, uploaded_before);
        assert_eq!(faker.stats.downloaded, downloaded_before);
        assert_eq!(faker.stats.current_upload_rate, 0.0);
        assert_eq!(faker.stats.current_download_rate, 0.0);
    }

    fn workflow_config(
        workflow: serde_json::Value,
        base: FakerConfig,
    ) -> std::result::Result<FakerConfig, serde_json::Error> {
        Ok(FakerConfig { workflow: Some(Arc::new(serde_json::from_value(workflow)?)), ..base })
    }

    fn running_faker(
        hash: [u8; 20],
        workflow: serde_json::Value,
        base: FakerConfig,
    ) -> std::result::Result<(RatioFaker, Instant), Box<dyn std::error::Error>> {
        let config = workflow_config(workflow, base)?;
        let mut faker = RatioFaker::new(torrent(hash), config, None)?;
        faker.stats.state = FakerState::Running;
        let now = faker.last_update;
        Ok((faker, now))
    }

    #[test]
    fn restored_ratio_uses_torrent_size() {
        let config = FakerConfig {
            initial_uploaded: 2048,
            initial_downloaded: 1024,
            ..FakerConfig::default()
        };
        let stats = FakerStats::from_config_for_torrent(&config, 10240);
        assert!((stats.ratio - 0.2).abs() < f64::EPSILON);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn replacing_workflow_invalidates_planned_deletion(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (mut faker, now) = running_faker(
            [9; 20],
            serde_json::json!({
                "name":"Remove","blocks":[{"kind":"update","next":1},{"kind":"delete_file"}]
            }),
            FakerConfig::default(),
        )?;
        let plan = faker.plan_tick(now + Duration::from_secs(1), false);
        let revision = plan.stop.ok_or("expected deletion")?;
        faker.update_config(FakerConfig::default(), None)?;
        assert!(!faker.stats.delete_torrent_file);
        assert_ne!(faker.stats.post_stop_action, PostStopAction::DeleteInstance);
        let handle = RatioFakerHandle::new(faker);
        handle.apply_post_stop_action(revision).await?;
        assert!(!handle.inner.lock().await.stats.stop_condition_met);
        Ok(())
    }

    #[test]
    fn workflow_reapply_preserves_progress() -> std::result::Result<(), Box<dyn std::error::Error>>
    {
        let mut config = workflow_config(
            serde_json::json!({"name":"Stop","blocks":[{"kind":"update","next":1},{"kind":"stop"}]}),
            FakerConfig { completion_percent: 20.0, ..FakerConfig::default() },
        )?;
        let mut faker = RatioFaker::new(torrent([11; 20]), config.clone(), None)?;
        faker.stats.set_completion(faker.torrent.total_size, 65.0);
        let left = faker.stats.left;
        faker.update_config(config.clone(), None)?;
        assert_eq!(faker.stats.left, left);
        config.completion_percent = 100.0;
        faker.update_config(config, None)?;
        assert_eq!(faker.stats.left, 0);
        Ok(())
    }

    #[test]
    fn workflow_overrides_simple_rules_and_stops_on_crossing(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (mut faker, now) = running_faker(
            [11; 20],
            serde_json::json!({
                "name":"Rate until goal",
                "blocks":[
                    {"kind":"update","next":1},
                    {"kind":"condition","metric":"ratio","op":">=","value":2,"next":2,"otherwise":3},
                    {"kind":"stop"},
                    {"kind":"upload","value":1}
                ]
            }),
            FakerConfig {
                stop_at_ratio: Some(0.1),
                initial_uploaded: 1024,
                initial_downloaded: 1024,
                completion_percent: 100.0,
                post_stop_action: PostStopAction::DeleteInstance,
                ..FakerConfig::default()
            },
        )?;
        assert!(!faker.tick(now + Duration::from_millis(500)).stop);
        assert_eq!(faker.stats.uploaded, 1536);
        assert!(faker.tick(now + Duration::from_secs(1)).stop);
        assert_eq!(faker.stats.uploaded, 2048);
        assert_eq!(faker.stats.post_stop_action, PostStopAction::StopSeeding);
        Ok(())
    }

    #[test]
    fn workflow_download_and_upload_override_tick_rates(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (mut faker, now) = running_faker(
            [11; 20],
            serde_json::json!({
                "name": "Rates",
                "blocks": [
                    {"kind": "update", "next": 1},
                    {"kind": "download", "value": 4, "next": 2},
                    {"kind": "upload", "value": 2, "next": 3},
                    {"kind": "condition", "metric": "completion", "op": ">=", "value": 200, "next": 4},
                    {"kind": "stop"}
                ]
            }),
            FakerConfig {
                upload_rate: 50.0,
                download_rate: 100.0,
                completion_percent: 0.0,
                ..FakerConfig::default()
            },
        )?;
        let outcome = faker.tick(now + Duration::from_secs(1));
        assert!(!outcome.stop);
        assert_eq!(faker.stats.current_upload_rate, 2.0);
        assert_eq!(faker.stats.current_download_rate, 4.0);
        assert_eq!(faker.stats.uploaded, 2048);
        assert_eq!(faker.stats.downloaded, 1024);
        assert_eq!(faker.stats.left, 0);
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn workflow_idle_action_preserves_connection_without_transfer(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (mut faker, now) = running_faker(
            [11; 20],
            serde_json::json!({
                "name": "Idle at ratio",
                "blocks": [
                    {"kind": "update", "next": 1},
                    {"kind": "condition", "metric": "ratio", "op": ">=", "value": 2, "next": 2, "otherwise": 3},
                    {"kind": "idle"},
                    {"kind": "upload", "value": 1}
                ]
            }),
            FakerConfig {
                initial_uploaded: 1024,
                initial_downloaded: 1024,
                completion_percent: 100.0,
                ..FakerConfig::default()
            },
        )?;
        let outcome = faker.tick(now + Duration::from_secs(1));
        assert!(outcome.stop);
        assert_eq!(faker.stats.post_stop_action, PostStopAction::Idle);
        assert_eq!(faker.stats.uploaded, 2048);
        faker.apply_post_stop_action().await?;
        assert!(faker.stats.stop_condition_met);
        assert!(faker.stats.is_idling);
        assert_eq!(faker.stats.idling_reason.as_deref(), Some("stop_condition_met"));
        let outcome = faker.tick(now + Duration::from_secs(2));
        assert!(!outcome.stop);
        assert_eq!(faker.stats.uploaded, 2048);
        assert_eq!(faker.stats.current_upload_rate, 0.0);
        assert_eq!(faker.stats.current_download_rate, 0.0);
        assert!(faker.stats.is_idling);
        Ok(())
    }

    #[test]
    fn workflow_cycle_alternates_and_survives_restore(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (mut faker, now) = running_faker(
            [11; 20],
            serde_json::json!({
                "name": "Cycle",
                "blocks": [
                    {"kind": "update", "next": 1},
                    {"kind": "cycle", "seed_min": 2, "seed_max": 2, "pause_min": 1, "pause_max": 1}
                ]
            }),
            FakerConfig { completion_percent: 100.0, ..FakerConfig::default() },
        )?;
        faker.start_time = now;
        for (minutes, paused) in [(60, false), (150, true), (210, false), (330, true)] {
            let outcome = faker.tick(now + Duration::from_secs(minutes * 60));
            assert!(!outcome.stop);
            assert_eq!(faker.stats.is_idling, paused, "at {minutes} minutes");
            assert_eq!(faker.stats.idling_reason.as_deref(), paused.then_some("workflow_cycle"));
        }
        let saved = faker.stats_snapshot();
        let mut restored = RatioFaker::new(torrent([11; 20]), faker.config.clone(), None)?;
        restored.restore_runtime(saved);
        restored.tick(restored.last_update + Duration::from_secs(1));
        assert_eq!(restored.stats.idling_reason.as_deref(), Some("workflow_cycle"));
        Ok(())
    }

    #[test]
    fn workflow_cycle_only_counts_active_time_within_a_tick(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (mut faker, now) = running_faker(
            [11; 20],
            serde_json::json!({
                "name": "Cycle",
                "blocks": [
                    {"kind": "update", "next": 1},
                    {"kind": "upload", "value": 1, "next": 2},
                    {"kind": "cycle", "seed_min": 0.5, "seed_max": 0.5, "pause_min": 0.5, "pause_max": 0.5}
                ]
            }),
            FakerConfig { completion_percent: 100.0, ..FakerConfig::default() },
        )?;
        faker.start_time = now;
        // Seeding covers minutes 0-30, 60-90, 120-150, 180-210 and 240-270.
        for (minutes, active_minutes, paused) in [
            (25, 25, false),
            (45, 30, true),
            (55, 30, true),
            (65, 35, false),
            (120, 60, false),
            (180, 90, false),
            (285, 150, true),
        ] {
            faker.tick(now + Duration::from_secs(minutes * 60));
            assert_eq!(
                faker.stats.session_uploaded,
                active_minutes * 60 * 1024,
                "at {minutes} minutes"
            );
            assert_eq!(faker.stats.is_idling, paused, "at {minutes} minutes");
            assert_eq!(faker.stats.current_upload_rate, if paused { 0.0 } else { 1.0 });
        }
        Ok(())
    }

    #[test]
    fn workflow_conditions_cross_on_uploaded() -> std::result::Result<(), Box<dyn std::error::Error>>
    {
        let gib = 1_073_741_824_u64;
        let (mut faker, now) = running_faker(
            [11; 20],
            serde_json::json!({
                "name": "Uploaded",
                "blocks": [
                    {"kind": "update", "next": 1},
                    {"kind": "condition", "metric": "uploaded", "op": ">=", "value": 2, "next": 2, "otherwise": 3},
                    {"kind": "delete"},
                    {"kind": "upload", "value": 1}
                ]
            }),
            FakerConfig {
                initial_uploaded: 2 * gib - 512,
                initial_downloaded: 1024,
                completion_percent: 100.0,
                ..FakerConfig::default()
            },
        )?;
        let outcome = faker.tick(now + Duration::from_millis(500));
        assert!(outcome.stop);
        assert_eq!(faker.stats.uploaded, 2 * gib);
        assert_eq!(faker.stats.post_stop_action, PostStopAction::DeleteInstance);
        Ok(())
    }

    #[test]
    fn workflow_conditions_cross_on_elapsed_time(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (mut faker, now) = running_faker(
            [12; 20],
            serde_json::json!({
                "name": "Hours",
                "blocks": [
                    {"kind": "update", "next": 1},
                    {"kind": "condition", "metric": "hours", "op": ">=", "value": 2, "next": 2, "otherwise": 3},
                    {"kind": "stop"},
                    {"kind": "upload", "value": 1}
                ]
            }),
            FakerConfig {
                initial_uploaded: 1024,
                initial_downloaded: 1024,
                completion_percent: 100.0,
                ..FakerConfig::default()
            },
        )?;
        faker.start_time = now.checked_sub(Duration::from_secs(7199)).unwrap_or(now);
        let outcome = faker.tick(now + Duration::from_secs(1));
        assert!(outcome.stop);
        assert_eq!(faker.stats.elapsed_time.as_secs(), 7200);
        assert_eq!(faker.stats.uploaded, 2048);
        assert_eq!(faker.stats.post_stop_action, PostStopAction::StopSeeding);
        Ok(())
    }

    #[test]
    fn workflow_delete_file_sets_action_and_flag(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (mut faker, now) = running_faker(
            [24; 20],
            serde_json::json!({
                "name": "Remove file",
                "blocks": [
                    {"kind": "update", "next": 1},
                    {"kind": "condition", "metric": "ratio", "op": ">=", "value": 2, "next": 2},
                    {"kind": "delete_file"}
                ]
            }),
            FakerConfig {
                initial_uploaded: 1024,
                initial_downloaded: 1024,
                completion_percent: 100.0,
                ..FakerConfig::default()
            },
        )?;
        let outcome = faker.tick(now + Duration::from_millis(500));
        assert!(outcome.stop);
        assert!(faker.stats.delete_torrent_file);
        assert_eq!(faker.stats.post_stop_action, PostStopAction::DeleteInstance);
        Ok(())
    }

    #[test]
    fn workflow_change_clears_pending_file_delete(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let config = workflow_config(
            serde_json::json!({
                "name": "Remove file",
                "blocks": [{"kind": "update", "next": 1}, {"kind": "delete_file"}]
            }),
            FakerConfig::default(),
        )?;
        let mut faker = RatioFaker::new(torrent([25u8; 20]), config.clone(), None)?;
        faker.stats.state = FakerState::Running;
        faker.tick(faker.last_update);
        assert!(faker.stats.delete_torrent_file);
        let next = workflow_config(
            serde_json::json!({
                "name": "Idle",
                "blocks": [{"kind": "update", "next": 1}, {"kind": "idle"}]
            }),
            config,
        )?;
        faker.update_config(next, None)?;
        assert!(!faker.stats.delete_torrent_file);
        Ok(())
    }

    #[test]
    fn tracker_error_message_marks_missing_torrents_as_invalid() {
        let message = RatioFaker::tracker_error_message(&TrackerError::TrackerFailure(
            "Torrent not registered here".to_string(),
        ));

        assert_eq!(message, "Torrent not found on tracker");
    }

    #[test]
    fn tracker_invalid_stops_faker_and_clears_runtime_rates() {
        let torrent = torrent([12u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.stats.state = FakerState::Running;
        faker.stats.is_idling = true;
        faker.stats.idling_reason = Some("no_leechers".to_string());
        faker.stats.current_upload_rate = 123.0;
        faker.stats.current_download_rate = 45.0;
        faker.stats.last_announce = Some(Instant::now());
        faker.stats.next_announce = Some(Instant::now() + Duration::from_mins(1));

        faker.apply_tracker_error(&FakerError::TrackerError(TrackerError::InvalidResponse(
            "Torrent deleted".to_string(),
        )));

        assert!(matches!(faker.stats.state, FakerState::Stopped));
        assert_eq!(faker.stats.tracker_error.as_deref(), Some("Torrent not found on tracker"));
        assert!(!faker.stats.is_idling);
        assert!(faker.stats.idling_reason.is_none());
        assert_eq!(faker.stats.current_upload_rate, 0.0);
        assert_eq!(faker.stats.current_download_rate, 0.0);
        assert!(faker.stats.last_announce.is_none());
        assert!(faker.stats.next_announce.is_none());
    }

    #[test]
    fn tracker_unreachable_stops_faker_and_sets_warning_message() {
        let torrent = torrent([13u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.stats.state = FakerState::Running;
        faker.stats.current_upload_rate = 123.0;
        faker.stats.current_download_rate = 45.0;
        faker.stats.next_announce = Some(Instant::now() + Duration::from_mins(1));

        faker.apply_tracker_error(&FakerError::TrackerError(TrackerError::HttpError(
            "connection refused".to_string(),
        )));

        assert!(matches!(faker.stats.state, FakerState::Stopped));
        assert_eq!(faker.stats.tracker_error.as_deref(), Some("Tracker unavailable"));
        assert_eq!(faker.stats.tracker_retry_attempt, 1);
        assert!(faker.stats.tracker_retry_at_ms.is_some());
        assert_eq!(faker.stats.current_upload_rate, 0.0);
        assert_eq!(faker.stats.current_download_rate, 0.0);
        assert!(faker.stats.next_announce.is_none());
    }

    #[test]
    fn tracker_missing_does_not_arm_retry() {
        let torrent = torrent([17u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.apply_tracker_error(&FakerError::TrackerError(TrackerError::TrackerFailure(
            "Torrent deleted".to_string(),
        )));

        assert_eq!(faker.stats.tracker_error.as_deref(), Some("Torrent not found on tracker"));
        assert_eq!(faker.stats.tracker_retry_attempt, 0);
        assert!(faker.stats.tracker_retry_at_ms.is_none());
        assert!(!faker.can_retry_tracker());
    }

    #[test]
    fn restore_runtime_seeds_retry_for_tracker_unavailable() {
        let torrent = torrent([18u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        let mut stats = faker.stats_snapshot();
        stats.state = FakerState::Stopped;
        stats.tracker_error = Some("Tracker unavailable".to_string());
        stats.tracker_retry_attempt = 0;
        stats.tracker_retry_at_ms = None;

        faker.restore_runtime(stats);

        assert_eq!(faker.stats.tracker_error.as_deref(), Some("Tracker unavailable"));
        assert_eq!(faker.stats.tracker_retry_attempt, 1);
        assert!(faker.stats.tracker_retry_at_ms.is_some());
        assert!(faker.can_retry_tracker());
    }

    #[test]
    fn successful_start_clears_tracker_retry_state() {
        let torrent = torrent([19u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.apply_tracker_error(&FakerError::TrackerError(TrackerError::HttpError(
            "connection refused".to_string(),
        )));
        assert_eq!(faker.stats.tracker_retry_attempt, 1);

        assert!(faker.begin_recovery().is_ok());
        faker.apply_start_result(Ok(AnnounceResponse {
            interval: 1800,
            min_interval: None,
            tracker_id: None,
            complete: 12,
            incomplete: 4,
            warning: None,
        }));

        assert!(matches!(faker.stats.state, FakerState::Running));
        assert!(faker.stats.tracker_error.is_none());
        assert_eq!(faker.stats.tracker_retry_attempt, 0);
        assert!(faker.stats.tracker_retry_at_ms.is_none());
    }

    #[test]
    fn tracker_retry_backoff_caps_at_max_interval() {
        let torrent = torrent([20u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        for _ in 0..6 {
            faker.apply_tracker_error(&FakerError::TrackerError(TrackerError::HttpError(
                "connection refused".to_string(),
            )));
        }

        assert_eq!(faker.stats.tracker_retry_attempt, 6);
        let retry_at = faker.stats.tracker_retry_at_ms.unwrap_or_default();
        let now = RatioFaker::current_timestamp_millis();
        let delay_ms = retry_at.saturating_sub(now);
        assert!(delay_ms <= 300_000);
        assert!(delay_ms > 0);
    }

    #[test]
    fn tracker_recovery_failures_increase_backoff_attempts() {
        let torrent = torrent([21u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.apply_tracker_error(&FakerError::TrackerError(TrackerError::HttpError(
            "connection refused".to_string(),
        )));
        assert_eq!(faker.stats.tracker_retry_attempt, 1);

        assert!(faker.begin_recovery().is_ok());
        faker.apply_start_result(Err(FakerError::TrackerError(TrackerError::HttpError(
            "still refused".to_string(),
        ))));
        assert_eq!(faker.stats.tracker_retry_attempt, 2);

        assert!(faker.begin_recovery().is_ok());
        faker.apply_start_result(Err(FakerError::TrackerError(TrackerError::HttpError(
            "still refused".to_string(),
        ))));
        assert_eq!(faker.stats.tracker_retry_attempt, 3);
    }

    #[test]
    fn start_failure_keeps_faker_stopped_for_tracker_issues() {
        let torrent = torrent([14u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.begin_start();
        faker.apply_start_result(Err(FakerError::TrackerError(TrackerError::HttpError(
            "connection refused".to_string(),
        ))));

        assert!(matches!(faker.stats.state, FakerState::Stopped));
        assert_eq!(faker.stats.tracker_error.as_deref(), Some("Tracker unavailable"));
        assert!(faker.stats.next_announce.is_none());
    }

    #[test]
    fn pause_clears_current_rates() {
        let torrent = torrent([15u8; 20]);

        let faker = RatioFaker::new(torrent, FakerConfig::default(), None);
        assert!(faker.is_ok());
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));

        faker.stats.state = FakerState::Running;
        faker.stats.current_upload_rate = 42.0;
        faker.stats.current_download_rate = 24.0;

        let paused = faker.pause();
        assert!(paused.is_ok());

        assert!(matches!(faker.stats.state, FakerState::Paused));
        assert_eq!(faker.stats.current_upload_rate, 0.0);
        assert_eq!(faker.stats.current_download_rate, 0.0);
    }

    #[test]
    fn stopping_clears_rates_and_prevents_late_ticks_from_restoring_idle() -> Result<()> {
        let torrent = torrent([16u8; 20]);

        let config = FakerConfig { idle_when_no_leechers: true, ..FakerConfig::default() };
        let mut faker = RatioFaker::new(torrent, config, None)?;
        faker.stats.state = FakerState::Running;
        faker.stats.announce_count = 1;
        faker.tick(Instant::now());
        assert!(faker.stats.is_idling);
        assert!(faker.begin_stop().is_some());
        faker.tick(Instant::now());
        assert!(matches!(faker.stats.state, FakerState::Stopping));
        assert!(!faker.stats.is_idling);
        assert!(faker.stats.idling_reason.is_none());
        faker.stats.current_upload_rate = 42.0;
        faker.stats.current_download_rate = 24.0;

        faker.apply_stop_result(Err(FakerError::TrackerError(TrackerError::HttpError(
            "connection refused".to_string(),
        ))));

        assert!(matches!(faker.stats.state, FakerState::Stopped));
        assert_eq!(faker.stats.current_upload_rate, 0.0);
        assert_eq!(faker.stats.current_download_rate, 0.0);
        faker.tick(Instant::now());
        assert!(!faker.stats.is_idling);
        Ok(())
    }

    #[test]
    fn faker_state_and_source_labels_match_summary_contract() {
        assert_eq!(faker_state_label(FakerState::Idle, false), "idle");
        assert_eq!(faker_state_label(FakerState::Starting, false), "starting");
        assert_eq!(faker_state_label(FakerState::Running, false), "running");
        assert_eq!(faker_state_label(FakerState::Stopping, false), "stopping");
        assert_eq!(faker_state_label(FakerState::Paused, false), "paused");
        assert_eq!(faker_state_label(FakerState::Stopped, false), "stopped");
        assert_eq!(faker_state_label(FakerState::Running, true), "idle");
        assert_eq!(faker_state_label(FakerState::Paused, true), "paused");
        assert_eq!(FakerState::Running.label(), "running");
        assert_eq!(source_label(false), "manual");
        assert_eq!(source_label(true), "watch_folder");
    }

    #[test]
    fn tracker_retry_predicate_matches_scheduler_contract() {
        assert!(tracker_error_is_retryable(TRACKER_UNAVAILABLE));
        assert!(!tracker_error_is_retryable(TRACKER_NOT_FOUND));
        assert!(should_retry_tracker(FakerState::Stopped, Some(TRACKER_UNAVAILABLE)));
        assert!(!should_retry_tracker(FakerState::Running, Some(TRACKER_UNAVAILABLE)));
        assert!(!should_retry_tracker(FakerState::Stopped, Some(TRACKER_NOT_FOUND)));
        assert!(!should_retry_tracker(FakerState::Stopped, None));
    }

    #[test]
    fn stats_helpers_compare_and_apply_runtime_changes() {
        let before = RatioFaker::stats_from_config(&FakerConfig::default());
        let mut after = before.clone();
        assert!(!stats_dirty(&before, &after));

        after.tracker_retry_attempt = 2;
        assert!(stats_dirty(&before, &after));

        let mut config = FakerConfig { completion_percent: 25.0, ..FakerConfig::default() };
        let stats = FakerStats::from_config_for_torrent(&config, 4096);
        assert_eq!(stats.left, 3072);
        assert_eq!(stats.torrent_completion, 25.0);

        apply_runtime_stats(&mut config, &stats);
        assert_eq!(config.completion_percent, 25.0);
    }

    #[test]
    fn completed_torrent_starts_fully_downloaded() -> Result<()> {
        let config = FakerConfig { completion_percent: 100.0, ..FakerConfig::default() };
        let faker = RatioFaker::new(torrent([22u8; 20]), config, None)?;
        assert_eq!(faker.stats.left, 0);
        assert_eq!(faker.stats.torrent_completion, 100.0);

        let empty = FakerStats::from_config_for_torrent(&FakerConfig::default(), 0);
        assert_eq!(empty.left, 0);
        assert_eq!(empty.torrent_completion, 100.0);
        Ok(())
    }

    #[test]
    fn plan_tick_only_schedules_periodic_announce_when_requested() -> Result<()> {
        let now = Instant::now();
        let mut faker = RatioFaker::new(torrent([23u8; 20]), FakerConfig::default(), None)?;
        faker.stats.state = FakerState::Running;
        faker.stats.next_announce = Some(now.checked_sub(Duration::from_secs(1)).unwrap_or(now));
        faker.last_update = now;

        let stats_only = faker.plan_tick(now, false);
        assert!(stats_only.announce.is_none());

        let full = faker.plan_tick(now, true);
        assert!(full.announce.is_some());
        Ok(())
    }

    #[test]
    fn completion_result_records_peer_counts_and_ignores_errors() -> Result<()> {
        let mut faker = RatioFaker::new(torrent([24u8; 20]), FakerConfig::default(), None)?;
        faker.apply_completion_result(Ok(AnnounceResponse {
            interval: 1800,
            min_interval: None,
            tracker_id: None,
            complete: 11,
            incomplete: 3,
            warning: None,
        }));
        assert_eq!(faker.stats.seeders, 11);
        assert_eq!(faker.stats.leechers, 3);
        assert_eq!(faker.stats.announce_count, 1);

        faker.apply_completion_result(Err(FakerError::InvalidState("test".to_string())));
        assert_eq!(faker.stats.seeders, 11);
        assert_eq!(faker.stats.leechers, 3);
        assert_eq!(faker.stats.announce_count, 1);
        Ok(())
    }

    #[test]
    fn workflow_deletes_only_after_a_matching_delete_action() {
        let mut stats = RatioFaker::stats_from_config(&FakerConfig::default());
        stats.post_stop_action = PostStopAction::DeleteInstance;
        assert!(!should_delete_instance(&stats));
        stats.stop_condition_met = true;
        assert!(should_delete_instance(&stats));
        stats.post_stop_action = PostStopAction::StopSeeding;
        assert!(!should_delete_instance(&stats));
    }

    fn announce_response(interval: i64) -> AnnounceResponse {
        AnnounceResponse {
            interval,
            min_interval: None,
            tracker_id: None,
            complete: 5,
            incomplete: 3,
            warning: None,
        }
    }

    #[test]
    fn invalid_announce_intervals_do_not_panic() -> Result<()> {
        for (interval, expected) in [
            (-1, DEFAULT_ANNOUNCE_INTERVAL),
            (0, DEFAULT_ANNOUNCE_INTERVAL),
            (i64::MIN, DEFAULT_ANNOUNCE_INTERVAL),
            (i64::MAX, MAX_ANNOUNCE_INTERVAL),
            (900, Duration::from_mins(15)),
        ] {
            let mut faker = RatioFaker::new(torrent([25u8; 20]), FakerConfig::default(), None)?;
            faker.begin_start();
            faker.apply_start_result(Ok(announce_response(interval)));

            assert_eq!(faker.stats.state, FakerState::Running);
            assert_eq!(faker.announce_interval, expected, "interval {interval}");
            assert!(faker.stats.next_announce.is_some());
        }
        Ok(())
    }

    #[test]
    fn failed_scrape_keeps_the_torrent_running() -> Result<()> {
        for error in [
            TrackerError::HttpError("HTTP status: 404 Not Found".to_string()),
            TrackerError::InvalidResponse("Torrent not found in scrape response".to_string()),
        ] {
            let mut faker = RatioFaker::new(torrent([26u8; 20]), FakerConfig::default(), None)?;
            faker.begin_start();
            faker.apply_start_result(Ok(announce_response(1800)));
            faker.apply_scrape_result(&Err(error.into()), Instant::now());

            assert_eq!(faker.stats.state, FakerState::Running);
            assert!(faker.stats.tracker_error.is_none());
            assert!(faker.stats.next_announce.is_some());
            assert!(!faker.scrape_supported);
        }
        Ok(())
    }

    #[test]
    fn successful_scrape_does_not_cancel_a_pending_announce_retry() -> Result<()> {
        let mut faker = RatioFaker::new(torrent([27u8; 20]), FakerConfig::default(), None)?;
        faker.mark_tracker_invalid(TRACKER_UNAVAILABLE);
        let scrape = crate::protocol::tracker::ScrapeResponse {
            complete: 8,
            incomplete: 2,
            downloaded: 1,
            name: None,
        };
        faker.apply_scrape_result(&Ok(scrape), Instant::now());

        assert_eq!(faker.stats.seeders, 8);
        assert!(faker.can_retry_tracker());
        assert!(faker.stats.tracker_retry_at_ms.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn tracker_recovery_announces_and_returns_to_running(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let announce = format!("http://{}/announce", listener.local_addr()?);
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await?;
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await?;
            let body = "d8:completei5e10:incompletei3e8:intervali1800ee";
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(format!("{head}{body}").as_bytes()).await
        });

        let torrent = torrent_with_announce([28u8; 20], announce);
        let client = reqwest::Client::builder().no_proxy().build()?;
        let mut faker = RatioFaker::new(torrent, FakerConfig::default(), Some(client))?;
        faker.mark_tracker_invalid(TRACKER_UNAVAILABLE);

        let stats = faker.recover_tracker().await?;
        server.await??;

        assert_eq!(stats.state, FakerState::Running);
        assert_eq!(stats.announce_count, 1);
        assert_eq!(stats.seeders, 5);
        assert!(stats.tracker_error.is_none());
        assert!(faker.stats.next_announce.is_some());
        Ok(())
    }

    #[test]
    fn pause_and_resume_only_apply_to_active_torrents() -> Result<()> {
        let mut faker = RatioFaker::new(torrent([29u8; 20]), FakerConfig::default(), None)?;
        faker.pause()?;
        assert_eq!(faker.stats.state, FakerState::Stopped);
        faker.resume()?;
        assert_eq!(faker.stats.state, FakerState::Stopped);

        faker.stats.state = FakerState::Running;
        faker.pause()?;
        assert_eq!(faker.stats.state, FakerState::Paused);
        faker.resume()?;
        assert_eq!(faker.stats.state, FakerState::Running);
        Ok(())
    }

    #[test]
    fn pausing_during_the_first_announce_is_kept() -> Result<()> {
        let mut faker = RatioFaker::new(torrent([30u8; 20]), FakerConfig::default(), None)?;
        faker.begin_start();
        faker.pause()?;
        faker.apply_start_result(Ok(announce_response(1800)));
        assert_eq!(faker.stats.state, FakerState::Paused);
        Ok(())
    }

    #[test]
    fn failed_announce_keeps_a_pause_or_stop_requested_meanwhile() -> Result<()> {
        let failure = || {
            Err(FakerError::TrackerError(TrackerError::HttpError("connection refused".to_string())))
        };

        for state in [FakerState::Paused, FakerState::Stopping, FakerState::Stopped] {
            let mut faker = RatioFaker::new(torrent([32u8; 20]), FakerConfig::default(), None)?;
            faker.stats.state = state;
            faker.apply_start_result(failure());
            faker.apply_periodic_announce_result(failure());

            assert_eq!(faker.stats.state, state);
            assert!(faker.stats.tracker_error.is_none(), "{state:?}");
            assert!(faker.stats.tracker_retry_at_ms.is_none(), "{state:?}");
            // A paused torrent announces again once resumed.
            assert_eq!(faker.stats.next_announce.is_some(), state == FakerState::Paused);
        }
        Ok(())
    }

    #[test]
    fn transfer_progress_counts_earlier_sessions_like_the_stop_rules() -> Result<()> {
        let config = FakerConfig {
            stop_at_uploaded: Some(1000 * 1024),
            stop_at_downloaded: Some(1000 * 1024),
            ..FakerConfig::default()
        };
        let mut faker = RatioFaker::new(torrent([31u8; 20]), config.clone(), None)?;
        faker.stats.uploaded = 950 * 1024;
        faker.stats.session_uploaded = 50 * 1024;
        faker.stats.downloaded = 750 * 1024;
        faker.stats.session_downloaded = 50 * 1024;
        faker.stats.average_upload_rate = 10.0;
        RatioFaker::update_progress_and_eta_with_size(&mut faker.stats, &config, 1024);

        assert!((faker.stats.upload_progress - 95.0).abs() < 1e-9);
        assert!((faker.stats.download_progress - 75.0).abs() < 1e-9);
        assert_eq!(faker.stats.eta_uploaded, Some(Duration::from_secs(5)));
        Ok(())
    }
}
