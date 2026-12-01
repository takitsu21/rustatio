//! Tool implementations shared by the MCP handlers.
//!
//! The MCP layer is a thin, typed facade over the existing server state. These
//! helpers keep per-instance failures out of the MCP transport so a batch can
//! report which ids succeeded without dropping the response.

use crate::api::{middleware, ServerState};
use crate::services::persistence::{CustomPreset, DefaultPreset, InstanceSource, WatchSettings};
use crate::services::{AppState, InstanceInfo, InstanceLifecycle};
use rmcp::model::CallToolResult;
use rustatio_core::{validate_torrent_path, FakerStats, TorrentSummary};
use rustatio_mcp::{
    browse_paths, build_preset, decode_torrent_base64, default_from_preset, guidelines_value,
    normalize_tags, sanitize_stats, validate_preset, AddTorrentInput, BatchAction,
    BrowsePathsInput, DefaultRecord, DeletePresetInput, DeleteWatchFileInput, InstancePatch,
    PresetInput, PresetRecord, SetDefaultPresetInput, UpdateDefaultConfigInput, WatchConfigInput,
    WatchFileInput, MAX_TORRENT_BYTES,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

pub fn tool_ok(value: Value) -> CallToolResult {
    CallToolResult::structured(value)
}

pub fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::structured_error(json!({ "error": message.into() }))
}

pub fn tool_result(result: Result<Value, String>) -> CallToolResult {
    match result {
        Ok(value) => tool_ok(value),
        Err(error) => tool_error(error),
    }
}

pub fn detail_value(info: &InstanceInfo) -> Result<Value, String> {
    let torrent = serde_json::to_value(&info.torrent)
        .map_err(|error| format!("Failed to serialize torrent: {error}"))?;
    let config = serde_json::to_value(&info.config)
        .map_err(|error| format!("Failed to serialize instance config: {error}"))?;
    let stats = sanitize_stats(&info.stats)?;

    Ok(json!({
        "id": info.id,
        "torrent": torrent,
        "config": config,
        "stats": stats,
        "created_at": info.created_at,
        "source": info.source,
        "tags": info.tags,
    }))
}

async fn read_torrent_path(path: &str) -> Result<Vec<u8>, String> {
    let path = validate_torrent_path(path).map_err(|error| error.to_string())?;
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|error| format!("Failed to read torrent metadata: {error}"))?;
    if metadata.len() > MAX_TORRENT_BYTES {
        return Err(format!(
            "Torrent file is larger than the {} MiB limit",
            MAX_TORRENT_BYTES / (1024 * 1024)
        ));
    }
    tokio::fs::read(&path).await.map_err(|error| format!("Failed to read torrent file: {error}"))
}

pub async fn load_torrent(
    path: Option<&str>,
    encoded: Option<&str>,
) -> Result<TorrentSummary, String> {
    let bytes = match (path, encoded) {
        (Some(_), Some(_)) => {
            return Err("Provide exactly one of path or base64, not both".to_string());
        }
        (None, None) => {
            return Err("Provide a torrent with either path or base64".to_string());
        }
        (Some(path), None) => read_torrent_path(path).await?,
        (None, Some(encoded)) => decode_torrent_base64(encoded)?,
    };

    TorrentSummary::from_bytes(&bytes)
        .map_err(|error| format!("Failed to parse torrent file: {error}"))
}

pub async fn list_watch_files(state: &ServerState) -> Result<Value, String> {
    let watch = state.watch.read().await;
    let files = watch.list_files().await;
    Ok(json!({ "files": files }))
}

pub async fn reload_watch_file(
    state: &ServerState,
    input: &WatchFileInput,
) -> Result<Value, String> {
    let watch = state.watch.read().await;
    watch.reload_file(&input.filename).await?;
    Ok(json!({ "reloaded": input.filename }))
}

pub async fn delete_watch_file(
    state: &ServerState,
    input: &DeleteWatchFileInput,
) -> Result<Value, String> {
    if !input.confirm {
        return Err("Deleting a watch file requires confirm=true".to_string());
    }
    let watch = state.watch.read().await;
    watch.delete_file(&input.filename).await?;
    Ok(json!({ "deleted": input.filename }))
}

