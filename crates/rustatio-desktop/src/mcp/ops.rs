use crate::error::AppError;
use crate::instance::{FakerInstance, build_summary};
use crate::state::AppState;
use rustatio_core::grid::InstanceSummary;
use rustatio_core::torrent::{ClientType, TorrentInfo};
use rustatio_core::validation;
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_mcp_commands::McpServer;

async fn ensure_writable(state: &AppState) -> Result<(), String> {
    if state.settings.mcp.read().await.read_only {
        return Err("MCP is running in read-only mode".to_string());
    }

    Ok(())
}

fn detail_value(id: u32, instance: &FakerInstance) -> Result<Value, String> {
    let stats = instance.faker.stats_snapshot();
    let stats = rustatio_mcp::view::sanitize_stats(&stats)?;

    Ok(json!({
        "id": id.to_string(),
        "torrent": instance.torrent,
        "config": instance.config,
        "stats": stats,
        "created_at": instance.created_at,
        "source": crate::instance::source_label(instance.source),
        "tags": instance.tags,
    }))
}

fn summary_for(id: u32, instance: &FakerInstance) -> InstanceSummary {
    instance.faker.with_stats(|stats| build_summary(id, instance, stats))
}

async fn read_torrent(
    input: &rustatio_mcp::inputs::AddTorrentInput,
) -> Result<TorrentInfo, String> {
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
            if metadata.len() > rustatio_mcp::view::MAX_TORRENT_BYTES {
                return Err("Torrent file exceeds the 10 MiB limit".to_string());
            }

            let bytes = tokio::fs::read(&path)
                .await
                .map_err(|error| format!("Failed to read torrent file: {error}"))?;
            TorrentInfo::from_bytes(&bytes).map_err(|error| format!("Invalid torrent: {error}"))
        }
        (None, Some(encoded)) => {
            let bytes = rustatio_mcp::view::decode_torrent_base64(encoded)?;
            TorrentInfo::from_bytes(&bytes).map_err(|error| format!("Invalid torrent: {error}"))
        }
    }
}

