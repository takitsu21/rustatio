use crate::faker::{FakerState, RatioFakerHandle};
use crate::protocol::peer::PeerHandshake;
use crate::{log_debug, log_info, log_warn};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const KEEP_OPEN_DELAY: Duration = Duration::from_secs(2);
const BIND_RETRY_DELAY: Duration = Duration::from_millis(500);
const MAX_BIND_RETRY_DELAY: Duration = Duration::from_secs(30);

fn next_bind_retry_delay(delay: Duration) -> Duration {
    delay.saturating_mul(2).min(MAX_BIND_RETRY_DELAY)
}

/// Pick the port to listen on from the ones used by active instances.
///
/// `forwarded` is the VPN port when an active instance follows it. Only one
/// port can be bound, so several different ports are an error.
pub fn desired_peer_port(
    forwarded: Option<u16>,
    manual: &BTreeSet<u16>,
) -> Result<Option<u16>, String> {
    let ports: Vec<u16> = forwarded.into_iter().chain(manual.iter().copied()).collect();
    match ports.as_slice() {
        [] => Ok(None),
        [port] => Ok(Some(*port)),
        _ => Err(format!(
            "multiple active peer ports configured: {}",
            ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
        )),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PeerListenerStatus {
    pub enabled: bool,
    pub desired_port: Option<u16>,
    pub bound_port: Option<u16>,
    pub active_torrents: usize,
    pub last_error: Option<String>,
}

#[async_trait]
pub trait PeerLookup: Send + Sync {
    async fn snapshot(&self) -> PeerCatalog;
}

pub type PeerCatalog = HashMap<[u8; 20], Result<Arc<RatioFakerHandle>, String>>;

pub struct PeerListenerService {
    desired_port_tx: watch::Sender<Option<u16>>,
    status_tx: watch::Sender<PeerListenerStatus>,
    shutdown_tx: Option<mpsc::Sender<()>>,
    task_handle: Option<tokio::task::JoinHandle<()>>,
}

impl PeerListenerService {
    pub fn new() -> Self {
        let (desired_port_tx, _) = watch::channel(None);
        let (status_tx, _) = watch::channel(PeerListenerStatus::default());
        Self { desired_port_tx, status_tx, shutdown_tx: None, task_handle: None }
    }

    pub fn subscribe(&self) -> watch::Receiver<PeerListenerStatus> {
        self.status_tx.subscribe()
    }

    pub fn start(&mut self, lookup: Arc<dyn PeerLookup>) {
        if self.task_handle.is_some() {
            return;
        }

        let (shutdown_tx, shutdown_rx) = mpsc::channel(1);
        let desired_port_rx = self.desired_port_tx.subscribe();
        let status_tx = self.status_tx.clone();
        let task = tokio::spawn(async move {
            run_listener_loop(desired_port_rx, status_tx, lookup, shutdown_rx).await;
        });

        self.shutdown_tx = Some(shutdown_tx);
        self.task_handle = Some(task);
    }

    pub fn set_desired_port(&self, port: Option<u16>) {
        // Same-port notifications also refresh the active torrent catalog.
        self.desired_port_tx.send_replace(port);
    }

    pub async fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(()).await;
        }
        if let Some(handle) = self.task_handle.take() {
            crate::worker::finish(handle, Duration::from_secs(5)).await;
        }
    }
}

impl Default for PeerListenerService {
    fn default() -> Self {
        Self::new()
    }
}

const fn listener_status(
    desired: Option<u16>,
    bound: Option<u16>,
    active: usize,
    error: Option<String>,
) -> PeerListenerStatus {
    PeerListenerStatus {
        enabled: desired.is_some(),
        desired_port: desired,
        bound_port: bound,
        active_torrents: active,
        last_error: error,
    }
}

fn publish_status(tx: &watch::Sender<PeerListenerStatus>, status: PeerListenerStatus) {
    let _ = tx.send(status);
}