pub async fn get_watch_config(state: &ServerState) -> Result<Value, String> {
    let watch = state.watch.read().await;
    let config = watch.config();

    Ok(json!({
        "watch_dir": config.watch_dir.to_string_lossy().to_string(),
        "enabled": config.enabled,
        "auto_start": config.auto_start,
        "max_depth": config.max_depth,
    }))
}

pub async fn update_watch_config(
    state: &ServerState,
    input: &WatchConfigInput,
) -> Result<Value, String> {
    let current = {
        let watch = state.watch.read().await;
        watch.config()
    };
    let max_depth = input.max_depth.unwrap_or(current.max_depth);
    let auto_start = input.auto_start.unwrap_or(current.auto_start);

    state.app.set_watch_settings(WatchSettings { max_depth, auto_start }).await?;

    let mut watch = state.watch.write().await;
    watch.set_max_depth(max_depth);
    watch.set_auto_start(auto_start);

    Ok(json!({
        "max_depth": max_depth,
        "auto_start": auto_start,
    }))
}

pub async fn get_default_config(state: &ServerState) -> Value {
    json!({ "config": state.app.get_effective_default_config().await })
}

pub async fn update_default_config(
    state: &ServerState,
    input: &UpdateDefaultConfigInput,
) -> Result<Value, String> {
    if input.settings.tags.is_some() {
        return Err("Tags cannot be set on the default configuration".to_string());
    }

    let mut config = state.app.get_effective_default_config().await;
    input.settings.apply(&mut config).map_err(|error| error.to_string())?;
    state.app.set_default_config(Some(config.clone())).await?;
    Ok(json!({ "config": config }))
}

pub fn browse_server_paths(input: &BrowsePathsInput) -> Result<Value, String> {
    browse_paths(input.path.as_deref().unwrap_or("/"))
}

pub fn preset_guidelines() -> Value {
    guidelines_value()
}

fn preset_record(preset: &CustomPreset) -> PresetRecord {
    PresetRecord {
        id: preset.id.clone(),
        name: preset.name.clone(),
        description: preset.description.clone(),
        icon: preset.icon.clone(),
        custom: preset.custom,
        created_at: preset.created_at.clone(),
        settings: preset.settings.clone(),
    }
}

fn custom_preset(record: PresetRecord) -> CustomPreset {
    CustomPreset {
        id: record.id,
        name: record.name,
        description: record.description,
        icon: record.icon,
        custom: record.custom,
        created_at: record.created_at,
        settings: record.settings,
    }
}

fn default_preset(record: DefaultRecord) -> DefaultPreset {
    DefaultPreset { id: record.id, name: record.name, settings: record.settings }
}

pub async fn save_preset(state: &ServerState, input: &PresetInput) -> Result<Value, String> {
    validate_preset(input)?;

    let existing_id = input.id.as_deref().map(str::trim);
    let existing = state
        .app
        .list_custom_presets()
        .await
        .into_iter()
        .find(|preset| existing_id.is_some_and(|id| preset.id == id))
        .map(|preset| preset_record(&preset));
    let preset = custom_preset(build_preset(input, existing.as_ref()));

    state.app.upsert_custom_preset(preset.clone()).await?;
    Ok(json!({ "preset": preset }))
}

pub async fn delete_preset(
    state: &ServerState,
    input: &DeletePresetInput,
) -> Result<Value, String> {
    if !input.confirm {
        return Err("Deleting a preset requires confirm=true".to_string());
    }
    let id = input.id.trim();
    if id.is_empty() {
        return Err("Preset id must not be empty".to_string());
    }

    state.app.delete_custom_preset(id).await?;
    if state.app.get_default_preset().await.is_some_and(|preset| preset.id == id) {
        state.app.set_default_preset(None).await?;
    }

    Ok(json!({ "deleted": id }))
}

pub async fn get_default_preset(state: &ServerState) -> Value {
    json!({ "preset": state.app.get_default_preset().await })
}

