use rustatio_core::{FakerConfig, RatioFaker, TorrentInfo, TorrentSummary};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

/// Serialize to `JsValue` with maps as plain JS objects (not Map instances).
/// `serde_wasm_bindgen`'s default serializes `serde_json::Value::Object` as JS Map,
/// which breaks property access like `result.imported` in JavaScript.
pub fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsValue> {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| JsValue::from_str(&e.to_string()))
}

pub struct WasmFakerInstance {
    pub faker: RatioFaker,
    pub torrent: Arc<TorrentInfo>,
    pub summary: Arc<TorrentSummary>,
    pub config: FakerConfig,
    pub torrent_info_hash: [u8; 20],
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub tags: Vec<String>,
    pub created_at: u64,
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    pub static INSTANCES: RefCell<HashMap<u32, WasmFakerInstance>> = RefCell::new(HashMap::new());
    static NEXT_ID: RefCell<u32> = const { RefCell::new(1) };
}

pub fn take_instance(id: u32) -> Result<WasmFakerInstance, JsValue> {
    INSTANCES.with(|instances| {
        instances.borrow_mut().remove(&id).ok_or_else(|| JsValue::from_str("Instance not found"))
    })
}

pub fn put_instance(id: u32, instance: WasmFakerInstance) {
    INSTANCES.with(|instances| {
        instances.borrow_mut().insert(id, instance);
    });
}

pub async fn with_instance<F, Fut, T>(id: u32, f: F) -> Result<T, JsValue>
where
    F: FnOnce(WasmFakerInstance) -> Fut,
    Fut: std::future::Future<Output = (WasmFakerInstance, Result<T, JsValue>)>,
{
    let instance = take_instance(id)?;
    let (instance, result) = f(instance).await;
    put_instance(id, instance);
    result
}

pub fn now_millis() -> u64 {
    js_sys::Date::now() as u64
}

pub fn allocate_id() -> u32 {
    NEXT_ID.with(|next_id| {
        let mut id_ref = next_id.borrow_mut();
        let id = *id_ref;
        *id_ref += 1;
        id
    })
}
