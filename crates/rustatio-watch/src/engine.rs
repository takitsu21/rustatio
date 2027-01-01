use crate::paths::relative_watch_path;
use crate::scan::{is_torrent_file, scan_torrent_paths};
use crate::types::{EngineConfig, InstanceSource, WatchStatus, WatchedFile, WatchedFileStatus};
use async_trait::async_trait;
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rustatio_core::torrent::TorrentSummary;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tokio::sync::{RwLock, mpsc};

#[derive(Clone)]
pub struct InstanceState {
    pub id: String,
    pub info_hash: [u8; 20],
    pub source: InstanceSource,
    pub state: String,
    pub name: String,
}

impl InstanceState {
    pub fn label(stats: &rustatio_core::faker::FakerStats) -> &'static str {
        if stats.stop_condition_met
            && (stats.delete_torrent_file
                || stats.post_stop_action == rustatio_core::faker::PostStopAction::DeleteInstance)
        {
            "deleting"
        } else {
            rustatio_core::faker::faker_state_label(stats.state, stats.is_idling)
        }
    }
}

pub struct NewInstance {
    pub id: String,
    pub info: rustatio_core::torrent::TorrentInfo,
    pub config: rustatio_core::faker::FakerConfig,
    pub auto_start: bool,
}

#[async_trait]
pub trait WatchEngine: Send + Sync {
    async fn list_instances(&self) -> Vec<InstanceState>;
    async fn create_instance(&self, instance: NewInstance) -> Result<(), String>;
    async fn start_instance(&self, id: &str) -> Result<(), String>;
    /// Swap the instance of the same torrent for a new one that keeps its proxy. The old one
    /// stays until the new one is ready, so its proxy is never lost. Creates the instance if
    /// there is none.
    async fn replace_instance(&self, instance: NewInstance) -> Result<(), String>;
    async fn delete_instance_by_info_hash(&self, info_hash: &[u8; 20]) -> Result<(), String>;
    async fn update_instance_source_by_info_hash(
        &self,
        info_hash: &[u8; 20],
        source: InstanceSource,
    ) -> Result<(), String>;
    async fn update_instance_sources_by_info_hash(
        &self,
        info_hashes: &[[u8; 20]],
        source: InstanceSource,
    ) -> Result<(), String> {
        for info_hash in info_hashes {
            self.update_instance_source_by_info_hash(info_hash, source).await?;
        }
        Ok(())
    }
    async fn default_config(&self) -> Option<rustatio_core::faker::FakerConfig>;
    fn next_instance_id(&self) -> String;
}

pub struct WatchService<E: WatchEngine> {
    indexed: Arc<AtomicBool>,
    config: EngineConfig,
    engine: Arc<E>,
    loaded_hashes: Arc<RwLock<HashSet<[u8; 20]>>>,
    path_to_hash: Arc<RwLock<HashMap<PathBuf, [u8; 20]>>>,
    max_depth: Arc<AtomicU32>,
    auto_start: Arc<AtomicBool>,
    shutdown_tx: Option<mpsc::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

fn resolve_watch_file(watch_dir: &Path, filename: &str) -> Result<(PathBuf, PathBuf), String> {
    let path = watch_dir.join(filename);

    let canonical_watch =
        watch_dir.canonicalize().map_err(|e| format!("Failed to canonicalize watch dir: {e}"))?;
    let canonical_file = path.canonicalize().map_err(|e| format!("File not found: {e}"))?;

    if !canonical_file.starts_with(&canonical_watch) {
        return Err("Invalid file path".to_string());
    }

    let relative = relative_watch_path(&canonical_watch, &canonical_file)?;
    Ok((canonical_file, relative))
}

impl<E: WatchEngine + 'static> WatchService<E> {
    pub fn new(config: EngineConfig, engine: Arc<E>) -> Self {
        let auto_start = config.auto_start;
        let max_depth = config.max_depth;
        Self {
            config,
            engine,
            loaded_hashes: Arc::new(RwLock::new(HashSet::new())),
            path_to_hash: Arc::new(RwLock::new(HashMap::new())),
            indexed: Arc::new(AtomicBool::new(false)),
            max_depth: Arc::new(AtomicU32::new(max_depth)),
            auto_start: Arc::new(AtomicBool::new(auto_start)),
            shutdown_tx: None,
            task: None,
        }
    }

    pub fn config(&self) -> EngineConfig {
        self.config.clone()
    }

    pub fn set_max_depth(&mut self, depth: u32) {
        self.config.max_depth = depth;
        self.max_depth.store(depth, Ordering::Relaxed);
    }

    pub fn set_auto_start(&mut self, enabled: bool) {
        self.config.auto_start = enabled;
        self.auto_start.store(enabled, Ordering::Relaxed);
    }

    pub fn start(&mut self) -> Result<(), String> {
        self.launch(true)
    }

    /// Resume monitoring without restarting previously paused or stopped instances.
    pub fn resume(&mut self) -> Result<(), String> {
        self.launch(false)
    }

