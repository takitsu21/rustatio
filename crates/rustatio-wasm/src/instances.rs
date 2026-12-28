use crate::state;
use rustatio_core::faker::{FakerConfig, RatioFakerHandle};
use rustatio_core::logger::{InstanceContext, in_instance_context, with_instance_context};
use rustatio_core::torrent::{ClientType, TorrentInfo};
use std::sync::Arc;
use wasm_bindgen::prelude::*;

/// Labels the log lines of one command with its instance.
fn log_context(id: u32) -> Arc<InstanceContext> {
    Arc::new(InstanceContext::new(id, ""))
}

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
                stats: instance.faker.stats_snapshot(),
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
    with_instance_context(&log_context(id), || {
        rustatio_core::log_info!(
            "Loading torrent for instance {} ({} bytes)",
            id,
            file_bytes.len()
        );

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
    })
}

fn register(id: u32, torrent: TorrentInfo, config: FakerConfig) -> Result<(), JsValue> {
    if state::has_other_torrent(id, &torrent.info_hash) {
        return Err(JsValue::from_str("Duplicate torrent skipped: already imported"));
    }
    let seed = state::InstanceSeed {
        seed_time: state::seed_time_of(id, &torrent.info_hash),
        ..state::InstanceSeed::fresh()
    };
    let instance = state::build_instance(id, torrent, config, seed).map_err(state::js_error)?;
    state::put_instance(id, instance);
    Ok(())
}

#[wasm_bindgen]
pub async fn update_instance_config(id: u32, config_json: JsValue) -> Result<(), JsValue> {
    let config: FakerConfig = state::from_js(config_json)?;
    state::update_config(id, config.clone(), config).await.map_err(state::js_error)
}

#[wasm_bindgen]
pub async fn start_faker(
    id: u32,
    torrent_json: JsValue,
    config_json: JsValue,
) -> Result<(), JsValue> {
    in_instance_context(&log_context(id), async {
        let torrent: TorrentInfo = state::from_js(torrent_json)?;
        let mut config: FakerConfig = state::from_js(config_json)?;
        let seed = state::seed_for(id, &torrent.info_hash, &torrent.name);
        config.initial_uploaded = seed.cumulative_uploaded;
        config.initial_downloaded = seed.cumulative_downloaded;

        let instance = state::build_instance(id, torrent, config, seed).map_err(state::js_error)?;
        let faker = instance.faker.clone();
        state::put_instance(id, instance);
        faker.start().await.map_err(state::js_error)
    })
    .await
}

/// Handle used by one command. It labels its own logs with the instance.
fn faker_for(id: u32) -> Result<RatioFakerHandle, JsValue> {
    state::faker(id).map_err(state::js_error)
}

#[wasm_bindgen]
pub async fn update_faker(id: u32) -> Result<JsValue, JsValue> {
    let faker = faker_for(id)?;
    faker.update().await.map_err(state::js_error)?;
    state::to_js(&faker.stats_snapshot())
}

#[wasm_bindgen]
pub async fn update_stats_only(id: u32) -> Result<JsValue, JsValue> {
    let faker = faker_for(id)?;
    faker.update_stats_only().await.map_err(state::js_error)?;
    state::to_js(&faker.stats_snapshot())
}

#[wasm_bindgen]
pub fn get_stats(id: u32) -> Result<JsValue, JsValue> {
    let faker = state::faker(id).map_err(state::js_error)?;
    state::to_js(&faker.stats_snapshot())
}

#[wasm_bindgen]
pub async fn stop_faker(id: u32) -> Result<(), JsValue> {
    in_instance_context(&log_context(id), async {
        let stats = state::stop(id).await.map_err(state::js_error)?;
        rustatio_core::log_info!(
            "Faker stopped - Cumulative: uploaded={} bytes, downloaded={} bytes",
            stats.uploaded,
            stats.downloaded
        );
        Ok(())
    })
    .await
}

#[wasm_bindgen]
pub async fn pause_faker(id: u32) -> Result<(), JsValue> {
    faker_for(id)?.pause().await.map_err(state::js_error)
}

#[wasm_bindgen]
pub async fn resume_faker(id: u32) -> Result<(), JsValue> {
    faker_for(id)?.resume().await.map_err(state::js_error)
}

#[wasm_bindgen]
pub async fn recover_tracker_faker(id: u32) -> Result<JsValue, JsValue> {
    let stats = faker_for(id)?.recover_tracker().await.map_err(state::js_error)?;
    state::to_js(&stats)
}

#[wasm_bindgen]
pub async fn scrape_tracker(id: u32) -> Result<JsValue, JsValue> {
    let scrape = faker_for(id)?.scrape().await.map_err(state::js_error)?;
    state::to_js(&scrape)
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
        let instance =
            instances_ref.get(&id).ok_or_else(|| JsValue::from_str(&state::not_found(id)))?;
        state::to_js(&*instance.torrent)
    })
}

#[wasm_bindgen]
pub fn get_instance_summary(id: u32) -> Result<JsValue, JsValue> {
    state::INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        let instance =
            instances_ref.get(&id).ok_or_else(|| JsValue::from_str(&state::not_found(id)))?;
        state::to_js(&*instance.summary)
    })
}

#[wasm_bindgen]
pub fn get_client_infos() -> Result<JsValue, JsValue> {
    let infos = ClientType::all_infos();
    state::to_js(&infos)
}
