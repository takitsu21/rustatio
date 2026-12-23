use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{generate, Shell};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "rustatio")]
#[command(author, version, about = "BitTorrent ratio faker CLI", long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

impl Cli {
    /// Generate shell completions and print to stdout
    pub fn generate_completions(shell: Shell) {
        let mut cmd = Self::command();
        generate(shell, &mut cmd, "rustatio", &mut io::stdout());
    }
}

#[derive(Subcommand, Debug)]
#[allow(clippy::large_enum_variant)] // Start command has many options by design
pub enum Commands {
    /// Start faking ratio for a torrent
    Start {
        /// Path to the .torrent file
        #[arg(value_name = "TORRENT_FILE")]
        torrent: PathBuf,

        /// Client to emulate
        #[arg(short, long, value_enum, default_value = "qbittorrent")]
        client: ClientArg,

        /// Client version string (e.g., "5.2.0")
        #[arg(long, value_name = "VERSION")]
        client_version: Option<String>,

        /// Upload rate in KB/s [default: from the config file, or 50]
        #[arg(short, long, value_name = "KB/s")]
        upload_rate: Option<f64>,

        /// Download rate in KB/s [default: from the config file, or 100]
        #[arg(short, long, value_name = "KB/s")]
        download_rate: Option<f64>,

        /// Port to announce [default: from the config file, or 6881]
        #[arg(short, long)]
        port: Option<u16>,

        /// Initial completion percentage (0-100)
        #[arg(long, default_value = "0.0", value_name = "PERCENT")]
        completion: f64,

        /// Initial uploaded bytes (for continuing sessions)
        #[arg(long, default_value = "0", value_name = "BYTES")]
        initial_uploaded: u64,

        /// Initial downloaded bytes (for continuing sessions)
        #[arg(long, default_value = "0", value_name = "BYTES")]
        initial_downloaded: u64,

        /// Stop when session ratio reaches this value
        #[arg(long, value_name = "RATIO")]
        stop_ratio: Option<f64>,

        /// Stop after uploading this many gigabytes
        #[arg(long, value_name = "GB")]
        stop_uploaded: Option<f64>,

        /// Stop after downloading this many gigabytes
        #[arg(long, value_name = "GB")]
        stop_downloaded: Option<f64>,

        /// Stop after running for this many hours
        #[arg(long, value_name = "HOURS")]
        stop_time: Option<f64>,

        /// Idle (0 KB/s) when there are no leechers instead of uploading
        #[arg(long)]
        idle_when_no_leechers: bool,

        /// Idle (0 KB/s) when there are no seeders instead of downloading
        #[arg(long)]
        idle_when_no_seeders: bool,

        /// Disable rate randomization
        #[arg(long)]
        no_randomize: bool,

        /// Randomization range percentage (default: 20%)
        #[arg(long, default_value = "20.0", value_name = "PERCENT")]
        random_range: f64,

        /// Randomize the stop ratio target within a percentage range
        #[arg(long)]
        randomize_ratio: bool,

        /// Randomization range percentage for stop ratio (default: 10%)
        #[arg(long, default_value = "10.0", value_name = "PERCENT")]
        random_ratio_range: f64,

        /// Action to take when stop conditions are met
        #[arg(long, value_enum, default_value = "idle")]
        post_stop_action: PostStopActionArg,

        /// Enable progressive rate adjustment
        #[arg(long)]
        progressive: bool,

        /// Target upload rate for progressive mode (KB/s)
        #[arg(long, value_name = "KB/s")]
        target_upload: Option<f64>,

        /// Target download rate for progressive mode (KB/s)
        #[arg(long, value_name = "KB/s")]
        target_download: Option<f64>,

        /// Duration to reach target rates (hours)
        #[arg(long, default_value = "1.0", value_name = "HOURS")]
        progressive_duration: f64,

        /// Path to config file
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,

        /// Output JSON Lines instead of TUI (for integrations)
        #[arg(long)]
        json: bool,

        /// Stats update interval in seconds (JSON mode only)
        #[arg(long, default_value = "1", value_name = "SECONDS")]
        interval: u64,

        /// Resume from saved session (if exists for this torrent)
        #[arg(long)]
        resume: bool,

        /// Save session progress on exit (enabled by default)
        #[arg(long, default_value = "true")]
        save_session: bool,

        /// Don't save session progress on exit
        #[arg(long)]
        no_save_session: bool,
    },