async fn run_listener_loop(
    mut desired_port_rx: watch::Receiver<Option<u16>>,
    status_tx: watch::Sender<PeerListenerStatus>,
    lookup: Arc<dyn PeerLookup>,
    mut shutdown_rx: mpsc::Receiver<()>,
) {
    let mut bound_port: Option<u16> = None;
    let mut listener: Option<TcpListener> = None;
    let mut retry_delay = BIND_RETRY_DELAY;
    let mut retry_attempt: u32 = 0;
    let mut failed_port: Option<u16> = None;

    loop {
        let desired = *desired_port_rx.borrow();
        let catalog = lookup.snapshot().await;
        let active_torrents = catalog.len();

        if desired == bound_port {
            let current = status_tx.borrow().clone();
            if current.active_torrents != active_torrents || current.desired_port != desired {
                publish_status(
                    &status_tx,
                    listener_status(desired, bound_port, active_torrents, current.last_error),
                );
            }
        } else {
            listener = None;
            bound_port = None;
            if failed_port != desired {
                retry_delay = BIND_RETRY_DELAY;
                retry_attempt = 0;
                failed_port = None;
            }

            if let Some(port) = desired {
                match TcpListener::bind(("0.0.0.0", port)).await {
                    Ok(sock) => {
                        bound_port = Some(port);
                        listener = Some(sock);
                        retry_delay = BIND_RETRY_DELAY;
                        retry_attempt = 0;
                        failed_port = None;
                        log_info!("Peer listener bound on port {}", port);
                        publish_status(
                            &status_tx,
                            listener_status(desired, bound_port, active_torrents, None),
                        );
                    }
                    Err(err) => {
                        if crate::retry::should_log_retry_failure(retry_attempt) {
                            log_warn!("Failed to bind peer listener on port {}: {}", port, err);
                        }
                        retry_attempt = retry_attempt.saturating_add(1);
                        failed_port = Some(port);
                        publish_status(
                            &status_tx,
                            listener_status(desired, None, active_torrents, Some(err.to_string())),
                        );
                    }
                }
            } else {
                publish_status(&status_tx, listener_status(None, None, active_torrents, None));
            }
        }

        match listener.as_mut() {
            Some(sock) => {
                tokio::select! {
                    _ = shutdown_rx.recv() => break,
                    changed = desired_port_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                    accepted = sock.accept() => {
                        match accepted {
                            Ok((stream, addr)) => {
                                let task_catalog = catalog.clone();
                                tokio::spawn(async move {
                                    if let Err(err) = handle_peer(stream, task_catalog).await {
                                        log_debug!("Peer connection from {} closed: {}", addr, err);
                                    }
                                });
                            }
                            Err(err) => {
                                log_warn!("Peer listener accept failed: {}", err);
                                let mut current = status_tx.borrow().clone();
                                current.last_error = Some(err.to_string());
                                publish_status(&status_tx, current);
                                tokio::time::sleep(Duration::from_millis(250)).await;
                            }
                        }
                    }
                }
            }
            None => {
                tokio::select! {
                    _ = shutdown_rx.recv() => break,
                    changed = desired_port_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                    () = tokio::time::sleep(retry_delay), if desired.is_some() => {
                        retry_delay = next_bind_retry_delay(retry_delay);
                    }
                }
            }
        }
    }
}

async fn handle_peer(mut stream: TcpStream, catalog: PeerCatalog) -> Result<(), String> {
    let mut buf = [0u8; 68];
    tokio::time::timeout(HANDSHAKE_TIMEOUT, stream.read_exact(&mut buf))
        .await
        .map_err(|_| "handshake read timed out".to_string())?
        .map_err(|e| e.to_string())?;

    let hs = PeerHandshake::from_bytes(&buf).map_err(|e| e.to_string())?;
    let Some(faker) = catalog.get(&hs.info_hash) else {
        return Err("unknown info_hash".to_string());
    };

    let faker = faker.as_ref().map_err(Clone::clone)?;

    if !faker.is_peer_connectable().await {
        return Err("instance not connectable".to_string());
    }

    let peer_id = faker.peer_id_bytes().await.map_err(|e| e.to_string())?;
    let reply = PeerHandshake::new([0u8; 8], hs.info_hash, peer_id).to_bytes();
    stream.write_all(&reply).await.map_err(|e| e.to_string())?;
    stream.flush().await.map_err(|e| e.to_string())?;
    tokio::time::sleep(KEEP_OPEN_DELAY).await;
    let _ = stream.shutdown().await;
    Ok(())
}