    fn launch(&mut self, startup: bool) -> Result<(), String> {
        if self.task.is_some() {
            return Err("Watch folder service already started".into());
        }
        if !self.config.enabled {
            tracing::info!("Watch folder service is disabled");
            return Ok(());
        }

        if !self.config.watch_dir.exists() {
            if let Err(e) = std::fs::create_dir_all(&self.config.watch_dir) {
                return Err(format!("Failed to create watch directory: {e}"));
            }
            tracing::info!("Created watch directory: {:?}", self.config.watch_dir);
        }

        let (shutdown_tx, shutdown_rx) = mpsc::channel(1);
        self.shutdown_tx = Some(shutdown_tx);

        self.indexed.store(false, Ordering::Release);
        let runner = WatchRunner {
            indexed: Arc::clone(&self.indexed),
            watch_dir: self.config.watch_dir.clone(),
            auto_start: Arc::clone(&self.auto_start),
            max_depth: Arc::clone(&self.max_depth),
            engine: Arc::clone(&self.engine),
            loaded_hashes: Arc::clone(&self.loaded_hashes),
            path_to_hash: Arc::clone(&self.path_to_hash),
            shutdown_rx,
        };

        // The initial scan runs inside the runner so the HTTP server can bind
        // immediately instead of waiting for every torrent to be processed.
        self.task = Some(tokio::spawn(async move {
            if let Err(e) = runner.run(startup).await {
                tracing::error!("Watch service error: {}", e);
            }
        }));

        tracing::info!(
            "Watch folder service started: {:?} (auto_start={})",
            self.config.watch_dir,
            self.config.auto_start
        );

        Ok(())
    }

    pub async fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(()).await;
            if let Some(task) = self.task.take() {
                rustatio_core::worker::finish(task, std::time::Duration::from_secs(5)).await;
            }
            tracing::info!("Watch folder service stopped");
            self.indexed.store(false, Ordering::Release);
        }
    }

    pub async fn get_status(&self) -> WatchStatus {
        let loaded_count = self.loaded_hashes.read().await.len();
        let file_count = scan_torrent_paths(&self.config.watch_dir, self.config.max_depth)
            .map_or(0, |entries| entries.len());

        WatchStatus {
            enabled: self.config.enabled,
            watch_dir: self.config.watch_dir.to_string_lossy().to_string(),
            auto_start: self.auto_start.load(Ordering::Relaxed),
            file_count,
            loaded_count,
        }
    }

    pub async fn list_files(&self) -> Vec<WatchedFile> {
        let mut files = Vec::new();
        let loaded_hashes = self.loaded_hashes.read().await;

        let Ok(entries) = scan_torrent_paths(&self.config.watch_dir, self.config.max_depth) else {
            return files;
        };

        for path in entries {
            let Ok(relative) = relative_watch_path(&self.config.watch_dir, &path) else {
                continue;
            };

            let filename = relative.to_string_lossy().to_string();
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());

            let (status, info_hash, name) =
                std::fs::read(&path).map_or((WatchedFileStatus::Invalid, None, None), |data| {
                    match TorrentSummary::from_bytes(&data) {
                        Ok(torrent) => {
                            let hash = torrent.info_hash;
                            let hash_hex = hex::encode(hash);

                            let status = if loaded_hashes.contains(&hash) {
                                WatchedFileStatus::Loaded
                            } else {
                                WatchedFileStatus::Pending
                            };

                            (status, Some(hash_hex), Some(torrent.name))
                        }
                        Err(_) => (WatchedFileStatus::Invalid, None, None),
                    }
                });

            files.push(WatchedFile {
                filename,
                path: path.to_string_lossy().to_string(),
                status,
                info_hash,
                name,
                size,
            });
        }

        files.sort_by(|a, b| a.filename.cmp(&b.filename));
        files
    }

    fn context(&self) -> WatchContext<E> {
        WatchContext {
            auto_start: Arc::clone(&self.auto_start),
            engine: Arc::clone(&self.engine),
            loaded_hashes: Arc::clone(&self.loaded_hashes),
            path_to_hash: Arc::clone(&self.path_to_hash),
            watch_dir: self.config.watch_dir.clone(),
        }
    }

    pub async fn reload_file(&self, filename: &str) -> Result<(), String> {
        let (canonical_file, relative) = resolve_watch_file(&self.config.watch_dir, filename)?;
        let context = self.context();

        // An unreadable file must not cost the torrent its instance and proxy
        let torrent = read_torrent(&canonical_file)?;
        let previous = context.hash_for_relative(&relative).await;
        let replace = previous == Some(torrent.info_hash);
        if let Some(hash) = previous.filter(|_| !replace) {
            context.detach(Some(&relative), &hash, false).await?;
        }
        context.process_and_update_source(&canonical_file, torrent, replace).await?;

        tracing::info!("Reloaded torrent file: {}", filename);
        Ok(())
    }

    pub async fn reload_all(&self) -> Result<u32, String> {
        if !self.config.watch_dir.exists() {
            return Err("Watch directory does not exist".to_string());
        }

        let entries = scan_torrent_paths(&self.config.watch_dir, self.config.max_depth)
            .map_err(|e| format!("Failed to read watch directory: {e}"))?;

        let context = self.context();
        let mut updates = Vec::new();
        let mut count = 0;

        for path in entries {
            let Ok(torrent) = read_torrent(&path) else {
                continue;
            };

            let replace = self.loaded_hashes.read().await.contains(&torrent.info_hash);
            match load_torrent(&path, torrent, &context, replace).await {
                Ok(Some(hash)) => {
                    updates.push(hash);
                    count += 1;
                }
                Ok(None) => count += 1,
                Err(e) => tracing::warn!("Failed to process {:?}: {}", path, e),
            }
        }

        context.update_watch_sources(&updates).await;

        if count > 0 {
            tracing::info!("Reloaded {} torrent(s) from watch folder", count);
        }

        Ok(count)
    }

    pub async fn delete_file(&self, filename: &str) -> Result<(), String> {
        let (canonical_file, relative) = resolve_watch_file(&self.config.watch_dir, filename)?;
        let context = self.context();
        let info_hash = context.hash_for_relative(&relative).await;

        std::fs::remove_file(&canonical_file).map_err(|e| format!("Failed to delete file: {e}"))?;

        if let Some(hash) = info_hash {
            context.detach(Some(&relative), &hash, true).await?;
        }

        Ok(())
    }

    /// Remove tracked watch-folder files for an info hash without touching instances.
    /// Returns `false` when the hash has no tracked file in this watch service.
    pub async fn delete_file_by_info_hash(&self, info_hash: &[u8; 20]) -> Result<bool, String> {
        let mut removed = false;
        let mut failure = None;

        {
            let mut paths = self.path_to_hash.write().await;
            let targets: Vec<PathBuf> = paths
                .iter()
                .filter(|(_, hash)| *hash == info_hash)
                .map(|(path, _)| path.clone())
                .collect();

            for relative in &targets {
                match remove_matching(&self.config.watch_dir, relative, info_hash) {
                    Ok(matched) => {
                        removed |= matched;
                        paths.remove(relative);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        removed = true;
                        paths.remove(relative);
                    }
                    Err(error) => {
                        failure = Some(format!("Failed to delete torrent file: {error}"));
                    }
                }
            }
        }

        if let Some(error) = failure {
            return Err(error);
        }

        if removed {
            let mut hashes = self.loaded_hashes.write().await;
            let still_mapped =
                self.path_to_hash.read().await.values().any(|hash| hash == info_hash);
            if !still_mapped {
                hashes.remove(info_hash);
            }
        }

        Ok(removed)
    }

    pub async fn remove_info_hash(&self, info_hash: &[u8; 20]) {
        let removed = self.loaded_hashes.write().await.remove(info_hash);
        if removed {
            tracing::info!("Removed info_hash {} from watch service", hex::encode(info_hash));
        }
    }
}

