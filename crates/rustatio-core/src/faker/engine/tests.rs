use super::*;
use crate::faker::*;
use crate::torrent::ClientType;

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
async fn cancelled_stop_announce_leaves_a_stopped_snapshot()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let torrent =
        torrent_with_announce([16; 20], format!("http://{}/announce", listener.local_addr()?));
    let config =
        FakerConfig { post_stop_action: PostStopAction::StopSeeding, ..FakerConfig::default() };
    let mut faker = RatioFaker::new(torrent, config, None)?;
    faker.stats.state = FakerState::Running;
    let handle = RatioFakerHandle::new(1, faker);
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

    let updated = faker.update_config(FakerConfig {
        stop_at_ratio: Some(2.0),
        randomize_ratio: true,
        effective_stop_at_ratio: Some(1.8689),
        ..FakerConfig::default()
    });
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
    let config =
        FakerConfig { initial_uploaded: 2048, initial_downloaded: 1024, ..FakerConfig::default() };
    let stats = FakerStats::from_config_for_torrent(&config, 10240);
    assert!((stats.ratio - 0.2).abs() < f64::EPSILON);
}

#[cfg(not(target_arch = "wasm32"))]
#[tokio::test]
async fn replacing_workflow_invalidates_planned_deletion()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let (mut faker, now) = running_faker(
        [9; 20],
        serde_json::json!({
            "name":"Remove","blocks":[{"kind":"update","next":1},{"kind":"delete_file"}]
        }),
        FakerConfig::default(),
    )?;
    let plan = faker.plan_tick(now + Duration::from_secs(1), false);
    let revision = plan.stop.ok_or("expected deletion")?;
    faker.update_config(FakerConfig::default())?;
    assert!(!faker.stats.delete_torrent_file);
    assert_ne!(faker.stats.post_stop_action, PostStopAction::DeleteInstance);
    let handle = RatioFakerHandle::new(1, faker);
    handle.apply_post_stop_action(revision).await;
    assert!(!handle.stats_snapshot().stop_condition_met);
    Ok(())
}

#[test]
fn workflow_reapply_preserves_progress() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut config = workflow_config(
        serde_json::json!({"name":"Stop","blocks":[{"kind":"update","next":1},{"kind":"stop"}]}),
        FakerConfig { completion_percent: 20.0, ..FakerConfig::default() },
    )?;
    let mut faker = RatioFaker::new(torrent([11; 20]), config.clone(), None)?;
    faker.stats.set_completion(faker.torrent.total_size, 65.0);
    let left = faker.stats.left;
    faker.update_config(config.clone())?;
    assert_eq!(faker.stats.left, left);
    config.completion_percent = 100.0;
    faker.update_config(config)?;
    assert_eq!(faker.stats.left, 0);
    Ok(())
}

