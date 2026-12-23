//! Conversion between live stats and the runtime saved in the state file.

use super::persistence::PersistedRuntime;
use rustatio_core::faker::{FakerState, FakerStats, PostStopAction};
use std::time::Duration;

pub fn runtime_from_stats(stats: &FakerStats) -> PersistedRuntime {
    PersistedRuntime {
        uploaded: stats.uploaded,
        downloaded: stats.downloaded,
        ratio: stats.ratio,
        left: stats.left,
        torrent_completion: stats.torrent_completion,
        seeders: stats.seeders,
        leechers: stats.leechers,
        session_uploaded: stats.session_uploaded,
        session_downloaded: stats.session_downloaded,
        session_ratio: stats.session_ratio,
        elapsed_secs: stats.elapsed_time.as_secs(),
        seed_time_secs: stats.total_seed_time.as_secs(),
        current_upload_rate: stats.current_upload_rate,
        current_download_rate: stats.current_download_rate,
        average_upload_rate: stats.average_upload_rate,
        average_download_rate: stats.average_download_rate,
        upload_progress: stats.upload_progress,
        download_progress: stats.download_progress,
        ratio_progress: stats.ratio_progress,
        seed_time_progress: stats.seed_time_progress,
        effective_stop_at_ratio: stats.effective_stop_at_ratio,
        eta_ratio_secs: stats.eta_ratio.map(|value| value.as_secs()),
        eta_uploaded_secs: stats.eta_uploaded.map(|value| value.as_secs()),
        eta_seed_time_secs: stats.eta_seed_time.map(|value| value.as_secs()),
        eta_download_completion_secs: stats.eta_download_completion.map(|value| value.as_secs()),
        stop_condition_met: stats.stop_condition_met,
        is_idling: stats.is_idling,
        idling_reason: stats.idling_reason.clone(),
        tracker_error: stats.tracker_error.clone(),
        post_stop_action: Some(stats.post_stop_action),
        delete_torrent_file: stats.delete_torrent_file,
        announce_count: stats.announce_count,
    }
}

pub fn stats_from_runtime(
    runtime: &PersistedRuntime,
    state: FakerState,
    fallback_post_stop_action: PostStopAction,
) -> FakerStats {
    FakerStats {
        uploaded: runtime.uploaded,
        downloaded: runtime.downloaded,
        ratio: runtime.ratio,
        left: runtime.left,
        torrent_completion: runtime.torrent_completion,
        seeders: runtime.seeders,
        leechers: runtime.leechers,
        seeders_known: false,
        leechers_known: false,
        state,
        is_idling: runtime.is_idling,
        idling_reason: runtime.idling_reason.clone(),
        tracker_error: runtime.tracker_error.clone(),
        tracker_retry_attempt: 0,
        tracker_retry_at_ms: None,
        session_uploaded: runtime.session_uploaded,
        session_downloaded: runtime.session_downloaded,
        session_ratio: runtime.session_ratio,
        elapsed_time: Duration::from_secs(runtime.elapsed_secs),
        total_seed_time: Duration::from_secs(runtime.seed_time_secs),
        current_upload_rate: runtime.current_upload_rate,
        current_download_rate: runtime.current_download_rate,
        average_upload_rate: runtime.average_upload_rate,
        average_download_rate: runtime.average_download_rate,
        upload_progress: runtime.upload_progress,
        download_progress: runtime.download_progress,
        ratio_progress: runtime.ratio_progress,
        seed_time_progress: runtime.seed_time_progress,
        effective_stop_at_ratio: runtime.effective_stop_at_ratio,
        eta_ratio: runtime.eta_ratio_secs.map(Duration::from_secs),
        eta_uploaded: runtime.eta_uploaded_secs.map(Duration::from_secs),
        eta_seed_time: runtime.eta_seed_time_secs.map(Duration::from_secs),
        eta_download_completion: runtime.eta_download_completion_secs.map(Duration::from_secs),
        upload_rate_history: Vec::new(),
        download_rate_history: Vec::new(),
        ratio_history: Vec::new(),
        history_timestamps: Vec::new(),
        last_announce: None,
        next_announce: None,
        announce_count: runtime.announce_count,
        stop_condition_met: runtime.stop_condition_met,
        post_stop_action: runtime.post_stop_action.unwrap_or(fallback_post_stop_action),
        delete_torrent_file: runtime.delete_torrent_file,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustatio_core::faker::{FakerConfig, RatioFaker};
    use std::sync::Arc;

    #[test]
    fn runtime_roundtrip_preserves_workflow_delete_intent() -> anyhow::Result<()> {
        let workflow = serde_json::from_value(serde_json::json!({
            "name": "Remove file",
            "blocks": [{"kind": "update", "next": 1}, {"kind": "delete_file"}]
        }))?;
        let config = FakerConfig { workflow: Some(Arc::new(workflow)), ..FakerConfig::default() };
        let mut stats = RatioFaker::stats_from_config(&config);
        stats.state = FakerState::Stopped;
        stats.stop_condition_met = true;
        stats.post_stop_action = PostStopAction::DeleteInstance;
        stats.delete_torrent_file = true;
        stats.total_seed_time = Duration::from_hours(30);

        let runtime = runtime_from_stats(&stats);
        let restored = stats_from_runtime(&runtime, stats.state, PostStopAction::Idle);
        assert!(restored.stop_condition_met);
        assert!(restored.delete_torrent_file);
        assert_eq!(restored.total_seed_time, Duration::from_hours(30));
        assert_eq!(restored.post_stop_action, PostStopAction::DeleteInstance);

        let legacy = PersistedRuntime { post_stop_action: None, ..runtime };
        let fallback = stats_from_runtime(&legacy, stats.state, PostStopAction::Idle);
        assert_eq!(fallback.post_stop_action, PostStopAction::Idle);
        Ok(())
    }
}
