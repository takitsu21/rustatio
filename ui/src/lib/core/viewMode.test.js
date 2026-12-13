import assert from 'node:assert/strict';
import test from 'node:test';
import { createVisibilityCheck, normalizeViewMode, statsMode } from './viewMode.js';

test('a paused restore needs one snapshot and resuming needs live stats again', () => {
  const instance = { isRunning: true, isPaused: true, stats: { state: 'Paused' } };
  assert.equal(statsMode(instance), 'snapshot');
  assert.equal(statsMode({ ...instance, isPaused: false }), 'live');
});

test('restore refreshes final history only for an existing session', () => {
  assert.equal(statsMode({ isRunning: false, stats: { state: 'Stopped' } }), 'snapshot');
  assert.equal(statsMode({ isRunning: false, stats: null }), 'none');
  assert.equal(statsMode(null), 'none');
});

test('normalizeViewMode accepts known modes', () => {
  assert.equal(normalizeViewMode('standard'), 'standard');
  assert.equal(normalizeViewMode('grid'), 'grid');
  assert.equal(normalizeViewMode('watch'), 'watch');
});

test('normalizeViewMode falls back on invalid values', () => {
  assert.equal(normalizeViewMode('unknown'), 'grid');
  assert.equal(normalizeViewMode(null), 'grid');
  assert.equal(normalizeViewMode(undefined, 'standard'), 'standard');
});

test('desktop updates pause on minimize or tray hide, not on loss of focus', async () => {
  let visible = true;
  let minimized = false;
  const changes = [];
  const check = createVisibilityCheck(
    { isVisible: async () => visible, isMinimized: async () => minimized },
    active => changes.push(active)
  );

  await check(); // Unfocused, but still on screen.
  minimized = true;
  await check();
  await check();
  minimized = false;
  await check();
  visible = false;
  await check();
  visible = true;
  await check();

  assert.deepEqual(changes, [false, true, false, true]);
});

test('a late minimize result cannot suspend a restored window', async () => {
  const pending = Promise.withResolvers();
  const changes = [];
  const win = { isVisible: async () => true, isMinimized: () => pending.promise };
  const check = createVisibilityCheck(win, active => changes.push(active));

  const first = check();
  win.isMinimized = async () => false;
  await check();
  pending.resolve(true);
  await first;

  assert.deepEqual(changes, []);
});