#[test]
fn workflow_overrides_simple_rules_and_stops_on_crossing()
-> std::result::Result<(), Box<dyn std::error::Error>> {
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
fn workflow_download_and_upload_override_tick_rates()
-> std::result::Result<(), Box<dyn std::error::Error>> {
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
async fn workflow_idle_action_preserves_connection_without_transfer()
-> std::result::Result<(), Box<dyn std::error::Error>> {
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
    assert!(faker.begin_post_stop_action(faker.workflow_revision).is_none());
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
fn workflow_cycle_alternates_and_survives_restore()
-> std::result::Result<(), Box<dyn std::error::Error>> {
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
fn workflow_cycle_only_counts_active_time_within_a_tick()
-> std::result::Result<(), Box<dyn std::error::Error>> {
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
fn workflow_conditions_cross_on_uploaded() -> std::result::Result<(), Box<dyn std::error::Error>> {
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
fn workflow_conditions_cross_on_elapsed_time() -> std::result::Result<(), Box<dyn std::error::Error>>
{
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
fn seed_time_adds_up_across_sessions_once_the_torrent_is_complete()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let workflow = serde_json::json!({
        "name": "Seed time",
        "blocks": [
            {"kind": "update", "next": 1},
            {"kind": "condition", "metric": "seed_hours", "op": ">=", "value": 2, "next": 2},
            {"kind": "stop"}
        ]
    });
    let config = FakerConfig { completion_percent: 100.0, ..FakerConfig::default() };
    let (faker, now) = running_faker([13; 20], workflow, config)?;
    let mut faker = faker.with_seed_time(Duration::from_secs(3600));
    faker.start_time = now;

    assert!(!faker.tick(now + Duration::from_secs(600)).stop);
    assert_eq!(faker.stats.total_seed_time.as_secs(), 4200);

    faker.reset_session_state_for_start(true);
    faker.stats.state = FakerState::Running;
    faker.start_time = now + Duration::from_secs(5000);
    faker.stats.left = 1 << 40;
    assert!(!faker.tick(now + Duration::from_mins(100)).stop);
    assert_eq!(faker.stats.total_seed_time.as_secs(), 4200);

    faker.stats.left = 0;
    assert!(faker.tick(now + Duration::from_mins(150)).stop);
    assert_eq!(faker.stats.elapsed_time.as_secs(), 4000);
    assert_eq!(faker.stats.total_seed_time.as_secs(), 7200);
    Ok(())
}

#[test]
fn the_tick_that_completes_the_torrent_is_not_seed_time() -> Result<()> {
    let config =
        FakerConfig { completion_percent: 0.0, download_rate: 1000.0, ..FakerConfig::default() };
    let mut faker = RatioFaker::new(torrent([14; 20]), config, None)?;
    faker.stats.state = FakerState::Running;
    let now = faker.last_update;
    faker.start_time = now;

    assert!(faker.tick(now + Duration::from_mins(1)).completed);
    assert!(faker.stats.total_seed_time.is_zero());
    faker.tick(now + Duration::from_mins(2));
    assert_eq!(faker.stats.total_seed_time.as_secs(), 60);
    Ok(())
}

#[test]
fn workflow_delete_file_sets_action_and_flag() -> std::result::Result<(), Box<dyn std::error::Error>>
{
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
fn workflow_change_clears_pending_file_delete()
-> std::result::Result<(), Box<dyn std::error::Error>> {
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
    faker.update_config(next)?;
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
fn removed_torrents_are_not_retried() {
    for reason in [
        "Torrent removed: rejected at validation",
        "Torrent has been deleted",
        "info hash is not authorized with this tracker",
        "Requested download is not authorized for use with this tracker.",
    ] {
        let message =
            RatioFaker::tracker_error_message(&TrackerError::TrackerFailure(reason.to_string()));
        assert_eq!(message, TRACKER_NOT_FOUND, "{reason}");
    }
    for reason in ["Passkey not authorized", "Your client is not authorized"] {
        let message =
            RatioFaker::tracker_error_message(&TrackerError::TrackerFailure(reason.to_string()));
        assert_eq!(message, TRACKER_UNAVAILABLE, "{reason}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn start_with_warning(
    warning: &str,
) -> std::result::Result<RatioFaker, Box<dyn std::error::Error>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let torrent =
        torrent_with_announce([18; 20], format!("http://{}/announce", listener.local_addr()?));
    let body = format!(
        "d8:completei0e10:incompletei0e8:intervali1800e15:warning message{}:{warning}e",
        warning.len()
    );
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let _ = stream.read(&mut [0u8; 2048]).await;
            let head = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length:";
            let _ =
                stream.write_all(format!("{head} {}\r\n\r\n{body}", body.len()).as_bytes()).await;
        }
    });

    let client = reqwest::Client::builder().no_proxy().build()?.into();
    let mut faker = RatioFaker::new(torrent, FakerConfig::default(), Some(client))?;
    faker.start().await?;
    Ok(faker)
}

#[cfg(not(target_arch = "wasm32"))]
#[tokio::test]
async fn only_a_warning_that_rejects_the_torrent_stops_it()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let rejected = start_with_warning("info hash is not authorized with this tracker").await?;
    assert_eq!(rejected.stats.state, FakerState::Stopped);
    assert_eq!(rejected.stats.tracker_error.as_deref(), Some(TRACKER_NOT_FOUND));
    assert!(rejected.stats.tracker_retry_at_ms.is_none());

    let warned = start_with_warning("Please update your client").await?;
    assert_eq!(warned.stats.state, FakerState::Running);
    assert!(warned.stats.tracker_error.is_none());
    Ok(())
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

#[cfg(not(target_arch = "wasm32"))]
#[tokio::test]
async fn unreadable_tracker_response_is_retried()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let torrent =
        torrent_with_announce([17; 20], format!("http://{}/announce", listener.local_addr()?));
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let _ = stream.read(&mut [0u8; 2048]).await;
            let body = "<html>Bad gateway</html>";
            let head = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length:";
            let _ =
                stream.write_all(format!("{head} {}\r\n\r\n{body}", body.len()).as_bytes()).await;
        }
    });

    let client = reqwest::Client::builder().no_proxy().build()?.into();
    let mut faker = RatioFaker::new(torrent, FakerConfig::default(), Some(client))?;
    faker.start().await?;

    assert_eq!(faker.stats.tracker_error.as_deref(), Some(TRACKER_UNAVAILABLE));
    assert!(faker.stats.tracker_retry_at_ms.is_some());
    Ok(())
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
fn proxy_failures_are_named_and_retried() {
    let proxy = |reason: &str| TrackerError::ProxyError(reason.to_string());
    for (error, message) in [
        (proxy("tcp connect error"), "Proxy unavailable"),
        (proxy("HTTP status: 407 Proxy Authentication Required"), "Proxy login refused"),
        (TrackerError::ProxiedTimeout(String::new()), "Proxy or tracker timed out"),
    ] {
        let faker = RatioFaker::new(torrent([29u8; 20]), FakerConfig::default(), None);
        let mut faker = faker.unwrap_or_else(|_| panic!("failed to create faker"));
        faker.apply_tracker_error(&error.into());

        assert_eq!(faker.stats.tracker_error.as_deref(), Some(message));
        assert!(faker.stats.tracker_retry_at_ms.is_some());
        assert!(faker.can_retry_tracker());
    }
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
        complete: Some(12),
        incomplete: Some(4),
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
    faker.stats.leechers_known = true;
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
        complete: Some(11),
        incomplete: Some(3),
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
fn completion_result_only_stops_a_rejected_torrent() -> Result<()> {
    let failure = |reason: &str| Err(TrackerError::TrackerFailure(reason.to_string()).into());
    let mut faker = RatioFaker::new(torrent([33u8; 20]), FakerConfig::default(), None)?;
    faker.stats.state = FakerState::Running;

    faker.apply_completion_result(failure("Try again later"));
    assert_eq!(faker.stats.state, FakerState::Running);
    assert!(faker.stats.tracker_error.is_none());

    faker.apply_completion_result(failure("Torrent has been deleted"));
    assert_eq!(faker.stats.state, FakerState::Stopped);
    assert_eq!(faker.stats.tracker_error.as_deref(), Some(TRACKER_NOT_FOUND));
    assert!(faker.stats.tracker_retry_at_ms.is_none());

    faker.stats.state = FakerState::Paused;
    faker.apply_completion_result(failure("Torrent has been deleted"));
    assert_eq!(faker.stats.state, FakerState::Paused);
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
        complete: Some(5),
        incomplete: Some(3),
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
        assert_eq!(faker.scrape_failures, 1);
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
async fn tracker_recovery_announces_and_returns_to_running()
-> std::result::Result<(), Box<dyn std::error::Error>> {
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
    let client = reqwest::Client::builder().no_proxy().build()?.into();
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
    let failure =
        || Err(FakerError::TrackerError(TrackerError::HttpError("connection refused".to_string())));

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

#[test]
fn pending_tracker_requests_are_not_sent_again() -> Result<()> {
    let config = FakerConfig { scrape_interval: 60, ..FakerConfig::default() };
    let mut faker = RatioFaker::new(torrent([32u8; 20]), config, None)?;
    let now = Instant::now() + Duration::from_mins(2);
    faker.stats.state = FakerState::Running;
    faker.stats.next_announce = Some(now);
    faker.last_update = now;

    let first = faker.plan_tick(now, true);
    assert!(first.scrape.is_some());
    assert!(first.announce.is_some());

    let second = faker.plan_tick(now + Duration::from_secs(5), true);
    assert!(second.scrape.is_none());
    assert!(second.announce.is_none());
    Ok(())
}

#[test]
fn late_stop_result_does_not_stop_a_restarted_torrent() -> Result<()> {
    let mut faker = RatioFaker::new(torrent([33u8; 20]), FakerConfig::default(), None)?;
    faker.stats.state = FakerState::Running;
    assert!(faker.begin_stop().is_some());
    assert!(faker.begin_start().is_some());
    faker.apply_start_result(Ok(announce_response(1800)));

    faker.apply_stop_result(Ok(announce_response(1800)));

    assert_eq!(faker.stats.state, FakerState::Running);
    assert_eq!(faker.stats.announce_count, 1);
    Ok(())
}

/// Reply of a tracker that only sends peer counts in scrapes.
fn announce_without_peers() -> AnnounceResponse {
    AnnounceResponse { complete: None, incomplete: None, ..announce_response(1800) }
}

fn scrape_response(complete: i64, incomplete: i64) -> ScrapeResponse {
    ScrapeResponse { complete, incomplete, downloaded: 1, name: None }
}

#[test]
fn announces_without_peer_counts_keep_the_scraped_ones() -> Result<()> {
    let config = FakerConfig {
        idle_when_no_leechers: true,
        idle_when_no_seeders: true,
        completion_percent: 0.0,
        ..FakerConfig::default()
    };
    let mut faker = RatioFaker::new(torrent([34u8; 20]), config, None)?;
    faker.begin_start();
    faker.apply_start_result(Ok(announce_without_peers()));

    // Unknown counts do not idle, and are asked for right away.
    let now = Instant::now();
    assert!(faker.plan_tick(now, true).scrape.is_some());
    assert!(!faker.stats.is_idling);

    faker.apply_scrape_result(&Ok(scrape_response(9, 4)), now);
    faker.apply_periodic_announce_result(Ok(announce_without_peers()));
    assert_eq!((faker.stats.seeders, faker.stats.leechers), (9, 4));
    assert!(faker.plan_tick(now, true).scrape.is_none());
    assert!(!faker.stats.is_idling);

    // A zero sent by the tracker still idles.
    faker.apply_scrape_result(&Ok(scrape_response(9, 0)), now);
    faker.plan_tick(now, true);
    assert_eq!(faker.stats.idling_reason.as_deref(), Some("no_leechers"));

    // The counts of the last session say nothing about a new one.
    faker.stats.state = FakerState::Stopped;
    faker.begin_start();
    faker.apply_start_result(Ok(announce_without_peers()));
    faker.plan_tick(now, true);
    assert!(!faker.stats.is_idling);
    Ok(())
}

#[test]
fn a_single_peer_count_is_used_without_the_other() -> Result<()> {
    let config = FakerConfig {
        idle_when_no_leechers: true,
        idle_when_no_seeders: true,
        completion_percent: 0.0,
        ..FakerConfig::default()
    };
    for (complete, incomplete, reason) in
        [(None, Some(0), "no_leechers"), (Some(0), None, "no_seeders")]
    {
        let mut faker = RatioFaker::new(torrent([36u8; 20]), config.clone(), None)?;
        faker.begin_start();
        faker.apply_start_result(Ok(AnnounceResponse {
            complete,
            incomplete,
            ..announce_response(1800)
        }));

        // The missing count is still asked for right away.
        assert!(faker.plan_tick(Instant::now(), true).scrape.is_some());
        assert_eq!(faker.stats.idling_reason.as_deref(), Some(reason));
    }
    Ok(())
}

#[test]
fn a_final_action_waits_for_peer_counts_without_transfers()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let workflow = serde_json::json!({
        "name": "Peers",
        "blocks": [
            {"kind": "update", "next": 1},
            {"kind": "condition", "metric": "seeders", "op": "<", "value": 5, "next": 2, "otherwise": 3},
            {"kind": "idle"},
            {"kind": "stop"}
        ]
    });
    let (mut faker, now) = running_faker([37; 20], workflow, FakerConfig::default())?;
    faker.apply_start_result(Ok(announce_without_peers()));

    let now = now + Duration::from_secs(60);
    let plan = faker.plan_tick(now, true);
    assert!(plan.stop.is_none());
    assert!(plan.scrape.is_some());
    assert_eq!(faker.stats.session_uploaded, 0);

    faker.apply_scrape_result(&Ok(scrape_response(4, 1)), now);
    assert!(faker.plan_tick(now, true).stop.is_some());
    assert_eq!(faker.stats.post_stop_action, PostStopAction::Idle);
    Ok(())
}

#[test]
fn failed_scrapes_are_retried_less_and_less_often() -> Result<()> {
    let mut faker = RatioFaker::new(torrent([35u8; 20]), FakerConfig::default(), None)?;
    let failure = || Err(TrackerError::HttpError("timeout".to_string()).into());
    faker.begin_start();
    faker.apply_start_result(Ok(announce_response(86400)));

    let mut now = Instant::now();
    for wait in [120, 240, 480, 960, 1920, 3600, 3600] {
        faker.apply_scrape_result(&failure(), now);
        assert!(faker.plan_tick(now + Duration::from_secs(wait - 1), true).scrape.is_none());
        now += Duration::from_secs(wait);
        assert!(faker.plan_tick(now, true).scrape.is_some(), "after {wait}s");
    }

    faker.apply_scrape_result(&Ok(scrape_response(9, 4)), now);
    assert!(faker.plan_tick(now + Duration::from_mins(1), true).scrape.is_some());

    // A longer configured interval is never shortened.
    faker.scrape_failures = 3;
    assert_eq!(faker.scrape_wait_secs(7200), 7200);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_proxy_change_applies_to_requests_already_planned()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let settings = crate::proxy::ProxySettings {
        enabled: true,
        url: "http://proxy.test:8080".to_string(),
        ..Default::default()
    };
    let proxied = crate::proxy::build_client(Some(&settings))?;
    let mut faker = RatioFaker::new(torrent([30; 20]), FakerConfig::default(), None)?;
    let planned = faker.announce_plan(TrackerEvent::None);
    assert!(!planned.tracker_client.uses_proxy());

    // The new client type must not detach the planned announce from later proxy changes
    faker.update_config(FakerConfig {
        client_type: ClientType::Transmission,
        ..FakerConfig::default()
    })?;
    faker.set_http_client(proxied);
    assert!(planned.tracker_client.uses_proxy());
    assert!(faker.announce_plan(TrackerEvent::None).tracker_client.uses_proxy());
    Ok(())
}
