import { isNetworkConfigured } from '$lib/core/network.js';

export function getVpnPortSyncEnabled(status) {
  return isNetworkConfigured(status) && (status?.vpn_port_sync_enabled ?? true);
}

export function getVpnPortSyncFlags({
  visible = false,
  enabled = true,
  configured = true,
  error = null,
  synced = false,
  isRunning = false,
} = {}) {
  const unavailable = error === 'unavailable';
  const blocked = !configured || !enabled || unavailable;
  const useSyncedPort = Boolean(visible && synced && configured && enabled);
  const disableToggle = Boolean(isRunning || (blocked && !synced));

  return {
    unavailable,
    blocked,
    useSyncedPort,
    disableToggle,
    portDisabled: useSyncedPort,
  };
}

export function shouldSyncPort({ visible, synced, enabled, port, forwarded }) {
  return Boolean(visible && synced && enabled && forwarded && port !== forwarded);
}

export function getVpnPortSyncUpdate(checked, forwarded) {
  if (checked && forwarded) {
    return { vpnPortSync: checked, port: forwarded };
  }
  return { vpnPortSync: checked };
}
