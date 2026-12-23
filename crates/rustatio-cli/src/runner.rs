use crate::cli::ClientArg;
use crate::json;
use crate::session::{RunOptions, Session, SessionInit};
use anyhow::{Context, Result};
use chrono::Utc;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::time::{interval, Duration};

/// Configuration for the runner
pub struct RunnerConfig {
    pub torrent_path: std::path::PathBuf,
    pub client: ClientArg,
    pub client_version: Option<String>,
    pub upload_rate: f64,
    pub download_rate: f64,
    pub port: u16,
    pub completion: f64,
    pub initial_uploaded: u64,
    pub initial_downloaded: u64,
    pub stop_ratio: Option<f64>,
    pub stop_uploaded: Option<f64>,
    pub options: RunOptions,
    pub stats_interval: u64,
    pub save_session: bool,
    pub info_hash: String,
    pub torrent_name: String,
    pub torrent_size: u64,
}

impl Default for RunnerConfig {
    fn default() -> Self {
        Self {
            torrent_path: std::path::PathBuf::new(),
            client: ClientArg::Qbittorrent,
            client_version: None,
            upload_rate: 50.0,
            download_rate: 100.0,
            port: 6881,
            completion: 0.0,
            initial_uploaded: 0,
            initial_downloaded: 0,
            stop_ratio: None,
            stop_uploaded: None,
            options: RunOptions::default(),
            stats_interval: 1,
            save_session: true,
            info_hash: String::new(),
            torrent_name: String::new(),
            torrent_size: 0,
        }
    }
}

impl RunnerConfig {
    /// Persist the current run as a resumable session.
    pub fn save_progress(&self, stats: &rustatio_core::faker::FakerStats) -> Result<()> {
        self.to_session(stats).save_session()
    }

    fn to_session(&self, stats: &rustatio_core::faker::FakerStats) -> Session {
        let client_type: rustatio_core::torrent::ClientType = self.client.into();
        let mut session = Session::new(SessionInit {
            info_hash: self.info_hash.clone(),
            torrent_name: self.torrent_name.clone(),
            torrent_path: self.torrent_path.to_string_lossy().into_owned(),
            torrent_size: self.torrent_size,
            client: format!("{client_type:?}"),
            client_version: self.client_version.clone(),
        });
        session.upload_rate = self.upload_rate;
        session.download_rate = self.download_rate;
        session.port = self.port;
        session.completion_percent = stats.torrent_completion;
        session.stop_at_ratio = self.stop_ratio;
        session.stop_at_uploaded_gb = self.stop_uploaded;
        session.options = self.options.clone();
        session.update(stats.uploaded, stats.downloaded, stats.elapsed_time.as_secs());
        session
    }
}

/// Internal command for controlling the runner
#[derive(Debug)]
pub enum RunnerCommand {
    Pause,
    Resume,
    Stop,
    Scrape,
    Stats,
    Shutdown,
}

/// Create a faker from config and a loaded torrent.
pub fn create_faker(
    torrent: Arc<rustatio_core::torrent::TorrentInfo>,
    config: &RunnerConfig,
) -> Result<rustatio_core::faker::RatioFaker> {
    rustatio_core::faker::RatioFaker::new(torrent, create_faker_config(config), None)
        .map_err(|e| anyhow::anyhow!("Failed to create faker: {e}"))
}

