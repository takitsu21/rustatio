//! Shared MCP request types and id/tag normalization.

use rustatio_core::{InstancePatch, PresetSettings};
use schemars::JsonSchema;
use serde::Deserialize;

/// Maximum number of instance ids accepted by a single batch call.
pub const MAX_BATCH_SIZE: usize = 100;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListInstancesInput {
    /// Filter by instance state, for example `running` or `idle`.
    pub state: Option<String>,
    /// Case-insensitive substring match against the torrent name.
    pub name: Option<String>,
    /// Exact tag match (case-insensitive).
    pub tag: Option<String>,
    /// Maximum number of instances to return, up to 200.
    pub limit: Option<u32>,
    /// Number of matching instances to skip.
    pub offset: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetInstanceInput {
    /// Instance id returned by `list_instances` or `add_torrent`.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddTorrentInput {
    /// Path to a `.torrent` file on the Rustatio host.
    pub path: Option<String>,
    /// Base64-encoded `.torrent` contents, for files on the caller's machine.
    pub base64: Option<String>,
    /// Optional settings applied when the instance is created.
    pub settings: Option<InstancePatch>,
    /// Tags to assign to the new instance.
    pub tags: Option<Vec<String>>,
    /// Start the instance immediately after adding it.
    pub start: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BatchInput {
    /// Instance ids to act on.
    pub ids: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateInstancesInput {
    /// Instance ids to update.
    pub ids: Vec<String>,
    /// Partial configuration and/or tag update.
    pub settings: InstancePatch,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteInstancesInput {
    /// Instance ids to delete.
    pub ids: Vec<String>,
    /// Must be `true` to confirm the destructive operation.
    pub confirm: bool,
    /// Allow deleting watch-folder instances. Defaults to `false`.
    pub force: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetLogsInput {
    /// Filter by exact log level: error, warn, info, debug, or trace.
    pub level: Option<String>,
    /// Case-insensitive substring match against the message.
    pub contains: Option<String>,
    /// Maximum number of records to return, up to 500.
    pub limit: Option<u32>,
    /// Number of matching records to skip.
    pub offset: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WatchFileInput {
    /// Relative filename inside the watch folder, as returned by `list_watch_files`.
    pub filename: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteWatchFileInput {
    /// Relative filename inside the watch folder, as returned by `list_watch_files`.
    pub filename: String,
    /// Must be `true` to confirm deleting the torrent file.
    pub confirm: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WatchConfigInput {
    /// Maximum directory depth to scan. `0` scans without a depth limit.
    pub max_depth: Option<u32>,
    /// Start new watch-folder instances automatically.
    pub auto_start: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateDefaultConfigInput {
    /// Partial configuration update applied to the default configuration.
    pub settings: InstancePatch,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BrowsePathsInput {
    /// Directory path on the Rustatio host. Defaults to `/` on the server.
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PresetInput {
    /// Existing preset id to update. Omit to create a new preset.
    pub id: Option<String>,
    /// Human-readable preset name.
    pub name: String,
    /// Optional description shown in the UI.
    pub description: Option<String>,
    /// Optional icon key used by the UI.
    pub icon: Option<String>,
    /// Settings stored by the preset.
    pub settings: PresetSettings,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeletePresetInput {
    /// Preset id to delete.
    pub id: String,
    /// Must be `true` to confirm deleting the preset.
    pub confirm: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetDefaultPresetInput {
    /// Custom preset id to use as the default.
    pub id: String,
}

/// Normalize string instance ids, rejecting empty or oversized batches.
pub fn normalize_ids(ids: &[String]) -> Result<Vec<String>, String> {
    if ids.is_empty() {
        return Err("ids must contain at least one instance id".to_string());
    }
    if ids.len() > MAX_BATCH_SIZE {
        return Err(format!("at most {MAX_BATCH_SIZE} ids can be processed at once"));
    }

    let mut normalized = Vec::with_capacity(ids.len());
    for id in ids {
        let id = id.trim();
        if id.is_empty() {
            return Err("ids must not contain empty strings".to_string());
        }
        if !normalized.iter().any(|existing| existing == id) {
            normalized.push(id.to_string());
        }
    }
    Ok(normalized)
}

/// Parse desktop instance ids as unsigned integers, rejecting empty or invalid values.
pub fn parse_ids(ids: &[String]) -> Result<Vec<u32>, String> {
    if ids.is_empty() {
        return Err("`ids` must contain at least one instance id".to_string());
    }

    if ids.len() > MAX_BATCH_SIZE {
        return Err(format!("`ids` is limited to {MAX_BATCH_SIZE} entries"));
    }

    let mut parsed = Vec::with_capacity(ids.len());
    for id in ids {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err("Instance ids must not be empty".to_string());
        }

        let parsed_id =
            trimmed.parse::<u32>().map_err(|_| format!("Invalid instance id: {trimmed}"))?;
        if !parsed.contains(&parsed_id) {
            parsed.push(parsed_id);
        }
    }

    Ok(parsed)
}

/// Trim tags, drop empty values, and remove duplicates while preserving order.
pub fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut normalized = Vec::with_capacity(tags.len());
    for tag in tags {
        let tag = tag.trim();
        if !tag.is_empty() && !normalized.iter().any(|existing| existing == tag) {
            normalized.push(tag.to_string());
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::{normalize_ids, normalize_tags, parse_ids};

    #[test]
    fn ids_are_trimmed_and_deduplicated() {
        let ids = vec![" a ".to_string(), "a".to_string(), "b".to_string()];

        assert_eq!(normalize_ids(&ids), Ok(vec!["a".to_string(), "b".to_string()]));
    }

    #[test]
    fn empty_id_list_is_rejected() {
        assert!(normalize_ids(&[]).is_err());
        assert!(normalize_ids(&[" ".to_string()]).is_err());
    }

    #[test]
    fn parse_ids_trims_and_deduplicates() {
        let ids = vec![" 3 ".to_string(), "5".to_string(), "3".to_string()];

        assert_eq!(parse_ids(&ids), Ok(vec![3, 5]));
    }

    #[test]
    fn parse_ids_rejects_empty_and_invalid_values() {
        assert!(parse_ids(&[]).is_err());
        assert!(parse_ids(&[String::new()]).is_err());
        assert!(parse_ids(&["abc".to_string()]).is_err());
    }

    #[test]
    fn normalize_tags_drops_empty_and_duplicates() {
        let tags =
            vec![" alpha ".to_string(), "alpha".to_string(), String::new(), "beta".to_string()];

        assert_eq!(normalize_tags(&tags), vec!["alpha".to_string(), "beta".to_string()]);
    }
}
