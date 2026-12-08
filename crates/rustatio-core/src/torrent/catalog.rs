use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::client::{ClientInfo, ClientType};

/// Version of the catalog format understood by this build.
pub const CATALOG_SCHEMA: u32 = 1;

/// Stable URL published by the daily client-versions workflow.
pub const DEFAULT_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/takitsu21/rustatio/client-versions/client-versions.json";

/// How long a downloaded catalog is considered fresh.
pub const CACHE_TTL_SECS: u64 = 24 * 60 * 60;

/// Safety cap for the number of versions listed for one client.
pub const MAX_VERSIONS_PER_CLIENT: usize = 200;

const BUNDLED_JSON: &str = include_str!("../../client-versions.json");

/// A versioned list of supported `BitTorrent` clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientCatalog {
    pub schema: u32,
    pub revision: u64,
    pub generated_at: String,
    pub clients: Vec<ClientInfo>,
}

impl ClientCatalog {
    /// Parse and validate a catalog document.
    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        let catalog: Self = serde_json::from_str(raw)?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// The catalog compiled into the binary.
    pub fn bundled() -> &'static Self {
        static CATALOG: OnceLock<ClientCatalog> = OnceLock::new();
        CATALOG.get_or_init(|| {
            Self::parse(BUNDLED_JSON).unwrap_or_else(|error| {
                log::error!("Bundled client catalog is invalid: {error}");
                Self::fallback()
            })
        })
    }

    /// Empty catalog used only when the bundled document cannot be parsed.
    const fn fallback() -> Self {
        Self {
            schema: CATALOG_SCHEMA,
            revision: 0,
            generated_at: String::new(),
            clients: Vec::new(),
        }
    }

    /// Check the document against the rules required by the app.
    pub fn validate(&self) -> Result<(), CatalogError> {
        if self.schema != CATALOG_SCHEMA {
            return Err(CatalogError::Invalid(format!(
                "unsupported catalog schema {}",
                self.schema
            )));
        }

        if self.revision == 0 {
            return Err(CatalogError::Invalid("catalog revision must be positive".into()));
        }

        if self.clients.is_empty() {
            return Err(CatalogError::Invalid("catalog has no clients".into()));
        }

        let mut ids = HashSet::new();
        for info in &self.clients {
            if !ids.insert(info.id.as_str()) {
                return Err(CatalogError::Invalid(format!("duplicate client id '{}'", info.id)));
            }

            if ClientType::from_id(&info.id).is_none() {
                return Err(CatalogError::Invalid(format!("unknown client id '{}'", info.id)));
            }

            if info.name.trim().is_empty() {
                return Err(CatalogError::Invalid(format!("client '{}' has no name", info.id)));
            }

            if info.default_port == 0 {
                return Err(CatalogError::Invalid(format!("client '{}' has port 0", info.id)));
            }

            if info.versions.is_empty() {
                return Err(CatalogError::Invalid(format!("client '{}' has no versions", info.id)));
            }

            if info.versions.len() > MAX_VERSIONS_PER_CLIENT {
                return Err(CatalogError::Invalid(format!(
                    "client '{}' has too many versions",
                    info.id
                )));
            }

            if !info.versions.iter().any(|version| version == &info.default_version) {
                return Err(CatalogError::Invalid(format!(
                    "client '{}' default version is not in its version list",
                    info.id
                )));
            }

            let mut versions = HashSet::new();
            for version in &info.versions {
                if !valid_version(version) {
                    return Err(CatalogError::Invalid(format!(
                        "client '{}' has invalid version '{}'",
                        info.id, version
                    )));
                }
                if !versions.insert(version.as_str()) {
                    return Err(CatalogError::Invalid(format!(
                        "client '{}' has duplicate version '{}'",
                        info.id, version
                    )));
                }
            }

            if info.versions.first() != Some(&info.default_version) {
                return Err(CatalogError::Invalid(format!(
                    "client '{}' default version is not the newest version",
                    info.id
                )));
            }

            if !info
                .versions
                .windows(2)
                .all(|pair| compare_versions(&pair[0], &pair[1]) != std::cmp::Ordering::Less)
            {
                return Err(CatalogError::Invalid(format!(
                    "client '{}' versions are not newest first",
                    info.id
                )));
            }
        }

        for client in ClientType::all() {
            if !ids.contains(client.id()) {
                return Err(CatalogError::Invalid(format!(
                    "catalog is missing client '{}'",
                    client.id()
                )));
            }
        }

        Ok(())
    }

    /// Look up a client by its stable id.
    pub fn client(&self, id: &str) -> Option<&ClientInfo> {
        self.clients.iter().find(|info| info.id == id)
    }

    /// Latest known version for a client.
    pub fn default_version(&self, id: &str) -> Option<&str> {
        self.client(id).map(|info| info.default_version.as_str())
    }

    /// Owned copy of all client definitions.
    pub fn infos(&self) -> Vec<ClientInfo> {
        self.clients.clone()
    }
}

/// A catalog plus the metadata needed to revalidate it later.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedCatalog {
    pub fetched_at: u64,
    pub etag: Option<String>,
    pub catalog: ClientCatalog,
}

/// Atomic JSON cache for the last known-good catalog.
#[derive(Debug, Clone)]
pub struct CatalogCache {
    path: PathBuf,
}

