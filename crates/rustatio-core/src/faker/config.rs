use crate::torrent::ClientType;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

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
