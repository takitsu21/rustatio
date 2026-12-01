//! Preset validation and safety guidance shared by MCP hosts.

use crate::inputs::PresetInput;
use rustatio_core::validation::{
    validate_percentage, validate_port, validate_rate, validate_update_interval,
};
use rustatio_core::PresetSettings;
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

/// Host-independent preset data used to build persisted records.
#[derive(Debug, Clone)]
pub struct PresetRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub custom: bool,
    pub created_at: String,
    pub settings: PresetSettings,
}

/// Host-independent default-preset data.
#[derive(Debug, Clone)]
pub struct DefaultRecord {
    pub id: String,
    pub name: String,
    pub settings: PresetSettings,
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
        build_preset, default_from_preset, guidelines_value, validate_preset, PresetRecord,
    };
    use crate::inputs::PresetInput;
    use rustatio_core::PresetSettings;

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
}
