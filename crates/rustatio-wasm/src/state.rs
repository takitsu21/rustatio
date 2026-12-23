use rustatio_core::faker::{FakerConfig, FakerError, RatioFaker};
use rustatio_core::torrent::{TorrentInfo, TorrentSummary};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

/// Convert any displayable error into a JavaScript error value.
pub fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

/// Serialize to `JsValue` with maps as plain JS objects (not Map instances).
/// `serde_wasm_bindgen`'s default serializes `serde_json::Value::Object` as JS Map,
/// which breaks property access like `result.imported` in JavaScript.
pub fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsValue> {
    value.serialize(&serde_wasm_bindgen::Serializer::json_compatible()).map_err(js_error)
}

/// Deserialize a JavaScript value into a Rust type.
pub fn from_js<T: DeserializeOwned>(value: JsValue) -> Result<T, JsValue> {
    serde_wasm_bindgen::from_value(value).map_err(js_error)
}

/// Format a 20-byte info hash as lowercase hex.
pub fn info_hash_hex(hash: &[u8; 20]) -> String {
    use std::fmt::Write as _;
    hash.iter().fold(String::with_capacity(hash.len() * 2), |mut output, byte| {
        let _ = write!(output, "{byte:02x}");
        output
    })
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

/// Metadata preserved when constructing or restarting an instance.
pub struct InstanceSeed {
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub tags: Vec<String>,
    pub created_at: u64,
}

impl InstanceSeed {
    pub fn fresh() -> Self {
        Self {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            tags: Vec::new(),
            created_at: now_millis(),
        }
    }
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

/// Build the stored faker instance from a loaded torrent and config.
pub fn build_instance(
    torrent: TorrentInfo,
    config: FakerConfig,
    seed: InstanceSeed,
) -> Result<WasmFakerInstance, FakerError> {
    let torrent_info_hash = torrent.info_hash;
    let torrent = Arc::new(torrent.without_files());
    let summary = Arc::new(torrent.summary());
    let faker = RatioFaker::new(Arc::clone(&torrent), config.clone(), None)?;

    Ok(WasmFakerInstance {
        faker,
        torrent,
        summary,
        config,
        torrent_info_hash,
        cumulative_uploaded: seed.cumulative_uploaded,
        cumulative_downloaded: seed.cumulative_downloaded,
        tags: seed.tags,
        created_at: seed.created_at,
    })
}

/// Whether any instance already uses this info hash.
pub fn has_torrent(hash: &[u8; 20]) -> bool {
    INSTANCES.with(|instances| {
        instances.borrow().values().any(|instance| instance.torrent_info_hash == *hash)
    })
}

/// Whether another instance id already uses this info hash.
pub fn has_other_torrent(id: u32, hash: &[u8; 20]) -> bool {
    INSTANCES.with(|instances| {
        instances.borrow().iter().any(|(existing_id, instance)| {
            *existing_id != id && instance.torrent_info_hash == *hash
        })
    })
}

/// Preserve cumulative state when restarting the same torrent on an id, otherwise reset it.
pub fn seed_for(id: u32, hash: &[u8; 20], new_name: &str) -> InstanceSeed {
    INSTANCES.with(|instances| {
        let instances_ref = instances.borrow();
        let Some(existing) = instances_ref.get(&id) else {
            return InstanceSeed::fresh();
        };

        if existing.torrent_info_hash == *hash {
            rustatio_core::log_info!(
                "Same torrent detected - continuing with cumulative stats: uploaded={} bytes, downloaded={} bytes",
                existing.cumulative_uploaded,
                existing.cumulative_downloaded
            );
            InstanceSeed {
                cumulative_uploaded: existing.cumulative_uploaded,
                cumulative_downloaded: existing.cumulative_downloaded,
                tags: existing.tags.clone(),
                created_at: existing.created_at,
            }
        } else {
            rustatio_core::log_info!(
                "Different torrent detected - resetting cumulative stats (was: {}, now: {})",
                existing.torrent.name,
                new_name
            );
            InstanceSeed::fresh()
        }
    })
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

#[cfg(test)]
mod tests {
    use super::{build_instance, info_hash_hex, InstanceSeed};
    use rustatio_core::faker::FakerConfig;
    use rustatio_core::torrent::TorrentInfo;

    #[test]
    fn formats_info_hash_as_lowercase_hex() {
        let mut hash = [0u8; 20];
        hash[0] = 0x0a;
        hash[1] = 0xff;
        hash[19] = 0x01;

        assert_eq!(info_hash_hex(&hash), "0aff000000000000000000000000000000000001");
    }

    #[test]
    fn build_instance_preserves_seed_and_strips_files() {
        let torrent = TorrentInfo {
            info_hash: [0xab; 20],
            announce: "http://tracker.example/announce".to_string(),
            name: "demo".to_string(),
            total_size: 1024,
            piece_length: 16_384,
            num_pieces: 1,
            is_single_file: true,
            file_count: 1,
            ..TorrentInfo::default()
        };
        let seed = InstanceSeed {
            cumulative_uploaded: 10,
            cumulative_downloaded: 4,
            tags: vec!["alpha".to_string()],
            created_at: 99,
        };

        let result = build_instance(torrent, FakerConfig::default(), seed);

        assert!(result.is_ok());
        if let Ok(instance) = result {
            assert_eq!(instance.torrent_info_hash, [0xab; 20]);
            assert!(instance.torrent.files.is_empty());
            assert_eq!(instance.summary.name, "demo");
            assert_eq!(instance.cumulative_uploaded, 10);
            assert_eq!(instance.cumulative_downloaded, 4);
            assert_eq!(instance.tags, vec!["alpha".to_string()]);
            assert_eq!(instance.created_at, 99);
            assert_eq!(instance.config.upload_rate, FakerConfig::default().upload_rate);
        }
    }
}
