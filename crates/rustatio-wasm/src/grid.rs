use crate::state;
use rustatio_core::faker::{source_label, FakerConfig, PresetSettings};
use rustatio_core::grid::{GridImportSettings, InstanceSummary};
use rustatio_core::torrent::{hex_info_hash, TorrentInfo};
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

async fn run_each<Fut>(ids_json: JsValue, action: impl Fn(u32) -> Fut) -> Result<JsValue, JsValue>
where
    Fut: Future<Output = Result<(), String>>,
{
    let ids: Vec<u32> = state::from_js(ids_json)?;
    let mut outcome = Outcome::default();
    for id in ids {
        match action(id).await {
            Ok(()) => outcome.success(id),
            Err(error) => outcome.failure(id, error),
        }
    }
    state::to_js(&outcome.value())
}

// --- Grid Operations ---

#[wasm_bindgen]
pub async fn grid_import(
    torrent_files: JsValue,
    config_json: JsValue,
    library: JsValue,
) -> Result<JsValue, JsValue> {
    let library: rustatio_core::workflow::Library = state::from_js(library)?;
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

        let config = settings.faker_config(&library);

        let name = torrent.name.clone();
        let torrent_info_hash = torrent.info_hash;
        let info_hash_hex = hex_info_hash(&torrent_info_hash);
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

        match state::build_instance(id, torrent, config, seed) {
            Ok(instance) => {
                let faker = instance.faker.clone();
                state::put_instance(id, instance);
                if settings.auto_start {
                    if let Err(e) = faker.start().await {
                        errors.push(format!("{name}: failed to start: {e}"));
                    }
                }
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
    run_each(
        ids_json,
        |id| async move { state::faker(id)?.start().await.map_err(|e| e.to_string()) },
    )
    .await
}

#[wasm_bindgen]
pub async fn grid_stop(ids_json: JsValue) -> Result<JsValue, JsValue> {
    run_each(ids_json, |id| async move { state::stop(id).await.map(|_| ()) }).await
}

#[wasm_bindgen]
pub async fn grid_pause(ids_json: JsValue) -> Result<JsValue, JsValue> {
    run_each(
        ids_json,
        |id| async move { state::faker(id)?.pause().await.map_err(|e| e.to_string()) },
    )
    .await
}

#[wasm_bindgen]
pub async fn grid_resume(ids_json: JsValue) -> Result<JsValue, JsValue> {
    run_each(
        ids_json,
        |id| async move { state::faker(id)?.resume().await.map_err(|e| e.to_string()) },
    )
    .await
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
                outcome.failure(id, state::not_found(id));
            }
        }
    });

    state::to_js(&outcome.value())
}

#[wasm_bindgen]
pub async fn grid_update_config(
    ids_json: JsValue,
    config_json: JsValue,
) -> Result<JsValue, JsValue> {
    let preset: PresetSettings = state::from_js(config_json)?;
    let base: &FakerConfig = &preset.into();

    run_each(ids_json, |id| async move {
        let (faker_config, config) = state::edit_instance(id, |instance| {
            let config = FakerConfig { workflow: instance.config.workflow.clone(), ..base.clone() };
            let faker_config = FakerConfig {
                initial_uploaded: instance.cumulative_uploaded,
                initial_downloaded: instance.cumulative_downloaded,
                ..config.clone()
            };
            (faker_config, config)
        })?;
        state::update_config(id, faker_config, config).await
    })
    .await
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

    state::edit_instance(id, |instance| instance.tags = tags).map_err(state::js_error)
}

#[wasm_bindgen]
pub fn list_summaries() -> Result<JsValue, JsValue> {
    let summaries: Vec<InstanceSummary> = state::INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        instances_ref
            .iter()
            .map(|(id, instance)| {
                let id = id.to_string();
                InstanceSummary {
                    tags: instance.tags.clone(),
                    source: source_label(false).to_string(),
                    created_at: instance.created_at,
                    ..instance.faker.with_stats(|stats| {
                        InstanceSummary::from_stats(id, &instance.summary, stats)
                    })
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
