use crate::state::{
    allocate_id, now_millis, put_instance, take_instance, to_js, WasmFakerInstance, INSTANCES,
};
use rustatio_core::{
    primary_tracker_host, FakerConfig, FakerState, GridImportSettings, InstanceSummary,
    PresetSettings, RatioFaker, TorrentInfo,
};
use std::fmt::Write;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

// --- Grid Operations ---

#[wasm_bindgen]
pub async fn grid_import(torrent_files: JsValue, config_json: JsValue) -> Result<JsValue, JsValue> {
    let files: Vec<Vec<u8>> = serde_wasm_bindgen::from_value(torrent_files)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let settings: GridImportSettings = serde_wasm_bindgen::from_value(config_json)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let mut imported: Vec<serde_json::Value> = Vec::new();
    let mut duplicates: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut seen_hashes = std::collections::HashSet::new();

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
        config.initial_uploaded = 0;
        config.initial_downloaded = 0;

        let name = torrent.name.clone();
        let info_hash_hex = torrent.info_hash.iter().fold(String::new(), |mut acc, b| {
            let _ = write!(acc, "{b:02x}");
            acc
        });
        let torrent_info_hash = torrent.info_hash;
        let total_size = torrent.total_size;

        if !seen_hashes.insert(torrent_info_hash) {
            duplicates.push(format!("{name}: duplicate in import batch"));
            continue;
        }

        let already_imported = INSTANCES.with(|instances| {
            instances
                .borrow()
                .values()
                .any(|instance| instance.torrent_info_hash == torrent_info_hash)
        });
        if already_imported {
            duplicates.push(format!("{name}: already imported"));
            continue;
        }

        let id = allocate_id();

        let torrent = Arc::new(torrent.without_files());
        let summary = Arc::new(torrent.summary());

        match RatioFaker::new(Arc::clone(&torrent), config.clone(), None) {
            Ok(mut faker) => {
                if settings.auto_start {
                    if let Err(e) = faker.start().await {
                        errors.push(format!("{name}: {e}"));
                        continue;
                    }
                }

                INSTANCES.with(|instances| {
                    instances.borrow_mut().insert(
                        id,
                        WasmFakerInstance {
                            faker,
                            torrent,
                            summary,
                            config,
                            torrent_info_hash,
                            cumulative_uploaded: 0,
                            cumulative_downloaded: 0,
                            tags: settings.tags.clone(),
                            created_at: now_millis(),
                        },
                    );
                });

                imported.push(serde_json::json!({
                    "id": id.to_string(),
                    "name": name,
                    "infoHash": info_hash_hex,
                    "totalSize": total_size,
                }));
            }
            Err(e) => {
                errors.push(format!("{name}: {e}"));
            }
        }
    }

    let result =
        serde_json::json!({ "imported": imported, "duplicates": duplicates, "errors": errors });
    to_js(&result)
}

#[wasm_bindgen]
pub async fn grid_start(ids_json: JsValue) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> =
        serde_wasm_bindgen::from_value(ids_json).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let mut succeeded: Vec<String> = Vec::new();
    let mut failed: Vec<serde_json::Value> = Vec::new();

    for id in ids {
        match take_instance(id) {
            Ok(mut instance) => {
                match instance.faker.start().await {
                    Ok(()) => succeeded.push(id.to_string()),
                    Err(e) => failed
                        .push(serde_json::json!({ "id": id.to_string(), "error": e.to_string() })),
                }
                put_instance(id, instance);
            }
            Err(_) => {
                failed.push(serde_json::json!({ "id": id.to_string(), "error": format!("Instance {} not found", id) }));
            }
        }
    }

    let result = serde_json::json!({ "succeeded": succeeded, "failed": failed });
    to_js(&result)
}

#[wasm_bindgen]
pub async fn grid_stop(ids_json: JsValue) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> =
        serde_wasm_bindgen::from_value(ids_json).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let mut succeeded: Vec<String> = Vec::new();
    let mut failed: Vec<serde_json::Value> = Vec::new();

    for id in ids {
        match take_instance(id) {
            Ok(mut instance) => {
                let final_stats = instance.faker.get_stats();
                match instance.faker.stop().await {
                    Ok(()) => {
                        instance.cumulative_uploaded = final_stats.uploaded;
                        instance.cumulative_downloaded = final_stats.downloaded;
                        succeeded.push(id.to_string());
                    }
                    Err(e) => failed
                        .push(serde_json::json!({ "id": id.to_string(), "error": e.to_string() })),
                }
                put_instance(id, instance);
            }
            Err(_) => {
                failed.push(serde_json::json!({ "id": id.to_string(), "error": format!("Instance {} not found", id) }));
            }
        }
    }

    let result = serde_json::json!({ "succeeded": succeeded, "failed": failed });
    to_js(&result)
}

#[wasm_bindgen]
pub fn grid_pause(ids_json: JsValue) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> =
        serde_wasm_bindgen::from_value(ids_json).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let mut succeeded: Vec<String> = Vec::new();
    let mut failed: Vec<serde_json::Value> = Vec::new();

    for id in ids {
        match take_instance(id) {
            Ok(mut instance) => {
                match instance.faker.pause() {
                    Ok(()) => succeeded.push(id.to_string()),
                    Err(e) => failed
                        .push(serde_json::json!({ "id": id.to_string(), "error": e.to_string() })),
                }
                put_instance(id, instance);
            }
            Err(_) => {
                failed.push(serde_json::json!({ "id": id.to_string(), "error": format!("Instance {} not found", id) }));
            }
        }
    }

    let result = serde_json::json!({ "succeeded": succeeded, "failed": failed });
    to_js(&result)
}

