export const ACTIVE_WINDOW_MS = 5 * 60 * 1000;

/**
 * A client is active when it made an MCP request within the last five minutes.
 * @param {number|undefined} lastSeen Unix milliseconds.
 * @param {number} now Unix milliseconds.
 */
export function isClientActive(lastSeen, now = Date.now()) {
  if (!Number.isFinite(lastSeen) || !Number.isFinite(now)) return false;
  return now - lastSeen <= ACTIVE_WINDOW_MS;
}

/**
 * Format how long ago a client was last active.
 * @param {number|undefined} lastSeen Unix milliseconds.
 * @param {number} now Unix milliseconds.
 */
export function formatLastSeen(lastSeen, now = Date.now()) {
  if (!Number.isFinite(lastSeen)) return 'unknown';

  const age = Math.max(0, now - lastSeen);
  if (age < 60_000) return 'just now';
  if (age < 3_600_000) return `${Math.floor(age / 60_000)}m ago`;
  if (age < 86_400_000) return `${Math.floor(age / 3_600_000)}h ago`;
  return `${Math.floor(age / 86_400_000)}d ago`;
}
