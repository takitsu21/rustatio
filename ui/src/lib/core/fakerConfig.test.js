import assert from 'node:assert/strict';
import test from 'node:test';

import { buildFakerConfig, matchesConfig, registerTorrent } from './fakerConfig.js';
import { convert } from './workflow.js';

test('fractional limits restore as integer bytes and seconds', () => {
  const config = buildFakerConfig({
    stopAtUploadedEnabled: true,
    stopAtUploadedGB: 0.1,
    stopAtDownloadedEnabled: true,
    stopAtDownloadedGB: 0.2,
    stopAtSeedTimeEnabled: true,
    stopAtSeedTimeHours: 0.1234,
    progressiveDurationHours: 0.1234,
  });
  assert.equal(config.stop_at_uploaded, 107374182);
  assert.equal(config.stop_at_downloaded, 214748365);
  assert.equal(config.stop_at_seed_time, 444);
  assert.equal(config.progressive_duration, 444);
});

test('registerTorrent attaches or clears automation before updating the config', async () => {
  const torrent = { total_size: 1000 };
  for (const [label, workflow] of [
    ['workflow', convert({})],
    ['removed', null],
  ]) {
    const calls = [];
    const api = {
      loadInstanceTorrent: async () => torrent,
      updateInstanceConfig: async (id, config) => calls.push({ id, config }),
    };
    await registerTorrent(api, { id: '3', workflow, completionPercent: 50 }, 'file');
    assert.equal(calls[0].id, '3', label);
    assert.deepEqual(calls[0].config.workflow, workflow, label);
    assert.equal(calls[0].config.initial_downloaded, 500, label);
  }
});

test('registerTorrent restores a saved torrent without starting it', async () => {
  const torrent = { total_size: 1000 };
  const workflow = convert({});
  const api = {
    restoreInstance: async (id, saved, config) => {
      assert.equal(id, '7');
      assert.deepEqual(config.workflow, workflow);
      return saved;
    },
  };
  assert.equal(await registerTorrent(api, { id: '7', torrent, workflow }), torrent);
});

test('buildFakerConfig includes workflow, update interval, and defaults', () => {
  const workflow = convert({});
  const config = buildFakerConfig({ updateIntervalSeconds: 30, workflow });
  assert.equal(config.update_interval_seconds, 30);
  assert.deepEqual(config.workflow, workflow);
  assert.equal(buildFakerConfig({}).update_interval_seconds, 5);
});

test('matchesConfig ignores our own edits coming back, but not real changes', () => {
  // Values the server config cannot represent exactly, or at all
  const instance = {
    selectedClient: 'qbittorrent',
    selectedClientVersion: '5.3.1',
    stopAtUploadedEnabled: true,
    stopAtUploadedGB: 1.1,
    stopAtRatioEnabled: false,
    stopAtRatio: 3,
    completionPercent: 40,
  };
  const config = JSON.parse(JSON.stringify(buildFakerConfig(instance, {}, { isServerMode: true })));

  assert.equal(matchesConfig(instance, config), true);
  assert.equal(matchesConfig(instance, { ...config, upload_rate: 999 }), false);
  assert.equal(matchesConfig(instance, { ...config, workflow: { blocks: [] } }), false);
  assert.equal(matchesConfig(instance, { ...config, completion_percent: 60 }), false);
  assert.equal(
    matchesConfig({ ...instance, isRunning: true }, { ...config, completion_percent: 60 }),
    true
  );
});
