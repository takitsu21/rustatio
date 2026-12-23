//! Preset validation and safety guidance shared by MCP hosts.

use crate::inputs::{DeletePresetInput, PresetInput, SetDefaultPresetInput};
use async_trait::async_trait;
use rustatio_core::faker::PresetSettings;
use rustatio_core::validation::{
    validate_percentage, validate_port, validate_rate, validate_update_interval,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Canonical safety guidance shown to agents and linked from the docs.
pub const PRESET_GUIDELINES: &str = include_str!("presets.md");

/// Create a fresh custom-preset id.
pub fn new_preset_id() -> String {
    format!("custom-{}", nanoid::nanoid!(10))
}

/// Current UTC timestamp in the ISO format used by the UI.
pub fn now_iso8601() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Custom preset as stored in the state files and sent to the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema), schema(as = CustomPreset))]
pub struct PresetRecord {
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
    #[cfg_attr(feature = "utoipa", schema(value_type = Object))]
    pub settings: PresetSettings,
}

/// Default preset as stored in the state files and sent to the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema), schema(as = DefaultPreset))]
pub struct DefaultRecord {
    pub id: String,
    pub name: String,
    #[cfg_attr(feature = "utoipa", schema(value_type = Object))]
    pub settings: PresetSettings,
}

/// Storage operations needed by the shared preset CRUD helpers.
#[async_trait]
pub trait PresetStore: Send + Sync {
    async fn list(&self) -> Vec<PresetRecord>;
    async fn upsert(&self, preset: PresetRecord) -> Result<(), String>;
    async fn delete(&self, id: &str) -> Result<(), String>;
    async fn get_default(&self) -> Option<DefaultRecord>;
    async fn set_default(&self, preset: Option<DefaultRecord>) -> Result<(), String>;
}

/// Validate and persist a custom preset, returning the host-compatible payload.
pub async fn save_preset(store: &dyn PresetStore, input: &PresetInput) -> Result<Value, String> {
    validate_preset(input)?;

    let existing_id = input.id.as_deref().map(str::trim);
    let existing =
        store.list().await.into_iter().find(|preset| existing_id.is_some_and(|id| preset.id == id));
    let preset = build_preset(input, existing.as_ref());

    store.upsert(preset.clone()).await?;
    Ok(json!({ "preset": preset }))
}

/// Delete a custom preset and clear the default when it referenced that preset.
pub async fn delete_preset(
    store: &dyn PresetStore,
    input: &DeletePresetInput,
) -> Result<Value, String> {
    if !input.confirm {
        return Err("Deleting a preset requires confirm=true".to_string());
    }
    let id = input.id.trim();
    if id.is_empty() {
        return Err("Preset id must not be empty".to_string());
    }

    store.delete(id).await?;
    if store.get_default().await.is_some_and(|preset| preset.id == id) {
        store.set_default(None).await?;
    }

    Ok(json!({ "deleted": id }))
}

/// Return the currently configured default preset payload.
pub async fn get_default_preset(store: &dyn PresetStore) -> Value {
    json!({ "preset": store.get_default().await })
}

/// Resolve a saved custom preset and make it the default.
pub async fn set_default_preset(
    store: &dyn PresetStore,
    input: &SetDefaultPresetInput,
) -> Result<Value, String> {
    let id = input.id.trim();
    let preset = store
        .list()
        .await
        .into_iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| format!("Preset {id} not found"))?;
    let default = default_from_preset(&preset);
    store.set_default(Some(default.clone())).await?;
    Ok(json!({ "preset": default }))
}

/// Clear the default preset.
pub async fn clear_default_preset(store: &dyn PresetStore) -> Result<Value, String> {
    store.set_default(None).await?;
    Ok(json!({ "cleared": true }))
}

