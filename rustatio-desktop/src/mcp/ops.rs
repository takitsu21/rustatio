use crate::persistence::{CustomPreset, DefaultPreset};
use crate::state::{build_summary, AppState, FakerInstance};
use rustatio_core::{validation, ClientType, InstanceSummary, TorrentInfo};
use rustatio_mcp::{
    browse_paths, build_preset, decode_torrent_base64, default_from_preset, guidelines_value,
    list_value, log_value, normalize_tags, parse_ids, sanitize_stats, validate_preset,
    AddTorrentInput, BatchAction, BatchInput, BrowsePathsInput, DefaultRecord,
    DeleteInstancesInput, DeletePresetInput, DeleteWatchFileInput, GetInstanceInput, GetLogsInput,
    ListInstancesInput, PresetInput, PresetRecord, SetDefaultPresetInput, UpdateDefaultConfigInput,
    UpdateInstancesInput, WatchConfigInput, WatchFileInput, MAX_TORRENT_BYTES,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_mcp_commands::McpServer;

async fn ensure_writable(state: &AppState) -> Result<(), String> {
    if state.mcp_settings.read().await.read_only {
        return Err("MCP is running in read-only mode".to_string());
    }

    Ok(())
}

fn detail_value(id: u32, instance: &FakerInstance) -> Result<Value, String> {
    let stats = instance.faker.stats_snapshot();
    let stats = sanitize_stats(&stats)?;

    Ok(json!({
        "id": id.to_string(),
        "torrent": instance.torrent,
        "config": instance.config,
        "stats": stats,
        "created_at": instance.created_at,
        "source": source_label(instance.source),
        "tags": instance.tags,
    }))
}

const fn source_label(source: rustatio_watch::InstanceSource) -> &'static str {
    match source {
        rustatio_watch::InstanceSource::Manual => "manual",
        rustatio_watch::InstanceSource::WatchFolder => "watch_folder",
    }
}

fn summary_for(id: u32, instance: &FakerInstance) -> InstanceSummary {
    instance.faker.with_stats(|stats| build_summary(id, instance, stats))
}

async fn read_torrent(input: &AddTorrentInput) -> Result<TorrentInfo, String> {
    match (input.path.as_deref(), input.base64.as_deref()) {
        (Some(_), Some(_)) | (None, None) => {
            Err("Provide exactly one of `path` or `base64`".to_string())
        }
        (Some(path), None) => {
            let path = validation::validate_torrent_path(path)
                .map_err(|error| format!("Invalid torrent path: {error}"))?;
            let metadata = tokio::fs::metadata(&path)
                .await
                .map_err(|error| format!("Failed to read torrent file: {error}"))?;
            if metadata.len() > MAX_TORRENT_BYTES {
                return Err("Torrent file exceeds the 10 MiB limit".to_string());
            }

            let bytes = tokio::fs::read(&path)
                .await
                .map_err(|error| format!("Failed to read torrent file: {error}"))?;
            TorrentInfo::from_bytes(&bytes).map_err(|error| format!("Invalid torrent: {error}"))
        }
        (None, Some(encoded)) => {
            let bytes = decode_torrent_base64(encoded)?;
            TorrentInfo::from_bytes(&bytes).map_err(|error| format!("Invalid torrent: {error}"))
        }
    }
}

