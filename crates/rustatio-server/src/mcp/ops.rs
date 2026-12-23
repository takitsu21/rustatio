//! Tool implementations shared by the MCP handlers.
//!
//! The MCP layer is a thin, typed facade over the existing server state. These
//! helpers keep per-instance failures out of the MCP transport so a batch can
//! report which ids succeeded without dropping the response.

use crate::api::{middleware, ServerState};
use crate::services::persistence::{CustomPreset, DefaultPreset, InstanceSource, WatchSettings};
use crate::services::{
    AppState, InstanceBuildContext, InstanceInfo, InstanceLifecycle, ServiceError,
};
use rmcp::model::CallToolResult;
use rustatio_core::{validate_torrent_path, FakerConfig, FakerStats, TorrentSummary};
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
    let stats = rustatio_mcp::sanitize_stats(&info.stats)?;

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
    if metadata.len() > rustatio_mcp::MAX_TORRENT_BYTES {
        return Err(format!(
            "Torrent file is larger than the {} MiB limit",
            rustatio_mcp::MAX_TORRENT_BYTES / (1024 * 1024)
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
        (None, Some(encoded)) => rustatio_mcp::decode_torrent_base64(encoded)?,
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
    input: &rustatio_mcp::WatchFileInput,
) -> Result<Value, String> {
    let watch = state.watch.read().await;
    watch.reload_file(&input.filename).await?;
    Ok(json!({ "reloaded": input.filename }))
}

pub async fn delete_watch_file(
    state: &ServerState,
    input: &rustatio_mcp::DeleteWatchFileInput,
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
    input: &rustatio_mcp::WatchConfigInput,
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
    let defaults = state.app.get_effective_default_config().await;
    let config = state.app.settings.workflows.read().await.apply(defaults);
    json!({ "config": config })
}

pub async fn update_default_config(
    state: &ServerState,
    input: &rustatio_mcp::UpdateDefaultConfigInput,
) -> Result<Value, String> {
    if input.settings.tags.is_some() {
        return Err("Tags cannot be set on the default configuration".to_string());
    }

    let mut config = state.app.get_effective_default_config().await;
    input.settings.apply(&mut config).map_err(|error| error.to_string())?;
    state.app.set_default_config(Some(config.clone())).await?;
    Ok(json!({ "config": config }))
}

pub fn browse_server_paths(input: &rustatio_mcp::BrowsePathsInput) -> Result<Value, String> {
    rustatio_mcp::browse_paths(input.path.as_deref().unwrap_or("/"))
}

pub fn preset_guidelines() -> Value {
    rustatio_mcp::guidelines_value()
}

fn preset_record(preset: &CustomPreset) -> rustatio_mcp::PresetRecord {
    rustatio_mcp::PresetRecord {
        id: preset.id.clone(),
        name: preset.name.clone(),
        description: preset.description.clone(),
        icon: preset.icon.clone(),
        custom: preset.custom,
        created_at: preset.created_at.clone(),
        settings: preset.settings.clone(),
    }
}

fn custom_preset(record: rustatio_mcp::PresetRecord) -> CustomPreset {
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

fn default_record(preset: &DefaultPreset) -> rustatio_mcp::DefaultRecord {
    rustatio_mcp::DefaultRecord {
        id: preset.id.clone(),
        name: preset.name.clone(),
        settings: preset.settings.clone(),
    }
}

fn default_preset(record: rustatio_mcp::DefaultRecord) -> DefaultPreset {
    DefaultPreset { id: record.id, name: record.name, settings: record.settings }
}

struct ServerPresetStore<'a> {
    state: &'a ServerState,
}

#[async_trait::async_trait]
impl rustatio_mcp::PresetStore for ServerPresetStore<'_> {
    async fn list(&self) -> Vec<rustatio_mcp::PresetRecord> {
        self.state.app.list_custom_presets().await.iter().map(preset_record).collect()
    }

    async fn upsert(&self, preset: rustatio_mcp::PresetRecord) -> Result<(), String> {
        self.state.app.upsert_custom_preset(custom_preset(preset)).await.map_err(Into::into)
    }

    async fn delete(&self, id: &str) -> Result<(), String> {
        self.state.app.delete_custom_preset(id).await.map_err(Into::into)
    }

    async fn get_default(&self) -> Option<rustatio_mcp::DefaultRecord> {
        self.state.app.get_default_preset().await.as_ref().map(default_record)
    }

    async fn set_default(&self, preset: Option<rustatio_mcp::DefaultRecord>) -> Result<(), String> {
        self.state.app.set_default_preset(preset.map(default_preset)).await.map_err(Into::into)
    }
}

pub async fn save_preset(
    state: &ServerState,
    input: &rustatio_mcp::PresetInput,
) -> Result<Value, String> {
    let store = ServerPresetStore { state };
    rustatio_mcp::save_preset(&store, input).await
}

pub async fn delete_preset(
    state: &ServerState,
    input: &rustatio_mcp::DeletePresetInput,
) -> Result<Value, String> {
    let store = ServerPresetStore { state };
    rustatio_mcp::delete_preset(&store, input).await
}

pub async fn get_default_preset(state: &ServerState) -> Value {
    let store = ServerPresetStore { state };
    rustatio_mcp::get_default_preset(&store).await
}

pub async fn set_default_preset(
    state: &ServerState,
    input: &rustatio_mcp::SetDefaultPresetInput,
) -> Result<Value, String> {
    let store = ServerPresetStore { state };
    rustatio_mcp::set_default_preset(&store, input).await
}

pub async fn clear_default_preset(state: &ServerState) -> Result<Value, String> {
    let store = ServerPresetStore { state };
    rustatio_mcp::clear_default_preset(&store).await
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
    action: rustatio_mcp::BatchAction,
) -> Result<Option<FakerStats>, ServiceError> {
    match action {
        rustatio_mcp::BatchAction::Start => app.start_instance(id).await.map(|()| None),
        rustatio_mcp::BatchAction::Stop => app.stop_instance(id).await.map(Some),
        rustatio_mcp::BatchAction::Pause => app.pause_instance(id).await.map(|()| None),
        rustatio_mcp::BatchAction::Resume => app.resume_instance(id).await.map(|()| None),
        rustatio_mcp::BatchAction::Recover => app.recover_tracker_instance(id).await.map(Some),
    }
}

fn action_value(id: &str, result: Result<Option<FakerStats>, ServiceError>) -> Value {
    match result {
        Ok(Some(stats)) => match rustatio_mcp::sanitize_stats(&stats) {
            Ok(stats) => json!({ "id": id, "ok": true, "stats": stats }),
            Err(error) => json!({ "id": id, "ok": false, "error": error }),
        },
        Ok(None) => json!({ "id": id, "ok": true }),
        Err(error) => json!({ "id": id, "ok": false, "error": error.to_string() }),
    }
}

pub async fn run_batch(app: &AppState, ids: &[String], action: rustatio_mcp::BatchAction) -> Value {
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        let result = run_action(app, id, action).await;
        results.push(action_value(id, result));
    }
    json!({ "action": action.name(), "results": results })
}