/// Build a complete preset, preserving fields omitted by an update.
pub fn build_preset(input: &PresetInput, existing: Option<&PresetRecord>) -> PresetRecord {
    let id = input
        .id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map_or_else(new_preset_id, ToString::to_string);
    let description = input
        .description
        .clone()
        .or_else(|| existing.map(|preset| preset.description.clone()))
        .unwrap_or_else(|| "Custom preset created through MCP.".to_string());
    let icon = input
        .icon
        .clone()
        .or_else(|| existing.map(|preset| preset.icon.clone()))
        .unwrap_or_else(|| "star".to_string());
    let created_at = existing.map_or_else(now_iso8601, |preset| preset.created_at.clone());

    PresetRecord {
        id,
        name: input.name.trim().to_string(),
        description,
        icon,
        custom: true,
        created_at,
        settings: input.settings.clone(),
    }
}

/// Build the default-preset record from a saved custom preset.
pub fn default_from_preset(preset: &PresetRecord) -> DefaultRecord {
    DefaultRecord {
        id: preset.id.clone(),
        name: preset.name.clone(),
        settings: preset.settings.clone(),
    }
}

/// Validate a preset before it is stored.
pub fn validate_preset(input: &PresetInput) -> Result<(), String> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err("Preset name must not be empty".to_string());
    }
    if name.chars().count() > 80 {
        return Err("Preset name must be at most 80 characters".to_string());
    }
    if input.description.as_deref().is_some_and(|value| value.len() > 1000) {
        return Err("Preset description must be at most 1000 characters".to_string());
    }
    if input.icon.as_deref().is_some_and(|value| value.len() > 64) {
        return Err("Preset icon must be at most 64 characters".to_string());
    }
    if input.id.as_deref().is_some_and(|value| value.trim().is_empty()) {
        return Err("Preset id must not be empty when provided".to_string());
    }
    if input.id.as_deref().is_some_and(|value| value.len() > 100) {
        return Err("Preset id must be at most 100 characters".to_string());
    }

    validate_settings(&input.settings)
}

/// Validate the numeric settings that can affect tracker traffic or stop behavior.
pub fn validate_settings(settings: &PresetSettings) -> Result<(), String> {
    if let Some(value) = settings.upload_rate {
        validate_rate(value, "rate").map_err(|error| format!("Invalid upload rate: {error}"))?;
    }
    if let Some(value) = settings.download_rate {
        validate_rate(value, "rate").map_err(|error| format!("Invalid download rate: {error}"))?;
    }
    if let Some(value) = settings.target_upload_rate {
        validate_rate(value, "rate")
            .map_err(|error| format!("Invalid target upload rate: {error}"))?;
    }
    if let Some(value) = settings.target_download_rate {
        validate_rate(value, "rate")
            .map_err(|error| format!("Invalid target download rate: {error}"))?;
    }
    if let Some(value) = settings.port {
        validate_port(value).map_err(|error| format!("Invalid port: {error}"))?;
    }
    if let Some(value) = settings.completion_percent {
        validate_percentage(value, "percentage")
            .map_err(|error| format!("Invalid completion percentage: {error}"))?;
    }
    if let Some(value) = settings.random_range_percent {
        validate_percentage(value, "percentage")
            .map_err(|error| format!("Invalid random rate range: {error}"))?;
    }
    if let Some(value) = settings.random_ratio_range_percent {
        validate_percentage(value, "percentage")
            .map_err(|error| format!("Invalid random ratio range: {error}"))?;
    }
    if let Some(value) = settings.update_interval_seconds {
        validate_update_interval(value)
            .map_err(|error| format!("Invalid update interval: {error}"))?;
    }
    if let Some(value) = settings.stop_at_ratio {
        if !value.is_finite() || value < 0.0 || value > 1000.0 {
            return Err("stopAtRatio must be between 0 and 1000".to_string());
        }
    }
    if let Some(value) = settings.stop_at_uploaded_gb {
        if !value.is_finite() || !(0.0..=1_000_000.0).contains(&value) {
            return Err("stopAtUploadedGB must be between 0 and 1,000,000".to_string());
        }
    }
    if let Some(value) = settings.stop_at_downloaded_gb {
        if !value.is_finite() || !(0.0..=1_000_000.0).contains(&value) {
            return Err("stopAtDownloadedGB must be between 0 and 1,000,000".to_string());
        }
    }
    if let Some(value) = settings.stop_at_seed_time_hours {
        if !value.is_finite() || !(0.0..=8760.0).contains(&value) {
            return Err("stopAtSeedTimeHours must be between 0 and 8760".to_string());
        }
    }
    if let Some(value) = settings.progressive_duration_hours {
        if !value.is_finite() || !(0.0..=8760.0).contains(&value) {
            return Err("progressiveDurationHours must be between 0 and 8760".to_string());
        }
    }
    if let Some(value) = settings.post_stop_action.as_deref() {
        if !matches!(value, "idle" | "stop_seeding" | "delete_instance") {
            return Err("postStopAction must be idle, stop_seeding, or delete_instance".to_string());
        }
    }
    Ok(())
}

