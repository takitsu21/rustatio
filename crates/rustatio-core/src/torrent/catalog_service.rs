use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{ETAG, IF_NONE_MATCH};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

use super::catalog::{is_fresh, CachedCatalog, CatalogCache, ClientCatalog, DEFAULT_CATALOG_URL};
use super::client::{ClientInfo, ClientType};

const USER_AGENT: &str = concat!("rustatio/", env!("CARGO_PKG_VERSION"));
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CATALOG_BYTES: usize = 2 * 1024 * 1024;

/// Result of a catalog refresh attempt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogStatus {
    pub revision: u64,
    pub updated: bool,
    pub fetched_at: Option<u64>,
    pub source: String,
    pub error: Option<String>,
}

struct CatalogState {
    catalog: ClientCatalog,
    fetched_at: Option<u64>,
    etag: Option<String>,
    source: String,
    error: Option<String>,
}

impl CatalogState {
    fn status(&self, updated: bool) -> CatalogStatus {
        CatalogStatus {
            revision: self.catalog.revision,
            updated,
            fetched_at: self.fetched_at,
            source: self.source.clone(),
            error: self.error.clone(),
        }
    }
}

/// Shared catalog holder used by the server and desktop app.
pub struct CatalogService {
    state: RwLock<CatalogState>,
    cache: CatalogCache,
    client: Arc<RwLock<reqwest::Client>>,
    url: Option<String>,
    refresh_lock: Mutex<()>,
}

impl CatalogService {
    /// Build the service from cache, falling back to the bundled catalog.
    pub fn new(cache_path: impl Into<PathBuf>, url: Option<String>) -> Self {
        Self::new_with_client(cache_path, url, Arc::new(RwLock::new(build_client())))
    }

    /// Build the service with a shared HTTP client so proxy changes are picked up.
    pub fn new_with_client(
        cache_path: impl Into<PathBuf>,
        url: Option<String>,
        client: Arc<RwLock<reqwest::Client>>,
    ) -> Self {
        let cache = CatalogCache::new(cache_path);
        let bundled = ClientCatalog::bundled();
        let state = match cache.load() {
            Some(cached) if cached.catalog.revision >= bundled.revision => CatalogState {
                catalog: cached.catalog,
                fetched_at: Some(cached.fetched_at),
                etag: cached.etag,
                source: "cache".into(),
                error: None,
            },
            Some(cached) => {
                log::info!(
                    "Ignoring client catalog cache revision {} older than bundled revision {}",
                    cached.catalog.revision,
                    bundled.revision
                );
                CatalogState {
                    catalog: bundled.clone(),
                    fetched_at: None,
                    etag: None,
                    source: "bundled".into(),
                    error: None,
                }
            }
            None => CatalogState {
                catalog: bundled.clone(),
                fetched_at: None,
                etag: None,
                source: "bundled".into(),
                error: None,
            },
        };

        Self {
            state: RwLock::new(state),
            cache,
            client,
            url: catalog_url(url),
            refresh_lock: Mutex::new(()),
        }
    }

    /// Service with no cache or network access, used by tests and WASM-like callers.
    pub fn bundled_only() -> Self {
        Self {
            state: RwLock::new(CatalogState {
                catalog: ClientCatalog::bundled().clone(),
                fetched_at: None,
                etag: None,
                source: "bundled".into(),
                error: None,
            }),
            cache: CatalogCache::new(std::env::temp_dir().join("rustatio-client-versions.json")),
            client: Arc::new(RwLock::new(build_client())),
            url: None,
            refresh_lock: Mutex::new(()),
        }
    }

    /// Default desktop cache location.
    pub fn default_cache_path() -> PathBuf {
        dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("rustatio")
            .join("client-versions.json")
    }

    /// Current client definitions.
    pub async fn infos(&self) -> Vec<ClientInfo> {
        self.state.read().await.catalog.infos()
    }

    /// Latest version for a client in the active catalog.
    pub async fn default_version(&self, client: ClientType) -> Option<String> {
        self.state.read().await.catalog.default_version(client.id()).map(ToString::to_string)
    }

    /// Current catalog status without touching the network.
    pub async fn status(&self) -> CatalogStatus {
        self.state.read().await.status(false)
    }