/// Run the faker in JSON mode
pub async fn run_json_mode(
    config: RunnerConfig,
    torrent: rustatio_core::torrent::TorrentInfo,
) -> Result<()> {
    // Emit init event
    json::OutputEvent::init().emit();

    json::OutputEvent::TorrentLoaded((&torrent).into()).emit();

    // Get client info for started event
    let client_type: rustatio_core::torrent::ClientType = config.client.into();
    let client_config =
        rustatio_core::torrent::ClientConfig::get(client_type, config.client_version.clone());

    // Create faker
    let mut faker = create_faker(Arc::new(torrent), &config)?;

    // Start faker
    faker.start().await.map_err(|e| anyhow::anyhow!("Failed to start faker: {e}"))?;

    // Emit started event
    json::OutputEvent::Started(json::StartedEvent {
        peer_id: client_config.generate_peer_id(),
        client: format!("{client_type:?}"),
        client_version: client_config.version.clone(),
        port: config.port,
        timestamp: Utc::now(),
    })
    .emit();

    // Emit initial announce event. FakerStats does not expose the tracker
    // response interval, so this reports the client default of 1800 seconds.
    let stats = faker.get_stats();
    json::OutputEvent::Announce(json::AnnounceEvent {
        announce_type: json::AnnounceType::Started,
        seeders: stats.seeders,
        leechers: stats.leechers,
        interval: 1800,
        timestamp: Utc::now(),
    })
    .emit();

    // Setup channels
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<RunnerCommand>(32);

    // Setup shutdown flag
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_clone = Arc::clone(&shutdown);

    // Setup Ctrl+C handler
    let cmd_tx_ctrlc = cmd_tx.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            shutdown_clone.store(true, Ordering::SeqCst);
            let _ = cmd_tx_ctrlc.send(RunnerCommand::Shutdown).await;
        }
    });

    // Setup stdin reader for commands
    let cmd_tx_stdin = cmd_tx.clone();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let reader = BufReader::new(stdin.lock());

        for line in reader.lines().map_while(Result::ok) {
            if let Ok(cmd) = json::InputCommand::parse(&line) {
                let runner_cmd = match cmd {
                    json::InputCommand::Pause => RunnerCommand::Pause,
                    json::InputCommand::Resume => RunnerCommand::Resume,
                    json::InputCommand::Stop => RunnerCommand::Stop,
                    json::InputCommand::Scrape => RunnerCommand::Scrape,
                    json::InputCommand::Stats => RunnerCommand::Stats,
                };
                if cmd_tx_stdin.blocking_send(runner_cmd).is_err() {
                    break;
                }
            }
        }
    });

    // Main loop
    let mut stats_ticker = interval(Duration::from_secs(config.stats_interval));
    let mut stop_reason = crate::json::StopReason::UserInterrupt;

    loop {
        tokio::select! {
            _ = stats_ticker.tick() => {
                if shutdown.load(Ordering::SeqCst) {
                    break;
                }

                // Update stats
                if let Err(e) = faker.update().await {
                    json::OutputEvent::error(format!("Update error: {e}")).emit();
                }

                let stats = faker.get_stats();

                // Check if stopped by stop condition
                if matches!(stats.state, rustatio_core::faker::FakerState::Stopped) {
                    stop_reason = determine_stop_reason(&config, &stats);
                    break;
                }

                // Emit stats event
                json::OutputEvent::Stats(json::StatsEvent::from(&stats)).emit();
            }

            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    RunnerCommand::Pause => {
                        if let Err(e) = faker.pause() {
                            json::OutputEvent::error(format!("Pause error: {e}")).emit();
                        } else {
                            json::OutputEvent::paused().emit();
                        }
                    }
                    RunnerCommand::Resume => {
                        if let Err(e) = faker.resume() {
                            json::OutputEvent::error(format!("Resume error: {e}")).emit();
                        } else {
                            json::OutputEvent::resumed().emit();
                        }
                    }
                    RunnerCommand::Stop => {
                        stop_reason = crate::json::StopReason::UserCommand;
                        break;
                    }
                    RunnerCommand::Scrape => {
                        match faker.scrape().await {
                            Ok(response) => {
                                json::OutputEvent::Scrape(json::ScrapeEvent {
                                    seeders: response.complete,
                                    leechers: response.incomplete,
                                    downloaded: response.downloaded,
                                    timestamp: Utc::now(),
                                }).emit();
                            }
                            Err(e) => {
                                json::OutputEvent::error(format!("Scrape error: {e}")).emit();
                            }
                        }
                    }
                    RunnerCommand::Stats => {
                        let stats = faker.get_stats();
                        json::OutputEvent::Stats(json::StatsEvent::from(&stats)).emit();
                    }
                    RunnerCommand::Shutdown => {
                        stop_reason = crate::json::StopReason::UserInterrupt;
                        break;
                    }
                }
            }
        }
    }

    // Stop faker gracefully
    let final_stats = faker.get_stats();

    if let Err(e) = faker.stop().await {
        json::OutputEvent::error(format!("Stop error: {e}")).emit();
    }

    // Save session if enabled
    if config.save_session {
        if let Err(e) = config.save_progress(&final_stats) {
            json::OutputEvent::error(format!("Failed to save session: {e}")).emit();
        }
    }

    // Emit stopped event
    json::OutputEvent::Stopped(json::StoppedEvent {
        reason: stop_reason,
        final_uploaded: final_stats.uploaded,
        final_downloaded: final_stats.downloaded,
        final_ratio: final_stats.ratio,
        session_uploaded: final_stats.session_uploaded,
        session_ratio: final_stats.session_ratio,
        elapsed_secs: final_stats.elapsed_time.as_secs(),
        timestamp: Utc::now(),
    })
    .emit();

    Ok(())
}