fn remove_matching(root: &Path, relative: &Path, expected: &[u8; 20]) -> std::io::Result<bool> {
    let root = root.canonicalize()?;
    let path = root.join(relative);
    let current = path.canonicalize()?;
    if current != path || !current.starts_with(&root) {
        return Err(std::io::Error::other("watch path changed"));
    }
    let bytes = std::fs::read(&path)?;
    let torrent = TorrentSummary::from_bytes(&bytes).map_err(std::io::Error::other)?;
    if torrent.info_hash != *expected {
        return Ok(false);
    }
    std::fs::remove_file(path)?;
    Ok(true)
}

/// Delete a tracked watch-folder file when the service is available.
/// A missing service is retried; an untracked file is treated as already absent.
pub async fn delete_tracked_file<E: WatchEngine + 'static>(
    watch: Option<&WatchService<E>>,
    info_hash: &[u8; 20],
) -> Result<(), String> {
    let watch = watch.ok_or_else(|| "watch service unavailable".to_string())?;
    if !watch.indexed.load(Ordering::Acquire) {
        return Err("watch folder index unavailable".into());
    }
    watch.delete_file_by_info_hash(info_hash).await?;
    Ok(())
}

struct WatchContext<E: WatchEngine> {
    auto_start: Arc<AtomicBool>,
    engine: Arc<E>,
    loaded_hashes: Arc<RwLock<HashSet<[u8; 20]>>>,
    path_to_hash: Arc<RwLock<HashMap<PathBuf, [u8; 20]>>>,
    watch_dir: PathBuf,
}

impl<E: WatchEngine> WatchContext<E> {
    async fn hash_for_relative(&self, relative: &PathBuf) -> Option<[u8; 20]> {
        self.path_to_hash.read().await.get(relative).copied()
    }

    async fn detach(
        &self,
        relative: Option<&PathBuf>,
        info_hash: &[u8; 20],
        manual: bool,
    ) -> Result<(), String> {
        if manual
            && let Err(e) = self
                .engine
                .update_instance_source_by_info_hash(info_hash, InstanceSource::Manual)
                .await
        {
            tracing::warn!("Failed to update instance source: {}", e);
        }

        self.engine.delete_instance_by_info_hash(info_hash).await?;
        if let Some(path) = relative {
            self.path_to_hash.write().await.remove(path);
        }
        self.loaded_hashes.write().await.remove(info_hash);
        Ok(())
    }

    async fn update_watch_source(&self, info_hash: &[u8; 20]) {
        if let Err(e) = self
            .engine
            .update_instance_source_by_info_hash(info_hash, InstanceSource::WatchFolder)
            .await
        {
            tracing::warn!("Failed to update instance source: {}", e);
        }
    }