fn named_failures(failed: Vec<(String, ServiceError)>) -> HashMap<String, String> {
    failed
        .into_iter()
        .map(|(id, error)| {
            let message = error.message_for(&id);
            (id, message)
        })
        .collect()
}

enum UpdateStep {
    Invalid { id: String, error: String },
    Unchanged { id: String },
    Changed { id: String, config: Box<FakerConfig> },
}

fn plan_updates(
    instances: &mut HashMap<String, InstanceInfo>,
    ids: &[String],
    patch: &rustatio_mcp::InstancePatch,
) -> Vec<UpdateStep> {
    ids.iter()
        .map(|id| {
            let Some(info) = instances.remove(id) else {
                return UpdateStep::Invalid {
                    id: id.clone(),
                    error: "Instance not found".to_string(),
                };
            };
            let mut config = info.config;
            match patch.apply(&mut config) {
                Err(error) => UpdateStep::Invalid { id: id.clone(), error: error.to_string() },
                Ok(()) if patch.has_config_changes() => {
                    UpdateStep::Changed { id: id.clone(), config: Box::new(config) }
                }
                Ok(()) => UpdateStep::Unchanged { id: id.clone() },
            }
        })
        .collect()
}

async fn update_tags_if_requested(
    app: &AppState,
    id: &str,
    tags: Option<&[String]>,
) -> Result<bool, String> {
    match tags {
        Some(tags) => {
            app.update_instance_tags(id, tags.to_vec()).await?;
            Ok(true)
        }
        None => Ok(false),
    }
}

