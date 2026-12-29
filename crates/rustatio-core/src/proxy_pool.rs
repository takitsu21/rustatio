//! Extra named proxies that torrents can use instead of the default one.

use crate::proxy::{ProxySettings, TrackerHttpClient, build_client};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedProxy {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

impl NamedProxy {
    fn build_client(&self) -> Result<TrackerHttpClient, String> {
        let settings = ProxySettings {
            enabled: true,
            url: self.url.clone(),
            username: self.username.clone(),
            password: self.password.clone(),
        };
        settings.validate()?;
        build_client(Some(&settings))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyPool {
    /// Give each new torrent the least used proxy instead of the default one.
    pub spread_new: bool,
    pub proxies: Vec<NamedProxy>,
}

impl ProxyPool {
    fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for proxy in &self.proxies {
            let name = proxy.name.trim();
            if name.is_empty() {
                return Err("Every proxy needs a name".to_string());
            }
            if !names.insert(name.to_lowercase()) {
                return Err(format!("Another proxy is already named \"{name}\""));
            }
            if proxy.id.is_empty() || !ids.insert(&proxy.id) {
                return Err(format!("Proxy \"{name}\" needs its own id"));
            }
        }
        Ok(())
    }

    /// Refuse to drop a proxy that torrents still use, as they would have no safe route left.
    pub fn check_removals<'a>(
        &self,
        next: &Self,
        used: impl Iterator<Item = Option<&'a str>>,
    ) -> Result<(), String> {
        let used: Vec<&str> = used.flatten().collect();
        for proxy in &self.proxies {
            let kept = next.proxies.iter().any(|item| item.id == proxy.id);
            let count = used.iter().filter(|id| **id == proxy.id).count();
            if !kept && count > 0 {
                let torrents = if count == 1 { "torrent uses" } else { "torrents use" };
                return Err(format!(
                    "{count} {torrents} \"{}\". Assign another proxy first.",
                    proxy.name
                ));
            }
        }
        Ok(())
    }
}

/// Which proxy to give to a selection of torrents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum ProxyTarget {
    Default,
    /// The least used proxy, chosen for each torrent.
    Spread,
    Proxy(String),
}

/// The proxy pool with one ready HTTP client per proxy.
#[derive(Debug, Default)]
pub struct ProxyRoutes {
    pool: ProxyPool,
    clients: HashMap<String, TrackerHttpClient>,
}

impl ProxyRoutes {
    pub fn new(pool: ProxyPool) -> Result<Self, String> {
        pool.validate()?;
        let mut clients = HashMap::new();
        for proxy in &pool.proxies {
            let client = proxy.build_client().map_err(|e| format!("{}: {e}", proxy.name))?;
            clients.insert(proxy.id.clone(), client);
        }
        Ok(Self { pool, clients })
    }

    /// Load a saved pool. A proxy that is no longer valid stays listed, but its torrents
    /// cannot reach their tracker until it is fixed.
    pub fn restore(pool: ProxyPool) -> Self {
        let mut clients = HashMap::new();
        for proxy in &pool.proxies {
            match proxy.build_client() {
                Ok(client) => {
                    clients.insert(proxy.id.clone(), client);
                }
                Err(e) => log::warn!("Saved proxy \"{}\" cannot be used: {e}", proxy.name),
            }
        }
        Self { pool, clients }
    }

    pub const fn pool(&self) -> &ProxyPool {
        &self.pool
    }

    /// Client of one proxy. An unknown proxy gets a client that always fails, because a
    /// direct connection would reveal the real IP.
    pub fn client(&self, id: &str) -> Result<TrackerHttpClient, String> {
        self.clients.get(id).cloned().map_or_else(blocked_client, Ok)
    }

    /// Proxy for a new torrent, or `None` for the default one.
    pub fn pick_new<'a>(&self, used: impl Iterator<Item = Option<&'a str>>) -> Option<String> {
        self.pool.spread_new.then(|| self.least_used(used)).flatten()
    }

    /// Check that a target can be used before changing any torrent.
    pub fn check(&self, target: &ProxyTarget) -> Result<(), String> {
        let proxies = &self.pool.proxies;
        match target {
            ProxyTarget::Spread if proxies.is_empty() => {
                Err("Add a proxy in the connection settings first".to_string())
            }
            ProxyTarget::Proxy(id) if !proxies.iter().any(|proxy| proxy.id == *id) => {
                Err("This proxy no longer exists".to_string())
            }
            _ => Ok(()),
        }
    }

    pub fn resolve<'a>(
        &self,
        target: &ProxyTarget,
        used: impl Iterator<Item = Option<&'a str>>,
    ) -> Option<String> {
        match target {
            ProxyTarget::Default => None,
            ProxyTarget::Spread => self.least_used(used),
            ProxyTarget::Proxy(id) => Some(id.clone()),
        }
    }

    /// Ties go to the first proxy in the list.
    fn least_used<'a>(&self, used: impl Iterator<Item = Option<&'a str>>) -> Option<String> {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for id in used.flatten() {
            *counts.entry(id).or_default() += 1;
        }
        self.pool
            .proxies
            .iter()
            .min_by_key(|proxy| counts.get(proxy.id.as_str()).copied().unwrap_or(0))
            .map(|proxy| proxy.id.clone())
    }
}