    async fn update_watch_sources(&self, hashes: &[[u8; 20]]) {
        if hashes.is_empty() {
            return;
        }

        let mut updates = hashes.to_vec();
        updates.sort_unstable();
        updates.dedup();

        if let Err(e) = self
            .engine
            .update_instance_sources_by_info_hash(&updates, InstanceSource::WatchFolder)
            .await
        {
            tracing::warn!("Failed to update instance sources: {}", e);
        }
    }

    async fn process_and_update_source(
        &self,
        path: &Path,
        torrent: TorrentSummary,
        replace: bool,
    ) -> Result<Option<[u8; 20]>, String> {
        let info_hash = load_torrent(path, torrent, self, replace).await?;
        if let Some(hash) = info_hash {
            self.update_watch_source(&hash).await;
        }
        Ok(info_hash)
    }
}

async fn init_instances<E: WatchEngine>(
    engine: &Arc<E>,
    loaded_hashes: &Arc<RwLock<HashSet<[u8; 20]>>>,
    auto_start: bool,
) {
    let instances = engine.list_instances().await;
    let mut hashes = loaded_hashes.write().await;

    let mut watch_folder_to_start = Vec::new();

    for instance in &instances {
        hashes.insert(instance.info_hash);

        if auto_start
            && instance.source == InstanceSource::WatchFolder
            && !matches!(instance.state.as_str(), "starting" | "running" | "deleting")
        {
            watch_folder_to_start.push(instance.id.clone());
        }
    }

    drop(hashes);

    for id in watch_folder_to_start {
        if let Err(e) = engine.start_instance(&id).await {
            tracing::warn!("Failed to auto-start watch folder instance {}: {}", id, e);
        }
    }
}

async fn scan_watch_dir<E: WatchEngine>(context: &WatchContext<E>, max_depth: u32) -> bool {
    let entries = match scan_torrent_paths(&context.watch_dir, max_depth) {
        Ok(entries) => entries,
        Err(e) => {
            tracing::warn!("Failed to scan watch directory: {}", e);
            return false;
        }
    };

    let mut updates = Vec::new();
    for path in entries {
        let loaded = match read_torrent(&path) {
            Ok(torrent) => load_torrent(&path, torrent, context, false).await,
            Err(e) => Err(e),
        };
        match loaded {
            Ok(Some(info_hash)) => updates.push(info_hash),
            Ok(None) => {}
            Err(e) => tracing::warn!("Failed to process {:?}: {}", path, e),
        }
    }

    context.update_watch_sources(&updates).await;
    true
}

fn read_torrent(path: &Path) -> Result<TorrentSummary, String> {
    let data = std::fs::read(path).map_err(|e| format!("Failed to read torrent file: {e}"))?;
    TorrentSummary::from_bytes(&data).map_err(|e| format!("Failed to parse torrent: {e}"))
}

/// Create the instance of a torrent file. A torrent that is already loaded is skipped, unless
/// `replace` asks for a fresh instance.
async fn load_torrent<E: WatchEngine>(
    path: &Path,
    torrent: TorrentSummary,
    context: &WatchContext<E>,
    replace: bool,
) -> Result<Option<[u8; 20]>, String> {
    let auto_start = context.auto_start.load(Ordering::Relaxed);
    let info_hash = torrent.info_hash;

    if !replace {
        let hashes = context.loaded_hashes.read().await;
        if hashes.contains(&info_hash) {
            let canonical_path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            if let Ok(relative) = relative_watch_path(&context.watch_dir, &canonical_path) {
                context.path_to_hash.write().await.insert(relative, info_hash);
            }

            tracing::warn!(
                "Skipping duplicate torrent '{}' (info_hash: {})",
                torrent.name,
                hex::encode(info_hash)
            );
            return Ok(Some(info_hash));
        }
    }

    let new_id = context.engine.next_instance_id();
    let config = context
        .engine
        .default_config()
        .await
        .unwrap_or_else(rustatio_core::faker::FakerConfig::default);
    let instance = NewInstance { id: new_id.clone(), info: torrent.to_info(), config, auto_start };

    // Track the file first: a workflow can delete the instance and its file as
    // soon as the instance exists.
    let canonical_path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let relative = relative_watch_path(&context.watch_dir, &canonical_path);
    context.loaded_hashes.write().await.insert(info_hash);
    if let Ok(relative) = &relative {
        context.path_to_hash.write().await.insert(relative.clone(), info_hash);
    }

    if replace {
        context.engine.replace_instance(instance).await?;
    } else if let Err(error) = context.engine.create_instance(instance).await {
        if let Ok(relative) = &relative {
            context.path_to_hash.write().await.remove(relative);
        }
        context.loaded_hashes.write().await.remove(&info_hash);
        return Err(error);
    }
    relative?;

    tracing::info!("Loaded torrent '{}' from watch folder as instance", torrent.name);

    if auto_start && let Err(e) = context.engine.start_instance(&new_id).await {
        tracing::warn!("Failed to auto-start instance {}: {}", new_id, e);
    }

    Ok(None)
}

pub struct WatchRunner<E: WatchEngine> {
    indexed: Arc<AtomicBool>,
    watch_dir: PathBuf,
    auto_start: Arc<AtomicBool>,
    max_depth: Arc<AtomicU32>,
    engine: Arc<E>,
    loaded_hashes: Arc<RwLock<HashSet<[u8; 20]>>>,
    path_to_hash: Arc<RwLock<HashMap<PathBuf, [u8; 20]>>>,
    shutdown_rx: mpsc::Receiver<()>,
}