async fn add_torrent(app: &AppHandle<Wry>, input: AddTorrentInput) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;

    if input.tags.is_some() && input.settings.as_ref().and_then(|item| item.tags.as_ref()).is_some()
    {
        return Err("Provide tags in either `tags` or `settings.tags`, not both".to_string());
    }

    let torrent = read_torrent(&input).await?;
    let info_hash = torrent.info_hash;
    let already_exists = {
        let fakers = state.fakers.read().await;
        fakers.values().any(|instance| instance.torrent.info_hash == info_hash)
    };
    if already_exists {
        return Err("A torrent with the same info hash already exists".to_string());
    }

    let mut config = state.default_config.read().await.clone().unwrap_or_default();
    if let Some(settings) = input.settings.as_ref() {
        settings.apply(&mut config).map_err(|error| error.to_string())?;
    }

    let tags = input
        .tags
        .as_deref()
        .or_else(|| input.settings.as_ref().and_then(|item| item.tags.as_deref()))
        .map_or_else(Vec::new, normalize_tags);

    let id = {
        let mut next_id = state.next_instance_id.write().await;
        let id = *next_id;
        *next_id = next_id.saturating_add(1);
        id
    };

    let should_start = input.start.unwrap_or(false);
    let start_torrent = should_start.then(|| torrent.clone());
    let start_config = config.clone();
    state.create_torrent_instance(id, torrent, config, tags.clone()).await?;

    let mut start_error = None;
    let mut started = false;
    if let Some(torrent) = start_torrent {
        match crate::commands::faker::start_faker(
            id,
            torrent,
            start_config,
            app.state::<AppState>(),
            app.clone(),
        )
        .await
        {
            Ok(()) => started = true,
            Err(error) => start_error = Some(error),
        }
    }

    let instance = {
        let fakers = state.fakers.read().await;
        fakers.get(&id).map(|instance| summary_for(id, instance))
    };

    Ok(json!({
        "id": id.to_string(),
        "instance": instance,
        "tags": tags,
        "started": started,
        "start_error": start_error,
    }))
}

async fn run_batch(
    app: &AppHandle<Wry>,
    ids: Vec<u32>,
    action: BatchAction,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;

    let mut results = Vec::with_capacity(ids.len());
    let mut cumulative_changed = false;
    let mut state_changed = false;

    for id in ids {
        let faker = {
            let fakers = state.fakers.read().await;
            fakers.get(&id).map(|instance| Arc::clone(&instance.faker))
        };
        let Some(faker) = faker else {
            results.push(json!({"id": id.to_string(), "ok": false, "error": format!("Instance {id} not found")}));
            continue;
        };

        match action {
            BatchAction::Start => match faker.start().await {
                Ok(()) => {
                    state_changed = true;
                    results.push(json!({"id": id.to_string(), "ok": true}));
                }
                Err(error) => results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()})),
            },
            BatchAction::Pause => match faker.pause().await {
                Ok(()) => {
                    state_changed = true;
                    results.push(json!({"id": id.to_string(), "ok": true}));
                }
                Err(error) => results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()})),
            },
            BatchAction::Resume => match faker.resume().await {
                Ok(()) => {
                    state_changed = true;
                    results.push(json!({"id": id.to_string(), "ok": true}));
                }
                Err(error) => results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()})),
            },
            BatchAction::Recover => match faker.recover_tracker().await {
                Ok(stats) => {
                    state_changed = true;
                    let stats = sanitize_stats(&stats)?;
                    results.push(json!({"id": id.to_string(), "ok": true, "stats": stats}));
                }
                Err(error) => results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()})),
            },
            BatchAction::Stop => {
                let stats = faker.stats_snapshot();
                match faker.stop().await {
                    Ok(()) => {
                        if let Some(instance) = state.fakers.write().await.get_mut(&id) {
                            instance.cumulative_uploaded = stats.uploaded;
                            instance.cumulative_downloaded = stats.downloaded;
                            instance.config.completion_percent = stats.torrent_completion;
                        }
                        cumulative_changed = true;
                        state_changed = true;
                        let stats = sanitize_stats(&stats)?;
                        results.push(json!({"id": id.to_string(), "ok": true, "stats": stats}));
                    }
                    Err(error) => results.push(
                        json!({"id": id.to_string(), "ok": false, "error": error.to_string()}),
                    ),
                }
            }
        }
    }

    if state_changed {
        state.refresh_peer_listener_port().await;
    }

    let save_error = if cumulative_changed { state.save_state().await.err() } else { None };

    Ok(json!({
        "action": action.name(),
        "results": results,
        "save_error": save_error,
    }))
}