/// Load torrent file from path
pub fn load_torrent(path: &Path) -> Result<rustatio_core::torrent::TorrentInfo> {
    rustatio_core::torrent::TorrentInfo::from_file_summary(path)
        .context("Failed to parse torrent file")
}

fn gigabytes_to_bytes(gigabytes: f64) -> u64 {
    (gigabytes * 1024.0 * 1024.0 * 1024.0) as u64
}

fn hours_to_seconds(hours: f64) -> u64 {
    (hours * 3600.0) as u64
}

/// Create `FakerConfig` from `RunnerConfig`
pub fn create_faker_config(config: &RunnerConfig) -> rustatio_core::faker::FakerConfig {
    rustatio_core::faker::FakerConfig {
        upload_rate: config.upload_rate,
        download_rate: config.download_rate,
        port: config.port,
        vpn_port_sync: false,
        client_type: config.client.into(),
        client_version: config.client_version.clone(),
        initial_uploaded: config.initial_uploaded,
        initial_downloaded: config.initial_downloaded,
        completion_percent: config.completion,
        num_want: 50,
        randomize_rates: !config.options.no_randomize,
        random_range_percent: config.options.random_range,
        randomize_ratio: config.options.randomize_ratio,
        random_ratio_range_percent: config.options.random_ratio_range,
        stop_at_ratio: config.stop_ratio,
        workflow: None,
        effective_stop_at_ratio: None,
        stop_at_uploaded: config.stop_uploaded.map(gigabytes_to_bytes),
        stop_at_downloaded: config.options.stop_downloaded.map(gigabytes_to_bytes),
        stop_at_seed_time: config.options.stop_time.map(hours_to_seconds),
        idle_when_no_leechers: config.options.idle_when_no_leechers,
        idle_when_no_seeders: config.options.idle_when_no_seeders,
        scrape_interval: 60,
        update_interval_seconds: 5,
        post_stop_action: config.options.post_stop_action.into(),
        progressive_rates: config.options.progressive,
        target_upload_rate: config.options.target_upload,
        target_download_rate: config.options.target_download,
        progressive_duration: hours_to_seconds(config.options.progressive_duration),
    }
}

/// Determine why the faker stopped based on config and final stats.
fn determine_stop_reason(
    config: &RunnerConfig,
    stats: &rustatio_core::faker::FakerStats,
) -> crate::json::StopReason {
    if let Some(target_ratio) = stats.effective_stop_at_ratio.or(config.stop_ratio) {
        if stats.ratio >= target_ratio - 0.001 {
            return crate::json::StopReason::TargetRatio;
        }
    }

    if let Some(target_gb) = config.stop_uploaded {
        if stats.uploaded >= gigabytes_to_bytes(target_gb) {
            return crate::json::StopReason::TargetUploaded;
        }
    }

    if let Some(target_gb) = config.options.stop_downloaded {
        if stats.downloaded >= gigabytes_to_bytes(target_gb) {
            return crate::json::StopReason::TargetDownloaded;
        }
    }

    if let Some(target_hours) = config.options.stop_time {
        if stats.elapsed_time.as_secs() >= hours_to_seconds(target_hours) {
            return crate::json::StopReason::TargetSeedTime;
        }
    }

    if stats.tracker_error.is_some() {
        return crate::json::StopReason::Error;
    }

    crate::json::StopReason::UserInterrupt
}

#[cfg(test)]
mod tests {
    use super::{determine_stop_reason, gigabytes_to_bytes, RunnerConfig};
    use crate::cli::PostStopActionArg;
    use crate::session::{RunOptions, Session};
    use rustatio_core::faker::{FakerConfig, FakerStats, RatioFaker};
    use std::time::Duration;

    fn stats() -> FakerStats {
        RatioFaker::stats_from_config(&FakerConfig::default())
    }

