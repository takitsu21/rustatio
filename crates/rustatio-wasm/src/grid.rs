use crate::state;
use rustatio_core::{
    primary_tracker_host, FakerConfig, GridImportSettings, InstanceSummary, PresetSettings,
    TorrentInfo,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::future::Future;
use wasm_bindgen::prelude::*;

#[derive(Default)]
struct Outcome {
    succeeded: Vec<String>,
    failed: Vec<Value>,
}

impl Outcome {
    fn success(&mut self, id: u32) {
        self.succeeded.push(id.to_string());
    }

    fn failure(&mut self, id: u32, error: impl Into<String>) {
        let error = error.into();
        self.failed.push(json!({ "id": id.to_string(), "error": error }));
    }

    fn value(self) -> Value {
        json!({ "succeeded": self.succeeded, "failed": self.failed })
    }
}

async fn run_async<F, Fut>(ids_json: JsValue, action: F) -> Result<JsValue, JsValue>
where
    F: Fn(state::WasmFakerInstance) -> Fut,
    Fut: Future<Output = (state::WasmFakerInstance, Result<(), String>)>,
{
    let ids: Vec<u32> = state::from_js(ids_json)?;
    let mut outcome = Outcome::default();

    for id in ids {
        let result = {
            let action = &action;
            state::with_instance(id, |instance| async move {
                let (instance, inner) = action(instance).await;
                (instance, Ok(inner))
            })
            .await
        };
        match result {
            Ok(Ok(())) => outcome.success(id),
            Ok(Err(error)) => outcome.failure(id, error),
            Err(_) => outcome.failure(id, format!("Instance {id} not found")),
        }
    }

    state::to_js(&outcome.value())
}

fn run_sync<F>(ids_json: JsValue, mut action: F) -> Result<JsValue, JsValue>
where
    F: FnMut(&mut state::WasmFakerInstance) -> Result<(), String>,
{
    let ids: Vec<u32> = state::from_js(ids_json)?;
    let mut outcome = Outcome::default();

    state::INSTANCES.with(|instances| {
        let mut instances_ref = instances.borrow_mut();
        for id in ids {
            match instances_ref.get_mut(&id) {
                Some(instance) => match action(instance) {
                    Ok(()) => outcome.success(id),
                    Err(error) => outcome.failure(id, error),
                },
                None => outcome.failure(id, format!("Instance {id} not found")),
            }
        }
    });

    state::to_js(&outcome.value())
}

// --- Grid Operations ---

#[wasm_bindgen]
pub async fn grid_import(
    torrent_files: JsValue,
    config_json: JsValue,
    workflow: JsValue,
) -> Result<JsValue, JsValue> {
    let workflow: Option<rustatio_core::workflow::Workflow> = state::from_js(workflow)?;
    let files: Vec<Vec<u8>> = state::from_js(torrent_files)?;
    let settings: GridImportSettings = state::from_js(config_json)?;

    let mut imported: Vec<Value> = Vec::new();
    let mut duplicates: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut seen_hashes = HashSet::new();

    for file_bytes in &files {
        let torrent = match TorrentInfo::from_bytes_summary(file_bytes) {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!("Failed to parse torrent: {e}"));
                continue;
            }
        };

        let preset = settings.resolve_for_instance();
        let mut config: FakerConfig = preset.into();
        if let Some(flow) = &workflow {
            config.workflow = Some(std::sync::Arc::new(flow.clone()));
        }
        config.initial_uploaded = 0;
        config.initial_downloaded = 0;

        let name = torrent.name.clone();
        let torrent_info_hash = torrent.info_hash;
        let info_hash_hex = state::info_hash_hex(&torrent_info_hash);
        let total_size = torrent.total_size;

        if !seen_hashes.insert(torrent_info_hash) {
            duplicates.push(format!("{name}: duplicate in import batch"));
            continue;
        }
        if state::has_torrent(&torrent_info_hash) {
            duplicates.push(format!("{name}: already imported"));
            continue;
        }

        let id = state::allocate_id();
        let mut seed = state::InstanceSeed::fresh();
        seed.tags = settings.tags.clone();

        match state::build_instance(torrent, config, seed) {
            Ok(mut instance) => {
                if settings.auto_start {
                    if let Err(e) = instance.faker.start().await {
                        errors.push(format!("{name}: {e}"));
                        continue;
                    }
                }

                state::put_instance(id, instance);
                imported.push(json!({
                    "id": id.to_string(),
                    "name": name,
                    "infoHash": info_hash_hex,
                    "totalSize": total_size,
                }));
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }

    let result = json!({ "imported": imported, "duplicates": duplicates, "errors": errors });
    state::to_js(&result)
}

#[wasm_bindgen]
pub async fn grid_start(ids_json: JsValue) -> Result<JsValue, JsValue> {
    run_async(ids_json, |instance| async move {
        let mut instance = instance;
        let result = instance.faker.start().await.map_err(|e| e.to_string());
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn grid_stop(ids_json: JsValue) -> Result<JsValue, JsValue> {
    run_async(ids_json, |instance| async move {
        let mut instance = instance;
        let final_stats = instance.faker.get_stats();
        let result = instance.faker.stop().await.map_err(|e| e.to_string());
        if result.is_ok() {
            instance.cumulative_uploaded = final_stats.uploaded;
            instance.cumulative_downloaded = final_stats.downloaded;
        }
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub fn grid_pause(ids_json: JsValue) -> Result<JsValue, JsValue> {
    run_sync(ids_json, |instance| instance.faker.pause().map_err(|e| e.to_string()))
}

#[wasm_bindgen]
pub fn grid_resume(ids_json: JsValue) -> Result<JsValue, JsValue> {
    run_sync(ids_json, |instance| instance.faker.resume().map_err(|e| e.to_string()))
}

#[wasm_bindgen]
pub fn grid_delete(ids_json: JsValue) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> = state::from_js(ids_json)?;
    let mut outcome = Outcome::default();

    state::INSTANCES.with(|instances| {
        let mut instances_ref = instances.borrow_mut();
        for id in ids {
            if instances_ref.remove(&id).is_some() {
                outcome.success(id);
            } else {
                outcome.failure(id, format!("Instance {id} not found"));
            }
        }
    });

    state::to_js(&outcome.value())
}

#[wasm_bindgen]
pub fn grid_update_config(ids_json: JsValue, config_json: JsValue) -> Result<JsValue, JsValue> {
    let preset: PresetSettings = state::from_js(config_json)?;
    let faker_config: FakerConfig = preset.into();

    run_sync(ids_json, |instance| {
        let workflow = instance.config.workflow.clone();
        let mut new_config = faker_config.clone();
        new_config.workflow = workflow.clone();
        new_config.initial_uploaded = instance.cumulative_uploaded;
        new_config.initial_downloaded = instance.cumulative_downloaded;

        instance.faker.update_config(new_config, None).map_err(|e| e.to_string())?;
        instance.config = FakerConfig { workflow, ..faker_config.clone() };
        Ok(())
    })
}

#[wasm_bindgen]
pub fn grid_tag(
    ids_json: JsValue,
    add_tags: JsValue,
    remove_tags: JsValue,
) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> = state::from_js(ids_json)?;
    let add: Vec<String> = state::from_js(add_tags)?;
    let remove: Vec<String> = state::from_js(remove_tags)?;

    let mut updated = 0u32;

    state::INSTANCES.with(|instances| {
        let mut instances_ref = instances.borrow_mut();
        for id in ids {
            if let Some(instance) = instances_ref.get_mut(&id) {
                for tag in &remove {
                    instance.tags.retain(|t| t != tag);
                }
                for tag in &add {
                    if !instance.tags.contains(tag) {
                        instance.tags.push(tag.clone());
                    }
                }
                updated += 1;
            }
        }
    });

    let result = json!({ "updated": updated });
    state::to_js(&result)
}

#[wasm_bindgen]
pub fn set_instance_tags(id: u32, tags_json: JsValue) -> Result<(), JsValue> {
    let tags: Vec<String> = state::from_js(tags_json)?;

    state::INSTANCES.with(|instances| {
        let mut instances_ref = instances.borrow_mut();
        match instances_ref.get_mut(&id) {
            Some(instance) => {
                instance.tags = tags;
                Ok(())
            }
            None => Err(JsValue::from_str(&format!("Instance {id} not found"))),
        }
    })
}

#[wasm_bindgen]
pub fn list_summaries() -> Result<JsValue, JsValue> {
    let summaries: Vec<InstanceSummary> = state::INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        instances_ref
            .iter()
            .map(|(id, instance)| {
                let stats = instance.faker.get_stats();
                InstanceSummary {
                    id: id.to_string(),
                    name: instance.torrent.name.clone(),
                    info_hash: state::info_hash_hex(&instance.torrent_info_hash),
                    primary_tracker_host: primary_tracker_host(&instance.torrent.announce),
                    state: rustatio_core::faker_state_label(stats.state, stats.is_idling)
                        .to_string(),
                    is_tracker_invalid: stats.tracker_error.is_some(),
                    tracker_error: stats.tracker_error.clone(),
                    tracker_retry_attempt: stats.tracker_retry_attempt,
                    tracker_retry_at_ms: stats.tracker_retry_at_ms,
                    tags: instance.tags.clone(),
                    total_size: instance.torrent.total_size,
                    uploaded: stats.uploaded,
                    downloaded: stats.downloaded,
                    ratio: stats.ratio,
                    current_upload_rate: stats.current_upload_rate,
                    current_download_rate: stats.current_download_rate,
                    seeders: stats.seeders,
                    leechers: stats.leechers,
                    left: stats.left,
                    torrent_completion: stats.torrent_completion,
                    source: rustatio_core::source_label(false).to_string(),
                    created_at: instance.created_at,
                    is_idling: stats.is_idling,
                    idling_reason: stats.idling_reason.clone(),
                    stop_condition_met: stats.stop_condition_met,
                    post_stop_action: stats.post_stop_action,
                    effective_stop_at_ratio: stats.effective_stop_at_ratio,
                }
            })
            .collect()
    });

    state::to_js(&summaries)
}

#[cfg(test)]
mod tests {
    use super::Outcome;

    #[test]
    fn batch_outcome_preserves_result_shape() {
        let mut outcome = Outcome::default();
        outcome.success(1);
        outcome.failure(2, "failed");

        let value = outcome.value();

        assert_eq!(value["succeeded"], serde_json::json!(["1"]));
        assert_eq!(value["failed"], serde_json::json!([{ "id": "2", "error": "failed" }]));
    }
}
