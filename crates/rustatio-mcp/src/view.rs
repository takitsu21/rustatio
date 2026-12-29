//! Pure helpers shared by the MCP host implementations.

use crate::inputs::{GetLogsInput, ListInstancesInput};
use base64::Engine as _;
use rustatio_core::faker::FakerStats;
use rustatio_core::grid::InstanceSummary;
use rustatio_core::logger::recent_logs;
use serde_json::{Value, json};
use std::path::Path;

/// Maximum size of a torrent accepted through MCP.
pub const MAX_TORRENT_BYTES: u64 = 10 * 1024 * 1024;
pub const DEFAULT_LIST_LIMIT: u32 = 50;
pub const MAX_LIST_LIMIT: u32 = 200;
pub const DEFAULT_LOG_LIMIT: u32 = 100;
pub const MAX_LOG_LIMIT: u32 = 500;
pub const MAX_BROWSE_ENTRIES: usize = 500;

/// Serialize stats and remove history arrays that are too large for tool output.
pub fn sanitize_stats(stats: &FakerStats) -> Result<Value, String> {
    let mut value = serde_json::to_value(stats)
        .map_err(|error| format!("Failed to serialize instance stats: {error}"))?;
    if let Value::Object(map) = &mut value {
        for key in
            ["upload_rate_history", "download_rate_history", "ratio_history", "history_timestamps"]
        {
            map.remove(key);
        }
    }
    Ok(value)
}

fn trimmed_filter(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn clamp_limit(limit: Option<u32>, default: u32, max: u32) -> u32 {
    limit.unwrap_or(default).clamp(1, max)
}

fn page_value<T: serde::Serialize>(key: &str, items: Vec<T>, offset: u32, limit: u32) -> Value {
    let total = items.len();
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let count = usize::try_from(limit).unwrap_or(usize::MAX);
    let page: Vec<T> = items.into_iter().skip(start).take(count).collect();
    let has_more = start.saturating_add(page.len()) < total;
    let mut value = serde_json::Map::new();
    value.insert(key.to_string(), json!(page));
    value.insert("total".to_string(), json!(total));
    value.insert("offset".to_string(), json!(offset));
    value.insert("limit".to_string(), json!(limit));
    value.insert("has_more".to_string(), json!(has_more));
    Value::Object(value)
}

/// Filter, sort, and paginate compact instance summaries.
pub fn list_value(mut instances: Vec<InstanceSummary>, input: &ListInstancesInput) -> Value {
    if let Some(state) = trimmed_filter(input.state.as_deref()) {
        instances.retain(|instance| instance.state.eq_ignore_ascii_case(state));
    }
    if let Some(name) = trimmed_filter(input.name.as_deref()) {
        let name = name.to_lowercase();
        instances.retain(|instance| instance.name.to_lowercase().contains(&name));
    }
    if let Some(tag) = trimmed_filter(input.tag.as_deref()) {
        instances.retain(|instance| {
            instance.tags.iter().any(|instance_tag| instance_tag.eq_ignore_ascii_case(tag))
        });
    }

    instances.sort_by(|left, right| {
        right.created_at.cmp(&left.created_at).then_with(|| left.name.cmp(&right.name))
    });

    let limit = clamp_limit(input.limit, DEFAULT_LIST_LIMIT, MAX_LIST_LIMIT);
    page_value("instances", instances, input.offset.unwrap_or(0), limit)
}

/// Filter and paginate recent in-memory log records, newest first.
pub fn log_value(input: &GetLogsInput) -> Value {
    let mut records = recent_logs();

    if let Some(level) = trimmed_filter(input.level.as_deref()) {
        records.retain(|record| record.level.eq_ignore_ascii_case(level));
    }
    if let Some(contains) = trimmed_filter(input.contains.as_deref()) {
        let contains = contains.to_lowercase();
        records.retain(|record| record.message.to_lowercase().contains(&contains));
    }

    records.reverse();

    let limit = clamp_limit(input.limit, DEFAULT_LOG_LIMIT, MAX_LOG_LIMIT);
    page_value("logs", records, input.offset.unwrap_or(0), limit)
}

/// List directories and `.torrent` files below a host path.
pub fn browse_paths(path: &str) -> Result<Value, String> {
    let path = Path::new(path.trim());
    let metadata = std::fs::metadata(path).map_err(|error| format!("Path not found: {error}"))?;
    if !metadata.is_dir() {
        return Err(format!("Not a directory: {}", path.display()));
    }

    let canonical =
        path.canonicalize().map_err(|error| format!("Failed to resolve path: {error}"))?;
    let parent = canonical.parent().map(|value| value.to_string_lossy().to_string());
    let read_dir = std::fs::read_dir(&canonical)
        .map_err(|error| format!("Failed to read directory: {error}"))?;

    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }

        let is_dir = file_type.is_dir();
        if !is_dir && !name.ends_with(".torrent") {
            continue;
        }

        let size = if is_dir { None } else { entry.metadata().ok().map(|value| value.len()) };
        entries.push(json!({
            "name": name,
            "path": entry.path().to_string_lossy(),
            "is_dir": is_dir,
            "size": size,
        }));
    }

    entries.sort_by(|left, right| {
        let left_dir = left["is_dir"].as_bool().unwrap_or(false);
        let right_dir = right["is_dir"].as_bool().unwrap_or(false);
        right_dir.cmp(&left_dir).then_with(|| {
            left["name"]
                .as_str()
                .unwrap_or_default()
                .cmp(right["name"].as_str().unwrap_or_default())
        })
    });

    let truncated = entries.len() > MAX_BROWSE_ENTRIES;
    entries.truncate(MAX_BROWSE_ENTRIES);

    Ok(json!({
        "path": canonical.to_string_lossy(),
        "parent": parent,
        "entries": entries,
        "truncated": truncated,
    }))
}

