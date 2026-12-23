//! Port used by the peer listener, including the one forwarded by the VPN.

use super::error::ServiceError;
use super::state::AppState;
use crate::util::env::env_bool;
use rustatio_core::{FakerConfig, FakerState, PeerListenerService, PeerListenerStatus};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};

type PeerListenerHandle = Arc<Mutex<PeerListenerService>>;

pub struct PeerPort {
    /// Port forwarded by the VPN, or 0 when there is none.
    forwarded: AtomicU16,
    vpn_sync: bool,
    listener: RwLock<Option<PeerListenerHandle>>,
    status: RwLock<PeerListenerStatus>,
}

impl PeerPort {
    pub fn from_env() -> Self {
        Self {
            forwarded: AtomicU16::new(0),
            vpn_sync: env_bool("VPN_PORT_SYNC", false),
            listener: RwLock::new(None),
            status: RwLock::default(),
        }
    }
}

impl AppState {
    pub fn current_forwarded_port(&self) -> Option<u16> {
        match self.peer_port.forwarded.load(Ordering::Relaxed) {
            0 => None,
            port => Some(port),
        }
    }

    pub fn set_current_forwarded_port(&self, port: Option<u16>) {
        self.peer_port.forwarded.store(port.unwrap_or(0), Ordering::Relaxed);
    }

    pub fn vpn_port_sync_enabled(&self) -> bool {
        self.peer_port.vpn_sync
    }

    pub async fn peer_listener_status(&self) -> PeerListenerStatus {
        self.peer_port.status.read().await.clone()
    }

    pub async fn set_peer_listener_status(&self, status: PeerListenerStatus) {
        *self.peer_port.status.write().await = status;
    }

    pub async fn attach_peer_listener(&self, listener: PeerListenerHandle) {
        *self.peer_port.listener.write().await = Some(listener);
        self.refresh_peer_listener_port().await;
    }

    pub(super) async fn desired_peer_port_from_instances(&self) -> Result<Option<u16>, String> {
        let instances = self.instances.read().await;
        let mut manual_ports = BTreeSet::new();
        let mut has_synced_active = false;

        for instance in instances.values() {
            let state = instance.faker.stats_snapshot().state;
            if matches!(state, FakerState::Starting | FakerState::Running | FakerState::Paused) {
                if instance.config.vpn_port_sync {
                    has_synced_active = true;
                } else {
                    manual_ports.insert(instance.config.port);
                }
            }
        }

        if has_synced_active {
            if let Some(port) = self.current_forwarded_port() {
                if manual_ports.is_empty() {
                    return Ok(Some(port));
                }

                return Err(format!(
                    "multiple active peer ports configured: {}, {}",
                    port,
                    manual_ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
                ));
            }
        }

        match manual_ports.len() {
            0 => Ok(None),
            1 => Ok(manual_ports.iter().next().copied()),
            _ => Err(format!(
                "multiple active peer ports configured: {}",
                manual_ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
            )),
        }
    }

    pub async fn refresh_peer_listener_port(&self) {
        let listener = self.peer_port.listener.read().await.clone();
        let Some(listener) = listener else {
            return;
        };

        match self.desired_peer_port_from_instances().await {
            Ok(port) => {
                listener.lock().await.set_desired_port(port);
            }
            Err(err) => {
                tracing::warn!("Peer listener disabled: {err}");
                listener.lock().await.set_desired_port(None);
                let current = self.peer_listener_status().await;
                self.set_peer_listener_status(PeerListenerStatus {
                    enabled: true,
                    desired_port: None,
                    bound_port: None,
                    active_torrents: current.active_torrents,
                    last_error: Some(err),
                })
                .await;
            }
        }
    }

    pub(super) fn apply_forwarded_port_to_config(&self, config: &mut FakerConfig) {
        if config.vpn_port_sync {
            if let Some(port) = self.current_forwarded_port() {
                config.port = port;
            }
        }
    }

    pub async fn apply_vpn_forwarded_port(&self, port: u16) -> Result<usize, ServiceError> {
        self.set_current_forwarded_port(Some(port));

        let mut instances = self.instances.write().await;
        let mut updated = Vec::new();

        for (id, instance) in instances.iter_mut() {
            if !instance.config.vpn_port_sync || instance.config.port == port {
                continue;
            }

            let mut config = instance.config.clone();
            config.port = port;
            let config = self.prepare_config(config).await;

            let state = instance.faker.stats_snapshot().state;
            let is_running =
                matches!(state, FakerState::Starting | FakerState::Running | FakerState::Paused);

            if is_running {
                instance.faker.set_runtime_port(port).await;
                instance.config = config;
            } else {
                self.apply_instance_config(instance, config).await?;
            }

            updated.push(id.clone());
        }

        drop(instances);
        self.refresh_peer_listener_port().await;
        self.emit_config_updates(&updated).await;

        Ok(updated.len())
    }
}
