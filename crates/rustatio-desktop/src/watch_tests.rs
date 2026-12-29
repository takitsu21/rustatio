#[cfg(test)]
mod tests {
    use crate::persistence::parse_auto_start;
    use crate::state::AppState;
    use crate::watch::{DesktopWatchEngine, watch_dir_or};
    use rustatio_core::faker::FakerConfig;
    use rustatio_core::torrent::TorrentInfo;
    use rustatio_watch::engine::{NewInstance, WatchEngine};
    use rustatio_watch::types::InstanceSource;
    use std::sync::Arc;
    use tokio::sync::RwLock;

    #[test]
    fn watch_dir_uses_fallback_without_settings() {
        let resolved = watch_dir_or(None, Some("/data/watch".to_string()));
        assert_eq!(resolved.to_string_lossy(), "/data/watch");
    }

    #[test]
    fn watch_dir_defaults_to_torrents() {
        assert_eq!(watch_dir_or(None, None).to_string_lossy(), "torrents");
    }

    #[test]
    fn watch_dir_uses_settings_first() {
        let settings = crate::persistence::WatchSettings {
            max_depth: 2,
            auto_start: false,
            watch_dir: Some("/tmp/rustatio-watch".to_string()),
        };
        let resolved = watch_dir_or(Some(&settings), Some("/data/watch".to_string()));
        assert_eq!(resolved.to_string_lossy(), "/tmp/rustatio-watch");
    }

    #[test]
    fn auto_start_accepts_only_true_and_one() {
        for value in ["true", "TRUE", "1"] {
            assert!(parse_auto_start(Some(value)), "{value}");
        }
        for value in [None, Some("0"), Some("false"), Some("")] {
            assert!(!parse_auto_start(value), "{value:?}");
        }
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
            proxy_id: None,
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