#[wasm_bindgen]
pub fn grid_resume(ids_json: JsValue) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> =
        serde_wasm_bindgen::from_value(ids_json).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let mut succeeded: Vec<String> = Vec::new();
    let mut failed: Vec<serde_json::Value> = Vec::new();

    for id in ids {
        match take_instance(id) {
            Ok(mut instance) => {
                match instance.faker.resume() {
                    Ok(()) => succeeded.push(id.to_string()),
                    Err(e) => failed
                        .push(serde_json::json!({ "id": id.to_string(), "error": e.to_string() })),
                }
                put_instance(id, instance);
            }
            Err(_) => {
                failed.push(serde_json::json!({ "id": id.to_string(), "error": format!("Instance {} not found", id) }));
            }
        }
    }

    let result = serde_json::json!({ "succeeded": succeeded, "failed": failed });
    to_js(&result)
}

#[wasm_bindgen]
pub fn grid_delete(ids_json: JsValue) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> =
        serde_wasm_bindgen::from_value(ids_json).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let mut succeeded: Vec<String> = Vec::new();
    let mut failed: Vec<serde_json::Value> = Vec::new();

    INSTANCES.with(|instances| {
        let mut instances_ref = instances.borrow_mut();
        for id in ids {
            if instances_ref.remove(&id).is_some() {
                succeeded.push(id.to_string());
            } else {
                failed.push(serde_json::json!({ "id": id.to_string(), "error": format!("Instance {} not found", id) }));
            }
        }
    });

    let result = serde_json::json!({ "succeeded": succeeded, "failed": failed });
    to_js(&result)
}

#[wasm_bindgen]
pub fn grid_update_config(ids_json: JsValue, config_json: JsValue) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> =
        serde_wasm_bindgen::from_value(ids_json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let preset: PresetSettings = serde_wasm_bindgen::from_value(config_json)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    let faker_config: FakerConfig = preset.into();

    let mut succeeded: Vec<String> = Vec::new();
    let mut failed: Vec<serde_json::Value> = Vec::new();

    INSTANCES.with(|instances| {
        let mut instances_ref = instances.borrow_mut();
        for id in ids {
            match instances_ref.get_mut(&id) {
                Some(instance) => {
                    let mut new_config = faker_config.clone();
                    new_config.initial_uploaded = instance.cumulative_uploaded;
                    new_config.initial_downloaded = instance.cumulative_downloaded;

                    match instance.faker.update_config(new_config, None) {
                        Ok(()) => {
                            instance.config = faker_config.clone();
                            succeeded.push(id.to_string());
                        }
                        Err(e) => {
                            failed.push(serde_json::json!({ "id": id.to_string(), "error": e.to_string() }));
                        }
                    }
                }
                None => {
                    failed.push(
                        serde_json::json!({ "id": id.to_string(), "error": format!("Instance {} not found", id) }),
                    );
                }
            }
        }
    });

    let result = serde_json::json!({ "succeeded": succeeded, "failed": failed });
    to_js(&result)
}

#[wasm_bindgen]
pub fn grid_tag(
    ids_json: JsValue,
    add_tags: JsValue,
    remove_tags: JsValue,
) -> Result<JsValue, JsValue> {
    let ids: Vec<u32> =
        serde_wasm_bindgen::from_value(ids_json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let add: Vec<String> =
        serde_wasm_bindgen::from_value(add_tags).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let remove: Vec<String> = serde_wasm_bindgen::from_value(remove_tags)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let mut updated = 0u32;

    INSTANCES.with(|instances| {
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

    let result = serde_json::json!({ "updated": updated });
    to_js(&result)
}

#[wasm_bindgen]
pub fn set_instance_tags(id: u32, tags_json: JsValue) -> Result<(), JsValue> {
    let tags: Vec<String> =
        serde_wasm_bindgen::from_value(tags_json).map_err(|e| JsValue::from_str(&e.to_string()))?;

    INSTANCES.with(|instances| {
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
    let mut summaries: Vec<InstanceSummary> = Vec::new();

    // Collect IDs first to avoid borrow issues with async get_stats
    let ids: Vec<u32> = INSTANCES.with(|instances| instances.borrow().keys().copied().collect());

    for id in ids {
        let instance = take_instance(id)?;
        let stats = instance.faker.get_stats();
        let info_hash_hex = instance.torrent_info_hash.iter().fold(String::new(), |mut acc, b| {
            let _ = write!(acc, "{b:02x}");
            acc
        });

        summaries.push(InstanceSummary {
            id: id.to_string(),
            name: instance.torrent.name.clone(),
            info_hash: info_hash_hex,
            primary_tracker_host: primary_tracker_host(&instance.torrent.announce),
            state: match stats.state {
                FakerState::Paused => "paused".to_string(),
                _ if stats.is_idling => "idle".to_string(),
                _ => format!("{:?}", stats.state).to_lowercase(),
            },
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
            source: "manual".to_string(),
            created_at: instance.created_at,
            is_idling: stats.is_idling,
            idling_reason: stats.idling_reason.clone(),
            stop_condition_met: stats.stop_condition_met,
            post_stop_action: stats.post_stop_action,
            effective_stop_at_ratio: stats.effective_stop_at_ratio,
        });

        put_instance(id, instance);
    }

    to_js(&summaries)
}