/// Safety guidance for agents creating presets.
pub fn guidelines_value() -> Value {
    json!({
        "version": 1,
        "summary": "Prefer realistic rates and conservative stop conditions. Presets are traffic profiles, not proof-of-work settings.",
        "markdown": PRESET_GUIDELINES,
        "recommended": {
            "uploadRate": { "min": 10, "typical": 50, "max": 1000 },
            "downloadRate": { "min": 0, "typical": 0, "max": 2000 },
            "completionPercent": { "min": 0, "typical": 100, "max": 100 },
            "randomRangePercent": { "min": 0, "typical": 20, "max": 20 },
            "stopAtRatio": { "min": 0.5, "typical": 2.0, "max": 10.0 },
            "updateIntervalSeconds": { "min": 5, "typical": 5, "max": 60 }
        },
        "hardLimits": {
            "uploadRate": 1_000_000,
            "downloadRate": 1_000_000,
            "stopAtRatio": 1000,
            "stopAtSeedTimeHours": 8760,
            "progressiveDurationHours": 8760
        },
        "rules": [
            "Ratio is uploaded divided by downloaded: upload builds it, download lowers it.",
            "For ratio building set downloadRate to 0; if downloading, keep it below uploadRate.",
            "Keep upload and download rates at or below what the local connection can sustain.",
            "Use stopAtRatio between 0.5 and 10; values above 10 are usually unrealistic.",
            "Use completionPercent below 100 only when intentionally testing partial-torrent behavior.",
            "Set stopAtSeedTimeHours to 24 or less for short-lived presets.",
            "Prefer idle or stop_seeding post-stop actions over delete_instance.",
            "Do not use presets to evade tracker limits or abuse other peers."
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::{
        build_preset, clear_default_preset, default_from_preset, delete_preset, get_default_preset,
        guidelines_value, save_preset, set_default_preset, validate_preset, DefaultRecord,
        PresetRecord, PresetStore,
    };
    use crate::inputs::{DeletePresetInput, PresetInput, SetDefaultPresetInput};
    use async_trait::async_trait;
    use rustatio_core::faker::PresetSettings;

    fn preset(settings: PresetSettings) -> PresetInput {
        PresetInput {
            id: None,
            name: "Safe preset".to_string(),
            description: None,
            icon: None,
            settings,
        }
    }

    #[test]
    fn preset_record_reads_presets_already_on_disk() -> Result<(), serde_json::Error> {
        let saved = serde_json::json!({
            "id": "custom-one", "name": "One", "description": "Mine", "icon": "star",
            "custom": true, "created_at": "2026-03-24T00:00:00Z", "settings": {}
        });
        let record: PresetRecord = serde_json::from_value(saved.clone())?;
        let written = serde_json::to_value(&record)?;
        for key in ["id", "name", "description", "icon", "custom", "created_at"] {
            assert_eq!(written[key], saved[key], "{key} must keep its name and value");
        }

        // Presets exported by the UI use camelCase and may leave fields out.
        let minimal: PresetRecord = serde_json::from_value(serde_json::json!({
            "id": "custom-two", "name": "Two", "createdAt": "2026-03-24T00:00:00Z", "settings": {}
        }))?;
        assert_eq!(minimal.created_at, "2026-03-24T00:00:00Z");
        assert_eq!(minimal.description, "");
        assert!(!minimal.custom);
        Ok(())
    }

    #[test]
    fn rejects_empty_names() {
        let input = PresetInput {
            id: None,
            name: " ".to_string(),
            description: None,
            icon: None,
            settings: PresetSettings::default(),
        };

        assert!(validate_preset(&input).is_err());
    }

    #[test]
    fn rejects_extreme_stop_ratio() {
        let input =
            preset(PresetSettings { stop_at_ratio: Some(1001.0), ..PresetSettings::default() });

        assert!(validate_preset(&input).is_err());
    }

    #[test]
    fn rejects_unknown_post_stop_action() {
        let input = preset(PresetSettings {
            post_stop_action: Some("explode".to_string()),
            ..PresetSettings::default()
        });

        assert!(validate_preset(&input).is_err());
    }

    #[test]
    fn guidelines_include_safe_ranges() {
        let value = guidelines_value();

        assert_eq!(value["recommended"]["stopAtRatio"]["max"], 10.0);
        assert_eq!(value["recommended"]["downloadRate"]["typical"], 0);
        assert!(value["rules"].as_array().is_some_and(|rules| !rules.is_empty()));
        assert!(value["markdown"]
            .as_str()
            .is_some_and(|markdown| markdown.contains("stopAtRatio")
                && markdown.contains("\"downloadRate\": 0")
                && markdown.contains("1,000,000")));
    }

    #[test]
    fn accepts_default_preset() {
        let input = preset(PresetSettings {
            post_stop_action: Some("idle".to_string()),
            ..PresetSettings::default()
        });

        assert!(validate_preset(&input).is_ok());
    }

    #[test]
    fn builds_preset_with_defaults_and_trims_name() {
        let input = PresetInput {
            id: None,
            name: "  Balanced  ".to_string(),
            description: None,
            icon: None,
            settings: PresetSettings::default(),
        };

        let record = build_preset(&input, None);

        assert_ne!(record.id, "");
        assert_eq!(record.name, "Balanced");
        assert_eq!(record.description, "Custom preset created through MCP.");
        assert_eq!(record.icon, "star");
        assert!(record.custom);
        assert_ne!(record.created_at, "");
    }

    #[test]
    fn update_preserves_metadata_omitted_by_the_caller() {
        let existing = PresetRecord {
            id: "custom-1".to_string(),
            name: "Old".to_string(),
            description: "Keep me".to_string(),
            icon: "scale".to_string(),
            custom: true,
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            settings: PresetSettings::default(),
        };
        let input = PresetInput {
            id: Some("custom-1".to_string()),
            name: "New".to_string(),
            description: None,
            icon: None,
            settings: PresetSettings { upload_rate: Some(42.0), ..PresetSettings::default() },
        };

        let record = build_preset(&input, Some(&existing));

        assert_eq!(record.id, "custom-1");
        assert_eq!(record.name, "New");
        assert_eq!(record.description, "Keep me");
        assert_eq!(record.icon, "scale");
        assert_eq!(record.created_at, existing.created_at);
        assert_eq!(record.settings.upload_rate, Some(42.0));
    }

    #[test]
    fn default_preset_copies_id_name_and_settings() {
        let record = PresetRecord {
            id: "custom-1".to_string(),
            name: "Balanced".to_string(),
            description: "Desc".to_string(),
            icon: "star".to_string(),
            custom: true,
            created_at: "now".to_string(),
            settings: PresetSettings { upload_rate: Some(10.0), ..PresetSettings::default() },
        };

        let default = default_from_preset(&record);

        assert_eq!(default.id, "custom-1");
        assert_eq!(default.name, "Balanced");
        assert_eq!(default.settings.upload_rate, Some(10.0));
    }

    struct FakeStore {
        presets: tokio::sync::Mutex<Vec<PresetRecord>>,
        default: tokio::sync::Mutex<Option<DefaultRecord>>,
    }

    impl FakeStore {
        fn new() -> Self {
            Self {
                presets: tokio::sync::Mutex::new(Vec::new()),
                default: tokio::sync::Mutex::new(None),
            }
        }
    }

    #[async_trait]
    impl PresetStore for FakeStore {
        async fn list(&self) -> Vec<PresetRecord> {
            self.presets.lock().await.clone()
        }

        async fn upsert(&self, preset: PresetRecord) -> Result<(), String> {
            let mut presets = self.presets.lock().await;
            if let Some(existing) = presets.iter_mut().find(|item| item.id == preset.id) {
                *existing = preset;
            } else {
                presets.push(preset);
            }
            Ok(())
        }

        async fn delete(&self, id: &str) -> Result<(), String> {
            self.presets.lock().await.retain(|preset| preset.id != id);
            Ok(())
        }

        async fn get_default(&self) -> Option<DefaultRecord> {
            self.default.lock().await.clone()
        }

        async fn set_default(&self, preset: Option<DefaultRecord>) -> Result<(), String> {
            *self.default.lock().await = preset;
            Ok(())
        }
    }

    #[tokio::test]
    async fn shared_preset_crud_matches_host_contract() -> Result<(), String> {
        let store = FakeStore::new();
        let input = PresetInput {
            id: None,
            name: "  Balanced  ".to_string(),
            description: None,
            icon: None,
            settings: PresetSettings { upload_rate: Some(42.0), ..PresetSettings::default() },
        };

        let saved = save_preset(&store, &input).await?;
        let id = saved["preset"]["id"]
            .as_str()
            .ok_or_else(|| "preset id missing".to_string())?
            .to_string();
        assert_eq!(saved["preset"]["name"], "Balanced");
        assert_eq!(saved["preset"]["description"], "Custom preset created through MCP.");
        assert_eq!(saved["preset"]["custom"], true);
        assert_eq!(store.list().await.len(), 1);

        let update = PresetInput {
            id: Some(id.clone()),
            name: "Updated".to_string(),
            description: Some("Kept".to_string()),
            icon: None,
            settings: PresetSettings { upload_rate: Some(55.0), ..PresetSettings::default() },
        };
        let updated = save_preset(&store, &update).await?;
        assert_eq!(updated["preset"]["id"].as_str(), Some(id.as_str()));
        assert_eq!(updated["preset"]["name"], "Updated");
        assert_eq!(updated["preset"]["description"], "Kept");
        assert_eq!(store.list().await.len(), 1);

        let missing =
            set_default_preset(&store, &SetDefaultPresetInput { id: "missing".to_string() }).await;
        assert!(matches!(missing, Err(error) if error == "Preset missing not found"));

        let default = set_default_preset(&store, &SetDefaultPresetInput { id: id.clone() }).await?;
        assert_eq!(default["preset"]["id"].as_str(), Some(id.as_str()));
        assert_eq!(get_default_preset(&store).await["preset"]["id"].as_str(), Some(id.as_str()));

        let unconfirmed =
            delete_preset(&store, &DeletePresetInput { id: id.clone(), confirm: false }).await;
        assert!(
            matches!(unconfirmed, Err(error) if error == "Deleting a preset requires confirm=true")
        );
        let empty =
            delete_preset(&store, &DeletePresetInput { id: " ".to_string(), confirm: true }).await;
        assert!(matches!(empty, Err(error) if error == "Preset id must not be empty"));

        let deleted =
            delete_preset(&store, &DeletePresetInput { id: id.clone(), confirm: true }).await?;
        assert_eq!(deleted["deleted"].as_str(), Some(id.as_str()));
        assert!(store.list().await.is_empty());
        assert!(store.get_default().await.is_none());
        assert_eq!(get_default_preset(&store).await["preset"], serde_json::Value::Null);

        let cleared = clear_default_preset(&store).await?;
        assert_eq!(cleared["cleared"], true);
        Ok(())
    }

    #[tokio::test]
    async fn shared_save_preset_validates_before_storing() {
        let store = FakeStore::new();
        let invalid = PresetInput {
            id: None,
            name: " ".to_string(),
            description: None,
            icon: None,
            settings: PresetSettings::default(),
        };

        let result = save_preset(&store, &invalid).await;

        assert!(result.is_err());
        assert!(store.list().await.is_empty());
    }
}
