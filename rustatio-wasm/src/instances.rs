use crate::state::{allocate_id, now_millis, to_js, with_instance, WasmFakerInstance, INSTANCES};
use rustatio_core::{ClientType, FakerConfig, RatioFaker, TorrentInfo};
use std::sync::Arc;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn create_instance() -> u32 {
    allocate_id()
}

#[wasm_bindgen]
pub fn delete_instance(id: u32) -> Result<(), JsValue> {
    INSTANCES.with(|instances| {
        instances.borrow_mut().remove(&id);
        Ok(())
    })
}

#[wasm_bindgen]
pub fn load_torrent(file_bytes: &[u8]) -> Result<JsValue, JsValue> {
    rustatio_core::log_info!("Loading torrent file ({} bytes)", file_bytes.len());

    let torrent = TorrentInfo::from_bytes_summary(file_bytes).map_err(|e| {
        let error_msg = format!("Failed to load torrent: {e}");
        rustatio_core::log_error!("{}", error_msg);
        JsValue::from_str(&error_msg)
    })?;

    rustatio_core::log_info!("Torrent loaded: {} ({} bytes)", torrent.name, torrent.total_size);

    to_js(&torrent)
}

#[wasm_bindgen]
pub fn load_instance_torrent(id: u32, file_bytes: &[u8]) -> Result<JsValue, JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    rustatio_core::log_info!("Loading torrent for instance {} ({} bytes)", id, file_bytes.len());

    let torrent = TorrentInfo::from_bytes_summary(file_bytes).map_err(|e| {
        let error_msg = format!("Failed to load torrent: {e}");
        rustatio_core::log_error!("{}", error_msg);
        JsValue::from_str(&error_msg)
    })?;

    let torrent_info_hash = torrent.info_hash;
    let config = FakerConfig::default();
    let response_torrent = torrent.clone();

    let duplicate = INSTANCES.with(|instances| {
        instances.borrow().iter().any(|(existing_id, instance)| {
            *existing_id != id && instance.torrent_info_hash == torrent_info_hash
        })
    });
    if duplicate {
        return Err(JsValue::from_str("Duplicate torrent skipped: already imported"));
    }

    let torrent = Arc::new(torrent.without_files());
    let summary = Arc::new(torrent.summary());

    let faker = RatioFaker::new(Arc::clone(&torrent), config.clone(), None)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    INSTANCES.with(|instances| {
        instances.borrow_mut().insert(
            id,
            WasmFakerInstance {
                faker,
                torrent: Arc::clone(&torrent),
                summary,
                config,
                torrent_info_hash,
                cumulative_uploaded: 0,
                cumulative_downloaded: 0,
                tags: Vec::new(),
                created_at: now_millis(),
            },
        );
    });

    rustatio_core::log_info!(
        "Torrent loaded for instance {}: {} ({} bytes)",
        id,
        torrent.name,
        torrent.total_size
    );

    to_js(&response_torrent)
}

#[wasm_bindgen]
pub fn update_instance_config(id: u32, config_json: JsValue) -> Result<(), JsValue> {
    let config: FakerConfig = serde_wasm_bindgen::from_value(config_json)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    INSTANCES.with(|instances| {
        let mut instances_ref = instances.borrow_mut();
        let instance = instances_ref
            .get_mut(&id)
            .ok_or_else(|| JsValue::from_str(&format!("Instance {id} not found")))?;

        instance
            .faker
            .update_config(config.clone(), None)
            .map_err(|e| JsValue::from_str(&format!("Failed to update faker config: {e}")))?;
        instance.config = config;
        Ok(())
    })
}

#[wasm_bindgen]
pub async fn start_faker(
    id: u32,
    torrent_json: JsValue,
    config_json: JsValue,
) -> Result<(), JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));

    let torrent: TorrentInfo = serde_wasm_bindgen::from_value(torrent_json)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let mut config: FakerConfig = serde_wasm_bindgen::from_value(config_json)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let torrent_info_hash = torrent.info_hash;

    // Preserve cumulative stats if same torrent
    let (cumulative_uploaded, cumulative_downloaded, tags, created_at) = INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        if let Some(existing) = instances_ref.get(&id) {
            if existing.torrent_info_hash == torrent_info_hash {
                rustatio_core::log_info!(
                    "Same torrent detected - continuing with cumulative stats: uploaded={} bytes, downloaded={} bytes",
                    existing.cumulative_uploaded,
                    existing.cumulative_downloaded
                );
                (
                    existing.cumulative_uploaded,
                    existing.cumulative_downloaded,
                    existing.tags.clone(),
                    existing.created_at,
                )
            } else {
                rustatio_core::log_info!(
                    "Different torrent detected - resetting cumulative stats (was: {}, now: {})",
                    existing.torrent.name,
                    torrent.name
                );
                (0u64, 0u64, Vec::new(), now_millis())
            }
        } else {
            (0u64, 0u64, Vec::new(), now_millis())
        }
    });

    config.initial_uploaded = cumulative_uploaded;
    config.initial_downloaded = cumulative_downloaded;

    let stored_config = config.clone();
    let torrent = Arc::new(torrent.without_files());
    let summary = Arc::new(torrent.summary());
    let mut faker = RatioFaker::new(Arc::clone(&torrent), config, None)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    faker.start().await.map_err(|e| JsValue::from_str(&e.to_string()))?;

    INSTANCES.with(|instances| {
        instances.borrow_mut().insert(
            id,
            WasmFakerInstance {
                faker,
                torrent,
                summary,
                config: stored_config,
                torrent_info_hash,
                cumulative_uploaded,
                cumulative_downloaded,
                tags,
                created_at,
            },
        );
    });

    Ok(())
}

