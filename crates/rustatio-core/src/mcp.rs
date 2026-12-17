//! Partial-instance updates shared by the MCP integrations.
//!
//! `InstancePatch` intentionally mirrors [`FakerConfig`] with every field
//! optional. Missing fields are left untouched, which makes it safe for agents
//! to change one setting without resetting the rest of the instance.

use crate::faker::{FakerConfig, PostStopAction};
use crate::torrent::ClientType;
use crate::validation::{
    validate_percentage, validate_port, validate_rate, validate_update_interval,
};
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

/// Error returned when a patch contains invalid values.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0}")]
pub struct PatchError(String);

impl PatchError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// A partial update for an existing faker configuration.
///
/// Optional configuration values use `Option<Option<T>>` so callers can tell
/// the difference between an omitted field and an explicit `null`:
///
/// - omitted: leave the current value unchanged
/// - `null`: clear an optional value
/// - value: replace the current value
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[allow(clippy::option_option)] // Missing, null, and present are distinct patch states.
pub struct InstancePatch {
    pub upload_rate: Option<f64>,
    pub download_rate: Option<f64>,
    pub port: Option<u16>,
    pub vpn_port_sync: Option<bool>,
    pub client_type: Option<ClientType>,
    #[serde(default, deserialize_with = "deserialize_some")]
    pub client_version: Option<Option<String>>,
    pub initial_uploaded: Option<u64>,
    pub initial_downloaded: Option<u64>,
    pub completion_percent: Option<f64>,
    pub num_want: Option<u32>,
    pub randomize_rates: Option<bool>,
    pub random_range_percent: Option<f64>,
    pub randomize_ratio: Option<bool>,
    pub random_ratio_range_percent: Option<f64>,
    #[serde(default, deserialize_with = "deserialize_some")]
    pub stop_at_ratio: Option<Option<f64>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    pub stop_at_uploaded: Option<Option<u64>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    pub stop_at_downloaded: Option<Option<u64>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    pub stop_at_seed_time: Option<Option<u64>>,
    pub idle_when_no_leechers: Option<bool>,
    pub idle_when_no_seeders: Option<bool>,
    pub scrape_interval: Option<u64>,
    pub update_interval_seconds: Option<u64>,
    pub progressive_rates: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_some")]
    pub target_upload_rate: Option<Option<f64>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    pub target_download_rate: Option<Option<f64>>,
    pub progressive_duration: Option<u64>,
    pub post_stop_action: Option<PostStopAction>,
    /// Apply a workflow copy. Null restores legacy stop conditions; clear `stop_at_*` too for no automation.
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
    pub workflow: Option<Option<crate::workflow::Workflow>>,
    /// Replacement tag list. `None` leaves tags unchanged; `Some([])` clears them.
    pub tags: Option<Vec<String>>,
}

impl InstancePatch {
    /// Apply this patch to `config`, leaving omitted fields unchanged.
    pub fn apply(&self, config: &mut FakerConfig) -> Result<(), PatchError> {
        self.validate()?;

        if let Some(value) = self.upload_rate {
            config.upload_rate = value;
        }
        if let Some(value) = self.download_rate {
            config.download_rate = value;
        }
        if let Some(value) = self.port {
            config.port = value;
        }
        if let Some(value) = self.vpn_port_sync {
            config.vpn_port_sync = value;
        }
        if let Some(value) = self.client_type {
            config.client_type = value;
        }
        if let Some(value) = self.client_version.as_ref() {
            config.client_version.clone_from(value);
        }
        if let Some(value) = self.initial_uploaded {
            config.initial_uploaded = value;
        }
        if let Some(value) = self.initial_downloaded {
            config.initial_downloaded = value;
        }
        if let Some(value) = self.completion_percent {
            config.completion_percent = value;
        }
        if let Some(value) = self.num_want {
            config.num_want = value;
        }
        if let Some(value) = self.randomize_rates {
            config.randomize_rates = value;
        }
        if let Some(value) = self.random_range_percent {
            config.random_range_percent = value;
        }
        if let Some(value) = self.randomize_ratio {
            config.randomize_ratio = value;
        }
        if let Some(value) = self.random_ratio_range_percent {
            config.random_ratio_range_percent = value;
        }
        if let Some(value) = self.stop_at_ratio {
            config.stop_at_ratio = value;
        }
        if let Some(value) = self.stop_at_uploaded {
            config.stop_at_uploaded = value;
        }
        if let Some(value) = self.stop_at_downloaded {
            config.stop_at_downloaded = value;
        }
        if let Some(value) = self.stop_at_seed_time {
            config.stop_at_seed_time = value;
        }
        if let Some(value) = self.idle_when_no_leechers {
            config.idle_when_no_leechers = value;
        }
        if let Some(value) = self.idle_when_no_seeders {
            config.idle_when_no_seeders = value;
        }
        if let Some(value) = self.scrape_interval {
            config.scrape_interval = value;
        }
        if let Some(value) = self.update_interval_seconds {
            config.update_interval_seconds = value;
        }
        if let Some(value) = self.progressive_rates {
            config.progressive_rates = value;
        }
        if let Some(value) = self.target_upload_rate {
            config.target_upload_rate = value;
        }
        if let Some(value) = self.target_download_rate {
            config.target_download_rate = value;
        }
        if let Some(value) = self.progressive_duration {
            config.progressive_duration = value;
        }
        if let Some(value) = self.post_stop_action {
            config.post_stop_action = value;
        }
        if let Some(value) = &self.workflow {
            config.workflow = value.clone().map(std::sync::Arc::new);
        }

        if self.stop_at_ratio.is_some()
            || self.randomize_ratio.is_some()
            || self.random_ratio_range_percent.is_some()
        {
            // The faker recomputes this from the new ratio settings.
            config.effective_stop_at_ratio = None;
        }

        Ok(())
    }

