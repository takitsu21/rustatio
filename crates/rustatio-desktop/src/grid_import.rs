//! Imports a batch of torrents: skips duplicates, creates the instances, then saves once.

use crate::instance::FakerInstance;
use crate::state::AppState;
use rustatio_core::grid::GridImportSettings;
use rustatio_core::torrent::{TorrentInfo, hex_info_hash};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridImportResponse {
    pub imported: Vec<GridImportedInstance>,
    pub duplicates: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridImportedInstance {
    pub id: u32,
    pub name: String,
    pub info_hash: String,
}

/// Sorted `.torrent` files directly inside a folder.
pub fn torrent_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    if !dir.is_dir() {
        return Err(format!("Not a directory: {}", dir.display()));
    }

    let mut paths = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("Failed to read directory: {e}"))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("Failed to read entry: {e}"))?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("torrent") {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

/// Import the files and save the new instances. Starting them is left to the caller.
pub async fn import_files(
    state: &AppState,
    paths: Vec<PathBuf>,
    settings: &GridImportSettings,
) -> GridImportResponse {
    let mut report = GridImportResponse::default();
    let next_id = reserve_ids(state, paths.len()).await;

    let parsed = tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|path| {
                let torrent = TorrentInfo::from_file_summary(&path);
                (path, torrent)
            })
            .collect::<Vec<_>>()
    })
    .await;
    let parsed = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            report.errors.push(format!("Failed to read torrent files: {error}"));
            return report;
        }
    };

    let mut torrents = Vec::new();
    for (path, torrent) in parsed {
        match torrent {
            Ok(torrent) => torrents.push((path, torrent)),
            Err(error) => report.errors.push(format!("{}: {error}", path.display())),
        }
    }

    {
        let _change = state.settings.proxy_changes.lock().await;
        let torrents = skip_duplicates(state, torrents, &mut report).await;
        let instances = build_instances(state, next_id, torrents, settings, &mut report).await;
        insert_instances(state, instances, &mut report).await;
    }

    if !report.imported.is_empty() {
        state.save_applied_change().await;
    }
    report
}

/// Reserve the whole range up front so concurrent imports cannot claim the same ids.
async fn reserve_ids(state: &AppState, count: usize) -> u32 {
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    let mut next_id = state.next_instance_id.write().await;
    let first = *next_id;
    *next_id = first.saturating_add(count);
    first
}

async fn skip_duplicates(
    state: &AppState,
    torrents: Vec<(PathBuf, TorrentInfo)>,
    report: &mut GridImportResponse,
) -> Vec<TorrentInfo> {
    let existing: HashSet<[u8; 20]> =
        state.fakers.read().await.values().map(|instance| instance.torrent.info_hash).collect();
    let mut seen = HashSet::new();
    let mut unique = Vec::new();

    for (path, torrent) in torrents {
        if !seen.insert(torrent.info_hash) {
            report.duplicates.push(format!("{}: duplicate in import batch", path.display()));
        } else if existing.contains(&torrent.info_hash) {
            report.duplicates.push(format!("{}: already imported", path.display()));
        } else {
            unique.push(torrent);
        }
    }
    unique
}

async fn build_instances(
    state: &AppState,
    first_id: u32,
    torrents: Vec<TorrentInfo>,
    settings: &GridImportSettings,
    report: &mut GridImportResponse,
) -> Vec<(u32, FakerInstance)> {
    let mut instances = Vec::new();
    let mut spread = {
        let fakers = state.fakers.read().await;
        let used = fakers.values().map(|instance| instance.proxy_id.as_deref());
        state.settings.proxies.read().await.new_batch(used)
    };
    for (id, torrent) in (first_id..=u32::MAX).zip(torrents) {
        let name = torrent.name.clone();
        let config = settings.faker_config(&*state.settings.workflows.read().await);
        match state.build_instance(id, torrent, config, spread.current()).await {
            Ok(mut instance) => {
                spread.advance();
                instance.tags.clone_from(&settings.tags);
                instances.push((id, instance));
            }
            Err(error) => report.errors.push(format!("{name}: {error}")),
        }
    }
    instances
}