    /// Fetch the remote catalog when the cache is stale or `force` is set.
    pub async fn refresh(&self, force: bool) -> CatalogStatus {
        let _guard = self.refresh_lock.lock().await;
        let Some(url) = &self.url else {
            if force {
                return self.fail("client version updates are disabled".into()).await;
            }
            return self.status().await;
        };

        let now = now_secs();
        let (etag, current) = {
            let state = self.state.read().await;
            if !force && state.fetched_at.is_some_and(|at| is_fresh(at, now)) {
                return state.status(false);
            }
            (state.etag.clone(), state.catalog.clone())
        };

        let client = self.client.read().await.clone();
        let mut request = client.get(url);
        if let Some(etag) = etag {
            request = request.header(IF_NONE_MATCH, etag);
        }

        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                return self.fail(format!("failed to fetch client versions: {error}")).await;
            }
        };

        if response.status() == reqwest::StatusCode::NOT_MODIFIED {
            return self.refresh_not_modified(now).await;
        }

        if !response.status().is_success() {
            return self
                .fail(format!("client version server returned {}", response.status()))
                .await;
        }

        if response.content_length().is_some_and(|length| length > MAX_CATALOG_BYTES as u64) {
            return self.fail("client version catalog is too large".into()).await;
        }

        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .map(ToString::to_string);

        let mut response = response;
        let mut body = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if body.len() + chunk.len() > MAX_CATALOG_BYTES {
                        return self.fail("client version catalog is too large".into()).await;
                    }
                    body.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => {
                    return self.fail(format!("failed to read client versions: {error}")).await;
                }
            }
        }

        let body = match String::from_utf8(body) {
            Ok(body) => body,
            Err(error) => {
                return self.fail(format!("client versions are not UTF-8: {error}")).await;
            }
        };

        let catalog = match ClientCatalog::parse(&body) {
            Ok(catalog) => catalog,
            Err(error) => {
                return self.fail(format!("invalid client versions: {error}")).await;
            }
        };

        let mut state = self.state.write().await;
        if catalog.revision < state.catalog.revision {
            let message = format!(
                "client version revision {} is older than {}",
                catalog.revision, state.catalog.revision
            );
            log::warn!("{message}");
            state.error = Some(message);
            return state.status(false);
        }

        if catalog.revision == state.catalog.revision && catalog != current {
            let message = format!(
                "client version revision {} changed without a revision bump",
                catalog.revision
            );
            log::warn!("{message}");
            state.error = Some(message);
            return state.status(false);
        }

        let updated = catalog.revision > state.catalog.revision;
        if updated {
            state.catalog = catalog;
        }
        state.fetched_at = Some(now);
        state.etag = etag;
        state.source = "remote".into();
        state.error = None;

        let cached = CachedCatalog {
            fetched_at: now,
            etag: state.etag.clone(),
            catalog: state.catalog.clone(),
        };
        if let Err(error) = self.cache.save(&cached) {
            log::warn!("Failed to save client catalog cache: {error}");
        }

        state.status(updated)
    }

    async fn refresh_not_modified(&self, now: u64) -> CatalogStatus {
        let mut state = self.state.write().await;
        state.fetched_at = Some(now);
        state.error = None;

        let cached = CachedCatalog {
            fetched_at: now,
            etag: state.etag.clone(),
            catalog: state.catalog.clone(),
        };
        if let Err(error) = self.cache.save(&cached) {
            log::warn!("Failed to save client catalog cache: {error}");
        }

        state.status(false)
    }

    async fn fail(&self, message: String) -> CatalogStatus {
        log::warn!("{message}");
        let mut state = self.state.write().await;
        state.error = Some(message);
        state.status(false)
    }
}

fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(USER_AGENT)
        .build()
        .unwrap_or_else(|error| {
            log::warn!("Failed to build client catalog HTTP client: {error}");
            reqwest::Client::new()
        })
}

fn catalog_url(override_url: Option<String>) -> Option<String> {
    if let Some(url) = override_url {
        return non_empty(url);
    }

    match std::env::var("CLIENT_VERSIONS_URL") {
        Ok(url) if url.eq_ignore_ascii_case("off") => None,
        Ok(url) => non_empty(url),
        Err(_) => Some(DEFAULT_CATALOG_URL.to_string()),
    }
}

fn non_empty(url: String) -> Option<String> {
    if url.trim().is_empty() {
        None
    } else {
        Some(url)
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bundled_only_exposes_every_client() {
        let service = CatalogService::bundled_only();
        let infos = service.infos().await;
        assert_eq!(infos.len(), ClientType::all().len());
    }

    #[tokio::test]
    async fn resolves_latest_version() {
        let service = CatalogService::bundled_only();
        let version = service.default_version(ClientType::QBittorrent).await;
        assert_eq!(version.as_deref(), Some("5.3.1"));
    }

    #[tokio::test]
    async fn loads_cached_catalog() {
        let dir = tempfile::tempdir();
        assert!(dir.is_ok(), "temp dir should be created");
        let Ok(dir) = dir else {
            return;
        };

        let cache = CatalogCache::new(dir.path().join("client-versions.json"));
        let mut catalog = ClientCatalog::bundled().clone();
        catalog.revision = 7;
        let cached = CachedCatalog { fetched_at: 1, etag: None, catalog };
        assert!(cache.save(&cached).is_ok(), "cache should be written");

        let service = CatalogService::new(dir.path().join("client-versions.json"), None);
        let status = service.status().await;
        assert_eq!(status.revision, 7);
        assert_eq!(status.source, "cache");
    }

    #[test]
    fn empty_url_disables_refresh() {
        assert!(catalog_url(Some(String::new())).is_none());
    }
}