pub async fn set_default_preset(
    state: &ServerState,
    input: &SetDefaultPresetInput,
) -> Result<Value, String> {
    let id = input.id.trim();
    let preset = state
        .app
        .list_custom_presets()
        .await
        .into_iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| format!("Preset {id} not found"))?;
    let default = default_preset(default_from_preset(&preset_record(&preset)));
    state.app.set_default_preset(Some(default.clone())).await?;
    Ok(json!({ "preset": default }))
}

pub async fn clear_default_preset(state: &ServerState) -> Result<Value, String> {
    state.app.set_default_preset(None).await?;
    Ok(json!({ "cleared": true }))
}

pub async fn server_status(state: &ServerState, started_at: Instant, read_only: bool) -> Value {
    let summaries = state.app.list_instance_summaries().await;
    let total = summaries.len();
    let mut by_state = BTreeMap::new();
    for summary in &summaries {
        *by_state.entry(summary.state.clone()).or_insert(0usize) += 1;
    }

    let watch = state.watch.read().await.get_status().await;
    let proxy = state.app.proxy_settings().await;

    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_seconds": started_at.elapsed().as_secs(),
        "instances": {
            "total": total,
            "by_state": by_state,
        },
        "watch": watch,
        "proxy_configured": proxy.is_configured(),
        "auth_required": middleware::is_auth_enabled(),
        "mcp": {
            "enabled": true,
            "read_only": read_only,
        },
    })
}

async fn run_action(
    app: &AppState,
    id: &str,
    action: BatchAction,
) -> Result<Option<FakerStats>, String> {
    match action {
        BatchAction::Start => app.start_instance(id).await.map(|()| None),
        BatchAction::Stop => app.stop_instance(id).await.map(Some),
        BatchAction::Pause => app.pause_instance(id).await.map(|()| None),
        BatchAction::Resume => app.resume_instance(id).await.map(|()| None),
        BatchAction::Recover => app.recover_tracker_instance(id).await.map(Some),
    }
}

fn action_value(id: &str, result: Result<Option<FakerStats>, String>) -> Value {
    match result {
        Ok(Some(stats)) => match sanitize_stats(&stats) {
            Ok(stats) => json!({ "id": id, "ok": true, "stats": stats }),
            Err(error) => json!({ "id": id, "ok": false, "error": error }),
        },
        Ok(None) => json!({ "id": id, "ok": true }),
        Err(error) => json!({ "id": id, "ok": false, "error": error }),
    }
}

pub async fn run_batch(app: &AppState, ids: &[String], action: BatchAction) -> Value {
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        let result = run_action(app, id, action).await;
        results.push(action_value(id, result));
    }
    json!({ "action": action.name(), "results": results })
}

pub async fn update_instances(app: &AppState, ids: &[String], patch: &InstancePatch) -> Value {
    let mut instances: HashMap<String, InstanceInfo> =
        app.list_instances().await.into_iter().map(|info| (info.id.clone(), info)).collect();
    let tags = patch.normalized_tags();
    let mut results = Vec::with_capacity(ids.len());

    for id in ids {
        let Some(info) = instances.remove(id) else {
            results.push(json!({ "id": id, "ok": false, "error": "Instance not found" }));
            continue;
        };

        let mut config = info.config.clone();
        if let Err(error) = patch.apply(&mut config) {
            results.push(json!({ "id": id, "ok": false, "error": error.to_string() }));
            continue;
        }

        let changed = patch.has_config_changes();
        let mut config_updated = false;
        let mut tags_updated = false;
        let mut error = None;

        if changed {
            match app.update_instance_config_only(id, config).await {
                Ok(()) => config_updated = true,
                Err(message) => error = Some(message),
            }
        }

        if error.is_none() {
            if let Some(tags) = &tags {
                match app.update_instance_tags(id, tags.clone()).await {
                    Ok(()) => tags_updated = true,
                    Err(message) => error = Some(message),
                }
            }
        }

        let mut value = json!({
            "id": id,
            "ok": error.is_none(),
            "changed": changed,
            "config_updated": config_updated,
            "tags_updated": tags_updated,
        });
        if let Some(error) = error {
            value["error"] = Value::String(error);
        }
        results.push(value);
    }

    json!({ "results": results })
}