impl<E: WatchEngine> WatchRunner<E> {
    fn context(&self) -> WatchContext<E> {
        WatchContext {
            auto_start: Arc::clone(&self.auto_start),
            engine: Arc::clone(&self.engine),
            loaded_hashes: Arc::clone(&self.loaded_hashes),
            path_to_hash: Arc::clone(&self.path_to_hash),
            watch_dir: self.watch_dir.clone(),
        }
    }

    async fn run(mut self, startup: bool) -> Result<(), String> {
        init_instances(
            &self.engine,
            &self.loaded_hashes,
            startup && self.auto_start.load(Ordering::Relaxed),
        )
        .await;

        let context = self.context();
        let scan = scan_watch_dir(&context, self.max_depth.load(Ordering::Relaxed));
        tokio::pin!(scan);

        tokio::select! {
            indexed = &mut scan => self.indexed.store(indexed, Ordering::Release),
            _ = self.shutdown_rx.recv() => return Ok(()),
        }

        let (tx, mut rx) = mpsc::channel(100);

        let mut watcher = RecommendedWatcher::new(
            move |res: Result<Event, notify::Error>| {
                if let Ok(event) = res {
                    let _ = tx.blocking_send(event);
                }
            },
            Config::default(),
        )
        .map_err(|e| format!("Failed to create watcher: {e}"))?;

        watcher
            .watch(&self.watch_dir, RecursiveMode::Recursive)
            .map_err(|e| format!("Failed to watch directory: {e}"))?;

        loop {
            let event = tokio::select! {
                _ = self.shutdown_rx.recv() => break,
                Some(event) = rx.recv() => event,
            };

            self.handle_event(event).await;
        }

        Ok(())
    }

