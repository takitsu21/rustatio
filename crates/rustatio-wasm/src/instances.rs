use crate::state;
use rustatio_core::faker::FakerConfig;
use rustatio_core::torrent::{ClientType, TorrentInfo};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn create_instance() -> u32 {
    state::allocate_id()
}

#[wasm_bindgen]
pub fn list_instances() -> Result<JsValue, JsValue> {
    #[derive(serde::Serialize)]
    struct Entry<'a> {
        id: String,
        torrent: &'a rustatio_core::torrent::TorrentSummary,
        config: &'a FakerConfig,
        stats: rustatio_core::faker::FakerStats,
    }

    state::INSTANCES.with(|instances| {
        let instances = instances.borrow();
        let entries: Vec<_> = instances
            .iter()
            .map(|(id, instance)| Entry {
                id: id.to_string(),
                torrent: &instance.summary,
                config: &instance.config,
                stats: instance.faker.get_stats(),
            })
            .collect();
        state::to_js(&entries)
    })
}

#[wasm_bindgen]
pub fn restore_instance(id: u32, torrent: JsValue, config: JsValue) -> Result<(), JsValue> {
    register(id, state::from_js(torrent)?, state::from_js(config)?)
}

#[wasm_bindgen]
pub fn delete_instance(id: u32) -> Result<(), JsValue> {
    state::INSTANCES.with(|instances| {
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

    state::to_js(&torrent)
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

    register(id, torrent.clone(), FakerConfig::default())?;

    rustatio_core::log_info!(
        "Torrent loaded for instance {}: {} ({} bytes)",
        id,
        torrent.name,
        torrent.total_size
    );

    state::to_js(&torrent)
}

fn register(id: u32, torrent: TorrentInfo, config: FakerConfig) -> Result<(), JsValue> {
    if state::has_other_torrent(id, &torrent.info_hash) {
        return Err(JsValue::from_str("Duplicate torrent skipped: already imported"));
    }
    let instance = state::build_instance(torrent, config, state::InstanceSeed::fresh())
        .map_err(state::js_error)?;
    state::put_instance(id, instance);
    Ok(())
}

#[wasm_bindgen]
pub fn update_instance_config(id: u32, config_json: JsValue) -> Result<(), JsValue> {
    let config: FakerConfig = state::from_js(config_json)?;

    state::INSTANCES.with(|instances| {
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

    let torrent: TorrentInfo = state::from_js(torrent_json)?;
    let mut config: FakerConfig = state::from_js(config_json)?;
    let seed = state::seed_for(id, &torrent.info_hash, &torrent.name);
    config.initial_uploaded = seed.cumulative_uploaded;
    config.initial_downloaded = seed.cumulative_downloaded;

    let mut instance = state::build_instance(torrent, config, seed).map_err(state::js_error)?;
    instance.faker.start().await.map_err(state::js_error)?;
    state::put_instance(id, instance);

    Ok(())
}

async fn update_stats(id: u32, stats_only: bool) -> Result<JsValue, JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    state::with_instance(id, |mut instance| async move {
        let update = if stats_only {
            instance.faker.update_stats_only().await
        } else {
            instance.faker.update().await
        };
        if let Err(error) = update {
            return (instance, Err(state::js_error(error)));
        }
        let stats = instance.faker.get_stats();
        let result = state::to_js(&stats);
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn update_faker(id: u32) -> Result<JsValue, JsValue> {
    update_stats(id, false).await
}

#[wasm_bindgen]
pub async fn update_stats_only(id: u32) -> Result<JsValue, JsValue> {
    update_stats(id, true).await
}

#[wasm_bindgen]
pub async fn get_stats(id: u32) -> Result<JsValue, JsValue> {
    state::with_instance(id, |instance| async move {
        let stats = instance.faker.get_stats();
        let result = state::to_js(&stats);
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn stop_faker(id: u32) -> Result<(), JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    state::with_instance(id, |mut instance| async move {
        let final_stats = instance.faker.get_stats();

        let result = instance.faker.stop().await.map_err(state::js_error);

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
    state::with_instance(id, |mut instance| async move {
        let result = instance.faker.pause().map_err(state::js_error);
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn resume_faker(id: u32) -> Result<(), JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    state::with_instance(id, |mut instance| async move {
        let result = instance.faker.resume().map_err(state::js_error);
        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn recover_tracker_faker(id: u32) -> Result<JsValue, JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    state::with_instance(id, |mut instance| async move {
        let result = match instance.faker.recover_tracker().map(|stats| state::to_js(&stats)) {
            Ok(stats) => stats,
            Err(error) => return (instance, Err(state::js_error(error))),
        };

        (instance, result)
    })
    .await
}

#[wasm_bindgen]
pub async fn scrape_tracker(id: u32) -> Result<JsValue, JsValue> {
    rustatio_core::logger::set_instance_context(Some(id));
    state::with_instance(id, |instance| async move {
        match instance.faker.scrape().await {
            Ok(scrape_response) => {
                let result = state::to_js(&scrape_response);
                (instance, result)
            }
            Err(error) => (instance, Err(state::js_error(error))),
        }
    })
    .await
}

#[wasm_bindgen]
pub fn get_client_types() -> Result<JsValue, JsValue> {
    let types = ClientType::all_ids();
    state::to_js(&types)
}

#[wasm_bindgen]
pub fn get_instance_torrent(id: u32) -> Result<JsValue, JsValue> {
    state::INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        let instance = instances_ref
            .get(&id)
            .ok_or_else(|| JsValue::from_str(&format!("Instance {id} not found")))?;
        state::to_js(&*instance.torrent)
    })
}

#[wasm_bindgen]
pub fn get_instance_summary(id: u32) -> Result<JsValue, JsValue> {
    state::INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        let instance = instances_ref
            .get(&id)
            .ok_or_else(|| JsValue::from_str(&format!("Instance {id} not found")))?;
        state::to_js(&*instance.summary)
    })
}

#[wasm_bindgen]
pub fn get_client_infos() -> Result<JsValue, JsValue> {
    let infos = ClientType::all_infos();
    state::to_js(&infos)
}