impl CatalogCache {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load a cached catalog, ignoring corrupt or outdated files.
    pub fn load(&self) -> Option<CachedCatalog> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                log::warn!("Failed to read client catalog cache: {error}");
                return None;
            }
        };

        match serde_json::from_str::<CachedCatalog>(&raw) {
            Ok(cached) => match cached.catalog.validate() {
                Ok(()) => Some(cached),
                Err(error) => {
                    log::warn!("Ignoring invalid client catalog cache: {error}");
                    None
                }
            },
            Err(error) => {
                log::warn!("Ignoring corrupt client catalog cache: {error}");
                None
            }
        }
    }

    /// Write the cache through a temporary file so readers never see a partial document.
    pub fn save(&self, cached: &CachedCatalog) -> Result<(), CatalogError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }

        let raw = serde_json::to_vec_pretty(cached)?;
        let temp = self.path.with_extension("json.tmp");
        fs::write(&temp, raw)?;
        fs::rename(&temp, &self.path)?;
        Ok(())
    }
}

/// True when the cache was fetched within the configured TTL.
pub const fn is_fresh(fetched_at: u64, now: u64) -> bool {
    now.saturating_sub(fetched_at) < CACHE_TTL_SECS
}

fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

fn compare_versions(left: &str, right: &str) -> std::cmp::Ordering {
    let left = left.split('.').map(|part| part.parse::<u64>().unwrap_or(0));
    let right = right.split('.').map(|part| part.parse::<u64>().unwrap_or(0));
    left.cmp(right)
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("failed to read or write catalog cache: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid catalog JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid catalog: {0}")]
    Invalid(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled() -> ClientCatalog {
        let parsed = ClientCatalog::parse(BUNDLED_JSON);
        assert!(parsed.is_ok(), "bundled catalog should be valid");
        parsed.unwrap_or_else(|_| ClientCatalog::fallback())
    }

    #[test]
    fn bundled_catalog_is_valid() {
        let catalog = bundled();
        assert_eq!(catalog.schema, CATALOG_SCHEMA);
        assert_eq!(catalog.clients.len(), ClientType::all().len());
    }

    #[test]
    fn rejects_zero_revision() {
        let mut catalog = bundled();
        catalog.revision = 0;
        assert!(matches!(catalog.validate(), Err(CatalogError::Invalid(_))));
    }

    #[test]
    fn rejects_unsorted_versions() {
        let mut catalog = bundled();
        if let Some(info) = catalog.clients.first_mut() {
            if info.versions.len() > 1 {
                info.versions.swap(0, 1);
            }
        }
        assert!(matches!(catalog.validate(), Err(CatalogError::Invalid(_))));
    }

    #[test]
    fn rejects_default_version_outside_list() {
        let mut catalog = bundled();
        if let Some(info) = catalog.clients.first_mut() {
            info.default_version = "9.9.9".into();
        }
        assert!(matches!(catalog.validate(), Err(CatalogError::Invalid(_))));
    }

    #[test]
    fn rejects_duplicate_versions() {
        let mut catalog = bundled();
        if let Some(info) = catalog.clients.first_mut() {
            if let Some(version) = info.versions.first().cloned() {
                info.versions.push(version);
            }
        }
        assert!(matches!(catalog.validate(), Err(CatalogError::Invalid(_))));
    }

    #[test]
    fn rejects_unknown_client() {
        let mut catalog = bundled();
        if let Some(info) = catalog.clients.first_mut() {
            info.id = "unknown".into();
        }
        assert!(matches!(catalog.validate(), Err(CatalogError::Invalid(_))));
    }

    #[test]
    fn rejects_missing_client() {
        let mut catalog = bundled();
        catalog.clients.pop();
        assert!(matches!(catalog.validate(), Err(CatalogError::Invalid(_))));
    }

    #[test]
    fn rejects_too_many_versions() {
        let mut catalog = bundled();
        if let Some(info) = catalog.clients.first_mut() {
            let versions: Vec<String> = (0..=MAX_VERSIONS_PER_CLIENT)
                .map(|index| format!("9.9.{}", MAX_VERSIONS_PER_CLIENT - index))
                .collect();
            info.default_version = versions[0].clone();
            info.versions = versions;
        }
        assert!(matches!(catalog.validate(), Err(CatalogError::Invalid(_))));
    }

    #[test]
    fn cache_roundtrip() {
        let dir = tempfile::tempdir();
        assert!(dir.is_ok(), "temp dir should be created");
        let Ok(dir) = dir else {
            return;
        };

        let cache = CatalogCache::new(dir.path().join("client-versions.json"));
        let catalog = bundled();
        let cached = CachedCatalog {
            fetched_at: 42,
            etag: Some("\"abc\"".into()),
            catalog: catalog.clone(),
        };

        let saved = cache.save(&cached);
        assert!(saved.is_ok(), "cache should be written");

        let loaded = cache.load();
        assert!(loaded.is_some(), "cache should be readable");
        if let Some(loaded) = loaded {
            assert_eq!(loaded.fetched_at, 42);
            assert_eq!(loaded.etag.as_deref(), Some("\"abc\""));
            assert_eq!(loaded.catalog, catalog);
        }
    }
}