async fn add_torrent(
    app: &AppHandle<Wry>,
    input: rustatio_mcp::inputs::AddTorrentInput,
) -> Result<Value, String> {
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

    let defaults = state.settings.default_config.read().await.clone().unwrap_or_default();
    let mut config = state.settings.workflows.read().await.apply(defaults);
    if let Some(settings) = input.settings.as_ref() {
        settings.apply(&mut config).map_err(|error| error.to_string())?;
    }

    let tags = input
        .tags
        .as_deref()
        .or_else(|| input.settings.as_ref().and_then(|item| item.tags.as_deref()))
        .map_or_else(Vec::new, rustatio_mcp::inputs::normalize_tags);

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
    action: rustatio_mcp::view::BatchAction,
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
            results.push(json!({"id": id.to_string(), "ok": false, "error": AppError::NotFound(id).to_string()}));
            continue;
        };

        match action {
            rustatio_mcp::view::BatchAction::Start => match faker.start().await {
                Ok(()) => {
                    state_changed = true;
                    results.push(json!({"id": id.to_string(), "ok": true}));
                }
                Err(error) => results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()})),
            },
            rustatio_mcp::view::BatchAction::Pause => match faker.pause().await {
                Ok(()) => {
                    state_changed = true;
                    results.push(json!({"id": id.to_string(), "ok": true}));
                }
                Err(error) => results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()})),
            },
            rustatio_mcp::view::BatchAction::Resume => match faker.resume().await {
                Ok(()) => {
                    state_changed = true;
                    results.push(json!({"id": id.to_string(), "ok": true}));
                }
                Err(error) => results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()})),
            },
            rustatio_mcp::view::BatchAction::Recover => match faker.recover_tracker().await {
                Ok(stats) => {
                    state_changed = true;
                    let stats = rustatio_mcp::view::sanitize_stats(&stats)?;
                    results.push(json!({"id": id.to_string(), "ok": true, "stats": stats}));
                }
                Err(error) => results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()})),
            },
            rustatio_mcp::view::BatchAction::Stop => {
                match faker.stop().await {
                    Ok(()) => {
                        // Read the totals once stopped: only then do they include a pending tick.
                        let stats = faker.stats_snapshot();
                        if let Some(instance) = state.fakers.write().await.get_mut(&id) {
                            instance.cumulative_uploaded = stats.uploaded;
                            instance.cumulative_downloaded = stats.downloaded;
                            instance.config.completion_percent = stats.torrent_completion;
                        }
                        cumulative_changed = true;
                        state_changed = true;
                        let stats = rustatio_mcp::view::sanitize_stats(&stats)?;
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

    let save_error =
        if cumulative_changed { state.save_state().await.err().map(String::from) } else { None };

    Ok(json!({
        "action": action.name(),
        "results": results,
        "save_error": save_error,
    }))
}

async fn update_instances(
    app: &AppHandle<Wry>,
    input: rustatio_mcp::inputs::UpdateInstancesInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    let ids = rustatio_mcp::inputs::parse_ids(&input.ids)?;
    let patch = input.settings;
    let tags = patch.normalized_tags();
    let mut results = Vec::with_capacity(ids.len());
    let mut changed_any = false;

    for id in ids {
        let current = {
            let fakers = state.fakers.read().await;
            fakers.get(&id).map(|instance| {
                (instance.config.clone(), Arc::clone(&instance.faker), instance.proxy_id.clone())
            })
        };
        let Some((mut config, faker, proxy_id)) = current else {
            results.push(json!({"id": id.to_string(), "ok": false, "error": AppError::NotFound(id).to_string()}));
            continue;
        };

        if let Err(error) = patch.apply(&mut config) {
            results.push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()}));
            continue;
        }

        let config_changed = patch.has_config_changes();
        if config_changed {
            let updated = match state.client_for(proxy_id.as_deref()).await {
                Ok(client) => faker
                    .update_config(config.clone(), Some(client))
                    .await
                    .map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            if let Err(error) = updated {
                results.push(json!({"id": id.to_string(), "ok": false, "error": error}));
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
            results.push(json!({"id": id.to_string(), "ok": false, "error": AppError::NotFound(id).to_string()}));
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

    let save_error =
        if changed_any { state.save_state().await.err().map(String::from) } else { None };

    Ok(json!({"results": results, "save_error": save_error}))
}

async fn delete_instances(
    app: &AppHandle<Wry>,
    input: rustatio_mcp::inputs::DeleteInstancesInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    if !input.confirm {
        return Err("Deletion requires `confirm: true`".to_string());
    }

    let ids = rustatio_mcp::inputs::parse_ids(&input.ids)?;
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
                results.push(json!({"id": id.to_string(), "ok": false, "error": AppError::NotFound(id).to_string()}));
            }
            Err(error) => {
                results
                    .push(json!({"id": id.to_string(), "ok": false, "error": error.to_string()}));
            }
        }
    }

    let save_error =
        if deleted.is_empty() { None } else { state.save_state().await.err().map(String::from) };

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
    let settings = state.settings.mcp.read().await.clone();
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
        let settings = state.settings.watch.read().await.clone().unwrap_or_default();
        let watch_dir = crate::watch::default_watch_dir(Some(&settings));
        rustatio_watch::types::WatchStatus {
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
    let settings = state.settings.watch.read().await.clone().unwrap_or_default();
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
    input: &rustatio_mcp::inputs::WatchConfigInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;

    let mut settings = state.settings.watch.read().await.clone().unwrap_or_default();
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

async fn reload_watch_file(
    app: &AppHandle<Wry>,
    input: &rustatio_mcp::inputs::WatchFileInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    let watch = state.watch.read().await;
    let watch = watch.as_ref().ok_or_else(|| "Watch service not initialized".to_string())?;
    watch.reload_file(&input.filename).await?;
    Ok(json!({ "reloaded": input.filename }))
}

async fn delete_watch_file(
    app: &AppHandle<Wry>,
    input: &rustatio_mcp::inputs::DeleteWatchFileInput,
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
    let defaults = state.settings.default_config.read().await.clone().unwrap_or_default();
    let config = state.settings.workflows.read().await.apply(defaults);
    Ok(json!({ "config": config }))
}

async fn update_default_config(
    app: &AppHandle<Wry>,
    input: &rustatio_mcp::inputs::UpdateDefaultConfigInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    if input.settings.tags.is_some() {
        return Err("Tags cannot be set on the default configuration".to_string());
    }

    let previous = state.settings.default_config.read().await.clone();
    let mut config = previous.clone().unwrap_or_default();
    input.settings.apply(&mut config).map_err(|error| error.to_string())?;
    *state.settings.default_config.write().await = Some(config.clone());

    if let Err(error) = state.save_state().await {
        *state.settings.default_config.write().await = previous;
        return Err(error.into());
    }

    Ok(json!({ "config": config }))
}

fn browse_server_paths(input: &rustatio_mcp::inputs::BrowsePathsInput) -> Result<Value, String> {
    rustatio_mcp::view::browse_paths(input.path.as_deref().unwrap_or("."))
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

struct DesktopPresetStore {
    state: AppState,
}

#[async_trait::async_trait]
impl rustatio_mcp::presets::PresetStore for DesktopPresetStore {
    async fn list(&self) -> Vec<rustatio_mcp::presets::PresetRecord> {
        self.state.list_custom_presets().await
    }

    async fn upsert(&self, preset: rustatio_mcp::presets::PresetRecord) -> Result<(), String> {
        Ok(self.state.upsert_custom_preset(preset).await?)
    }

    async fn delete(&self, id: &str) -> Result<(), String> {
        Ok(self.state.delete_custom_preset(id).await?)
    }

    async fn get_default(&self) -> Option<rustatio_mcp::presets::DefaultRecord> {
        self.state.get_default_preset().await
    }

    async fn set_default(
        &self,
        preset: Option<rustatio_mcp::presets::DefaultRecord>,
    ) -> Result<(), String> {
        Ok(self.state.set_default_preset(preset).await?)
    }
}

fn preset_store(app: &AppHandle<Wry>) -> DesktopPresetStore {
    DesktopPresetStore { state: app.state::<AppState>().inner().clone() }
}

async fn save_preset(
    app: &AppHandle<Wry>,
    input: &rustatio_mcp::inputs::PresetInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    rustatio_mcp::presets::save_preset(&preset_store(app), input).await
}

async fn delete_preset(
    app: &AppHandle<Wry>,
    input: &rustatio_mcp::inputs::DeletePresetInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    rustatio_mcp::presets::delete_preset(&preset_store(app), input).await
}

async fn get_default_preset(app: &AppHandle<Wry>) -> Result<Value, String> {
    Ok(rustatio_mcp::presets::get_default_preset(&preset_store(app)).await)
}

async fn set_default_preset(
    app: &AppHandle<Wry>,
    input: &rustatio_mcp::inputs::SetDefaultPresetInput,
) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    rustatio_mcp::presets::set_default_preset(&preset_store(app), input).await
}

async fn clear_default_preset(app: &AppHandle<Wry>) -> Result<Value, String> {
    let state = app.state::<AppState>();
    ensure_writable(&state).await?;
    rustatio_mcp::presets::clear_default_preset(&preset_store(app)).await
}

fn preset_guidelines() -> Value {
    rustatio_mcp::presets::guidelines_value()
}

pub async fn call(app: &AppHandle<Wry>, name: &str, input: Value) -> Result<Value, String> {
    match name {
        "list_instances" => {
            let input: rustatio_mcp::inputs::ListInstancesInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            let state = app.state::<AppState>();
            let summaries = {
                let fakers = state.fakers.read().await;
                fakers.iter().map(|(id, instance)| summary_for(*id, instance)).collect()
            };
            Ok(rustatio_mcp::view::list_value(summaries, &input))
        }
        "get_instance" => {
            let input: rustatio_mcp::inputs::GetInstanceInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            let id = rustatio_mcp::inputs::parse_ids(&[input.id])?
                .first()
                .copied()
                .ok_or_else(|| "`id` must not be empty".to_string())?;
            let state = app.state::<AppState>();
            let fakers = state.fakers.read().await;
            let instance = fakers.get(&id).ok_or(AppError::NotFound(id))?;
            detail_value(id, instance)
        }
        "add_torrent" => {
            let input: rustatio_mcp::inputs::AddTorrentInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            add_torrent(app, input).await
        }
        "start_instances" => {
            let input: rustatio_mcp::inputs::BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(
                app,
                rustatio_mcp::inputs::parse_ids(&input.ids)?,
                rustatio_mcp::view::BatchAction::Start,
            )
            .await
        }
        "stop_instances" => {
            let input: rustatio_mcp::inputs::BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(
                app,
                rustatio_mcp::inputs::parse_ids(&input.ids)?,
                rustatio_mcp::view::BatchAction::Stop,
            )
            .await
        }
        "pause_instances" => {
            let input: rustatio_mcp::inputs::BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(
                app,
                rustatio_mcp::inputs::parse_ids(&input.ids)?,
                rustatio_mcp::view::BatchAction::Pause,
            )
            .await
        }
        "resume_instances" => {
            let input: rustatio_mcp::inputs::BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(
                app,
                rustatio_mcp::inputs::parse_ids(&input.ids)?,
                rustatio_mcp::view::BatchAction::Resume,
            )
            .await
        }
        "recover_tracker" => {
            let input: rustatio_mcp::inputs::BatchInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            run_batch(
                app,
                rustatio_mcp::inputs::parse_ids(&input.ids)?,
                rustatio_mcp::view::BatchAction::Recover,
            )
            .await
        }
        "update_instances" => {
            let input: rustatio_mcp::inputs::UpdateInstancesInput =
                serde_json::from_value(input)
                    .map_err(|error| format!("Invalid arguments: {error}"))?;
            update_instances(app, input).await
        }
        "delete_instances" => {
            let input: rustatio_mcp::inputs::DeleteInstancesInput =
                serde_json::from_value(input)
                    .map_err(|error| format!("Invalid arguments: {error}"))?;
            delete_instances(app, input).await
        }
        "get_server_status" => server_status(app).await,
        "get_logs" => {
            let input: rustatio_mcp::inputs::GetLogsInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            Ok(rustatio_mcp::view::log_value(&input))
        }
        "get_watch_status" => watch_status(app).await,
        "get_watch_config" => get_watch_config(app).await,
        "update_watch_config" => {
            let input: rustatio_mcp::inputs::WatchConfigInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            update_watch_config(app, &input).await
        }
        "list_watch_files" => list_watch_files(app).await,
        "reload_watch_file" => {
            let input: rustatio_mcp::inputs::WatchFileInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            reload_watch_file(app, &input).await
        }
        "delete_watch_file" => {
            let input: rustatio_mcp::inputs::DeleteWatchFileInput =
                serde_json::from_value(input)
                    .map_err(|error| format!("Invalid arguments: {error}"))?;
            delete_watch_file(app, &input).await
        }
        "reload_watch" => reload_watch(app).await,
        "get_default_config" => get_default_config(app).await,
        "update_default_config" => {
            let input: rustatio_mcp::inputs::UpdateDefaultConfigInput =
                serde_json::from_value(input)
                    .map_err(|error| format!("Invalid arguments: {error}"))?;
            update_default_config(app, &input).await
        }
        "browse_server_paths" => {
            let input: rustatio_mcp::inputs::BrowsePathsInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            browse_server_paths(&input)
        }
        "list_clients" => list_clients(),
        "list_workflows" => {
            let state = app.state::<AppState>();
            let library = state.settings.workflows.read().await;
            Ok(json!(&*library))
        }
        "save_workflows" => {
            let state = app.state::<AppState>();
            ensure_writable(&state).await?;
            let library: rustatio_mcp::inputs::WorkflowsInput =
                serde_json::from_value(input).map_err(|error| error.to_string())?;
            state.save_workflows(library.into()).await?;
            Ok(json!({"saved": true}))
        }
        "list_presets" => list_presets(app).await,
        "save_preset" => {
            let input: rustatio_mcp::inputs::PresetInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            save_preset(app, &input).await
        }
        "delete_preset" => {
            let input: rustatio_mcp::inputs::DeletePresetInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            delete_preset(app, &input).await
        }
        "get_default_preset" => get_default_preset(app).await,
        "set_default_preset" => {
            let input: rustatio_mcp::inputs::SetDefaultPresetInput = serde_json::from_value(input)
                .map_err(|error| format!("Invalid arguments: {error}"))?;
            set_default_preset(app, &input).await
        }
        "clear_default_preset" => clear_default_preset(app).await,
        "get_preset_guidelines" => Ok(preset_guidelines()),
        other => Err(format!("Unknown MCP tool: {other}")),
    }
}
