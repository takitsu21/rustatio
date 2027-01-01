import assert from 'node:assert/strict';
import test from 'node:test';

import {
  formatRetrySeconds,
  getGridIssue,
  getIdlingReasonText,
  getIdlingStatus,
  getInstanceState,
  getRuntimeStatus,
  getStatusFromStats,
  getTrackerIssue,
  isRetryableTrackerError,
} from './status.js';
import { getGridLivePeers, getGridLiveRate, isGridLiveState } from '../grid/gridMetrics.js';

test('grid badges show actionable messages only, with errors ahead of tracker warnings', () => {
  const error = { statusType: 'error', statusMessage: 'Authentication failed' };
  const warning = { statusType: 'warning', statusMessage: 'File missing' };
  const summary = { trackerError: 'Tracker unavailable', trackerRetryAtMs: 1 };
  assert.deepEqual(getGridIssue(summary, error), { ...error, label: error.statusMessage });
  assert.deepEqual(getGridIssue({}, warning), { ...warning, label: warning.statusMessage });
  assert.deepEqual(getGridIssue(summary), {
    statusType: 'warning',
    label: 'Tracker unavailable',
    statusMessage: 'Tracker unavailable, retrying now',
  });
  assert.equal(getGridIssue({}, { stats: summary, ...getTrackerIssue(summary) }), null);
  assert.equal(getGridIssue({}, { ...warning, trackerMessage: warning.statusMessage }), null);
  assert.equal(getGridIssue({}, { statusType: 'running', statusMessage: 'Running' }), null);
  assert.equal(getGridIssue({ statusType: 'error' }), null);
});

test('getIdlingReasonText handles snake_case and camelCase reasons', () => {
  assert.equal(getIdlingReasonText('no_leechers'), 'No leechers available');
  assert.equal(getIdlingReasonText('noLeechers'), 'No leechers available');
  assert.equal(getIdlingReasonText('no_seeders'), 'No seeders available');
  assert.equal(getIdlingReasonText('stop_condition_met'), 'Stop condition met');
  assert.equal(getIdlingReasonText('workflow_cycle'), 'Paused by workflow cycle');
});

test('getIdlingStatus avoids misleading fallback message', () => {
  assert.equal(getIdlingStatus(undefined).statusMessage, 'Idling');
  assert.equal(getIdlingStatus('unknown_reason').statusMessage, 'Idling');
});

test('getStatusFromStats uses idling reason when available', () => {
  assert.deepEqual(getStatusFromStats({ is_idling: true, idling_reason: 'noLeechers' }), {
    statusMessage: 'Idling - No leechers available',
    statusType: 'idling',
    statusIcon: 'moon',
  });
});

test('getTrackerIssue supports tracker errors from stats and summaries', () => {
  assert.deepEqual(getTrackerIssue({ tracker_error: 'Tracker unavailable' }), {
    statusMessage: 'Tracker unavailable',
    statusType: 'warning',
    statusIcon: null,
  });

  assert.deepEqual(getTrackerIssue({ trackerError: 'Torrent not found on tracker' }), {
    statusMessage: 'Torrent not found on tracker',
    statusType: 'warning',
    statusIcon: null,
  });
});

test('getTrackerIssue formats visible retry countdown for temporary tracker failures', () => {
  const retryAtMs = Date.now() + 12_000;

  assert.deepEqual(
    getTrackerIssue({ tracker_error: 'Tracker unavailable', tracker_retry_at_ms: retryAtMs }),
    {
      statusMessage: 'Tracker unavailable, retrying in 12s',
      statusType: 'warning',
      statusIcon: null,
    }
  );
});

test('getTrackerIssue names the proxy and counts down its retry', () => {
  const issue = getTrackerIssue({
    tracker_error: 'Proxy login refused',
    tracker_retry_at_ms: Date.now() + 12_000,
  });
  assert.equal(issue.statusMessage, 'Proxy login refused, retrying in 12s');
  assert.equal(isRetryableTrackerError('Proxy or tracker timed out'), true);
});

