use rustatio_core::faker::{FakerConfig, FakerError, FakerStats, RatioFaker, RatioFakerHandle};
use rustatio_core::logger::{with_instance_context, InstanceContext};
use rustatio_core::torrent::{TorrentInfo, TorrentSummary};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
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

pub struct WasmFakerInstance {
    pub faker: RatioFakerHandle,
    pub torrent: Arc<TorrentInfo>,
    pub summary: Arc<TorrentSummary>,
    pub config: FakerConfig,
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub tags: Vec<String>,
    pub created_at: u64,
}

/// Metadata preserved when constructing or restarting an instance.
pub struct InstanceSeed {
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub seed_time: Duration,
    pub tags: Vec<String>,
    pub created_at: u64,
}

impl InstanceSeed {
    pub fn fresh() -> Self {
        Self {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            seed_time: Duration::ZERO,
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

pub fn not_found(id: u32) -> String {
    format!("Instance {id} not found")
}

/// Handle of an instance. The instance stays listed while the handle waits for the tracker.
pub fn faker(id: u32) -> Result<RatioFakerHandle, String> {
    INSTANCES.with(|instances| {
        let instances = instances.borrow();
        instances.get(&id).map(|instance| instance.faker.clone()).ok_or_else(|| not_found(id))
    })
}

pub fn edit_instance<T>(
    id: u32,
    edit: impl FnOnce(&mut WasmFakerInstance) -> T,
) -> Result<T, String> {
    INSTANCES.with(|instances| {
        instances.borrow_mut().get_mut(&id).map(edit).ok_or_else(|| not_found(id))
    })
}

/// Stop an instance. Its totals are kept first, so starting it again while the
/// tracker answers continues from them.
pub async fn stop(id: u32) -> Result<FakerStats, String> {
    let faker = faker(id)?;
    let stats = faker.current_stats().await;
    edit_instance(id, |instance| {
        instance.cumulative_uploaded = stats.uploaded;
        instance.cumulative_downloaded = stats.downloaded;
    })?;
    faker.stop().await.map_err(|error| error.to_string())?;
    Ok(stats)
}

/// Change the config of an instance. `faker_config` is what the faker runs with.
pub async fn update_config(
    id: u32,
    faker_config: FakerConfig,
    config: FakerConfig,
) -> Result<(), String> {
    faker(id)?
        .update_config(faker_config, None)
        .await
        .map_err(|error| format!("Failed to update faker config: {error}"))?;
    edit_instance(id, |instance| instance.config = config)
}

pub fn put_instance(id: u32, instance: WasmFakerInstance) {
    INSTANCES.with(|instances| {
        instances.borrow_mut().insert(id, instance);
    });
}

/// Build the stored faker instance from a loaded torrent and config.
pub fn build_instance(
    id: u32,
    torrent: TorrentInfo,
    config: FakerConfig,
    seed: InstanceSeed,
) -> Result<WasmFakerInstance, FakerError> {
    let torrent = Arc::new(torrent.without_files());
    let summary = Arc::new(torrent.summary());
    let context = Arc::new(InstanceContext::new(id, &torrent.name));
    let faker = with_instance_context(&context, || {
        RatioFaker::new(Arc::clone(&torrent), config.clone(), None)
    })?
    .with_seed_time(seed.seed_time);

    Ok(WasmFakerInstance {
        faker: RatioFakerHandle::new(id, faker),
        torrent,
        summary,
        config,
        cumulative_uploaded: seed.cumulative_uploaded,
        cumulative_downloaded: seed.cumulative_downloaded,
        tags: seed.tags,
        created_at: seed.created_at,
    })
}

/// Whether any instance already uses this info hash.
pub fn has_torrent(hash: &[u8; 20]) -> bool {
    INSTANCES.with(|instances| {
        instances.borrow().values().any(|instance| instance.torrent.info_hash == *hash)
    })
}

/// Whether another instance id already uses this info hash.
pub fn has_other_torrent(id: u32, hash: &[u8; 20]) -> bool {
    INSTANCES.with(|instances| {
        instances.borrow().iter().any(|(existing_id, instance)| {
            *existing_id != id && instance.torrent.info_hash == *hash
        })
    })
}

/// Seed time to keep when a torrent is loaded into an id: zero unless it is the same one.
pub fn seed_time_of(id: u32, hash: &[u8; 20]) -> Duration {
    INSTANCES.with(|instances| {
        instances
            .borrow()
            .get(&id)
            .filter(|existing| existing.torrent.info_hash == *hash)
            .map_or(Duration::ZERO, |existing| {
                existing.faker.with_stats(|stats| stats.total_seed_time)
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

        if existing.torrent.info_hash == *hash {
            rustatio_core::log_info!(
                "Same torrent detected - continuing with cumulative stats: uploaded={} bytes, downloaded={} bytes",
                existing.cumulative_uploaded,
                existing.cumulative_downloaded
            );
            InstanceSeed {
                cumulative_uploaded: existing.cumulative_uploaded,
                cumulative_downloaded: existing.cumulative_downloaded,
                seed_time: existing.faker.with_stats(|stats| stats.total_seed_time),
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
    use super::{
        build_instance, edit_instance, faker, put_instance, seed_time_of, stop, Duration,
        InstanceSeed, INSTANCES,
    };
    use rustatio_core::faker::{FakerConfig, FakerState};
    use rustatio_core::torrent::TorrentInfo;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::oneshot;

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
            seed_time: Duration::from_secs(60),
            tags: vec!["alpha".to_string()],
            created_at: 99,
        };

        let result = build_instance(1, torrent, FakerConfig::default(), seed);

        assert!(result.is_ok());
        if let Ok(instance) = result {
            assert_eq!(instance.torrent.info_hash, [0xab; 20]);
            assert!(instance.torrent.files.is_empty());
            assert_eq!(instance.summary.name, "demo");
            assert_eq!(instance.cumulative_uploaded, 10);
            assert_eq!(instance.cumulative_downloaded, 4);
            assert_eq!(instance.faker.stats_snapshot().total_seed_time.as_secs(), 60);
            assert_eq!(instance.tags, vec!["alpha".to_string()]);
            assert_eq!(instance.created_at, 99);
            assert_eq!(instance.config.upload_rate, FakerConfig::default().upload_rate);
        }
    }

    #[test]
    fn only_the_same_torrent_keeps_its_seed_time() -> Result<(), Box<dyn std::error::Error>> {
        let seed = InstanceSeed {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            seed_time: Duration::from_secs(60),
            tags: Vec::new(),
            created_at: 1,
        };
        let torrent = TorrentInfo { info_hash: [1; 20], total_size: 1024, ..Default::default() };
        put_instance(9, build_instance(9, torrent, FakerConfig::default(), seed)?);

        assert_eq!(seed_time_of(9, &[1; 20]).as_secs(), 60);
        assert!(seed_time_of(9, &[2; 20]).is_zero());
        assert!(seed_time_of(10, &[1; 20]).is_zero());
        Ok(())
    }

    /// Tracker that answers the first announce and holds the second until released.
    async fn tracker(release: oneshot::Receiver<()>) -> std::io::Result<String> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let announce = format!("http://{}/announce", listener.local_addr()?);
        tokio::spawn(async move {
            let mut release = Some(release);
            let mut requests = 0;
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request).await;
                requests += 1;
                if requests == 2 {
                    if let Some(release) = release.take() {
                        let _ = release.await;
                    }
                }
                let body = "d8:completei5e10:incompletei3e8:intervali1800ee";
                let head = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length:";
                let _ = stream
                    .write_all(format!("{head} {}\r\n\r\n{body}", body.len()).as_bytes())
                    .await;
            }
        });
        Ok(announce)
    }

    #[tokio::test]
    async fn instance_stays_usable_and_deletable_while_the_tracker_answers(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (release, wait) = oneshot::channel();
        let torrent =
            TorrentInfo { announce: tracker(wait).await?, total_size: 1024, ..Default::default() };
        let seed = InstanceSeed {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            seed_time: Duration::ZERO,
            tags: Vec::new(),
            created_at: 1,
        };
        put_instance(7, build_instance(7, torrent, FakerConfig::default(), seed)?);
        faker(7)?.start().await?;
        assert_eq!(faker(7)?.stats_snapshot().state, FakerState::Running);

        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let stopping = tokio::task::spawn_local(stop(7));
                tokio::time::sleep(Duration::from_millis(100)).await;
                assert!(!stopping.is_finished());

                // Still listed and editable while the stop announce is pending.
                edit_instance(7, |instance| instance.tags.push("busy".to_string()))?;

                // Deleting it now must not be undone when the announce finishes.
                assert!(INSTANCES.with(|all| all.borrow_mut().remove(&7)).is_some());
                release.send(()).map_err(|()| "tracker is gone")?;
                stopping.await??;
                assert!(faker(7).is_err());
                Ok(())
            })
            .await
    }

    #[tokio::test]
    async fn stop_keeps_transfers_of_a_tick_waiting_for_the_tracker(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (release, wait) = oneshot::channel();
        let torrent =
            TorrentInfo { announce: tracker(wait).await?, total_size: 1024, ..Default::default() };
        let config =
            FakerConfig { upload_rate: 1000.0, scrape_interval: 0, ..FakerConfig::default() };
        let seed = InstanceSeed {
            cumulative_uploaded: 0,
            cumulative_downloaded: 0,
            seed_time: Duration::ZERO,
            tags: Vec::new(),
            created_at: 1,
        };
        put_instance(8, build_instance(8, torrent, config, seed)?);
        faker(8)?.start().await?;
        tokio::time::sleep(Duration::from_millis(50)).await;

        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let handle = faker(8)?;
                let ticking =
                    tokio::task::spawn_local(async move { handle.update_stats_only().await });
                tokio::time::sleep(Duration::from_millis(100)).await;
                assert!(!ticking.is_finished());

                let stopping = tokio::task::spawn_local(stop(8));
                tokio::time::sleep(Duration::from_millis(100)).await;
                let kept = edit_instance(8, |instance| instance.cumulative_uploaded)?;
                assert!(kept > 0);

                release.send(()).map_err(|()| "tracker is gone")?;
                ticking.await??;
                stopping.await??;
                assert_eq!(faker(8)?.stats_snapshot().uploaded, kept);
                Ok(())
            })
            .await
    }
}