/// Decode base64 torrent data and enforce the shared size limit.
pub fn decode_torrent_base64(encoded: &str) -> Result<Vec<u8>, String> {
    let encoded = encoded.trim();
    if encoded.is_empty() {
        return Err("base64 torrent data must not be empty".to_string());
    }
    let max_encoded = MAX_TORRENT_BYTES.saturating_mul(4) / 3 + 4;
    if u64::try_from(encoded.len()).unwrap_or(u64::MAX) > max_encoded {
        return Err(format!(
            "Base64 torrent data is larger than the {} MiB limit",
            MAX_TORRENT_BYTES / (1024 * 1024)
        ));
    }

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| format!("Invalid base64 torrent data: {error}"))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_TORRENT_BYTES {
        return Err(format!(
            "Torrent data is larger than the {} MiB limit",
            MAX_TORRENT_BYTES / (1024 * 1024)
        ));
    }
    Ok(bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BatchAction {
    Start,
    Stop,
    Pause,
    Resume,
    Recover,
}

impl BatchAction {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Recover => "recover_tracker",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{browse_paths, decode_torrent_base64, list_value, log_value, sanitize_stats};
    use crate::inputs::{GetLogsInput, ListInstancesInput};
    use rustatio_core::faker::{FakerConfig, PostStopAction, RatioFaker};
    use rustatio_core::grid::InstanceSummary;
    use rustatio_core::logger::record_log;
    use std::error::Error;

    fn summary(id: &str, state: &str, name: &str, tag: &str, created_at: u64) -> InstanceSummary {
        InstanceSummary {
            id: id.to_string(),
            name: name.to_string(),
            info_hash: "hash".to_string(),
            primary_tracker_host: None,
            state: state.to_string(),
            is_tracker_invalid: false,
            tracker_error: None,
            tracker_retry_attempt: 0,
            tracker_retry_at_ms: None,
            tags: vec![tag.to_string()],
            proxy_id: None,
            total_size: 1,
            uploaded: 0,
            downloaded: 0,
            ratio: 0.0,
            current_upload_rate: 0.0,
            current_download_rate: 0.0,
            seeders: 0,
            leechers: 0,
            left: 0,
            torrent_completion: 100.0,
            seed_time_secs: 0,
            source: "manual".to_string(),
            created_at,
            is_idling: false,
            idling_reason: None,
            stop_condition_met: false,
            post_stop_action: PostStopAction::Idle,
            effective_stop_at_ratio: None,
        }
    }

    #[test]
    fn list_value_filters_and_paginates() {
        let summaries = vec![
            summary("1", "running", "Alpha", "seed", 10),
            summary("2", "stopped", "Beta", "seed", 20),
            summary("3", "running", "Gamma", "other", 30),
        ];
        let input = ListInstancesInput {
            state: Some("running".to_string()),
            name: Some("a".to_string()),
            tag: Some("SEED".to_string()),
            limit: Some(1),
            offset: Some(0),
        };

        let value = list_value(summaries, &input);

        assert_eq!(value["total"], 1);
        assert_eq!(value["instances"][0]["id"], "1");
        assert_eq!(value["has_more"], false);
    }

    #[test]
    fn stats_history_is_removed() {
        let stats = RatioFaker::stats_from_config(&FakerConfig::default());
        let value = sanitize_stats(&stats);

        assert!(value.is_ok());
        if let Ok(value) = value {
            assert!(value.get("upload_rate_history").is_none());
            assert!(value.get("history_timestamps").is_none());
        }
    }

    #[test]
    fn base64_decoding_rejects_invalid_and_empty_data() {
        assert!(decode_torrent_base64("not base64!").is_err());
        assert!(decode_torrent_base64(" ").is_err());
    }

    #[test]
    fn log_value_filters_by_level_and_message() {
        let marker = "mcp-log-filter-marker";
        record_log("error", &format!("{marker} first"));
        record_log("info", &format!("{marker} second"));

        let error_logs = log_value(&GetLogsInput {
            level: Some("ERROR".to_string()),
            contains: Some(marker.to_string()),
            limit: Some(10),
            offset: Some(0),
        });
        let all_logs = log_value(&GetLogsInput {
            level: None,
            contains: Some(marker.to_string()),
            limit: Some(1),
            offset: Some(0),
        });

        assert_eq!(error_logs["total"], 1);
        assert_eq!(all_logs["total"], 2);
        assert_eq!(all_logs["logs"].as_array().map(Vec::len), Some(1));
        assert_eq!(all_logs["has_more"], true);
    }

    #[test]
    fn browse_paths_lists_directories_and_torrents_only() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        std::fs::create_dir(temp.path().join("nested"))?;
        std::fs::write(temp.path().join("a.torrent"), b"torrent")?;
        std::fs::write(temp.path().join("notes.txt"), b"notes")?;
        std::fs::write(temp.path().join(".hidden"), b"hidden")?;

        let value = browse_paths(&temp.path().to_string_lossy())?;
        let entries = value["entries"].as_array().ok_or("entries missing")?;

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["name"], "nested");
        assert_eq!(entries[1]["name"], "a.torrent");
        Ok(())
    }
}