    /// Resume a saved session by info hash
    Resume {
        /// Info hash of the session to resume (from `rustatio sessions`)
        #[arg(value_name = "INFO_HASH")]
        info_hash: String,

        /// Override upload rate (KB/s)
        #[arg(short, long, value_name = "KB/s")]
        upload_rate: Option<f64>,

        /// Override download rate (KB/s)
        #[arg(short, long, value_name = "KB/s")]
        download_rate: Option<f64>,

        /// Stop when session ratio reaches this value
        #[arg(long, value_name = "RATIO")]
        stop_ratio: Option<f64>,

        /// Stop after uploading this many gigabytes
        #[arg(long, value_name = "GB")]
        stop_uploaded: Option<f64>,

        /// Output JSON Lines instead of TUI
        #[arg(long)]
        json: bool,

        /// Stats update interval in seconds (JSON mode only)
        #[arg(long, default_value = "1", value_name = "SECONDS")]
        interval: u64,

        /// Don't save session progress on exit
        #[arg(long)]
        no_save_session: bool,
    },

    /// Display information about a torrent file
    Info {
        /// Path to the .torrent file
        #[arg(value_name = "TORRENT_FILE")]
        torrent: PathBuf,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// List supported `BitTorrent` clients
    Clients {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Manage configuration
    Config {
        /// Create a default configuration file
        #[arg(long)]
        init: bool,

        /// Show config file path
        #[arg(long)]
        path: bool,

        /// Show current configuration
        #[arg(long)]
        show: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// List and manage saved sessions
    Sessions {
        /// Delete a session by info hash
        #[arg(long, value_name = "INFO_HASH")]
        delete: Option<String>,

        /// Clear all sessions
        #[arg(long)]
        clear: bool,

        /// Show sessions directory path
        #[arg(long)]
        path: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Generate shell completions
    Completions {
        /// Shell to generate completions for
        #[arg(value_enum)]
        shell: ShellArg,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ClientArg {
    Qbittorrent,
    Utorrent,
    Transmission,
    Deluge,
    Bittorrent,
    Rtorrent,
}

impl From<ClientArg> for rustatio_core::torrent::ClientType {
    fn from(client: ClientArg) -> Self {
        match client {
            ClientArg::Qbittorrent => Self::QBittorrent,
            ClientArg::Utorrent => Self::UTorrent,
            ClientArg::Transmission => Self::Transmission,
            ClientArg::Deluge => Self::Deluge,
            ClientArg::Bittorrent => Self::BitTorrent,
            ClientArg::Rtorrent => Self::RTorrent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostStopActionArg {
    /// Stay connected but stop uploading/downloading (default)
    Idle,
    /// Send a stop event to the tracker
    StopSeeding,
    /// Delete the instance entirely
    DeleteInstance,
}

impl From<PostStopActionArg> for rustatio_core::faker::PostStopAction {
    fn from(action: PostStopActionArg) -> Self {
        match action {
            PostStopActionArg::Idle => Self::Idle,
            PostStopActionArg::StopSeeding => Self::StopSeeding,
            PostStopActionArg::DeleteInstance => Self::DeleteInstance,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ShellArg {
    Bash,
    Zsh,
    Fish,
    PowerShell,
    Elvish,
}

impl From<ShellArg> for Shell {
    fn from(shell: ShellArg) -> Self {
        match shell {
            ShellArg::Bash => Self::Bash,
            ShellArg::Zsh => Self::Zsh,
            ShellArg::Fish => Self::Fish,
            ShellArg::PowerShell => Self::PowerShell,
            ShellArg::Elvish => Self::Elvish,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Cli, Commands};
    use clap::Parser;

    fn start_rates(args: &[&str]) -> (Option<f64>, Option<f64>, Option<u16>) {
        let args = ["rustatio", "start", "a.torrent"].iter().chain(args);
        match Cli::try_parse_from(args).map(|cli| cli.command) {
            Ok(Commands::Start { upload_rate, download_rate, port, .. }) => {
                (upload_rate, download_rate, port)
            }
            other => panic!("expected the start command, got {other:?}"),
        }
    }

    #[test]
    fn explicit_values_equal_to_the_defaults_are_not_treated_as_omitted() {
        assert_eq!(start_rates(&[]), (None, None, None));
        assert_eq!(
            start_rates(&["-u", "50", "-d", "100", "-p", "6881"]),
            (Some(50.0), Some(100.0), Some(6881))
        );
    }
}