pub async fn delete_instances(state: &ServerState, ids: &[String], force: bool) -> Value {
    let watch_hashes: HashMap<String, [u8; 20]> = if force {
        let mut hashes = HashMap::new();
        for id in ids {
            if let Some((InstanceSource::WatchFolder, info_hash)) =
                state.app.get_instance_info_for_delete(id).await
            {
                hashes.insert(id.clone(), info_hash);
            }
        }
        hashes
    } else {
        HashMap::new()
    };

    let (succeeded, failed) = state.app.delete_instances(ids, force).await;
    let deleted: Vec<String> = ids.iter().filter(|id| succeeded.contains(id)).cloned().collect();
    let succeeded: HashSet<String> = succeeded.into_iter().collect();
    let failed: HashMap<String, String> = failed.into_iter().collect();

    if !watch_hashes.is_empty() {
        let watch = state.watch.write().await;
        for id in &deleted {
            if let Some(info_hash) = watch_hashes.get(id) {
                watch.remove_info_hash(info_hash).await;
            }
        }
    }

    let results: Vec<Value> = ids
        .iter()
        .map(|id| {
            if succeeded.contains(id) {
                json!({ "id": id, "ok": true })
            } else {
                json!({
                    "id": id,
                    "ok": false,
                    "error": failed.get(id).cloned().unwrap_or_else(|| "Instance not found".to_string()),
                })
            }
        })
        .collect();

    json!({
        "deleted": deleted,
        "failed": failed,
        "results": results,
    })
}

pub async fn add_torrent(app: &AppState, input: &AddTorrentInput) -> CallToolResult {
    tool_result(add_torrent_result(app, input).await)
}