/// Nothing can listen on port 0, so every request fails as an unavailable proxy.
fn blocked_client() -> Result<TrackerHttpClient, String> {
    build_client(Some(&ProxySettings {
        enabled: true,
        url: "http://127.0.0.1:0".to_string(),
        ..ProxySettings::default()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy(id: &str) -> NamedProxy {
        NamedProxy {
            id: id.to_string(),
            name: format!("Proxy {id}"),
            url: "socks5h://127.0.0.1:1080".to_string(),
            ..NamedProxy::default()
        }
    }

    fn pool(ids: &[&str]) -> ProxyPool {
        ProxyPool { spread_new: true, proxies: ids.iter().map(|id| proxy(id)).collect() }
    }

    #[test]
    fn new_torrents_are_spread_evenly() -> Result<(), String> {
        let routes = ProxyRoutes::new(pool(&["a", "b", "c"]))?;
        let mut used: Vec<Option<String>> = vec![None, Some("a".to_string())];
        for _ in 0..5 {
            let next = routes.pick_new(used.iter().map(Option::as_deref));
            used.push(next);
        }
        let picked: Vec<_> = used[2..].iter().flatten().map(String::as_str).collect();
        assert_eq!(picked, ["b", "c", "a", "b", "c"]);
        Ok(())
    }

    #[test]
    fn new_torrents_use_the_default_proxy_unless_spread() -> Result<(), String> {
        let routes = ProxyRoutes::new(ProxyPool { spread_new: false, ..pool(&["a"]) })?;
        assert_eq!(routes.pick_new(std::iter::empty()), None);
        assert_eq!(
            ProxyRoutes::new(pool(&[]))?.pick_new(std::iter::empty()),
            None,
            "an empty list has nothing to spread over"
        );
        Ok(())
    }

    #[test]
    fn invalid_pools_are_refused() {
        let mut unnamed = pool(&["a"]);
        unnamed.proxies[0].name = " ".to_string();
        let mut same_name = pool(&["a", "b"]);
        same_name.proxies[1].name = "proxy A".to_string();
        let mut bad_url = pool(&["a"]);
        bad_url.proxies[0].url = "ftp://127.0.0.1".to_string();

        for invalid in [unnamed, same_name, bad_url, pool(&["a", "a"]), pool(&[""])] {
            assert!(ProxyRoutes::new(invalid.clone()).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn a_proxy_in_use_cannot_be_removed() {
        let current = pool(&["a", "b"]);
        let used = || [Some("a"), Some("a"), None].into_iter();

        assert_eq!(current.check_removals(&pool(&["a"]), used()), Ok(()));
        assert_eq!(
            current.check_removals(&pool(&["b"]), used()),
            Err("2 torrents use \"Proxy a\". Assign another proxy first.".to_string())
        );
    }

    #[test]
    fn targets_must_exist() -> Result<(), String> {
        let routes = ProxyRoutes::new(pool(&["a"]))?;
        assert!(routes.check(&ProxyTarget::Proxy("a".to_string())).is_ok());
        assert!(routes.check(&ProxyTarget::Proxy("gone".to_string())).is_err());
        assert!(ProxyRoutes::default().check(&ProxyTarget::Spread).is_err());
        assert!(ProxyRoutes::default().check(&ProxyTarget::Default).is_ok());
        Ok(())
    }

    #[test]
    fn target_uses_a_tagged_json_form() -> Result<(), serde_json::Error> {
        let parse = serde_json::from_str::<ProxyTarget>;
        assert_eq!(parse(r#"{"type":"default"}"#)?, ProxyTarget::Default);
        assert_eq!(parse(r#"{"type":"spread"}"#)?, ProxyTarget::Spread);
        assert_eq!(parse(r#"{"type":"proxy","id":"a"}"#)?, ProxyTarget::Proxy("a".to_string()));
        Ok(())
    }

    #[tokio::test]
    async fn torrents_of_a_missing_or_broken_proxy_never_connect_directly()
    -> Result<(), Box<dyn std::error::Error>> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/announce", listener.local_addr()?);
        let mut saved = pool(&["broken"]);
        saved.proxies[0].url = "not a proxy".to_string();
        let routes = ProxyRoutes::restore(saved);
        assert_eq!(routes.pool().proxies.len(), 1);

        for id in ["broken", "missing"] {
            let client = routes.client(id)?;
            let Err(error) = client.tracker_get(&url, "test").await else {
                return Err("the request went through".into());
            };
            assert!(client.is_proxy_failure(&error), "{error:?}");
        }
        let direct =
            tokio::time::timeout(std::time::Duration::from_millis(50), listener.accept()).await;
        assert!(direct.is_err(), "the tracker was contacted directly");
        Ok(())
    }
}
