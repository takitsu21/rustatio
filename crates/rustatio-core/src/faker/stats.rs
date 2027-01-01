use super::config::{FakerConfig, PostStopAction};
use instant::Instant;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Error message used when a tracker cannot be reached and may be retried.
pub const TRACKER_UNAVAILABLE: &str = "Tracker unavailable";

/// Error message used when the proxy cannot be used and may be retried.
pub const PROXY_UNAVAILABLE: &str = "Proxy unavailable";

/// Error message used when the proxy refuses the username and password. Retried, since the
/// settings can be corrected at any time.
pub const PROXY_LOGIN_REFUSED: &str = "Proxy login refused";

/// Error message used when a request through a proxy times out, as either side may have stalled.
pub const PROXIED_TIMEOUT: &str = "Proxy or tracker timed out";

/// Error message used when the tracker permanently rejects the torrent.
pub const TRACKER_NOT_FOUND: &str = "Torrent not found on tracker";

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
    if is_watch_folder { "watch_folder" } else { "manual" }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FakerStats {
    // === CUMULATIVE STATS (lifetime totals for display) ===
    pub uploaded: u64,   // Total uploaded across all sessions
    pub downloaded: u64, // Total downloaded across all sessions
    pub ratio: f64,      // Cumulative ratio: uploaded / torrent_size

    /// Time seeded with the full torrent, across all sessions.
    #[serde(default)]
    pub total_seed_time: Duration,

    // === TORRENT STATE ===
    pub left: u64,               // Bytes left to download for THIS torrent
    pub torrent_completion: f64, // 0-100% of torrent downloaded
    pub seeders: i64,            // Seeders from tracker
    pub leechers: i64,           // Leechers from tracker
    /// Whether the tracker sent each count since the start or restore. Until
    /// then, `seeders` and `leechers` say nothing about the swarm.
    #[serde(skip)]
    pub seeders_known: bool,
    #[serde(skip)]
    pub leechers_known: bool,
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
            total_seed_time: Duration::ZERO,
            left: 0,
            torrent_completion: config.completion_percent.clamp(0.0, 100.0),
            seeders: 0,
            leechers: 0,
            seeders_known: false,
            leechers_known: false,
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

    pub(super) fn set_completion(&mut self, total_size: u64, percent: f64) {
        let completion = percent.clamp(0.0, 100.0) / 100.0;
        let downloaded = (total_size as f64 * completion) as u64;
        let left = total_size.saturating_sub(downloaded);
        self.left = left;
        self.torrent_completion = completion_from_left(total_size, left);
    }
}

pub(super) fn completion_from_left(total_size: u64, left: u64) -> f64 {
    if total_size > 0 {
        (total_size.saturating_sub(left) as f64 / total_size as f64) * 100.0
    } else {
        100.0
    }
}

/// True when a tracker failure message is retryable.
pub fn tracker_error_is_retryable(message: &str) -> bool {
    matches!(
        message,
        TRACKER_UNAVAILABLE | PROXY_UNAVAILABLE | PROXY_LOGIN_REFUSED | PROXIED_TIMEOUT
    )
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