#[wasm_bindgen]
pub async fn update_faker(id: u32) -> Result<JsValue, JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    with_instance(id, |mut instance| async move {
        let result = instance.faker.update().await;
        if let Err(e) = result {
            return (instance, Err(JsValue::from_str(&e.to_string())));
        }
        let stats = instance.faker.get_stats();
        let result = to_js(&stats);
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn update_stats_only(id: u32) -> Result<JsValue, JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    with_instance(id, |mut instance| async move {
        let result = instance.faker.update_stats_only().await;
        if let Err(e) = result {
            return (instance, Err(JsValue::from_str(&e.to_string())));
        }
        let stats = instance.faker.get_stats();
        let result = to_js(&stats);
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn get_stats(id: u32) -> Result<JsValue, JsValue> {
    with_instance(id, |instance| async move {
        let stats = instance.faker.get_stats();
        let result = to_js(&stats);
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn stop_faker(id: u32) -> Result<(), JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    with_instance(id, |mut instance| async move {
        let final_stats = instance.faker.get_stats();

        let result = instance.faker.stop().await.map_err(|e| JsValue::from_str(&e.to_string()));

        instance.cumulative_uploaded = final_stats.uploaded;
        instance.cumulative_downloaded = final_stats.downloaded;

        rustatio_core::log_info!(
            "Faker stopped - Cumulative: uploaded={} bytes, downloaded={} bytes",
            instance.cumulative_uploaded,
            instance.cumulative_downloaded
        );

        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn pause_faker(id: u32) -> Result<(), JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    with_instance(id, |mut instance| async move {
        let result = instance.faker.pause().map_err(|e| JsValue::from_str(&e.to_string()));
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn resume_faker(id: u32) -> Result<(), JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    with_instance(id, |mut instance| async move {
        let result = instance.faker.resume().map_err(|e| JsValue::from_str(&e.to_string()));
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn recover_tracker_faker(id: u32) -> Result<JsValue, JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    with_instance(id, |mut instance| async move {
        let result = instance
            .faker
            .recover_tracker()
            .map(|stats| to_js(&stats))
            .map_err(|e| JsValue::from_str(&e.to_string()));

        let result = match result {
            Ok(stats) => stats,
            Err(err) => return (instance, Err(err)),
        };

        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn scrape_tracker(id: u32) -> Result<JsValue, JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    with_instance(id, |instance| async move {
        let scrape_result = instance.faker.scrape().await;
        match scrape_result {
            Ok(scrape_response) => {
                let result = to_js(&scrape_response);
                (instance, result)
            }
            Err(e) => (instance, Err(JsValue::from_str(&e.to_string()))),
        }
    })
    .await
}

#[wasm_bindgen]
pub fn get_client_types() -> Result<JsValue, JsValue> {
    let types = ClientType::all_ids();
    to_js(&types)
}

#[wasm_bindgen]
pub fn get_instance_torrent(id: u32) -> Result<JsValue, JsValue> {
    INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        let instance = instances_ref
            .get(&id)
            .ok_or_else(|| JsValue::from_str(&format!("Instance {id} not found")))?;
        to_js(&*instance.torrent)
    })
}

#[wasm_bindgen]
pub fn get_instance_summary(id: u32) -> Result<JsValue, JsValue> {
    INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        let instance = instances_ref
            .get(&id)
            .ok_or_else(|| JsValue::from_str(&format!("Instance {id} not found")))?;
        to_js(&*instance.summary)
    })
}

#[wasm_bindgen]
pub fn get_client_infos() -> Result<JsValue, JsValue> {
    let infos = ClientType::all_infos();
    to_js(&infos)
}