    /// Whether this patch contains any configuration change (ignoring tags).
    pub fn has_config_changes(&self) -> bool {
        let mut config = self.clone();
        config.tags = None;
        config != Self::default()
    }

    /// Normalize tags for storage, removing empty and duplicate entries.
    pub fn normalized_tags(&self) -> Option<Vec<String>> {
        self.tags.as_ref().map(|tags| {
            let mut normalized = Vec::with_capacity(tags.len());
            for tag in tags {
                let tag = tag.trim();
                if !tag.is_empty() && !normalized.iter().any(|existing| existing == tag) {
                    normalized.push(tag.to_string());
                }
            }
            normalized
        })
    }

    fn validate(&self) -> Result<(), PatchError> {
        if let Some(rate) = self.upload_rate {
            validate_rate(rate, "upload_rate")
                .map_err(|error| PatchError::new(error.to_string()))?;
        }
        if let Some(rate) = self.download_rate {
            validate_rate(rate, "download_rate")
                .map_err(|error| PatchError::new(error.to_string()))?;
        }
        if let Some(port) = self.port {
            validate_port(port).map_err(|error| PatchError::new(error.to_string()))?;
        }
        if let Some(percent) = self.completion_percent {
            validate_percentage(percent, "completion_percent")
                .map_err(|error| PatchError::new(error.to_string()))?;
        }
        if let Some(percent) = self.random_range_percent {
            validate_percentage(percent, "random_range_percent")
                .map_err(|error| PatchError::new(error.to_string()))?;
        }
        if let Some(percent) = self.random_ratio_range_percent {
            validate_percentage(percent, "random_ratio_range_percent")
                .map_err(|error| PatchError::new(error.to_string()))?;
        }
        if let Some(interval) = self.update_interval_seconds {
            validate_update_interval(interval)
                .map_err(|error| PatchError::new(error.to_string()))?;
        }
        if let Some(interval) = self.scrape_interval {
            if interval == 0 {
                return Err(PatchError::new("scrape_interval must be at least 1"));
            }
        }
        if let Some(count) = self.num_want {
            if count > 2000 {
                return Err(PatchError::new("num_want must be at most 2000"));
            }
        }
        if let Some(duration) = self.progressive_duration {
            if duration == 0 {
                return Err(PatchError::new("progressive_duration must be at least 1"));
            }
        }
        if let Some(ratio) = self.stop_at_ratio.flatten() {
            if !ratio.is_finite() || ratio < 0.0 {
                return Err(PatchError::new("stop_at_ratio must be a finite non-negative number"));
            }
        }
        if let Some(rate) = self.target_upload_rate.flatten() {
            validate_rate(rate, "target_upload_rate")
                .map_err(|error| PatchError::new(error.to_string()))?;
        }
        if let Some(rate) = self.target_download_rate.flatten() {
            validate_rate(rate, "target_download_rate")
                .map_err(|error| PatchError::new(error.to_string()))?;
        }
        Ok(())
    }
}

