use super::persistence::InstanceSource;
use async_trait::async_trait;
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

pub struct FakerInstance {
    pub faker: Arc<rustatio_core::faker::RatioFakerHandle>,
    pub torrent: Arc<rustatio_core::torrent::TorrentInfo>,
    pub summary: Arc<rustatio_core::torrent::TorrentSummary>,
    pub config: rustatio_core::faker::FakerConfig,
    pub torrent_info_hash: [u8; 20],
    pub cumulative_uploaded: u64,
    pub cumulative_downloaded: u64,
    pub created_at: u64,
    pub source: InstanceSource,
    pub tags: Vec<String>,
    /// Extra proxy given to this torrent, or none for the default one.
    pub proxy_id: Option<String>,
}

#[derive(Clone)]
pub struct ServerPeerLookup {
    pub instances: Arc<tokio::sync::RwLock<std::collections::HashMap<String, FakerInstance>>>,
}

#[async_trait]
impl rustatio_core::peer_listener::PeerLookup for ServerPeerLookup {
    async fn snapshot(&self) -> rustatio_core::peer_listener::PeerCatalog {
        let guard = self.instances.read().await;
        let mut out = rustatio_core::peer_listener::PeerCatalog::new();
        for instance in guard.values() {
            out.entry(instance.torrent_info_hash)
                .and_modify(|entry| {
                    *entry = Err("duplicate active instances for info_hash".to_string());
                })
                .or_insert_with(|| Ok(Arc::clone(&instance.faker)));
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct InstanceInfo {
    pub id: String,
    #[schema(value_type = Object)]
    pub torrent: Arc<rustatio_core::torrent::TorrentSummary>,
    #[schema(value_type = Object)]
    pub config: rustatio_core::faker::FakerConfig,
    #[schema(value_type = Object)]
    pub stats: rustatio_core::faker::FakerStats,
    pub created_at: u64,
    pub source: InstanceSource,
    pub tags: Vec<String>,
}