async fn update_instances(
    app: &AppHandle<Wry>,
    input: UpdateInstancesInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    let ids = parse_ids(&input.ids)?;
    let patch = input.settings;
    let tags = patch.normalized_tags();
    let mut results = Vec::with_capacity(ids.len());
    let mut changed_any = false;

    for id in ids {
        let current = {
            let fakers = state.fakers.read().await;
            fakers.get(&id).map(|instance| (instance.config.clone(), Arc::clone(&instance.faker)))
        };
        let Some((mut config, faker)) = current else {
            results.push(json!({"id": id.to_string(), "ok": false, "error": format!("Instance {id} not found")}));
            continue;
        };

        if let Err(error) = patch.apply(&mut config) {
            results.push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()}));
            continue;
        }

        let config_changed = patch.has_config_changes();
        if config_changed {
            if let Err(error) =
                faker.update_config(config.clone(), Some(state.http_client().await)).await
            {
                results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()}));
                continue;
            }
        }

        let tags_updated = tags.is_some();
        if let Some(instance) = state.fakers.write().await.get_mut(&id) {
            if config_changed {
                instance.config = config;
            }
            if let Some(tags) = tags.as_ref() {
                instance.tags.clone_from(tags);
            }
        } else {
            results.push(json!({"id": id.to_string(), "ok": false, "error": format!("Instance {id} not found")}));
            continue;
        }

        changed_any = changed_any || config_changed || tags_updated;
        results.push(json!({
            "id": id.to_string(),
            "ok": true,
            "changed": config_changed || tags_updated,
            "config_updated": config_changed,
            "tags_updated": tags_updated,
        }));
    }

    if changed_any {
        state.refresh_peer_listener_port().await;
    }

    let save_error = if changed_any { state.save_state().await.err() } else { None };

    Ok(json!({"results": results, "save_error": save_error}))
}

async fn delete_instances(
    app: &AppHandle<Wry>,
    input: DeleteInstancesInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    if !input.confirm {
        return Err("Deletion requires `confirm: true`".to_string());
    }

    let ids = parse_ids(&input.ids)?;
    let force = input.force.unwrap_or(false);
    let mut deleted = Vec::new();
    let mut results = Vec::with_capacity(ids.len());

    for id in ids {
        match state.delete_instance(id, force).await {
            Ok((true, warning)) => {
                deleted.push(id);
                results.push(json!({"id": id.to_string(), "ok": true, "warning": warning}));
            }
            Ok((false, _)) => {
                results.push(json!({"id": id.to_string(), "ok": false, "error": format!("Instance {id} not found")}));
            }
            Err(error) => {
                results.push(json!({"id": id.to_string(), "ok": false, "error": error}));
            }
        }
    }

    let save_error = if deleted.is_empty() { None } else { state.save_state().await.err() };

    Ok(json!({"deleted": deleted, "results": results, "save_error": save_error}))
}

async fn server_status(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let fakers = state.fakers.read().await;
    let total = fakers.len();
    let mut by_state = std::collections::BTreeMap::new();
    for instance in fakers.values() {
        let summary = summary_for(0, instance);
        *by_state.entry(summary.state).or_insert(0u64) += 1;
    }
    drop(fakers);

    let watch = {
        let watch = state.watch.read().await;
        match watch.as_ref() {
            Some(watch) => Some(watch.get_status().await),
            None => None,
        }
    };
    let proxy = state.proxy_settings().await;
    let settings = state.mcp_settings.read().await.clone();
    let mcp = app.state::<McpServer<Wry>>().status();

    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "instances": { "total": total, "by_state": by_state },
        "watch": watch,
        "proxy_configured": proxy.is_configured(),
        "mcp": {
            "enabled": settings.enabled,
            "read_only": settings.read_only,
            "running": mcp.running,
            "url": mcp.url,
            "tools": mcp.tools,
            "clients": mcp.clients,
        },
    }))
}

async fn watch_status(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let watch = state.watch.read().await;
    let status = if let Some(watch) = watch.as_ref() {
        watch.get_status().await
    } else {
        let settings = state.watch_settings.read().await.clone().unwrap_or_default();
        let watch_dir = crate::watch::default_watch_dir(Some(&settings));
        rustatio_watch::WatchStatus {
            enabled: false,
            watch_dir: watch_dir.to_string_lossy().to_string(),
            auto_start: settings.auto_start,
            file_count: 0,
            loaded_count: 0,
        }
    };

    Ok(json!({"watch": status}))
}

async fn get_watch_config(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let settings = state.watch_settings.read().await.clone().unwrap_or_default();
    let watch_dir = crate::watch::default_watch_dir(Some(&settings));
    let enabled = {
        let watch = state.watch.read().await;
        match watch.as_ref() {
            Some(watch) => watch.get_status().await.enabled,
            None => false,
        }
    };

    Ok(json!({
        "watch_dir": watch_dir.to_string_lossy().to_string(),
        "enabled": enabled,
        "auto_start": settings.auto_start,
        "max_depth": settings.max_depth,
    }))
}