struct UpdateSummary {
    changed: bool,
    config_updated: bool,
    tags_updated: bool,
    error: Option<String>,
}

fn update_result(id: &str, summary: UpdateSummary) -> Value {
    let mut value = json!({
        "id": id,
        "ok": summary.error.is_none(),
        "changed": summary.changed,
        "config_updated": summary.config_updated,
        "tags_updated": summary.tags_updated,
    });
    if let Some(error) = summary.error {
        value["error"] = Value::String(error);
    }
    value
}

pub async fn update_instances(
    app: &AppState,
    ids: &[String],
    patch: &rustatio_mcp::InstancePatch,
) -> Value {
    let mut instances: HashMap<String, InstanceInfo> =
        app.list_instances().await.into_iter().map(|info| (info.id.clone(), info)).collect();
    let tags = patch.normalized_tags();
    let steps = plan_updates(&mut instances, ids, patch);
    let entries: Vec<(String, FakerConfig)> = steps
        .iter()
        .filter_map(|step| match step {
            UpdateStep::Changed { id, config } => Some((id.clone(), config.as_ref().clone())),
            UpdateStep::Invalid { .. } | UpdateStep::Unchanged { .. } => None,
        })
        .collect();
    let (succeeded, failed) = if entries.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        app.bulk_update_configs(entries).await
    };
    let succeeded: HashSet<String> = succeeded.into_iter().collect();
    let failed = named_failures(failed);
    let mut results = Vec::with_capacity(steps.len());

    for step in steps {
        let value = match step {
            UpdateStep::Invalid { id, error } => json!({ "id": id, "ok": false, "error": error }),
            UpdateStep::Unchanged { id } => {
                let (tags_updated, error) =
                    match update_tags_if_requested(app, &id, tags.as_deref()).await {
                        Ok(updated) => (updated, None),
                        Err(error) => (false, Some(error)),
                    };
                update_result(
                    &id,
                    UpdateSummary { changed: false, config_updated: false, tags_updated, error },
                )
            }
            UpdateStep::Changed { id, .. } => {
                let config_updated = succeeded.contains(&id);
                let mut error = if config_updated {
                    None
                } else {
                    Some(
                        failed
                            .get(&id)
                            .cloned()
                            .unwrap_or_else(|| "Instance not found".to_string()),
                    )
                };
                let mut tags_updated = false;
                if error.is_none() {
                    match update_tags_if_requested(app, &id, tags.as_deref()).await {
                        Ok(updated) => tags_updated = updated,
                        Err(message) => error = Some(message),
                    }
                }
                update_result(
                    &id,
                    UpdateSummary { changed: true, config_updated, tags_updated, error },
                )
            }
        };
        results.push(value);
    }

    json!({ "results": results })
}

