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

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn watch_reloads_keep_named_and_explicit_default_proxy_assignments()
    -> Result<(), Box<dyn std::error::Error>> {
        use rustatio_core::proxy_pool::{NamedProxy, ProxyPool, ProxyTarget};
        let _file = crate::state::StateFile::new().await?;
        let folder = tempfile::tempdir()?;
        std::fs::write(folder.path().join("one.torrent"),
            b"d8:announce23:http://tracker.example/4:infod6:lengthi100e4:name3:one12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee")?;
        let state = app_state();
        let watch = crate::watch::build_watch_service(
            state.clone(),
            Arc::new(RwLock::new(None)),
            Some(crate::persistence::WatchSettings {
                watch_dir: Some(folder.path().to_string_lossy().into_owned()),
                max_depth: 1,
                auto_start: false,
            }),
        );
        let mut pool = ProxyPool {
            proxies: vec![NamedProxy {
                id: "one".into(),
                name: "one".into(),
                url: "http://127.0.0.1:8080".into(),
                ..NamedProxy::default()
            }],
            ..ProxyPool::default()
        };
        pool.revision = state.set_proxy_pool(pool.clone()).await?;
        watch.reload_file("one.torrent").await?;
        let id = *state.fakers.read().await.keys().next().ok_or("no torrent")?;
        state.assign_proxy(&[id], &ProxyTarget::Proxy("one".into())).await?;
        watch.reload_file("one.torrent").await?;
        let new_id = *state.fakers.read().await.keys().next().ok_or("missing reload")?;
        assert_ne!(id, new_id);
        assert_eq!(state.proxy_for_start(new_id).await.as_deref(), Some("one"));
        state.assign_proxy(&[new_id], &ProxyTarget::Default).await?;
        pool.spread_new = true;
        state.set_proxy_pool(pool).await?;
        assert_eq!(watch.reload_all().await?, 1);
        let instances = state.fakers.read().await;
        assert_eq!(instances.len(), 1);
        assert!(instances.values().all(|item| item.proxy_id.is_none()));
        Ok(())
    }

    #[tokio::test]
    async fn a_proxy_stays_in_use_while_its_torrent_stops() -> Result<(), Box<dyn std::error::Error>>
    {
        use rustatio_core::proxy_pool::{NamedProxy, ProxyPool};

        let _file = crate::state::StateFile::new().await?;
        let state = app_state();
        let mut pool = ProxyPool {
            proxies: vec![NamedProxy {
                id: "one".into(),
                name: "one".into(),
                url: "http://proxy.test:8080".into(),
                ..NamedProxy::default()
            }],
            spread_new: true,
            ..ProxyPool::default()
        };
        pool.revision = state.set_proxy_pool(pool.clone()).await?;
        let engine = DesktopWatchEngine::new(state.clone(), Arc::new(RwLock::new(None)));
        let info = torrent();
        let new_instance = |id: &str| NewInstance {
            id: id.into(),
            info: info.clone(),
            config: FakerConfig::default(),
            auto_start: false,
        };
        engine.create_instance(new_instance("7")).await?;

        let (change, stopped) = state.stop_to_replace(&info.info_hash).await;
        assert_eq!(stopped, Some((7, Some("one".to_string()))));
        drop(change);
        let empty = ProxyPool { revision: pool.revision, ..ProxyPool::default() };
        assert!(state.set_proxy_pool(empty).await.is_err(), "the proxy is still in use");

        engine.replace_instance(new_instance("8")).await?;
        let instances = state.fakers.read().await;
        assert_eq!(instances.keys().collect::<Vec<_>>(), [&8]);
        assert_eq!(instances[&8].proxy_id.as_deref(), Some("one"));
        Ok(())
    }
}