async fn insert_instances(
    state: &AppState,
    instances: Vec<(u32, FakerInstance)>,
    report: &mut GridImportResponse,
) {
    let mut fakers = state.fakers.write().await;
    // Check again: another import may have added a torrent while these were prepared.
    let mut hashes: HashSet<[u8; 20]> =
        fakers.values().map(|instance| instance.torrent.info_hash).collect();

    for (id, instance) in instances {
        let name = instance.torrent.name.clone();
        let hash = instance.torrent.info_hash;
        if !hashes.insert(hash) {
            report.duplicates.push(format!("{name}: already imported"));
            continue;
        }
        fakers.insert(id, instance);
        report.imported.push(GridImportedInstance { id, name, info_hash: hex_info_hash(&hash) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence;
    use crate::state::{StateFile, test_app_state};
    use rustatio_core::proxy_pool::{NamedProxy, ProxyPool, ProxyTarget};

    #[tokio::test]
    async fn one_import_is_spread_over_the_proxies() -> Result<(), Box<dyn std::error::Error>> {
        let _file = StateFile::new().await?;
        let state = test_app_state();
        let proxy = |id: &str| NamedProxy {
            id: id.to_string(),
            name: id.to_string(),
            url: "socks5h://127.0.0.1:1080".to_string(),
            ..NamedProxy::default()
        };
        let mut pool =
            ProxyPool { revision: 0, spread_new: true, proxies: vec![proxy("a"), proxy("b")] };
        pool.revision = state.set_proxy_pool(pool.clone()).await?;

        let folder = tempfile::tempdir()?;
        for name in ["one", "two", "three", "four"] {
            std::fs::write(folder.path().join(format!("{name}.torrent")), torrent_bytes(name))?;
        }
        let paths = torrent_files(folder.path())?;
        let report = import_files(&state, paths, &GridImportSettings::default()).await;
        assert_eq!(report.imported.len(), 4);

        let saved = persistence::load_state();
        assert_eq!(saved.proxy_pool, pool);
        let count = |id: &str| {
            saved.instances.values().filter(|item| item.proxy_id.as_deref() == Some(id)).count()
        };
        assert_eq!((count("a"), count("b")), (2, 2));

        let ids: Vec<u32> = report.imported.iter().map(|item| item.id).collect();
        let empty = ProxyPool { revision: pool.revision, ..ProxyPool::default() };
        assert!(state.set_proxy_pool(empty.clone()).await.is_err());
        assert_eq!(state.assign_proxy(&ids, &ProxyTarget::Default).await?, 4);
        state.set_proxy_pool(empty).await?;
        Ok(())
    }

    fn torrent_bytes(name: &str) -> Vec<u8> {
        format!(
            "d8:announce23:http://tracker.example/4:infod6:lengthi100e4:name{}:{name}12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee",
            name.len()
        )
        .into_bytes()
    }

    #[tokio::test]
    async fn folder_import_reports_each_file_once_and_saves()
    -> Result<(), Box<dyn std::error::Error>> {
        let _file = StateFile::new().await?;
        let folder = tempfile::tempdir()?;
        let dir = folder.path();
        std::fs::write(dir.join("a.torrent"), torrent_bytes("one"))?;
        std::fs::write(dir.join("b.torrent"), torrent_bytes("one"))?;
        std::fs::write(dir.join("c.torrent"), b"nope")?;
        std::fs::write(dir.join("d.torrent"), torrent_bytes("two"))?;
        std::fs::write(dir.join("notes.txt"), b"ignored")?;

        let state = test_app_state();
        let first_id = *state.next_instance_id.read().await;
        let settings =
            GridImportSettings { tags: vec!["linux".to_string()], ..GridImportSettings::default() };
        let report = import_files(&state, torrent_files(dir)?, &settings).await;

        let names: Vec<_> = report.imported.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["one", "two"]);
        assert_eq!(report.duplicates.len(), 1);
        assert!(report.duplicates[0].ends_with("b.torrent: duplicate in import batch"));
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].contains("c.torrent: "));

        let saved = persistence::load_state();
        assert_eq!(saved.instances.len(), 2);
        assert_eq!(saved.next_instance_id, first_id + 4);
        for item in &report.imported {
            let instance = saved.instances.get(&item.id).ok_or("instance not saved")?;
            assert_eq!(instance.tags, ["linux"]);
            assert!(instance.config.client_version.is_some());
        }

        let again = import_files(&state, torrent_files(dir)?, &settings).await;
        assert!(again.imported.is_empty());
        assert_eq!(again.duplicates.iter().filter(|d| d.ends_with("already imported")).count(), 2);
        Ok(())
    }
}