pub const fn handle_is_connectable(state: FakerState) -> bool {
    matches!(state, FakerState::Running | FakerState::Paused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::faker::{FakerConfig, RatioFaker};
    use crate::protocol::peer::peer_id_to_array;
    use crate::torrent::{TorrentFile, TorrentInfo};

    struct StaticLookup {
        catalog: PeerCatalog,
    }

    #[test]
    fn desired_peer_port_accepts_a_single_port_only() {
        let manual = BTreeSet::from([50000]);
        assert_eq!(desired_peer_port(None, &BTreeSet::new()), Ok(None));
        assert_eq!(desired_peer_port(None, &manual), Ok(Some(50000)));
        assert_eq!(desired_peer_port(Some(53226), &BTreeSet::new()), Ok(Some(53226)));
        assert_eq!(
            desired_peer_port(Some(53226), &manual),
            Err("multiple active peer ports configured: 53226, 50000".to_string())
        );
        assert_eq!(
            desired_peer_port(None, &BTreeSet::from([50001, 50000])),
            Err("multiple active peer ports configured: 50000, 50001".to_string())
        );
    }

    #[async_trait]
    impl PeerLookup for StaticLookup {
        async fn snapshot(&self) -> PeerCatalog {
            self.catalog.clone()
        }
    }

    fn torrent() -> Arc<TorrentInfo> {
        Arc::new(TorrentInfo {
            info_hash: [7u8; 20],
            announce: "https://tracker.test/announce".to_string(),
            announce_list: None,
            name: "sample".to_string(),
            total_size: 1024,
            piece_length: 1024,
            num_pieces: 1,
            creation_date: None,
            comment: None,
            created_by: None,
            is_single_file: true,
            file_count: 1,
            files: vec![TorrentFile { path: vec!["sample.bin".to_string()], length: 1024 }],
        })
    }

    fn faker_handle() -> Arc<RatioFakerHandle> {
        let faker = RatioFaker::new(torrent(), FakerConfig::default(), None);
        assert!(faker.is_ok());
        Arc::new(RatioFakerHandle::new(1, faker.unwrap_or_else(|_| unreachable!())))
    }

    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0));
        assert!(listener.is_ok());
        let listener = listener.unwrap_or_else(|_| unreachable!());
        let addr = listener.local_addr();
        assert!(addr.is_ok());
        addr.unwrap_or_else(|_| unreachable!()).port()
    }

    async fn wait_for_status(
        rx: &mut watch::Receiver<PeerListenerStatus>,
        predicate: impl Fn(&PeerListenerStatus) -> bool,
    ) -> PeerListenerStatus {
        let wait = async {
            loop {
                if rx.changed().await.is_err() {
                    return rx.borrow().clone();
                }
                let status = rx.borrow().clone();
                if predicate(&status) {
                    return status;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(3), wait)
            .await
            .unwrap_or_else(|_| rx.borrow().clone())
    }

    #[tokio::test]
    async fn connectable_state_allows_running_and_paused() {
        assert!(handle_is_connectable(FakerState::Running));
        assert!(handle_is_connectable(FakerState::Paused));
        assert!(!handle_is_connectable(FakerState::Stopped));
    }

    #[test]
    fn same_port_notifies_catalog_refresh() {
        let svc = PeerListenerService::new();
        let mut rx = svc.desired_port_tx.subscribe();
        svc.set_desired_port(Some(6881));
        rx.borrow_and_update();
        svc.set_desired_port(Some(6881));
        assert!(matches!(rx.has_changed(), Ok(true)));
    }

    #[test]
    fn listener_status_derives_enabled_from_desired_port() {
        let enabled = listener_status(Some(6881), Some(6881), 2, None);
        assert!(enabled.enabled);
        assert_eq!(enabled.desired_port, Some(6881));
        assert_eq!(enabled.bound_port, Some(6881));
        assert_eq!(enabled.active_torrents, 2);

        let disabled = listener_status(None, None, 0, None);
        assert!(!disabled.enabled);
    }

    #[tokio::test]
    async fn listener_binds_and_reports_status() {
        let mut svc = PeerListenerService::new();
        let lookup = Arc::new(StaticLookup { catalog: HashMap::new() });
        svc.start(lookup);
        let mut status_rx = svc.subscribe();
        let port = free_port();
        svc.set_desired_port(Some(port));
        let status =
            wait_for_status(&mut status_rx, |status| status.bound_port == Some(port)).await;
        assert!(status.enabled);
        assert_eq!(status.desired_port, Some(port));
        assert_eq!(status.bound_port, Some(port));
        svc.shutdown().await;
    }

    #[tokio::test]
    async fn listener_handles_unknown_info_hash() {
        let mut catalog = HashMap::new();
        catalog.insert([9u8; 20], Ok(faker_handle()));
        let lookup = Arc::new(StaticLookup { catalog });
        let mut svc = PeerListenerService::new();
        svc.start(lookup);
        let port = free_port();
        svc.set_desired_port(Some(port));
        tokio::time::sleep(Duration::from_millis(300)).await;

        let stream = TcpStream::connect(("127.0.0.1", port)).await;
        assert!(stream.is_ok());
        let mut stream = stream.unwrap_or_else(|_| unreachable!());
        let hs = PeerHandshake::new([0u8; 8], [1u8; 20], *b"-UT0001-123456789012").to_bytes();
        let sent = stream.write_all(&hs).await;
        assert!(sent.is_ok());

        let mut buf = [0u8; 68];
        let read = tokio::time::timeout(Duration::from_secs(1), stream.read(&mut buf)).await;
        assert!(read.is_ok());
        assert_eq!(read.unwrap_or_else(|_| unreachable!()).unwrap_or(1), 0);

        svc.shutdown().await;
    }

    #[tokio::test]
    async fn listener_rebinds_when_desired_port_changes() {
        let mut svc = PeerListenerService::new();
        let lookup = Arc::new(StaticLookup { catalog: HashMap::new() });
        svc.start(lookup);
        let mut status_rx = svc.subscribe();
        let port_a = free_port();
        let port_b = free_port();

        svc.set_desired_port(Some(port_a));
        let first =
            wait_for_status(&mut status_rx, |status| status.bound_port == Some(port_a)).await;
        assert_eq!(first.bound_port, Some(port_a));

        svc.set_desired_port(Some(port_b));
        let second =
            wait_for_status(&mut status_rx, |status| status.bound_port == Some(port_b)).await;
        assert_eq!(second.bound_port, Some(port_b));

        svc.shutdown().await;
    }

    #[tokio::test]
    async fn peer_id_bytes_uses_string_accessor() {
        let arr = peer_id_to_array("-UT0001-123456789012");
        assert!(arr.is_ok());
        assert_eq!(arr.unwrap_or_else(|_| unreachable!()).len(), 20);
    }

    #[test]
    fn bind_retry_delay_doubles_and_caps() {
        assert_eq!(next_bind_retry_delay(BIND_RETRY_DELAY), Duration::from_secs(1));
        assert_eq!(next_bind_retry_delay(MAX_BIND_RETRY_DELAY), MAX_BIND_RETRY_DELAY);
    }

    #[tokio::test]
    async fn listener_retries_bind_after_port_becomes_available() {
        let hold = std::net::TcpListener::bind(("127.0.0.1", 0));
        assert!(hold.is_ok());
        let hold = hold.unwrap_or_else(|_| unreachable!());
        let port = hold.local_addr().unwrap_or_else(|_| unreachable!()).port();

        let mut svc = PeerListenerService::new();
        let lookup = Arc::new(StaticLookup { catalog: HashMap::new() });
        svc.start(lookup);
        let mut status_rx = svc.subscribe();

        svc.set_desired_port(Some(port));
        let failed = wait_for_status(&mut status_rx, |status| {
            status.bound_port.is_none() && status.last_error.is_some()
        })
        .await;
        assert_eq!(failed.desired_port, Some(port));
        assert_eq!(failed.bound_port, None);
        assert!(failed.last_error.is_some());

        drop(hold);

        let recovered =
            wait_for_status(&mut status_rx, |status| status.bound_port == Some(port)).await;
        assert_eq!(recovered.bound_port, Some(port));
        assert_eq!(recovered.last_error, None);

        svc.shutdown().await;
    }

    #[tokio::test]
    async fn duplicate_info_hash_is_reported_as_conflict() {
        let mut catalog = HashMap::new();
        catalog.insert([7u8; 20], Err("duplicate active instances for info_hash".to_string()));
        let mut svc = PeerListenerService::new();
        let lookup = Arc::new(StaticLookup { catalog });
        svc.start(lookup);
        let port = free_port();
        svc.set_desired_port(Some(port));
        tokio::time::sleep(Duration::from_millis(300)).await;

        let stream = TcpStream::connect(("127.0.0.1", port)).await;
        assert!(stream.is_ok());
        let mut stream = stream.unwrap_or_else(|_| unreachable!());
        let hs = PeerHandshake::new([0u8; 8], [7u8; 20], *b"-UT0001-123456789012").to_bytes();
        let sent = stream.write_all(&hs).await;
        assert!(sent.is_ok());

        let mut buf = [0u8; 68];
        let read = tokio::time::timeout(Duration::from_secs(1), stream.read(&mut buf)).await;
        assert!(read.is_ok());
        assert_eq!(read.unwrap_or_else(|_| unreachable!()).unwrap_or(1), 0);

        svc.shutdown().await;
    }
}
