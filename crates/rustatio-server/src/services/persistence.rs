use crate::util::env::env_bool;
use rustatio_core::{FakerConfig, FakerState, ProxySettings, TorrentSummary};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::fs;
use utoipa::ToSchema;

pub use rustatio_watch::InstanceSource;

pub const STATE_VERSION: u32 = 1;

const fn default_state_version() -> u32 {
    STATE_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedInstance {
    /// Legacy field retained for backward-compatible deserialization only.
    #[allow(dead_code)]
    #[serde(default, skip_serializing)]
    pub id: String,
    pub torrent: TorrentSummary,
    pub config: FakerConfig,
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub state: FakerState,
    pub created_at: u64,
    /// Legacy field retained for backward-compatible deserialization only.
    #[allow(dead_code)]
    #[serde(default, skip_serializing)]
    pub updated_at: u64,
    #[serde(default)]
    pub source: InstanceSource,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub runtime: Option<PersistedRuntime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedRuntime {
    pub uploaded: u64,
    pub downloaded: u64,
    pub ratio: f64,
    pub left: u64,
    pub torrent_completion: f64,
    pub seeders: i64,
    pub leechers: i64,
    pub session_uploaded: u64,
    pub session_downloaded: u64,
    pub session_ratio: f64,
    pub elapsed_secs: u64,
    pub current_upload_rate: f64,
    pub current_download_rate: f64,
    pub average_upload_rate: f64,
    pub average_download_rate: f64,
    pub upload_progress: f64,
    pub download_progress: f64,
    pub ratio_progress: f64,
    pub seed_time_progress: f64,
    pub effective_stop_at_ratio: Option<f64>,
    pub eta_ratio_secs: Option<u64>,
    pub eta_uploaded_secs: Option<u64>,
    pub eta_seed_time_secs: Option<u64>,
    pub eta_download_completion_secs: Option<u64>,
    pub stop_condition_met: bool,
    pub is_idling: bool,
    pub idling_reason: Option<String>,
    #[serde(default)]
    pub tracker_error: Option<String>,
    #[serde(default)]
    pub post_stop_action: Option<rustatio_core::PostStopAction>,
    #[serde(default)]
    pub delete_torrent_file: bool,
    pub announce_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CustomPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    #[serde(default)]
    pub custom: bool,
    #[serde(alias = "createdAt")]
    pub created_at: String,
    #[schema(value_type = Object)]
    pub settings: rustatio_core::PresetSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DefaultPreset {
    pub id: String,
    pub name: String,
    #[schema(value_type = Object)]
    pub settings: rustatio_core::PresetSettings,
}

const fn default_watch_max_depth() -> u32 {
    1
}

fn default_watch_auto_start() -> bool {
    env_bool("WATCH_AUTO_START", false)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
pub struct WatchSettings {
    #[serde(default = "default_watch_max_depth")]
    pub max_depth: u32,
    #[serde(default = "default_watch_auto_start")]
    pub auto_start: bool,
}

impl Default for WatchSettings {
    fn default() -> Self {
        Self { max_depth: default_watch_max_depth(), auto_start: default_watch_auto_start() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedState {
    pub instances: HashMap<String, PersistedInstance>,
    #[serde(default)]
    pub default_config: Option<FakerConfig>,
    #[serde(default)]
    pub default_preset: Option<DefaultPreset>,
    #[serde(default)]
    pub watch_settings: Option<WatchSettings>,
    #[serde(default)]
    pub proxy_settings: Option<ProxySettings>,
    #[serde(default)]
    pub custom_presets: Vec<CustomPreset>,
    #[serde(default)]
    pub workflows: rustatio_core::workflow::Library,
    #[serde(default = "default_state_version")]
    pub version: u32,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self::new()
    }
}

impl PersistedState {
    pub fn new() -> Self {
        Self {
            instances: HashMap::new(),
            default_config: None,
            default_preset: None,
            watch_settings: None,
            proxy_settings: None,
            custom_presets: Vec::new(),
            workflows: rustatio_core::workflow::Library::default(),
            version: STATE_VERSION,
        }
    }

    fn validate_version(&self) -> Result<(), String> {
        if self.version == STATE_VERSION {
            return Ok(());
        }
        Err(format!(
            "Unsupported state file version {} (supported version is {})",
            self.version, STATE_VERSION
        ))
    }
}

pub struct Persistence {
    state_file: String,
    /// Serializes writes so concurrent callers can never share or clobber a
    /// temp file. Before this lock, a bulk delete persisted once per instance
    /// and the interleaved writes could corrupt `state.json`, wiping every
    /// instance on the next load (#166).
    write_lock: tokio::sync::Mutex<()>,
}

impl Persistence {
    pub fn new(data_dir: &str) -> Self {
        Self {
            state_file: format!("{data_dir}/state.json"),
            write_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Block every write until the returned guard is dropped.
    #[cfg(test)]
    pub async fn block_writes(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.write_lock.lock().await
    }

    pub async fn load(&self) -> PersistedState {
        let path = Path::new(&self.state_file);
        let read_path = path.to_path_buf();
        let bytes = match tokio::task::spawn_blocking(move || {
            rustatio_core::persistence::read_optional(&read_path)
        })
        .await
        {
            Ok(Ok(Some(bytes))) => bytes,
            Ok(Ok(None)) => {
                tracing::info!("No saved state found at {}, starting fresh", self.state_file);
                return PersistedState::new();
            }
            Ok(Err(error)) => {
                tracing::error!("Failed to read state file: {}", error);
                return PersistedState::new();
            }
            Err(error) => {
                tracing::error!("Failed to read state file: {}", error);
                return PersistedState::new();
            }
        };

        let contents = match String::from_utf8(bytes) {
            Ok(contents) => contents,
            Err(error) => {
                tracing::error!("Failed to read state file: {}", error);
                return PersistedState::new();
            }
        };

        match serde_json::from_str::<PersistedState>(&contents) {
            Ok(state) => match state.validate_version() {
                Ok(()) => {
                    tracing::info!("Loaded saved state from {}", self.state_file);
                    state
                }
                Err(error) => {
                    tracing::error!(
                        "Invalid state file {}: {}. Starting with an empty state.",
                        self.state_file,
                        error
                    );
                    self.backup_state_file(path).await;
                    PersistedState::new()
                }
            },
            Err(e) => {
                tracing::error!(
                    "Failed to parse state file {}: {}. Starting with an empty state; \
                     instances will look deleted until the file is repaired.",
                    self.state_file,
                    e
                );
                self.backup_state_file(path).await;
                PersistedState::new()
            }
        }
    }

    async fn backup_state_file(&self, path: &Path) {
        let backup = format!("{}.corrupted.{}", self.state_file, now_timestamp());
        match fs::rename(path, &backup).await {
            Ok(()) => tracing::error!(
                "Corrupted state backed up to {}. Move it back after repairing it to restore instances.",
                backup
            ),
            Err(rename_err) => tracing::error!(
                "Failed to back up corrupted state to {}: {}",
                backup,
                rename_err
            ),
        }
    }

    pub async fn save(&self, state: &PersistedState) -> Result<(), String> {
        // Hold the lock across the write+rename so concurrent callers never race.
        let _guard = self.write_lock.lock().await;

        let data =
            serde_json::to_vec(state).map_err(|e| format!("Failed to serialize state: {e}"))?;
        let path = PathBuf::from(&self.state_file);
        let log_path = self.state_file.clone();
        tokio::task::spawn_blocking(move || rustatio_core::persistence::write_atomic(&path, &data))
            .await
            .map_err(|error| format!("Failed to save state file: {error}"))?
            .map_err(|error| format!("Failed to save state file: {error}"))?;

        tracing::debug!("State saved to {}", log_path);
        Ok(())
    }
}

pub use rustatio_core::persistence::now_timestamp;

#[cfg(test)]
mod tests {
    use super::{InstanceSource, PersistedInstance, PersistedState, Persistence, WatchSettings};
    use rustatio_core::{FakerConfig, FakerState, TorrentInfo};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    #[test]
    fn watch_settings_default_uses_env_auto_start() {
        let guard = env_lock().lock();
        assert!(guard.is_ok(), "failed to acquire env mutex");

        std::env::set_var("WATCH_AUTO_START", "1");
        let settings = WatchSettings::default();
        assert!(settings.auto_start);

        std::env::set_var("WATCH_AUTO_START", "false");
        let settings = WatchSettings::default();
        assert!(!settings.auto_start);

        std::env::remove_var("WATCH_AUTO_START");
    }

    fn sample_state(count: usize) -> PersistedState {
        let mut instances = HashMap::new();
        for i in 0..count {
            let id = format!("inst-{i}");
            let torrent = TorrentInfo {
                info_hash: [u8::try_from(i % 256).unwrap_or(0); 20],
                announce: "https://tracker.test/announce".to_string(),
                announce_list: None,
                name: format!("sample-{i}"),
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
            instances.insert(
                id.clone(),
                PersistedInstance {
                    id,
                    torrent: torrent.summary(),
                    config: FakerConfig::default(),
                    cumulative_uploaded: 0,
                    cumulative_downloaded: 0,
                    state: FakerState::Stopped,
                    created_at: 0,
                    updated_at: 0,
                    source: InstanceSource::Manual,
                    tags: Vec::new(),
                    runtime: None,
                },
            );
        }

        PersistedState {
            instances,
            default_config: None,
            default_preset: None,
            watch_settings: None,
            proxy_settings: None,
            custom_presets: Vec::new(),
            workflows: rustatio_core::workflow::Library::default(),
            version: 1,
        }
    }

    #[tokio::test]
    async fn concurrent_saves_never_corrupt_state_file() {
        let temp = tempfile::tempdir();
        assert!(temp.is_ok(), "failed to create tempdir");
        let Ok(temp) = temp else {
            return;
        };
        let persistence = Arc::new(Persistence::new(&temp.path().to_string_lossy()));
        let state = sample_state(200);

        let mut handles = Vec::new();
        for _ in 0..50 {
            let persistence = Arc::clone(&persistence);
            let state = state.clone();
            handles.push(tokio::spawn(async move { persistence.save(&state).await }));
        }

        for handle in handles {
            let joined = handle.await;
            assert!(joined.is_ok(), "save task should not panic");
            if let Ok(saved) = joined {
                assert!(saved.is_ok(), "every save should succeed");
            }
        }

        let loaded = persistence.load().await;
        assert_eq!(loaded.instances.len(), 200, "state file must never parse as empty/partial");
    }

    #[tokio::test]
    async fn state_version_defaults_when_missing_and_rejects_unsupported_versions(
    ) -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let persistence = Persistence::new(&temp.path().to_string_lossy());

        let mut state = sample_state(1);
        state.version = 999;
        persistence.save(&state).await.map_err(anyhow::Error::msg)?;
        let loaded = persistence.load().await;
        assert!(loaded.instances.is_empty(), "unsupported state versions must not load");

        let backups = std::fs::read_dir(temp.path())?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".corrupted."))
            .count();
        assert_eq!(backups, 1, "unsupported state file should be backed up");

        std::fs::write(temp.path().join("state.json"), r#"{"instances":{}}"#)?;
        let loaded = persistence.load().await;
        assert_eq!(loaded.version, super::STATE_VERSION);
        assert!(loaded.instances.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn legacy_instance_fields_deserialize_but_are_not_written() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let persistence = Persistence::new(&temp.path().to_string_lossy());
        let state = sample_state(1);
        persistence.save(&state).await.map_err(anyhow::Error::msg)?;

        let raw = std::fs::read_to_string(temp.path().join("state.json"))?;
        let value: serde_json::Value = serde_json::from_str(&raw)?;
        let instance = value
            .get("instances")
            .and_then(|instances| instances.get("inst-0"))
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| anyhow::anyhow!("missing saved instance"))?;
        assert!(!instance.contains_key("id"), "legacy id should not be written");
        assert!(!instance.contains_key("updated_at"), "legacy updated_at should not be written");

        let mut old = value;
        let saved = old
            .get_mut("instances")
            .and_then(serde_json::Value::as_object_mut)
            .and_then(|instances| instances.get_mut("inst-0"))
            .and_then(serde_json::Value::as_object_mut)
            .ok_or_else(|| anyhow::anyhow!("missing saved instance object"))?;
        saved.insert("id".to_string(), serde_json::Value::String("inst-0".to_string()));
        saved.insert("updated_at".to_string(), serde_json::Value::from(123));
        let loaded: PersistedState = serde_json::from_value(old)?;
        let legacy = loaded
            .instances
            .get("inst-0")
            .ok_or_else(|| anyhow::anyhow!("legacy instance missing after load"))?;
        assert_eq!(legacy.id, "inst-0");
        assert_eq!(legacy.updated_at, 123);
        Ok(())
    }
}
