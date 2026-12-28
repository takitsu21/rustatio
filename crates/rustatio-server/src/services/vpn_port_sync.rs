use super::state::AppState;
use crate::services::gluetun::GluetunClient;
use crate::util::env::env_bool;
use std::time::Duration;
use tokio::sync::mpsc;

const DEFAULT_INTERVAL_SECS: u64 = 15;

pub struct VpnPortSync {
    shutdown_tx: Option<mpsc::Sender<()>>,
    task_handle: Option<tokio::task::JoinHandle<()>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VpnPortSyncConfig {
    pub enabled: bool,
    pub interval: Duration,
}

impl VpnPortSyncConfig {
    pub fn from_env() -> Self {
        let enabled = env_bool("VPN_PORT_SYNC", false);

        let interval = std::env::var("VPN_PORT_SYNC_INTERVAL_SECONDS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|secs| *secs > 0)
            .unwrap_or(DEFAULT_INTERVAL_SECS);

        Self { enabled, interval: Duration::from_secs(interval) }
    }
}

impl VpnPortSync {
    pub const fn new() -> Self {
        Self { shutdown_tx: None, task_handle: None }
    }

    pub fn start(&mut self, state: AppState, config: VpnPortSyncConfig) {
        if !config.enabled || self.task_handle.is_some() {
            return;
        }

        let (shutdown_tx, shutdown_rx) = mpsc::channel(1);
        let handle = tokio::spawn(sync_loop(state, config, shutdown_rx));
        self.shutdown_tx = Some(shutdown_tx);
        self.task_handle = Some(handle);

        tracing::info!("VPN port sync started (interval={}s)", config.interval.as_secs());
    }

    pub async fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(()).await;
        }
        if let Some(handle) = self.task_handle.take() {
            rustatio_core::worker::finish(handle, Duration::from_secs(5)).await;
        }
        tracing::info!("VPN port sync stopped");
    }
}

async fn sync_loop(
    state: AppState,
    config: VpnPortSyncConfig,
    mut shutdown_rx: mpsc::Receiver<()>,
) {
    let client = match GluetunClient::from_env(Duration::from_secs(2)) {
        Ok(client) => client,
        Err(err) => {
            tracing::error!("VPN port sync failed to build HTTP client: {}", err);
            return;
        }
    };

    let mut ticker = tokio::time::interval(config.interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = shutdown_rx.recv() => break,
            _ = ticker.tick() => {
                if let Err(err) = sync_once(&state, &client).await {
                    tracing::debug!("VPN port sync skipped update: {}", err);
                }
            }
        }
    }
}

async fn sync_once(state: &AppState, client: &GluetunClient) -> Result<(), String> {
    let port = client
        .fetch_forwarded_port()
        .await?
        .ok_or_else(|| "Gluetun has no forwarded port available yet".to_string())?;
    if state.current_forwarded_port() == Some(port) {
        return Ok(());
    }

    let updated = state
        .apply_vpn_forwarded_port(port)
        .await
        .map_err(|e| format!("Failed to update synced port: {e}"))?;
    tracing::info!(
        "Detected new VPN forwarded port {} and updated {} synced instance(s)",
        port,
        updated
    );

    if updated > 0 {
        state.save_state().await.map_err(|e| format!("Failed to save synced port state: {e}"))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::env::test_env;

    #[test]
    fn config_defaults_to_disabled() {
        let prev_enabled = std::env::var("VPN_PORT_SYNC").ok();
        let prev_interval = std::env::var("VPN_PORT_SYNC_INTERVAL_SECONDS").ok();

        test_env::remove_var("VPN_PORT_SYNC");
        test_env::remove_var("VPN_PORT_SYNC_INTERVAL_SECONDS");

        let config = VpnPortSyncConfig::from_env();
        assert!(!config.enabled);
        assert_eq!(config.interval, Duration::from_secs(DEFAULT_INTERVAL_SECS));

        match prev_enabled {
            Some(value) => test_env::set_var("VPN_PORT_SYNC", value),
            None => test_env::remove_var("VPN_PORT_SYNC"),
        }
        match prev_interval {
            Some(value) => test_env::set_var("VPN_PORT_SYNC_INTERVAL_SECONDS", value),
            None => test_env::remove_var("VPN_PORT_SYNC_INTERVAL_SECONDS"),
        }
    }
}
