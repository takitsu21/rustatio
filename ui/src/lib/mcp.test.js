import assert from 'node:assert/strict';
import test from 'node:test';

import { ACTIVE_WINDOW_MS, formatLastSeen, isClientActive } from './mcp.js';

test('a client is active for exactly five minutes', () => {
  const now = 10_000_000;
  assert.equal(isClientActive(now - ACTIVE_WINDOW_MS, now), true);
  assert.equal(isClientActive(now - ACTIVE_WINDOW_MS - 1, now), false);
});

test('missing or invalid activity is inactive', () => {
  assert.equal(isClientActive(undefined), false);
  assert.equal(isClientActive(null), false);
  assert.equal(isClientActive(Number.NaN), false);
});

test('formats activity ages for the client list', () => {
  const now = 10_000_000;
  assert.equal(formatLastSeen(now - 30_000, now), 'just now');
  assert.equal(formatLastSeen(now - 3 * 60_000, now), '3m ago');
  assert.equal(formatLastSeen(now - 2 * 60 * 60_000, now), '2h ago');
  assert.equal(formatLastSeen(now - 2 * 24 * 60 * 60_000, now), '2d ago');
  assert.equal(formatLastSeen(undefined, now), 'unknown');
});
