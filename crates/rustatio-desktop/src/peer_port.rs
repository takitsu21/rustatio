//! Port of the peer listener, following the instances that are running.

use crate::state::AppState;
use rustatio_core::peer_listener::{desired_peer_port, PeerListenerService, PeerListenerStatus};
use std::collections::BTreeSet;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};

type PeerListenerHandle = Arc<Mutex<PeerListenerService>>;

#[derive(Clone, Default)]
pub struct PeerPort {
    listener: Arc<RwLock<Option<PeerListenerHandle>>>,
    status: Arc<RwLock<PeerListenerStatus>>,
}

impl AppState {
    pub async fn attach_peer_listener(&self, listener: PeerListenerHandle) {
        *self.peer_port.listener.write().await = Some(listener);
        self.refresh_peer_listener_port().await;
    }

    pub async fn set_peer_listener_status(&self, status: PeerListenerStatus) {
        *self.peer_port.status.write().await = status;
    }

    pub async fn peer_listener_status(&self) -> PeerListenerStatus {
        self.peer_port.status.read().await.clone()
    }

    async fn desired_peer_port_from_instances(&self) -> Result<Option<u16>, String> {
        let fakers = self.fakers.read().await;
        let ports: BTreeSet<u16> = fakers
            .values()
            .filter(|instance| instance.faker.stats_snapshot().state.is_active())
            .map(|instance| instance.config.port)
            .collect();
        desired_peer_port(None, &ports)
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
                log::warn!("Peer listener disabled: {err}");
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
}