    #[test]
    fn default_config_matches_cli_defaults() {
        let config = RunnerConfig::default();

        assert!((config.upload_rate - 50.0).abs() < f64::EPSILON);
        assert!((config.download_rate - 100.0).abs() < f64::EPSILON);
        assert_eq!(config.port, 6881);
        assert!((config.options.random_range - 20.0).abs() < f64::EPSILON);
        assert!((config.options.random_ratio_range - 10.0).abs() < f64::EPSILON);
        assert!((config.options.progressive_duration - 1.0).abs() < f64::EPSILON);
        assert_eq!(config.stats_interval, 1);
        assert!(config.save_session);
    }

    #[test]
    fn ratio_target_uses_cumulative_stats() {
        let config = RunnerConfig { stop_ratio: Some(2.0), ..RunnerConfig::default() };
        let mut stats = stats();
        stats.ratio = 1.0;
        stats.session_ratio = 5.0;

        assert!(matches!(
            determine_stop_reason(&config, &stats),
            crate::json::StopReason::UserInterrupt
        ));

        stats.ratio = 2.0;
        assert!(matches!(
            determine_stop_reason(&config, &stats),
            crate::json::StopReason::TargetRatio
        ));
    }

    #[test]
    fn upload_target_uses_cumulative_bytes() {
        let config = RunnerConfig { stop_uploaded: Some(2.0), ..RunnerConfig::default() };
        let target = gigabytes_to_bytes(2.0);
        let mut stats = stats();
        stats.uploaded = target - 1;
        stats.session_uploaded = target * 2;

        assert!(matches!(
            determine_stop_reason(&config, &stats),
            crate::json::StopReason::UserInterrupt
        ));

        stats.uploaded = target;
        assert!(matches!(
            determine_stop_reason(&config, &stats),
            crate::json::StopReason::TargetUploaded
        ));
    }

    #[test]
    fn download_target_uses_cumulative_bytes() {
        let config = RunnerConfig {
            options: RunOptions { stop_downloaded: Some(1.0), ..RunOptions::default() },
            ..RunnerConfig::default()
        };
        let target = gigabytes_to_bytes(1.0);
        let mut stats = stats();
        stats.downloaded = target - 1;
        stats.session_downloaded = target * 2;

        assert!(matches!(
            determine_stop_reason(&config, &stats),
            crate::json::StopReason::UserInterrupt
        ));

        stats.downloaded = target;
        assert!(matches!(
            determine_stop_reason(&config, &stats),
            crate::json::StopReason::TargetDownloaded
        ));
    }

    #[test]
    fn seed_time_target_uses_elapsed_time() {
        let config = RunnerConfig {
            options: RunOptions { stop_time: Some(1.0), ..RunOptions::default() },
            ..RunnerConfig::default()
        };
        let mut stats = stats();
        stats.elapsed_time = Duration::from_secs(3599);

        assert!(matches!(
            determine_stop_reason(&config, &stats),
            crate::json::StopReason::UserInterrupt
        ));

        stats.elapsed_time = Duration::from_secs(3600);
        assert!(matches!(
            determine_stop_reason(&config, &stats),
            crate::json::StopReason::TargetSeedTime
        ));
    }

    #[test]
    fn tracker_error_maps_to_error_reason() {
        let config = RunnerConfig::default();
        let mut stats = stats();
        stats.tracker_error = Some("Tracker unavailable".to_string());

        assert!(matches!(determine_stop_reason(&config, &stats), crate::json::StopReason::Error));
    }

    #[test]
    fn session_keeps_run_options_and_current_completion() -> Result<(), serde_json::Error> {
        let config = RunnerConfig {
            completion: 10.0,
            options: RunOptions {
                stop_downloaded: Some(3.0),
                stop_time: Some(4.0),
                idle_when_no_leechers: true,
                idle_when_no_seeders: true,
                post_stop_action: PostStopActionArg::StopSeeding,
                no_randomize: true,
                random_range: 5.0,
                randomize_ratio: true,
                random_ratio_range: 6.0,
                progressive: true,
                target_upload: Some(700.0),
                target_download: Some(800.0),
                progressive_duration: 9.0,
            },
            ..RunnerConfig::default()
        };
        let mut stats = stats();
        stats.torrent_completion = 60.0;

        let saved = serde_json::to_string(&config.to_session(&stats))?;
        let loaded: Session = serde_json::from_str(&saved)?;

        assert_eq!(loaded.options, config.options);
        assert!((loaded.completion_percent - 60.0).abs() < f64::EPSILON);
        Ok(())
    }
}