pub async fn delete_instances(state: &ServerState, ids: &[String], force: bool) -> Value {
    let (deleted_meta, failed_pairs) = state.delete_instances(ids, force).await;
    let succeeded_ids: Vec<String> = deleted_meta.into_iter().map(|item| item.id).collect();
    let deleted: Vec<String> =
        ids.iter().filter(|id| succeeded_ids.contains(id)).cloned().collect();
    let succeeded: HashSet<String> = succeeded_ids.into_iter().collect();
    let failed = named_failures(failed_pairs);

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

pub async fn add_torrent(app: &AppState, input: &rustatio_mcp::AddTorrentInput) -> CallToolResult {
    tool_result(add_torrent_result(app, input).await)
}

async fn add_torrent_result(
    app: &AppState,
    input: &rustatio_mcp::AddTorrentInput,
) -> Result<Value, String> {
    if input.tags.is_some() && input.settings.as_ref().is_some_and(|patch| patch.tags.is_some()) {
        return Err("Use either tags or settings.tags, not both".to_string());
    }

    let torrent = load_torrent(input.path.as_deref(), input.base64.as_deref()).await?;
    let tags = input
        .tags
        .as_deref()
        .map(rustatio_mcp::normalize_tags)
        .or_else(|| {
            input
                .settings
                .as_ref()
                .and_then(|patch| patch.tags.as_deref())
                .map(rustatio_mcp::normalize_tags)
        })
        .unwrap_or_default();

    let defaults = app.get_effective_default_config().await;
    let mut config = app.settings.workflows.read().await.apply(defaults);
    if let Some(settings) = &input.settings {
        settings.apply(&mut config).map_err(|error| error.to_string())?;
    }

    let id = app.next_instance_id();
    let context = InstanceBuildContext::new(&id, torrent.to_info(), config, InstanceSource::Manual);
    app.create_instance_with_tags(context, tags.clone(), false).await?;

    let mut started = false;
    let mut start_error = None;
    if input.start.unwrap_or(false) {
        match app.start_instance(&id).await {
            Ok(()) => started = true,
            Err(error) => start_error = Some(error.to_string()),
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
        // Tags are saved with the instance; kept so the result shape does not change.
        "tags_error": null,
        "started": started,
        "start_error": start_error,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{new_watch_service, WatchConfig};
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

    fn torrent_input(name: &str, tags: &[&str]) -> rustatio_mcp::AddTorrentInput {
        rustatio_mcp::AddTorrentInput {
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
    async fn workflow_defaults_are_copied_and_can_be_cleared() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let app = AppState::new(&temp.path().to_string_lossy());
        let flow = json!({"name":"Pause","blocks":[{"kind":"update","next":1},{"kind":"idle"}]});
        let input: rustatio_mcp::WorkflowsInput = serde_json::from_value(json!({
            "items":[flow], "default":flow, "revision":0
        }))?;
        app.save_workflows(input.into()).await?;
        let id = add(&app, "automation.txt", &[]).await?;
        let default = app.settings.workflows.read().await.default.clone();
        assert!(default.is_some());
        assert!(app
            .list_instances()
            .await
            .iter()
            .any(|info| { info.id == id && info.config.workflow.as_deref() == default.as_ref() }));
        let patch = serde_json::from_value(json!({"workflow":null}))?;
        let result = update_instances(&app, std::slice::from_ref(&id), &patch).await;
        assert_eq!(result["results"][0]["ok"], true);
        assert!(app
            .list_instances()
            .await
            .iter()
            .any(|info| { info.id == id && info.config.workflow.is_none() }));
        assert_eq!(app.settings.workflows.read().await.default, default);
        Ok(())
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
        let patch: rustatio_mcp::InstancePatch =
            serde_json::from_value(json!({"upload_rate": 123.0}))?;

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
        let patch: rustatio_mcp::InstancePatch =
            serde_json::from_value(json!({"tags": ["new", " new "] }))?;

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
        let watch = new_watch_service(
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

        update_watch_config(
            &state,
            &rustatio_mcp::WatchConfigInput { max_depth: Some(4), auto_start: None },
        )
        .await?;
        let value = update_watch_config(
            &state,
            &rustatio_mcp::WatchConfigInput { max_depth: None, auto_start: Some(true) },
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
        let watch = new_watch_service(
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
        let input = rustatio_mcp::UpdateDefaultConfigInput {
            settings: serde_json::from_value(json!({ "upload_rate": 321.0 }))?,
        };

        let value = update_default_config(&state, &input).await?;

        assert_eq!(value["config"]["upload_rate"].as_f64(), Some(321.0));
        let saved =
            app.get_default_config().await.ok_or_else(|| io::Error::other("missing default"))?;
        assert_eq!(saved.upload_rate, 321.0);
        app.settings.workflows.write().await.default = Some(serde_json::from_value(json!({
            "name":"Pause","blocks":[{"kind":"update","next":1},{"kind":"idle"}]
        }))?);
        assert_eq!(get_default_config(&state).await["config"]["workflow"]["name"], "Pause");
        Ok(())
    }

    #[tokio::test]
    async fn preset_lifecycle_saves_default_and_deletes() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let data_dir = temp.path().to_string_lossy().into_owned();
        let app = AppState::new(&data_dir);
        let watch = new_watch_service(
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
        let input = rustatio_mcp::PresetInput {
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

        let default =
            set_default_preset(&state, &rustatio_mcp::SetDefaultPresetInput { id: id.clone() })
                .await?;
        assert_eq!(default["preset"]["id"].as_str(), Some(id.as_str()));
        assert!(app.get_default_preset().await.is_some());

        let deleted = delete_preset(
            &state,
            &rustatio_mcp::DeletePresetInput { id: id.clone(), confirm: true },
        )
        .await?;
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
