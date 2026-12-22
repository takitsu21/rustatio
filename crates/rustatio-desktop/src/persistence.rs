use rustatio_core::{FakerConfig, FakerState, PresetSettings, ProxySettings, TorrentSummary};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(test)]
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedInstance {
    pub id: u32,
    pub torrent: TorrentSummary,
    pub config: FakerConfig,
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub state: FakerState,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub from_watch_folder: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub custom: bool,
    #[serde(alias = "createdAt")]
    pub created_at: String,
    pub settings: PresetSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefaultPreset {
    pub id: String,
    pub name: String,
    pub settings: PresetSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersistedState {
    pub instances: HashMap<u32, PersistedInstance>,
    pub next_instance_id: u32,
    #[serde(default)]
    pub default_config: Option<FakerConfig>,
    #[serde(default)]
    pub default_preset: Option<DefaultPreset>,
    #[serde(default)]
    pub custom_presets: Vec<CustomPreset>,
    #[serde(default)]
    pub workflows: rustatio_core::workflow::Library,
    #[serde(default)]
    pub watch_settings: Option<WatchSettings>,
    #[serde(default)]
    pub proxy_settings: Option<ProxySettings>,
    #[serde(default)]
    pub mcp: McpSettings,
    pub version: u32,
}

impl PersistedState {
    pub fn new() -> Self {
        Self {
            instances: HashMap::new(),
            next_instance_id: 1,
            default_config: None,
            default_preset: None,
            custom_presets: Vec::new(),
            workflows: rustatio_core::workflow::Library::default(),
            watch_settings: None,
            proxy_settings: None,
            mcp: McpSettings::default(),
            version: 1,
        }
    }
}

const fn default_watch_max_depth() -> u32 {
    1
}

fn default_watch_auto_start() -> bool {
    std::env::var("WATCH_AUTO_START").is_ok_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchSettings {
    #[serde(default = "default_watch_max_depth")]
    pub max_depth: u32,
    #[serde(default = "default_watch_auto_start")]
    pub auto_start: bool,
    #[serde(default)]
    pub watch_dir: Option<String>,
}

impl Default for WatchSettings {
    fn default() -> Self {
        Self {
            max_depth: default_watch_max_depth(),
            auto_start: default_watch_auto_start(),
            watch_dir: None,
        }
    }
}

fn state_file_path() -> PathBuf {
    if let Some(override_path) = test_state_file_path() {
        return override_path;
    }

    if let Some(dir) = crate::portable::data_dir() {
        return dir.join("desktop-state.json");
    }

    std::env::var("HOME").map_or_else(
        |_| PathBuf::from("desktop-state.json"),
        |home| PathBuf::from(home).join(".config").join("rustatio").join("desktop-state.json"),
    )
}

#[allow(clippy::missing_const_for_fn)]
fn test_state_file_path() -> Option<PathBuf> {
    #[cfg(test)]
    {
        let guard = test_state_path_store().lock().ok()?;
        guard.clone()
    }

    #[cfg(not(test))]
    {
        None
    }
}

#[cfg(test)]
fn test_state_path_store() -> &'static Mutex<Option<PathBuf>> {
    static TEST_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    TEST_PATH.get_or_init(|| Mutex::new(None))
}

#[cfg(test)]
pub fn set_test_state_file_path(path: Option<PathBuf>) {
    if let Ok(mut guard) = test_state_path_store().lock() {
        *guard = path;
    }
}

#[cfg(test)]
pub fn test_state_path_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub fn load_state() -> PersistedState {
    let path = state_file_path();

    let bytes = match rustatio_core::persistence::read_optional(&path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            log::info!("No saved state found at {}, starting fresh", path.display());
            return PersistedState::new();
        }
        Err(error) => {
            log::error!("Failed to read state file: {error}");
            return PersistedState::new();
        }
    };

    let contents = match String::from_utf8(bytes) {
        Ok(contents) => contents,
        Err(error) => {
            log::error!("Failed to read state file: {error}");
            return PersistedState::new();
        }
    };

    match serde_json::from_str::<PersistedState>(&contents) {
        Ok(state) => {
            log::info!(
                "Loaded saved state from {} ({} instances)",
                path.display(),
                state.instances.len()
            );
            state
        }
        Err(error) => {
            log::error!("Failed to parse state file: {error}");
            let backup = path.with_extension("json.corrupted");
            let _ = std::fs::rename(&path, &backup);
            log::warn!("Backed up corrupted state to {}", backup.display());
            PersistedState::new()
        }
    }
}

pub fn save_state(state: &PersistedState) -> Result<(), String> {
    let path = state_file_path();
    let json = serde_json::to_vec(state).map_err(|e| format!("Failed to serialize state: {e}"))?;
    rustatio_core::persistence::write_atomic(&path, &json)
        .map_err(|error| format!("Failed to save state file: {error}"))?;
    log::debug!("State saved to {}", path.display());
    Ok(())
}

pub use rustatio_core::persistence::now_timestamp;

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    struct PathGuard;

    impl PathGuard {
        fn set(path: PathBuf) -> Self {
            set_test_state_file_path(Some(path));
            Self
        }
    }

    impl Drop for PathGuard {
        fn drop(&mut self) {
            set_test_state_file_path(None);
        }
    }

    fn leftover_temps(state_path: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
        let mut temps = Vec::new();
        let Some(dir) = state_path.parent() else {
            return Ok(temps);
        };
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "tmp") {
                temps.push(path);
            }
        }
        Ok(temps)
    }

    #[tokio::test]
    async fn save_and_load_round_trip_uses_override_path() -> Result<(), Box<dyn std::error::Error>>
    {
        let _lock = test_state_path_lock().lock().await;
        let temp = TempDir::new()?;
        let path = temp.path().join("nested").join("desktop-state.json");
        let _guard = PathGuard::set(path.clone());

        let mut state = PersistedState::new();
        state.next_instance_id = 9;
        state.mcp = McpSettings { enabled: true, read_only: true };

        save_state(&state)?;

        let written = std::fs::read(&path)?;
        assert_eq!(written, serde_json::to_vec(&state)?);
        assert_eq!(leftover_temps(&path)?, Vec::<PathBuf>::new());

        let loaded = load_state();
        assert_eq!(loaded.next_instance_id, 9);
        assert_eq!(loaded.mcp, state.mcp);
        assert_eq!(loaded.version, 1);
        Ok(())
    }

    #[tokio::test]
    async fn save_state_cleans_temp_file_when_rename_fails(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let _lock = test_state_path_lock().lock().await;
        let temp = TempDir::new()?;
        let path = temp.path().join("desktop-state.json");
        std::fs::create_dir(&path)?;
        let _guard = PathGuard::set(path.clone());

        let result = save_state(&PersistedState::new());
        assert!(
            matches!(result, Err(ref message) if message.contains("Failed to save state file")),
            "expected rename failure, got {result:?}"
        );
        assert_eq!(leftover_temps(&path)?, Vec::<PathBuf>::new());
        Ok(())
    }

    #[tokio::test]
    async fn save_state_reports_directory_creation_errors() -> Result<(), Box<dyn std::error::Error>>
    {
        let _lock = test_state_path_lock().lock().await;
        let temp = TempDir::new()?;
        let blocker = temp.path().join("blocked-parent");
        std::fs::write(&blocker, b"not a directory")?;
        let _guard = PathGuard::set(blocker.join("desktop-state.json"));

        let result = save_state(&PersistedState::new());
        assert!(
            matches!(result, Err(ref message) if message.contains("Failed to save state file")),
            "expected directory creation failure, got {result:?}"
        );
        assert!(!blocker.join("desktop-state.json").exists());
        Ok(())
    }
}