    async fn handle_event(&self, event: Event) {
        if matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_)) {
            self.handle_changed_paths(event.paths).await;
        } else if matches!(event.kind, EventKind::Remove(_)) {
            self.handle_removed_paths(event.paths).await;
        }
    }

    async fn handle_changed_paths(&self, paths: Vec<PathBuf>) {
        let context = self.context();
        let max_depth = self.max_depth.load(Ordering::Relaxed);

        for path in paths {
            if !is_torrent_file(&path)
                || !crate::paths::is_within_depth(&self.watch_dir, &path, max_depth, false)
            {
                continue;
            }

            tokio::time::sleep(std::time::Duration::from_millis(500)).await;

            let loaded = match read_torrent(&path) {
                Ok(torrent) => context.process_and_update_source(&path, torrent, false).await,
                Err(e) => Err(e),
            };
            if let Err(e) = loaded {
                tracing::warn!("Failed to process {:?}: {}", path, e);
            }
        }
    }

    async fn handle_removed_paths(&self, paths: Vec<PathBuf>) {
        let context = self.context();

        for path in paths {
            let Ok(relative) = relative_watch_path(&self.watch_dir, &path) else {
                continue;
            };
            if let Some(hash) = context.hash_for_relative(&relative).await
                && let Err(e) = context.detach(Some(&relative), &hash, true).await
            {
                tracing::warn!("Failed to delete instance by info hash: {}", e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[derive(Clone, Default)]
    struct MockEngine {
        instances: Arc<RwLock<Vec<InstanceState>>>,
        started: Arc<RwLock<Vec<String>>>,
        deleted: Arc<RwLock<Vec<[u8; 20]>>>,
        replaced: Arc<RwLock<Vec<[u8; 20]>>>,
        bulk_updates: BulkUpdates,
        gate: Option<Arc<tokio::sync::Notify>>,
        /// Reached once the instance exists, then again before creation returns.
        created: Option<Arc<tokio::sync::Barrier>>,
        fail_create: bool,
    }

    type BulkUpdates = Arc<RwLock<Vec<(Vec<[u8; 20]>, InstanceSource)>>>;

    impl MockEngine {
        fn with_instances(instances: Vec<InstanceState>) -> Self {
            Self {
                instances: Arc::new(RwLock::new(instances)),
                started: Arc::new(RwLock::new(Vec::new())),
                deleted: Arc::new(RwLock::new(Vec::new())),
                bulk_updates: Arc::new(RwLock::new(Vec::new())),
                ..Self::default()
            }
        }

        async fn started_ids(&self) -> Vec<String> {
            self.started.read().await.clone()
        }
    }

    #[async_trait]
    impl WatchEngine for MockEngine {
        async fn list_instances(&self) -> Vec<InstanceState> {
            if let Some(gate) = &self.gate {
                gate.notified().await;
            }
            self.instances.read().await.clone()
        }

        async fn create_instance(&self, _instance: NewInstance) -> Result<(), String> {
            if self.fail_create {
                return Err("create failed".to_string());
            }
            if let Some(created) = &self.created {
                created.wait().await;
                created.wait().await;
            }
            Ok(())
        }

        async fn start_instance(&self, id: &str) -> Result<(), String> {
            self.started.write().await.push(id.to_string());
            Ok(())
        }

        async fn replace_instance(&self, instance: NewInstance) -> Result<(), String> {
            self.replaced.write().await.push(instance.info.info_hash);
            self.create_instance(instance).await
        }

        async fn delete_instance_by_info_hash(&self, info_hash: &[u8; 20]) -> Result<(), String> {
            self.deleted.write().await.push(*info_hash);
            Ok(())
        }

        async fn update_instance_source_by_info_hash(
            &self,
            info_hash: &[u8; 20],
            source: InstanceSource,
        ) -> Result<(), String> {
            let mut instances = self.instances.write().await;
            for inst in instances.iter_mut() {
                if inst.info_hash == *info_hash {
                    inst.source = source;
                }
            }
            Ok(())
        }

        async fn update_instance_sources_by_info_hash(
            &self,
            info_hashes: &[[u8; 20]],
            source: InstanceSource,
        ) -> Result<(), String> {
            self.bulk_updates.write().await.push((info_hashes.to_vec(), source));
            Ok(())
        }

        async fn default_config(&self) -> Option<rustatio_core::faker::FakerConfig> {
            None
        }

        fn next_instance_id(&self) -> String {
            "1".to_string()
        }
    }

    fn watch_instance(id: &str, state: &str) -> InstanceState {
        InstanceState {
            id: id.to_string(),
            info_hash: [1; 20],
            source: InstanceSource::WatchFolder,
            state: state.to_string(),
            name: "watch".to_string(),
        }
    }

    async fn init(engine: &MockEngine, auto_start: bool) {
        let engine = Arc::new(engine.clone());
        let hashes = Arc::new(RwLock::new(HashSet::new()));
        init_instances(&engine, &hashes, auto_start).await;
    }

    #[tokio::test]
    async fn init_skips_pending_deletion() {
        let engine = MockEngine::with_instances(vec![watch_instance("w1", "deleting")]);
        init(&engine, true).await;
        assert_eq!(engine.started_ids().await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn init_state_starts_stopped_watch_instances_when_auto_start_enabled() {
        let engine = MockEngine::with_instances(vec![watch_instance("w1", "stopped")]);
        init(&engine, true).await;

        let started = engine.started_ids().await;
        assert_eq!(started, vec!["w1".to_string()]);
    }

    #[tokio::test]
    async fn init_state_does_not_restart_running_watch_instances() {
        let engine = MockEngine::with_instances(vec![watch_instance("w1", "running")]);
        init(&engine, true).await;

        let started = engine.started_ids().await;
        assert_eq!(started, Vec::<String>::new());
    }

    #[tokio::test]
    async fn init_state_does_not_start_when_auto_start_is_disabled() {
        let engine = MockEngine::with_instances(vec![watch_instance("w1", "stopped")]);
        init(&engine, false).await;

        let started = engine.started_ids().await;
        assert_eq!(started, Vec::<String>::new());
    }

    fn torrent_bytes() -> Vec<u8> {
        let mut data =
            b"d8:announce28:http://tracker.test/announce4:infod6:lengthi123e4:name8:file.txt"
                .to_vec();
        data.extend_from_slice(b"12:piece lengthi16384e6:pieces20:");
        data.extend_from_slice(&[b'a'; 20]);
        data.extend_from_slice(b"ee");
        data
    }

    #[tokio::test]
    async fn scan_watch_dir_batches_duplicate_source_updates()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = TempDir::new()?;
        let data = torrent_bytes();
        let hash = TorrentSummary::from_bytes(&data)?.info_hash;

        std::fs::write(temp.path().join("one.torrent"), &data)?;
        std::fs::create_dir(temp.path().join("nested"))?;
        std::fs::write(temp.path().join("nested/two.torrent"), &data)?;

        let mut instance = watch_instance("w1", "stopped");
        instance.info_hash = hash;
        instance.source = InstanceSource::Manual;
        let engine = Arc::new(MockEngine::with_instances(vec![instance]));

        let hashes = Arc::new(RwLock::new(HashSet::from([hash])));
        let paths = Arc::new(RwLock::new(HashMap::new()));
        let auto_start = Arc::new(AtomicBool::new(false));

        let context = WatchContext {
            auto_start: Arc::clone(&auto_start),
            engine: Arc::clone(&engine),
            loaded_hashes: Arc::clone(&hashes),
            path_to_hash: Arc::clone(&paths),
            watch_dir: temp.path().to_path_buf(),
        };
        scan_watch_dir(&context, 2).await;

        let updates = engine.bulk_updates.read().await;
        assert_eq!(updates.len(), 1, "duplicates must produce one bulk update");
        assert_eq!(updates[0].0, vec![hash]);
        assert_eq!(updates[0].1, InstanceSource::WatchFolder);
        drop(updates);

        assert_eq!(paths.read().await.len(), 2, "both files must be mapped");
        Ok(())
    }

    #[tokio::test]
    async fn watch_context_batches_and_dedups_source_updates()
    -> Result<(), Box<dyn std::error::Error>> {
        let engine = Arc::new(MockEngine::default());
        let hashes = Arc::new(RwLock::new(HashSet::new()));
        let paths = Arc::new(RwLock::new(HashMap::new()));
        let auto_start = Arc::new(AtomicBool::new(false));
        let context = WatchContext {
            auto_start: Arc::clone(&auto_start),
            engine: Arc::clone(&engine),
            loaded_hashes: Arc::clone(&hashes),
            path_to_hash: Arc::clone(&paths),
            watch_dir: PathBuf::from("."),
        };

        let hash = [9u8; 20];
        context.update_watch_sources(&[hash, hash]).await;

        let updates = engine.bulk_updates.read().await;
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].0, vec![hash]);
        assert_eq!(updates[0].1, InstanceSource::WatchFolder);
        Ok(())
    }

    #[tokio::test]
    async fn recovery_preserves_stopped_watch_instances() -> Result<(), Box<dyn std::error::Error>>
    {
        let temp = TempDir::new()?;
        let engine = MockEngine::with_instances(vec![
            watch_instance("w1", "paused"),
            watch_instance("w2", "stopped"),
        ]);
        let config = EngineConfig {
            watch_dir: temp.path().to_path_buf(),
            auto_start: true,
            enabled: true,
            max_depth: 1,
        };
        let mut service = WatchService::new(config, Arc::new(engine.clone()));
        service.resume()?;
        service.stop().await;
        assert!(!service.loaded_hashes.read().await.is_empty());
        assert_eq!(engine.started_ids().await, Vec::<String>::new());
        Ok(())
    }

    struct DeleteFixture {
        temp: TempDir,
        engine: Arc<MockEngine>,
        service: WatchService<MockEngine>,
        hash: [u8; 20],
        file: PathBuf,
    }

    async fn delete_setup() -> Result<DeleteFixture, Box<dyn std::error::Error>> {
        let temp = TempDir::new()?;
        let data = torrent_bytes();
        let hash = TorrentSummary::from_bytes(&data)?.info_hash;
        let file = temp.path().join("sample.torrent");
        std::fs::write(&file, &data)?;
        let mut instance = watch_instance("w1", "stopped");
        instance.info_hash = hash;
        let engine = Arc::new(MockEngine::with_instances(vec![instance]));
        let config = EngineConfig {
            watch_dir: temp.path().to_path_buf(),
            auto_start: false,
            enabled: true,
            max_depth: 1,
        };
        let service = WatchService::new(config, Arc::clone(&engine));
        service.loaded_hashes.write().await.insert(hash);
        service.path_to_hash.write().await.insert(PathBuf::from("sample.torrent"), hash);
        Ok(DeleteFixture { temp, engine, service, hash, file })
    }

    #[tokio::test]
    async fn delete_file_by_info_hash_removes_only_tracked_files()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = delete_setup().await?;
        let replacement = fixture.temp.path().join("replacement.torrent");
        let mut bytes = torrent_bytes();
        let index = bytes.len() - 3;
        bytes[index] = b'b';
        assert_ne!(TorrentSummary::from_bytes(&bytes)?.info_hash, fixture.hash);
        std::fs::write(&replacement, &bytes)?;
        fixture
            .service
            .path_to_hash
            .write()
            .await
            .insert("replacement.torrent".into(), fixture.hash);
        assert!(fixture.service.delete_file_by_info_hash(&fixture.hash).await?);
        assert_eq!(std::fs::read(replacement)?, bytes);
        assert!(!fixture.file.exists());
        assert!(fixture.service.path_to_hash.read().await.is_empty());
        assert!(fixture.service.loaded_hashes.read().await.is_empty());
        assert!(fixture.engine.deleted.read().await.is_empty());
        assert_eq!(fixture.engine.instances.read().await[0].source, InstanceSource::WatchFolder);
        Ok(())
    }

    #[tokio::test]
    async fn delete_file_by_info_hash_ignores_untracked_hash()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = delete_setup().await?;
        let other = [42u8; 20];
        assert!(!fixture.service.delete_file_by_info_hash(&other).await?);
        assert!(fixture.file.exists());
        assert_eq!(fixture.service.path_to_hash.read().await.len(), 1);
        assert!(fixture.service.loaded_hashes.read().await.contains(&fixture.hash));
        assert!(fixture.engine.deleted.read().await.is_empty());
        assert_eq!(fixture.engine.instances.read().await[0].source, InstanceSource::WatchFolder);
        Ok(())
    }

    #[tokio::test]
    async fn delete_file_by_info_hash_retries_partial_failure()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = delete_setup().await?;
        let data = std::fs::read(&fixture.file)?;
        let nested = fixture.temp.path().join("dir.torrent");
        std::fs::create_dir(&nested)?;
        std::fs::write(nested.join("child"), data)?;
        fixture
            .service
            .path_to_hash
            .write()
            .await
            .insert(PathBuf::from("dir.torrent"), fixture.hash);

        let result = fixture.service.delete_file_by_info_hash(&fixture.hash).await;
        assert!(
            matches!(result, Err(message) if message.contains("Failed to delete torrent file"))
        );
        assert!(!fixture.file.exists());
        let paths = fixture.service.path_to_hash.read().await.clone();
        assert!(paths.contains_key(Path::new("dir.torrent")));
        assert!(!paths.contains_key(Path::new("sample.torrent")));
        assert!(fixture.service.loaded_hashes.read().await.contains(&fixture.hash));

        std::fs::remove_dir_all(&nested)?;
        assert!(fixture.service.delete_file_by_info_hash(&fixture.hash).await?);
        assert!(fixture.service.path_to_hash.read().await.is_empty());
        assert!(fixture.service.loaded_hashes.read().await.is_empty());
        assert!(fixture.engine.deleted.read().await.is_empty());
        Ok(())
    }

    fn service_with_file(
        engine: MockEngine,
    ) -> std::io::Result<(TempDir, PathBuf, WatchService<MockEngine>)> {
        let temp = TempDir::new()?;
        let file = temp.path().join("sample.torrent");
        std::fs::write(&file, torrent_bytes())?;
        let config = EngineConfig {
            watch_dir: temp.path().to_path_buf(),
            auto_start: false,
            enabled: true,
            max_depth: 1,
        };
        let service = WatchService::new(config, Arc::new(engine));
        service.indexed.store(true, Ordering::Release);
        Ok((temp, file, service))
    }

    #[tokio::test]
    async fn file_can_be_deleted_as_soon_as_its_instance_exists()
    -> Result<(), Box<dyn std::error::Error>> {
        let created = Arc::new(tokio::sync::Barrier::new(2));
        let engine = MockEngine { created: Some(Arc::clone(&created)), ..MockEngine::default() };
        let (_temp, file, service) = service_with_file(engine)?;
        let hash = TorrentSummary::from_bytes(&torrent_bytes())?.info_hash;

        let (loaded, deleted) = tokio::join!(service.reload_file("sample.torrent"), async {
            created.wait().await;
            let deleted = delete_tracked_file(Some(&service), &hash).await;
            created.wait().await;
            deleted
        });
        loaded?;
        deleted?;

        assert!(!file.exists(), "the file must be deleted with its instance");
        assert!(service.path_to_hash.read().await.is_empty());
        assert!(service.loaded_hashes.read().await.is_empty(), "the torrent can be added again");
        Ok(())
    }

    #[tokio::test]
    async fn reloading_an_unreadable_file_keeps_the_instance()
    -> Result<(), Box<dyn std::error::Error>> {
        let engine = MockEngine::default();
        let (_temp, file, service) = service_with_file(engine.clone())?;
        service.reload_file("sample.torrent").await?;

        std::fs::write(&file, "broken")?;
        assert!(service.reload_file("sample.torrent").await.is_err());
        assert!(engine.deleted.read().await.is_empty());
        assert_eq!(service.path_to_hash.read().await.len(), 1);
        assert_eq!(service.loaded_hashes.read().await.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn only_the_same_torrent_is_replaced() -> Result<(), Box<dyn std::error::Error>> {
        let engine = MockEngine::default();
        let (_temp, file, service) = service_with_file(engine.clone())?;
        let hash = TorrentSummary::from_bytes(&torrent_bytes())?.info_hash;
        service.reload_file("sample.torrent").await?;
        assert!(engine.replaced.read().await.is_empty(), "nothing was loaded yet");

        service.reload_file("sample.torrent").await?;
        assert_eq!(service.reload_all().await?, 1);
        assert_eq!(*engine.replaced.read().await, [hash, hash]);
        assert!(engine.deleted.read().await.is_empty());

        // Another torrent under the same name is a new instance
        let mut bytes = torrent_bytes();
        let index = bytes.len() - 3;
        bytes[index] = b'b';
        let other = TorrentSummary::from_bytes(&bytes)?.info_hash;
        std::fs::write(&file, bytes)?;
        service.reload_file("sample.torrent").await?;
        assert_eq!(*engine.deleted.read().await, [hash]);
        assert_eq!(engine.replaced.read().await.len(), 2);
        assert_eq!(*service.loaded_hashes.read().await, HashSet::from([other]));
        Ok(())
    }

    #[tokio::test]
    async fn failed_replacement_keeps_the_torrent_tracked() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut fixture = delete_setup().await?;
        let engine = MockEngine { fail_create: true, ..MockEngine::default() };
        fixture.service.engine = Arc::new(engine.clone());

        assert!(fixture.service.reload_file("sample.torrent").await.is_err());
        assert!(engine.deleted.read().await.is_empty());
        assert!(fixture.service.loaded_hashes.read().await.contains(&fixture.hash));
        assert_eq!(fixture.service.path_to_hash.read().await.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn failed_creation_leaves_nothing_tracked() -> Result<(), Box<dyn std::error::Error>> {
        let engine = MockEngine { fail_create: true, ..MockEngine::default() };
        let (_temp, file, service) = service_with_file(engine)?;

        assert!(service.reload_file("sample.torrent").await.is_err());
        assert!(file.exists());
        assert!(service.path_to_hash.read().await.is_empty());
        assert!(service.loaded_hashes.read().await.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn start_returns_before_initial_scan_finishes() -> Result<(), Box<dyn std::error::Error>>
    {
        let temp = TempDir::new()?;
        let gate = Arc::new(tokio::sync::Notify::new());
        let engine = MockEngine { gate: Some(Arc::clone(&gate)), ..MockEngine::default() };
        let config = EngineConfig {
            watch_dir: temp.path().to_path_buf(),
            auto_start: false,
            enabled: true,
            max_depth: 1,
        };
        let mut service = WatchService::new(config, Arc::new(engine));

        let started =
            tokio::time::timeout(std::time::Duration::from_secs(2), async { service.start() })
                .await;
        assert!(matches!(started, Ok(Ok(()))), "start must not wait for the initial scan");
        assert!(
            matches!(delete_tracked_file(Some(&service), &[1; 20]).await, Err(message) if message.contains("index unavailable"))
        );

        gate.notify_one();
        service.stop().await;
        Ok(())
    }
}