async fn add_torrent_result(app: &AppState, input: &AddTorrentInput) -> Result<Value, String> {
    if input.tags.is_some() && input.settings.as_ref().is_some_and(|patch| patch.tags.is_some()) {
        return Err("Use either tags or settings.tags, not both".to_string());
    }

    let torrent = load_torrent(input.path.as_deref(), input.base64.as_deref()).await?;
    let tags = input
        .tags
        .as_deref()
        .map(normalize_tags)
        .or_else(|| {
            input.settings.as_ref().and_then(|patch| patch.tags.as_deref()).map(normalize_tags)
        })
        .unwrap_or_default();

    let mut config = app.get_effective_default_config().await;
    if let Some(settings) = &input.settings {
        settings.apply(&mut config).map_err(|error| error.to_string())?;
    }

    let id = app.next_instance_id();
    app.create_instance(&id, torrent.to_info(), config).await?;

    let mut tags_error = None;
    if !tags.is_empty() {
        if let Err(error) = app.update_instance_tags(&id, tags.clone()).await {
            tags_error = Some(error);
        }
    }

    let mut started = false;
    let mut start_error = None;
    if input.start.unwrap_or(false) {
        match app.start_instance(&id).await {
            Ok(()) => started = true,
            Err(error) => start_error = Some(error),
        }
    }

    let summary = app
        .instance_summaries_for(std::slice::from_ref(&id))
        .await
        .into_iter()
        .next()
        .ok_or_else(|| "Instance was created but could not be found".to_string())?;

    Ok(json!({
        "id": id,
        "instance": summary,
        "tags": tags,
        "tags_error": tags_error,
        "started": started,
        "start_error": start_error,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{WatchConfig, WatchService};
    use base64::Engine as _;
    use serde_json::json;
    use std::error::Error;
    use std::io;
    use std::sync::Arc;
    use tokio::sync::RwLock;

    fn torrent_bytes(name: &str) -> Vec<u8> {
        format!(
            "d8:announce23:http://tracker.example/4:infod6:lengthi100e4:name{}:{}12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee",
            name.len(),
            name
        )
        .into_bytes()
    }

    fn torrent_input(name: &str, tags: &[&str]) -> AddTorrentInput {
        AddTorrentInput {
            path: None,
            base64: Some(base64::engine::general_purpose::STANDARD.encode(torrent_bytes(name))),
            settings: None,
            tags: Some(tags.iter().map(|tag| (*tag).to_string()).collect()),
            start: None,
        }
    }

    async fn add(app: &AppState, name: &str, tags: &[&str]) -> Result<String, Box<dyn Error>> {
        let value =
            add_torrent_result(app, &torrent_input(name, tags)).await.map_err(io::Error::other)?;
        value
            .get("id")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .ok_or_else(|| io::Error::other("add_torrent did not return an id").into())
    }

    #[tokio::test]
    async fn adds_a_base64_torrent_with_tags() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let data_dir = temp.path().to_string_lossy().into_owned();
        let app = AppState::new(&data_dir);

        let id = add(&app, "test.txt", &["linux"]).await?;
        let summaries = app.list_instance_summaries().await;

        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].id, id);
        assert_eq!(summaries[0].name, "test.txt");
        assert_eq!(summaries[0].tags, vec!["linux".to_string()]);
        Ok(())
    }

    #[tokio::test]
    async fn loads_a_torrent_from_a_server_path() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("local.torrent");
        tokio::fs::write(&path, torrent_bytes("local.txt")).await?;

        let torrent = load_torrent(Some(&path.to_string_lossy()), None).await?;

        assert_eq!(torrent.name, "local.txt");
        Ok(())
    }

    #[tokio::test]
    async fn rejects_ambiguous_or_missing_torrent_sources() {
        assert!(load_torrent(None, None).await.is_err());
        assert!(load_torrent(Some("one.torrent"), Some("dGVzdA==")).await.is_err());
        assert!(load_torrent(None, Some("not base64!")).await.is_err());
    }

    #[tokio::test]
    async fn partial_update_preserves_unrelated_settings() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let data_dir = temp.path().to_string_lossy().into_owned();
        let app = AppState::new(&data_dir);
        let id = add(&app, "partial.txt", &[]).await?;
        let before = app
            .list_instances()
            .await
            .into_iter()
            .find(|info| info.id == id)
            .ok_or_else(|| io::Error::other("instance missing before update"))?;
        let patch: InstancePatch = serde_json::from_value(json!({"upload_rate": 123.0}))?;

        let value = update_instances(&app, std::slice::from_ref(&id), &patch).await;
        let result = &value["results"][0];

        assert_eq!(result["ok"].as_bool(), Some(true));
        assert_eq!(result["config_updated"].as_bool(), Some(true));
        let after = app
            .list_instances()
            .await
            .into_iter()
            .find(|info| info.id == id)
            .ok_or_else(|| io::Error::other("instance missing after update"))?;
        assert_eq!(after.config.upload_rate, 123.0);
        assert_eq!(after.config.port, before.config.port);
        assert_eq!(after.config.download_rate, before.config.download_rate);
        Ok(())
    }

    #[tokio::test]
    async fn update_can_replace_tags_without_touching_config() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let data_dir = temp.path().to_string_lossy().into_owned();
        let app = AppState::new(&data_dir);
        let id = add(&app, "tags.txt", &["old"]).await?;
        let patch: InstancePatch = serde_json::from_value(json!({"tags": ["new", " new "] }))?;

        let value = update_instances(&app, std::slice::from_ref(&id), &patch).await;
        let result = &value["results"][0];
        let summaries = app.list_instance_summaries().await;

        assert_eq!(result["ok"].as_bool(), Some(true));
        assert_eq!(result["changed"].as_bool(), Some(false));
        assert_eq!(result["tags_updated"].as_bool(), Some(true));
        assert_eq!(summaries[0].tags, vec!["new".to_string()]);
        Ok(())
    }

    #[tokio::test]
    async fn updates_watch_config_without_losing_omitted_fields() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let data_dir = temp.path().to_string_lossy().into_owned();
        let app = AppState::new(&data_dir);
        let watch = WatchService::new(
            WatchConfig {
                watch_dir: temp.path().join("watch"),
                auto_start: false,
                enabled: false,
                max_depth: 1,
            },
            app.clone(),
        );
        let state =
            ServerState { app: app.clone(), watch: Arc::new(RwLock::new(watch)), mcp: None };

        update_watch_config(&state, &WatchConfigInput { max_depth: Some(4), auto_start: None })
            .await?;
        let value = update_watch_config(
            &state,
            &WatchConfigInput { max_depth: None, auto_start: Some(true) },
        )
        .await?;

        assert_eq!(value["max_depth"].as_u64(), Some(4));
        assert_eq!(value["auto_start"].as_bool(), Some(true));
        let config = get_watch_config(&state).await?;
        assert_eq!(config["max_depth"].as_u64(), Some(4));
        assert_eq!(config["auto_start"].as_bool(), Some(true));
        assert_eq!(config["enabled"].as_bool(), Some(false));
        assert!(config["watch_dir"].as_str().is_some());
        let saved = app
            .get_watch_settings_optional()
            .await
            .ok_or_else(|| io::Error::other("missing watch"))?;
        assert_eq!(saved.max_depth, 4);
        assert!(saved.auto_start);
        Ok(())
    }

    #[tokio::test]
    async fn updates_the_effective_default_config() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let data_dir = temp.path().to_string_lossy().into_owned();
        let app = AppState::new(&data_dir);
        let watch = WatchService::new(
            WatchConfig {
                watch_dir: temp.path().join("watch"),
                auto_start: false,
                enabled: false,
                max_depth: 1,
            },
            app.clone(),
        );
        let state =
            ServerState { app: app.clone(), watch: Arc::new(RwLock::new(watch)), mcp: None };
        let input = UpdateDefaultConfigInput {
            settings: serde_json::from_value(json!({ "upload_rate": 321.0 }))?,
        };

        let value = update_default_config(&state, &input).await?;

        assert_eq!(value["config"]["upload_rate"].as_f64(), Some(321.0));
        let saved =
            app.get_default_config().await.ok_or_else(|| io::Error::other("missing default"))?;
        assert_eq!(saved.upload_rate, 321.0);
        Ok(())
    }

    #[tokio::test]
    async fn preset_lifecycle_saves_default_and_deletes() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let data_dir = temp.path().to_string_lossy().into_owned();
        let app = AppState::new(&data_dir);
        let watch = WatchService::new(
            WatchConfig {
                watch_dir: temp.path().join("watch"),
                auto_start: false,
                enabled: false,
                max_depth: 1,
            },
            app.clone(),
        );
        let state =
            ServerState { app: app.clone(), watch: Arc::new(RwLock::new(watch)), mcp: None };
        let input = PresetInput {
            id: None,
            name: "MCP safe preset".to_string(),
            description: Some("Test preset".to_string()),
            icon: None,
            settings: rustatio_core::PresetSettings {
                upload_rate: Some(42.0),
                ..rustatio_core::PresetSettings::default()
            },
        };

        let saved = save_preset(&state, &input).await?;
        let id = saved["preset"]["id"]
            .as_str()
            .ok_or_else(|| io::Error::other("preset id missing"))?
            .to_string();
        assert_eq!(app.list_custom_presets().await.len(), 1);

        let default = set_default_preset(&state, &SetDefaultPresetInput { id: id.clone() }).await?;
        assert_eq!(default["preset"]["id"].as_str(), Some(id.as_str()));
        assert!(app.get_default_preset().await.is_some());

        let deleted =
            delete_preset(&state, &DeletePresetInput { id: id.clone(), confirm: true }).await?;
        assert_eq!(deleted["deleted"].as_str(), Some(id.as_str()));
        assert!(app.list_custom_presets().await.is_empty());
        assert!(app.get_default_preset().await.is_none());
        Ok(())
    }

    #[test]
    fn errors_are_structured_tool_errors() {
        let result = tool_error("nope");

        assert_eq!(result.is_error, Some(true));
        assert_eq!(result.structured_content, Some(json!({ "error": "nope" })));
    }
}