/// Deserialize an optional value while preserving an explicit JSON `null`.
#[allow(clippy::option_option)]
fn deserialize_some<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn workflow_patch_replaces_preserves_and_clears() -> Result<(), Box<dyn std::error::Error>> {
        let mut config = FakerConfig::default();
        let patch: InstancePatch = serde_json::from_value(json!({"workflow":{
            "name":"Pause", "blocks":[{"kind":"update","next":1},{"kind":"idle"}]
        }}))?;
        assert!(patch.has_config_changes());
        patch.apply(&mut config)?;
        InstancePatch::default().apply(&mut config)?;
        assert!(config.workflow.is_some());
        assert!(matches!(
            serde_json::from_value::<InstancePatch>(json!({"workflow":{
                "name":"Loop", "blocks":[{"kind":"update","next":0},{"kind":"idle"}]
            }})),
            Err(serde_json::Error { .. })
        ));
        let clear: InstancePatch = serde_json::from_value(json!({"workflow": null}))?;
        clear.apply(&mut config)?;
        assert!(config.workflow.is_none());
        Ok(())
    }

    #[test]
    fn empty_patch_keeps_config_unchanged() {
        let original = FakerConfig::default();
        let mut config = original.clone();
        let patch = InstancePatch::default();

        let result = patch.apply(&mut config);

        assert!(result.is_ok());
        assert_eq!(config, original);
        assert!(!patch.has_config_changes());
    }

    #[test]
    fn partial_patch_only_changes_given_fields() {
        let original = FakerConfig::default();
        let mut config = original.clone();
        let patch: InstancePatch = serde_json::from_value(json!({
            "upload_rate": 42.0,
            "stop_at_ratio": 2.5
        }))
        .expect("patch should deserialize");

        let result = patch.apply(&mut config);

        assert!(result.is_ok());
        assert_eq!(config.upload_rate, 42.0);
        assert_eq!(config.stop_at_ratio, Some(2.5));
        assert_eq!(config.download_rate, original.download_rate);
        assert_eq!(config.port, original.port);
        assert!(patch.has_config_changes());
    }

    #[test]
    fn explicit_null_clears_optional_value() {
        let mut config = FakerConfig {
            client_version: Some("1.2.3".to_string()),
            stop_at_ratio: Some(3.0),
            ..Default::default()
        };
        let patch: InstancePatch = serde_json::from_value(json!({
            "client_version": null,
            "stop_at_ratio": null
        }))
        .expect("patch should deserialize");

        let result = patch.apply(&mut config);

        assert!(result.is_ok());
        assert_eq!(config.client_version, None);
        assert_eq!(config.stop_at_ratio, None);
    }

    #[test]
    fn omitted_optional_value_is_not_cleared() {
        let mut config = FakerConfig {
            client_version: Some("1.2.3".to_string()),
            stop_at_ratio: Some(3.0),
            ..Default::default()
        };
        let patch: InstancePatch =
            serde_json::from_value(json!({})).expect("patch should deserialize");

        let result = patch.apply(&mut config);

        assert!(result.is_ok());
        assert_eq!(config.client_version, Some("1.2.3".to_string()));
        assert_eq!(config.stop_at_ratio, Some(3.0));
    }

    #[test]
    fn ratio_change_clears_effective_stop_ratio() {
        let mut config = FakerConfig { effective_stop_at_ratio: Some(1.5), ..Default::default() };
        let patch: InstancePatch = serde_json::from_value(json!({"stop_at_ratio": 2.0}))
            .expect("patch should deserialize");

        let result = patch.apply(&mut config);

        assert!(result.is_ok());
        assert_eq!(config.stop_at_ratio, Some(2.0));
        assert_eq!(config.effective_stop_at_ratio, None);
    }

    #[test]
    fn tags_are_normalized() {
        let patch: InstancePatch = serde_json::from_value(json!({
            "tags": ["  linux ", "linux", "", "seed"]
        }))
        .expect("patch should deserialize");

        assert_eq!(patch.normalized_tags(), Some(vec!["linux".to_string(), "seed".to_string()]));
        assert!(!patch.has_config_changes());
    }

    #[test]
    fn empty_tag_list_clears_tags() {
        let patch: InstancePatch =
            serde_json::from_value(json!({"tags": []})).expect("patch should deserialize");

        assert_eq!(patch.normalized_tags(), Some(Vec::new()));
        assert!(!patch.has_config_changes());
    }

    #[test]
    fn rejects_invalid_values() {
        for value in [
            json!({"upload_rate": -1.0}),
            json!({"port": 80}),
            json!({"completion_percent": 101.0}),
            json!({"update_interval_seconds": 0}),
            json!({"num_want": 2001}),
            json!({"progressive_duration": 0}),
            json!({"stop_at_ratio": -1.0}),
        ] {
            let patch: InstancePatch = serde_json::from_value(value).expect("patch should parse");
            let mut config = FakerConfig::default();
            assert!(matches!(patch.apply(&mut config), Err(PatchError(_))));
        }
    }

    #[test]
    fn rejects_unknown_fields() {
        let result = serde_json::from_value::<InstancePatch>(json!({"not_a_field": true}));

        assert!(result.is_err());
    }

    #[cfg(feature = "mcp")]
    #[test]
    fn patch_has_json_schema() {
        let schema = schemars::schema_for!(InstancePatch);
        let json = serde_json::to_value(schema).expect("schema should serialize");

        assert_eq!(json.get("type").and_then(|value| value.as_str()), Some("object"));
        assert!(json.get("properties").is_some());
    }
}
