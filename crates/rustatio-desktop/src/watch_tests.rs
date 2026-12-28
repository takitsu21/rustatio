#[cfg(test)]
mod tests {
    use crate::state::AppState;
    use crate::watch::{DesktopWatchEngine, default_watch_dir};
    use rustatio_core::faker::FakerConfig;
    use rustatio_core::torrent::TorrentInfo;
    use rustatio_watch::engine::{NewInstance, WatchEngine};
    use rustatio_watch::types::InstanceSource;
    use std::ffi::OsStr;
    use std::sync::{Arc, Mutex, OnceLock};
    use tempfile::TempDir;
    use tokio::sync::RwLock;

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    /// Set an environment variable from a test.
    #[allow(unsafe_code)]
    fn set_var(name: &str, value: impl AsRef<OsStr>) {
        // SAFETY: test-only, and the tests read the environment through std, which
        // synchronizes with this write.
        unsafe { std::env::set_var(name, value) }
    }

    /// Remove an environment variable from a test.
    #[allow(unsafe_code)]
    fn remove_var(name: &str) {
        // SAFETY: see `set_var`.
        unsafe { std::env::remove_var(name) }
    }

    #[test]
    fn default_watch_dir_uses_env() -> Result<(), Box<dyn std::error::Error>> {
        let guard = env_lock().lock();
        if guard.is_err() {
            return Err("failed to acquire env mutex".into());
        }

        let temp_dir = TempDir::new()?;
        let path = temp_dir.path().to_string_lossy().to_string();

        set_var("WATCH_DIR", &path);
        let resolved = default_watch_dir(None);
        assert_eq!(resolved, temp_dir.path());
        remove_var("WATCH_DIR");
        Ok(())
    }

    #[test]
    fn default_watch_dir_falls_back() {
        let guard = env_lock().lock();
        assert!(guard.is_ok(), "failed to acquire env mutex");

        remove_var("WATCH_DIR");
        let resolved = default_watch_dir(None);
        assert_eq!(resolved.to_string_lossy(), "torrents");
    }

    #[test]
    fn default_watch_dir_uses_settings_first() {
        let guard = env_lock().lock();
        assert!(guard.is_ok(), "failed to acquire env mutex");

        remove_var("WATCH_DIR");
        let settings = crate::persistence::WatchSettings {
            max_depth: 2,
            auto_start: false,
            watch_dir: Some("/tmp/rustatio-watch".to_string()),
        };
        let resolved = default_watch_dir(Some(&settings));
        assert_eq!(resolved.to_string_lossy(), "/tmp/rustatio-watch");
    }

    #[test]
    fn watch_settings_default_uses_env_auto_start() {
        let guard = env_lock().lock();
        assert!(guard.is_ok(), "failed to acquire env mutex");

        set_var("WATCH_AUTO_START", "true");
        let settings = crate::persistence::WatchSettings::default();
        assert!(settings.auto_start);

        set_var("WATCH_AUTO_START", "0");
        let settings = crate::persistence::WatchSettings::default();
        assert!(!settings.auto_start);

        remove_var("WATCH_AUTO_START");
    }

    #[test]
    fn persisted_instance_from_watch_folder_defaults_false() {
        let instance = crate::persistence::PersistedInstance {
            id: 42,
            torrent: rustatio_core::torrent::TorrentSummary::default(),
            config: rustatio_core::faker::FakerConfig::default(),
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            seed_time_secs: 0,
            state: rustatio_core::faker::FakerState::Stopped,
            created_at: 1,
            updated_at: 1,
            tags: vec![],
            from_watch_folder: false,
        };

        let json = serde_json::to_string(&instance).unwrap_or_else(|_| unreachable!());
        let parsed = serde_json::from_str::<crate::persistence::PersistedInstance>(&json);
        assert!(parsed.is_ok(), "persisted instance should deserialize");
        let loaded = parsed.unwrap_or_else(|_| unreachable!());
        assert!(!loaded.from_watch_folder);
    }

    fn app_state() -> AppState {
        crate::state::test_app_state()
    }

    fn torrent() -> TorrentInfo {
        TorrentInfo {
            info_hash: [5u8; 20],
            announce: "https://tracker.test/announce".to_string(),
            announce_list: None,
            name: "watched-torrent".to_string(),
            total_size: 512,
            piece_length: 128,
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
    async fn desktop_watch_engine_creates_and_lists_watch_instances() {
        let state = app_state();
        let engine = DesktopWatchEngine::new(
            state.clone(),
            Arc::new(RwLock::new(Some(FakerConfig::default()))),
        );

        let created = engine
            .create_instance(NewInstance {
                id: "7".to_string(),
                info: torrent(),
                config: FakerConfig::default(),
                auto_start: false,
            })
            .await;
        assert!(created.is_ok());

        let instances = engine.list_instances().await;
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].id, "7");
        assert_eq!(instances[0].name, "watched-torrent");
        assert_eq!(instances[0].state, "stopped");
        assert!(matches!(instances[0].source, InstanceSource::WatchFolder));

        let fakers = state.fakers.read().await;
        assert!(fakers.contains_key(&7));
    }
}