async fn update_watch_config(
    app: &AppHandle<Wry>,
    input: &WatchConfigInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;

    let mut settings = state.watch_settings.read().await.clone().unwrap_or_default();
    if let Some(max_depth) = input.max_depth {
        settings.max_depth = max_depth;
    }
    if let Some(auto_start) = input.auto_start {
        settings.auto_start = auto_start;
    }
    let max_depth = settings.max_depth;
    let auto_start = settings.auto_start;

    crate::commands::watch::set_watch_config(settings, state).await?;

    Ok(json!({
        "max_depth": max_depth,
        "auto_start": auto_start,
    }))
}

async fn reload_watch(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    let watch = state.watch.read().await;
    let watch = watch.as_ref().ok_or_else(|| "Watch service not initialized".to_string())?;
    let reloaded = watch.reload_all().await?;
    Ok(json!({"reloaded": reloaded}))
}

async fn list_watch_files(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let watch = state.watch.read().await;
    let files =
        if let Some(watch) = watch.as_ref() { watch.list_files().await } else { Vec::new() };
    Ok(json!({ "files": files }))
}

async fn reload_watch_file(app: &AppHandle<Wry>, input: &WatchFileInput) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    let watch = state.watch.read().await;
    let watch = watch.as_ref().ok_or_else(|| "Watch service not initialized".to_string())?;
    watch.reload_file(&input.filename).await?;
    Ok(json!({ "reloaded": input.filename }))
}

async fn delete_watch_file(
    app: &AppHandle<Wry>,
    input: &DeleteWatchFileInput,
) -> Result<Value, String> {
    if !input.confirm {
        return Err("Deleting a watch file requires confirm=true".to_string());
    }
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    let watch = state.watch.read().await;
    let watch = watch.as_ref().ok_or_else(|| "Watch service not initialized".to_string())?;
    watch.delete_file(&input.filename).await?;
    Ok(json!({ "deleted": input.filename }))
}

async fn get_default_config(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let config = state.default_config.read().await.clone().unwrap_or_default();
    Ok(json!({ "config": config }))
}

async fn update_default_config(
    app: &AppHandle<Wry>,
    input: &UpdateDefaultConfigInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    if input.settings.tags.is_some() {
        return Err("Tags cannot be set on the default configuration".to_string());
    }

    let previous = state.default_config.read().await.clone();
    let mut config = previous.clone().unwrap_or_default();
    input.settings.apply(&mut config).map_err(|error| error.to_string())?;
    *state.default_config.write().await = Some(config.clone());

    if let Err(error) = state.save_state().await {
        *state.default_config.write().await = previous;
        return Err(error);
    }

    Ok(json!({ "config": config }))
}

fn browse_server_paths(input: &BrowsePathsInput) -> Result<Value, String> {
    browse_paths(input.path.as_deref().unwrap_or("."))
}

fn list_clients() -> Result<Value, String> {
    let clients = serde_json::to_value(ClientType::all_infos())
        .map_err(|error| format!("Failed to serialize clients: {error}"))?;
    Ok(json!({"clients": clients}))
}

async fn list_presets(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let presets = state.list_custom_presets().await;
    Ok(json!({
        "presets": presets,
        "note": if presets.is_empty() {
            "No custom presets yet. Use save_preset to create one."
        } else {
            "Custom presets are stored by the desktop app."
        },
    }))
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

async fn save_preset(app: &AppHandle<Wry>, input: &PresetInput) -> Result<Value, String> {
    validate_preset(input)?;
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;

    let existing_id = input.id.as_deref().map(str::trim);
    let existing = state
        .list_custom_presets()
        .await
        .into_iter()
        .find(|preset| existing_id.is_some_and(|id| preset.id == id))
        .map(|preset| preset_record(&preset));
    let preset = custom_preset(build_preset(input, existing.as_ref()));

    state.upsert_custom_preset(preset.clone()).await?;
    Ok(json!({ "preset": preset }))
}

async fn delete_preset(app: &AppHandle<Wry>, input: &DeletePresetInput) -> Result<Value, String> {
    if !input.confirm {
        return Err("Deleting a preset requires confirm=true".to_string());
    }
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    let id = input.id.trim();
    if id.is_empty() {
        return Err("Preset id must not be empty".to_string());
    }

    state.delete_custom_preset(id).await?;
    if state.get_default_preset().await.is_some_and(|preset| preset.id == id) {
        state.set_default_preset(None).await?;
    }
    Ok(json!({ "deleted": id }))
}

async fn get_default_preset(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    Ok(json!({ "preset": state.get_default_preset().await }))
}

async fn set_default_preset(
    app: &AppHandle<Wry>,
    input: &SetDefaultPresetInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    let id = input.id.trim();
    let preset = state
        .list_custom_presets()
        .await
        .into_iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| format!("Preset {id} not found"))?;
    let default = default_preset(default_from_preset(&preset_record(&preset)));
    state.set_default_preset(Some(default.clone())).await?;
    Ok(json!({ "preset": default }))
}

