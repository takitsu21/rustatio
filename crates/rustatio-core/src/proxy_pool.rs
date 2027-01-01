//! Extra named proxies that torrents can use instead of the default one.

use crate::proxy::{ProxySettings, TrackerHttpClient, blocked_client, build_client};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::OnceLock;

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
    /// A replacement must carry the revision returned by the last read.
    pub revision: u32,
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
    fn check_removals<'a>(
        &self,
        next: &Self,
        used: impl Iterator<Item = Option<&'a str>>,
    ) -> Result<(), String> {
        let kept: HashSet<_> = next.proxies.iter().map(|proxy| &proxy.id).collect();
        let mut counts = HashMap::<_, usize>::new();
        for id in used.flatten() {
            *counts.entry(id).or_default() += 1;
        }
        for proxy in &self.proxies {
            let count = counts.get(proxy.id.as_str()).copied().unwrap_or_default();
            if !kept.contains(&proxy.id) && count > 0 {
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

/// The proxy pool with one ready HTTP client per usable proxy.
#[derive(Debug, Default)]
pub struct ProxyRoutes {
    pool: ProxyPool,
    clients: HashMap<String, TrackerHttpClient>,
    /// Shared by the torrents whose proxy is missing or unusable.
    blocked: OnceLock<TrackerHttpClient>,
}

impl ProxyRoutes {
    #[cfg(test)]
    fn new(pool: ProxyPool) -> Result<Self, String> {
        Self::default().build(pool).map(|(routes, _)| routes)
    }

    /// Prepare a replacement and identify the clients that need to be applied live.
    pub fn updated<'a>(
        &self,
        mut pool: ProxyPool,
        used: impl Iterator<Item = Option<&'a str>>,
    ) -> Result<(Self, HashSet<String>), String> {
        if pool.revision != self.pool.revision {
            return Err("The proxy list changed. Reopen Settings and try again.".to_string());
        }
        self.pool.check_removals(&pool, used)?;
        pool.revision = pool.revision.wrapping_add(1);
        self.build(pool)
    }

    fn build(&self, pool: ProxyPool) -> Result<(Self, HashSet<String>), String> {
        pool.validate()?;
        let previous: HashMap<_, _> = self.pool.proxies.iter().map(|p| (&p.id, p)).collect();
        let mut clients = HashMap::new();
        let mut changed = HashSet::new();
        for proxy in &pool.proxies {
            if let Some(old) = previous.get(&proxy.id)
                && old.url == proxy.url
                && old.username == proxy.username
                && old.password == proxy.password
            {
                // A saved proxy that cannot be used has no client and stays blocked, so that
                // it does not prevent changes to the others
                if let Some(client) = self.clients.get(&proxy.id) {
                    clients.insert(proxy.id.clone(), client.clone());
                }
                continue;
            }
            let client = proxy.build_client().map_err(|e| format!("{}: {e}", proxy.name))?;
            changed.insert(proxy.id.clone());
            clients.insert(proxy.id.clone(), client);
        }
        Ok((Self { pool, clients, blocked: self.blocked.clone() }, changed))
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
        Self { pool, clients, blocked: OnceLock::new() }
    }

    pub const fn pool(&self) -> &ProxyPool {
        &self.pool
    }

    /// Client of one proxy. An unknown proxy gets a client that always fails, because a
    /// direct connection would reveal the real IP.
    pub fn client(&self, id: &str) -> Result<TrackerHttpClient, String> {
        if let Some(client) = self.clients.get(id).or_else(|| self.blocked.get()) {
            return Ok(client.clone());
        }
        let blocked = blocked_client()?;
        Ok(self.blocked.get_or_init(|| blocked).clone())
    }

    /// Proxy for a new torrent, or `None` for the default one.
    pub fn pick_new<'a>(&self, used: impl Iterator<Item = Option<&'a str>>) -> Option<String> {
        self.new_batch(used).current()
    }

    pub fn new_batch<'a>(&self, used: impl Iterator<Item = Option<&'a str>>) -> ProxySpread {
        if self.pool.spread_new {
            ProxySpread::new(&self.pool.proxies, used.flatten())
        } else {
            ProxySpread::default()
        }
    }

    /// Check that a target can be used before changing any torrent.
    fn check(&self, target: &ProxyTarget) -> Result<(), String> {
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

    /// Spreading counts only unselected instances, as the selected ones get a new proxy.
    pub fn assign<'a>(
        &self,
        target: &ProxyTarget,
        instances: impl Iterator<Item = (bool, &'a mut Option<String>)>,
    ) -> Result<usize, String> {
        self.check(target)?;
        let (selected, others): (Vec<_>, Vec<_>) = instances.partition(|(included, _)| *included);
        let count = selected.len();
        let selected = selected.into_iter().map(|(_, id)| id);
        match target {
            ProxyTarget::Default => selected.for_each(|id| *id = None),
            ProxyTarget::Proxy(proxy) => selected.for_each(|id| *id = Some(proxy.clone())),
            ProxyTarget::Spread => {
                let used = others.iter().filter_map(|(_, id)| id.as_deref());
                let mut spread = ProxySpread::new(&self.pool.proxies, used);
                for id in selected {
                    *id = spread.current();
                    spread.advance();
                }
            }
        }
        Ok(count)
    }
}

/// Lowest usage first, breaking ties by position in the pool.
#[derive(Default)]
pub struct ProxySpread {
    queue: BinaryHeap<Reverse<(usize, usize, String)>>,
}

impl ProxySpread {
    fn new<'a>(proxies: &[NamedProxy], used: impl Iterator<Item = &'a str>) -> Self {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for id in used {
            *counts.entry(id).or_default() += 1;
        }
        let queue = proxies
            .iter()
            .enumerate()
            .map(|(index, proxy)| {
                let count = counts.get(proxy.id.as_str()).copied().unwrap_or_default();
                Reverse((count, index, proxy.id.clone()))
            })
            .collect();
        Self { queue }
    }

    pub fn current(&self) -> Option<String> {
        self.queue.peek().map(|Reverse((_, _, id))| id.clone())
    }

    /// Failed imports do not consume a slot.
    pub fn advance(&mut self) {
        if let Some(mut item) = self.queue.peek_mut() {
            let Reverse((count, _, _)) = &mut *item;
            *count += 1;
        }
    }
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
        ProxyPool {
            revision: 0,
            spread_new: true,
            proxies: ids.iter().map(|id| proxy(id)).collect(),
        }
    }

    #[test]
    fn stale_pool_edits_are_rejected_and_policy_changes_reuse_clients() -> Result<(), String> {
        let routes = ProxyRoutes::new(pool(&["a", "b"]))?;
        let mut change = routes.pool().clone();
        change.spread_new = false;
        let (updated, changed) = routes.updated(change.clone(), std::iter::empty())?;
        assert!(changed.is_empty());
        assert_eq!(updated.pool().revision, 1);
        assert!(updated.updated(change, std::iter::empty()).is_err());
        let mut edit = updated.pool().clone();
        edit.proxies[0].password = Some("new".into());
        let (_, changed) = updated.updated(edit, std::iter::empty())?;
        assert_eq!(changed, HashSet::from(["a".to_string()]));
        Ok(())
    }

    #[test]
    fn broken_saved_proxies_can_be_fixed_one_at_a_time() -> Result<(), String> {
        let mut saved = pool(&["a", "b", "c"]);
        saved.proxies[0].url = "ftp://127.0.0.1".to_string();
        saved.proxies[1].url = "ftp://127.0.0.1".to_string();
        let routes = ProxyRoutes::restore(saved);

        let mut fixed = routes.pool().clone();
        fixed.proxies[0].url = "socks5h://127.0.0.1:1080".to_string();
        let (routes, changed) = routes.updated(fixed, std::iter::empty())?;
        assert_eq!(changed, HashSet::from(["a".to_string()]));
        assert!(routes.clients.contains_key("a"));
        assert!(!routes.clients.contains_key("b"), "it must stay blocked");

        let mut still_broken = routes.pool().clone();
        still_broken.proxies[1].url = "ftp://127.0.0.2".to_string();
        assert!(routes.updated(still_broken, std::iter::empty()).is_err());

        let mut removed = routes.pool().clone();
        removed.proxies.remove(1);
        assert!(routes.updated(removed, std::iter::empty()).is_ok());
        Ok(())
    }

    #[test]
    fn spread_counts_unselected_torrents_once() -> Result<(), String> {
        let routes = ProxyRoutes::new(pool(&["a", "b"]))?;
        let mut ids = [Some("a".to_string()), Some("b".to_string()), None, None];
        let updated = routes
            .assign(&ProxyTarget::Spread, ids.iter_mut().enumerate().map(|(i, id)| (i != 0, id)))?;
        assert_eq!(updated, 3);
        assert_eq!(
            ids.each_ref().map(Option::as_deref),
            [Some("a"), Some("b"), Some("a"), Some("b")]
        );
        Ok(())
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

    #[test]
    fn torrents_of_a_missing_or_broken_proxy_never_connect_directly() -> Result<(), String> {
        let mut saved = pool(&["broken"]);
        saved.proxies[0].url = "not a proxy".to_string();
        let routes = ProxyRoutes::restore(saved);
        assert_eq!(routes.pool().proxies.len(), 1);

        let default = |url: &str| {
            let url = url.to_string();
            crate::proxy::restore_client(&ProxySettings {
                enabled: true,
                url,
                ..Default::default()
            })
        };
        let clients = [
            routes.client("broken")?,
            routes.client("missing")?,
            default("not a proxy"),
            default(""),
        ];
        assert!(clients.iter().all(TrackerHttpClient::uses_proxy));
        Ok(())
    }
}
