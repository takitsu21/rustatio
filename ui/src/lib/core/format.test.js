import assert from 'node:assert/strict';
import test from 'node:test';

import {
  formatHours,
  formatBytes,
  formatBytesCompact,
  formatRate,
  formatRateCompact,
  roundPercent,
} from './format.js';

test('formatBytes handles zero, boundaries, and large values', () => {
  assert.equal(formatBytes(0), '0 B');
  assert.equal(formatBytes(512), '512 B');
  assert.equal(formatBytes(1024), '1 KB');
  assert.equal(formatBytes(1536), '1.5 KB');
  assert.equal(formatBytes(1024 * 1024 * 1024 * 3.25), '3.3 GB');
});

test('formatBytesCompact drops the space between value and unit', () => {
  assert.equal(formatBytesCompact(0), '0');
  assert.equal(formatBytesCompact(1024), '1K');
  assert.equal(formatBytesCompact(1024 * 1024 * 5), '5M');
});

test('formatRate switches units at 1000 KB/s', () => {
  assert.equal(formatRate(0), '0 KB/s');
  assert.equal(formatRate(999), '999 KB/s');
  assert.equal(formatRate(1024), '1 MB/s');
  assert.equal(formatRate(1024 * 1024), '1 GB/s');
});

test('formatRateCompact compresses units for tight layouts', () => {
  assert.equal(formatRateCompact(0), '0');
  assert.equal(formatRateCompact(512), '512K');
  assert.equal(formatRateCompact(2048), '2M');
});

test('roundPercent hides byte conversion noise but keeps decimals', () => {
  assert.equal(roundPercent(55.99999999995422), 56);
  assert.equal(roundPercent(33.333), 33.333);
  assert.equal(roundPercent(0), 0);
  assert.equal(roundPercent(100), 100);
});

test('formatHours keeps the two largest units', () => {
  assert.equal(formatHours(undefined), '0m');
  assert.equal(formatHours(59 * 60 + 59), '59m');
  assert.equal(formatHours(3600 + 120), '1h 2m');
  assert.equal(formatHours(28 * 86400 + 3 * 3600), '28d 3h');
});