async fn clear_default_preset(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    state.set_default_preset(None).await?;
    Ok(json!({ "cleared": true }))
}

fn preset_guidelines() -> Value {
    guidelines_value()
}

pub async fn call(app: &AppHandle<Wry>, name: &str, input: Value) -> Result<Value, String> {
    match name {
        "list_instances" => {
            let input: ListInstancesInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            let state = app.state::<AppState>();
            let summaries = {
                let fakers = state.fakers.read().await;
                fakers.iter().map(|(id, instance)| summary_for(*id, instance)).collect()
            };
            Ok(list_value(summaries, &input))
        }
        "get_instance" => {
            let input: GetInstanceInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            let id = parse_ids(&[input.id])?
                .first()
                .copied()
                .ok_or_else(|| "`id` must not be empty".to_string())?;
            let state = app.state::<AppState>();
            let fakers = state.fakers.read().await;
            let instance = fakers.get(&id).ok_or_else(|| format!("Instance {id} not found"))?;
            detail_value(id, instance)
        }
        "add_torrent" => {
            let input: AddTorrentInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            add_torrent(app, input).await
        }
        "start_instances" => {
            let input: BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(app, parse_ids(&input.ids)?, BatchAction::Start).await
        }
        "stop_instances" => {
            let input: BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(app, parse_ids(&input.ids)?, BatchAction::Stop).await
        }
        "pause_instances" => {
            let input: BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(app, parse_ids(&input.ids)?, BatchAction::Pause).await
        }
        "resume_instances" => {
            let input: BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(app, parse_ids(&input.ids)?, BatchAction::Resume).await
        }
        "recover_tracker" => {
            let input: BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(app, parse_ids(&input.ids)?, BatchAction::Recover).await
        }
        "update_instances" => {
            let input: UpdateInstancesInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            update_instances(app, input).await
        }
        "delete_instances" => {
            let input: DeleteInstancesInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            delete_instances(app, input).await
        }
        "get_server_status" => server_status(app).await,
        "get_logs" => {
            let input: GetLogsInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            Ok(log_value(&input))
        }
        "get_watch_status" => watch_status(app).await,
        "get_watch_config" => get_watch_config(app).await,
        "update_watch_config" => {
            let input: WatchConfigInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            update_watch_config(app, &input).await
        }
        "list_watch_files" => list_watch_files(app).await,
        "reload_watch_file" => {
            let input: WatchFileInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            reload_watch_file(app, &input).await
        }
        "delete_watch_file" => {
            let input: DeleteWatchFileInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            delete_watch_file(app, &input).await
        }
        "reload_watch" => reload_watch(app).await,
        "get_default_config" => get_default_config(app).await,
        "update_default_config" => {
            let input: UpdateDefaultConfigInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            update_default_config(app, &input).await
        }
        "browse_server_paths" => {
            let input: BrowsePathsInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            browse_server_paths(&input)
        }
        "list_clients" => list_clients(),
        "list_presets" => list_presets(app).await,
        "save_preset" => {
            let input: PresetInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            save_preset(app, &input).await
        }
        "delete_preset" => {
            let input: DeletePresetInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            delete_preset(app, &input).await
        }
        "get_default_preset" => get_default_preset(app).await,
        "set_default_preset" => {
            let input: SetDefaultPresetInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            set_default_preset(app, &input).await
        }
        "clear_default_preset" => clear_default_preset(app).await,
        "get_preset_guidelines" => Ok(preset_guidelines()),
        other => Err(format!("Unknown MCP tool: {other}")),
    }
}