test('formatRetrySeconds rounds up remaining retry countdown', () => {
  assert.equal(formatRetrySeconds(1_500, 0), 2);
  assert.equal(formatRetrySeconds(1_000, 0), 1);
  assert.equal(formatRetrySeconds(0, 0), 0);
});

test('isNetworkConfigured defaults to true when status is absent', () => {
  const isNetworkConfigured = status => status?.configured !== false;
  assert.equal(isNetworkConfigured(null), true);
  assert.equal(isNetworkConfigured(undefined), true);
});

test('isNetworkConfigured returns false when backend reports no VPN configured', () => {
  const isNetworkConfigured = status => status?.configured !== false;
  assert.equal(isNetworkConfigured({ configured: false }), false);
});

test('shouldShowNetworkStatus hides unconfigured VPN state', () => {
  const shouldShowNetworkStatus = status => status?.configured !== false;
  assert.equal(shouldShowNetworkStatus({ configured: false }), false);
  assert.equal(shouldShowNetworkStatus({ configured: true }), true);
});

test('getVpnPortSyncEnabled requires both configuration and server enablement', () => {
  const getVpnPortSyncEnabled = status =>
    status?.configured !== false && (status?.vpn_port_sync_enabled ?? true);
  assert.equal(getVpnPortSyncEnabled({ configured: false, vpn_port_sync_enabled: true }), false);
  assert.equal(getVpnPortSyncEnabled({ configured: true, vpn_port_sync_enabled: false }), false);
  assert.equal(getVpnPortSyncEnabled({ configured: true, vpn_port_sync_enabled: true }), true);
});

test('grid live metrics exclude paused and stopped states', () => {
  assert.equal(isGridLiveState('running'), true);
  assert.equal(isGridLiveState('idle'), true);
  assert.equal(isGridLiveState('paused'), false);
  assert.equal(isGridLiveState('stopped'), false);
  assert.equal(getGridLiveRate('paused', 42.5), 0);
  assert.equal(getGridLiveRate('stopped', 42.5), 0);
  assert.equal(getGridLiveRate('running', 42.5), 42.5);
  assert.deepEqual(getGridLivePeers('paused', 10, 20), { seeders: null, leechers: null });
  assert.deepEqual(getGridLivePeers('stopped', 10, 20), { seeders: null, leechers: null });
  assert.deepEqual(getGridLivePeers('idle', 10, 20), { seeders: 10, leechers: 20 });
});

test('getRuntimeStatus follows tracker, paused, idle, running, ready priority', () => {
  const tracker = getTrackerIssue({ tracker_error: 'Tracker unavailable' });
  assert.deepEqual(getRuntimeStatus({ trackerIssue: tracker, isPaused: true, isRunning: true }), {
    statusMessage: tracker.statusMessage,
    statusType: tracker.statusType,
    statusIcon: tracker.statusIcon,
  });
  assert.equal(getRuntimeStatus({ isPaused: true, isRunning: true }).statusMessage, 'Paused');
  assert.equal(
    getRuntimeStatus({ idleStatus: getIdlingStatus('no_leechers') }).statusMessage,
    'Idling - No leechers available'
  );
  assert.equal(
    getRuntimeStatus({ isRunning: true, runningMessage: 'Running now' }).statusMessage,
    'Running now'
  );
  assert.equal(getRuntimeStatus({ includeReady: false }), null);
  assert.deepEqual(getRuntimeStatus({ readyMessage: 'Ready' }), {
    statusMessage: 'Ready',
    statusType: 'idle',
    statusIcon: null,
  });
});

test('getInstanceState maps instance flags to canonical states', () => {
  assert.equal(getInstanceState(null), 'stopped');
  assert.equal(getInstanceState({}), 'stopped');
  assert.equal(getInstanceState({ isRunning: false }), 'stopped');
  assert.equal(getInstanceState({ isRunning: true, isPaused: true }), 'paused');
  assert.equal(getInstanceState({ isRunning: true, stats: { is_idling: true } }), 'idle');
  assert.equal(getInstanceState({ isRunning: true, stats: {} }), 'running');
});
