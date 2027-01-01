export function getIdlingReasonText(reason) {
  if (reason === 'stop_condition_met' || reason === 'stopConditionMet') {
    return 'Stop condition met';
  }

  if (reason === 'no_leechers' || reason === 'noLeechers') {
    return 'No leechers available';
  }

  if (reason === 'no_seeders' || reason === 'noSeeders') {
    return 'No seeders available';
  }

  if (reason === 'workflow_cycle') {
    return 'Paused by workflow cycle';
  }

  return null;
}

export function getRunningStatus(message = 'Actively faking ratio...') {
  return {
    statusMessage: message,
    statusType: 'running',
    statusIcon: 'rocket',
  };
}

export function getPausedStatus(message = 'Paused') {
  return {
    statusMessage: message,
    statusType: 'paused',
    statusIcon: 'pause',
  };
}

export function formatRetrySeconds(retryAtMs, nowMs = Date.now()) {
  if (retryAtMs == null) {
    return null;
  }

  const remainingMs = Math.max(0, retryAtMs - nowMs);
  return Math.ceil(remainingMs / 1000);
}

// Set by the backend, which tries these again on its own
const RETRYABLE_ERRORS = [
  'Tracker unavailable',
  'Proxy unavailable',
  'Proxy login refused',
  'Proxy or tracker timed out',
];

export function isRetryableTrackerError(message) {
  return RETRYABLE_ERRORS.includes(message);
}

export function getTrackerIssue(stats) {
  const message = stats?.tracker_error || stats?.trackerError;
  if (!message) {
    return null;
  }

  const retryAtMs = stats?.tracker_retry_at_ms ?? stats?.trackerRetryAtMs;
  const retrySecs = formatRetrySeconds(retryAtMs);
  const statusMessage =
    isRetryableTrackerError(message) && retrySecs != null
      ? retrySecs > 0
        ? `${message}, retrying in ${retrySecs}s`
        : `${message}, retrying now`
      : message;

  return {
    statusMessage,
    statusType: 'warning',
    statusIcon: null,
  };
}

export function getGridIssue(summary, instance) {
  if (summary.actionError) {
    return { statusType: 'error', statusMessage: summary.actionError, label: summary.actionError };
  }
  const { statusType, statusMessage } = summary.statusType ? summary : (instance ?? {});
  if (statusType === 'error' && statusMessage) {
    return { statusType, statusMessage, label: statusMessage };
  }

  const tracker = getTrackerIssue(summary);
  if (tracker) {
    return {
      statusType: tracker.statusType,
      statusMessage: tracker.statusMessage,
      label: summary.tracker_error || summary.trackerError,
    };
  }

  // The detail view can still hold an old tracker warning after the grid recovers.
  if (statusType !== 'warning' || !statusMessage) return null;
  if (!summary.statusType) {
    const previous = instance?.stats?.tracker_error || instance?.stats?.trackerError;
    if (
      statusMessage === instance?.trackerMessage ||
      (previous && statusMessage.startsWith(previous))
    ) {
      return null;
    }
  }
  return { statusType, statusMessage, label: statusMessage };
}

export function getIdlingStatus(reason) {
  const text = getIdlingReasonText(reason);

  return {
    statusMessage: text ? `Idling - ${text}` : 'Idling',
    statusType: 'idling',
    statusIcon: 'moon',
  };
}

export function getRuntimeStatus({
  trackerIssue = null,
  isPaused = false,
  idleStatus = null,
  isRunning = false,
  runningMessage = 'Actively faking ratio...',
  pausedMessage = 'Paused',
  readyMessage = 'Ready to start faking',
  includeReady = true,
} = {}) {
  if (trackerIssue) {
    return {
      statusMessage: trackerIssue.statusMessage,
      statusType: trackerIssue.statusType,
      statusIcon: trackerIssue.statusIcon,
    };
  }
  if (isPaused) {
    return getPausedStatus(pausedMessage);
  }
  if (idleStatus) {
    return idleStatus;
  }
  if (isRunning) {
    return getRunningStatus(runningMessage);
  }
  if (!includeReady) {
    return null;
  }
  return {
    statusMessage: readyMessage,
    statusType: 'idle',
    statusIcon: null,
  };
}

export function getStatusFromStats(stats) {
  const trackerIssue = getTrackerIssue(stats);
  if (trackerIssue) {
    return trackerIssue;
  }

  if (stats?.is_idling) {
    return getIdlingStatus(stats.idling_reason);
  }

  return getRunningStatus();
}

/**
 * Canonical presentation state for an instance object (frontend store shape).
 */
export function getInstanceState(instance) {
  if (!instance) return 'stopped';
  if (instance.manualStop === 'pending') return 'stopping';
  if (instance.isRunning) {
    if (instance.isPaused) return 'paused';
    if (instance.stats?.is_idling) return 'idle';
    return 'running';
  }
  return 'stopped';
}
