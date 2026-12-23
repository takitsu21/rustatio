import assert from 'node:assert/strict';
import test from 'node:test';

import {
  buildCustomPreset,
  buildPresetExportData,
  normalizePreset,
  normalizePresetSettings,
  importAutomation,
} from './customPreset.js';

test('import uses workflow ratios without legacy targets or variance', () => {
  const settings = normalizePresetSettings({
    stopAtRatioEnabled: true,
    stopAtRatio: 2,
    randomizeRatio: true,
    randomRatioRangePercent: 15,
    stopAtUploadedEnabled: true,
    stopAtUploadedGB: 5,
  });
  const grouped = importAutomation(settings);
  assert.equal(grouped.workflow.blocks[1].conditions[0].value, 2);
  assert.equal(grouped.randomRatioRangePercent, undefined);
  assert.equal(grouped.randomizeRatio, undefined);
  assert.equal(grouped.effectiveStopAtRatio, null);
  const single = normalizePresetSettings({ stopAtRatioEnabled: true, stopAtRatio: 3 }).workflow;
  const edited = importAutomation(settings, null, single);
  assert.equal(edited.stopAtRatioEnabled, false);
  assert.equal(edited.stopAtRatio, undefined);
  assert.equal(edited.workflow.blocks[1].value, 3);
});

test('import shows converted rules and respects workflow edits and explicit clearing', () => {
  const settings = normalizePresetSettings({
    stopAtDownloadedEnabled: true,
    stopAtDownloadedGB: 5,
  });
  assert.deepEqual(importAutomation(settings).workflow, settings.workflow);
  const custom = { ...settings.workflow, name: 'Custom' };
  const library = { default: custom };
  assert.equal(importAutomation(settings, library).workflow, custom);
  assert.equal(importAutomation(settings, { disabled: true }, custom).workflow, custom);
  const cleared = importAutomation(settings, library, null);
  assert.equal(normalizePresetSettings(cleared).workflow, null);
  assert.equal(cleared.stopAtDownloadedEnabled, false);
});

test('server transfer units normalize before building editable workflow rules', () => {
  const settings = normalizePresetSettings({
    stopAtDownloadedEnabled: true,
    stopAtDownloadedGb: 5,
  });
  assert.equal(settings.workflow.blocks[1].value, 5);
  assert.equal(settings.stopAtDownloadedGB, 5);
  assert.equal(importAutomation(settings).workflow.blocks[1].value, 5);
});

function makeInstance() {
  return {
    selectedClient: 'qbittorrent',
    selectedClientVersion: '5.2.0',
    uploadRate: 50,
    downloadRate: 100,
    port: 6881,
    vpnPortSync: true,
    completionPercent: 100,
    randomizeRates: true,
    randomRangePercent: 20,
    updateIntervalSeconds: 5,
    scrapeInterval: 60,
    progressiveRatesEnabled: true,
    targetUploadRate: 80,
    targetDownloadRate: 120,
    progressiveDurationHours: 3,
    stopAtRatioEnabled: true,
    stopAtRatio: 2.5,
    randomizeRatio: false,
    randomRatioRangePercent: 10,
    stopAtUploadedEnabled: false,
    stopAtUploadedGB: 10,
    stopAtDownloadedEnabled: false,
    stopAtDownloadedGB: 10,
    stopAtSeedTimeEnabled: true,
    stopAtSeedTimeHours: 24,
    idleWhenNoLeechers: true,
    idleWhenNoSeeders: false,
    postStopAction: 'pause',
  };
}

test('legacy presets become independent OR snapshots and can disable automation', () => {
  const instance = makeInstance();
  const { settings } = normalizePreset({ settings: instance });
  assert.equal(settings.workflow.blocks[1].kind, 'or');
  assert.equal(settings.workflow.blocks[2].kind, 'idle');
  const saved = buildCustomPreset(settings, { name: 'Snapshot' });
  settings.workflow.blocks[1].conditions[0].value = 9;
  assert.equal(saved.settings.workflow.blocks[1].conditions[0].value, 2.5);
  const off = buildCustomPreset(instance, { name: 'Off', workflow: null });
  assert.equal(normalizePreset(off).settings.workflow, null);
  assert.equal(off.settings.stopAtRatioEnabled, false);
  assert.equal(off.settings.stopAtSeedTimeEnabled, false);
});

test('buildCustomPreset creates a storable custom preset', () => {
  const now = new Date('2026-03-27T12:00:00.000Z');
  const preset = buildCustomPreset(makeInstance(), {
    id: 'custom-fixed',
    name: '  My preset  ',
    description: '  Great preset  ',
    now,
  });

  assert.equal(preset.id, 'custom-fixed');
  assert.equal(preset.name, 'My preset');
  assert.equal(preset.description, 'Great preset');
  assert.equal(preset.custom, true);
  assert.equal(preset.created_at, '2026-03-27T12:00:00.000Z');
  assert.equal(preset.settings.selectedClient, 'qbittorrent');
  assert.equal(preset.settings.postStopAction, 'pause');
});

test('buildCustomPreset saves completion without byte conversion noise', () => {
  const instance = { ...makeInstance(), completionPercent: 55.99999999995422 };
  const preset = buildCustomPreset(instance, { name: 'Partial' });

  assert.equal(preset.settings.completionPercent, 56);
});

test('buildPresetExportData wraps preset data for file export', () => {
  const now = new Date('2026-03-27T12:00:00.000Z');
  const data = buildPresetExportData(makeInstance(), { name: 'Exported', now });

  assert.equal(data.type, 'rustatio-preset');
  assert.equal(data.name, 'Exported');
  assert.equal(data.createdAt, '2026-03-27T12:00:00.000Z');
  assert.equal(data.settings.uploadRate, 50);
});

test('buildCustomPreset rejects missing preset names', () => {
  assert.throws(
    () => buildCustomPreset(makeInstance(), { name: '   ' }),
    /Please enter a preset name/
  );
});

test('normalizePresetSettings maps legacy stopWhenNo aliases', () => {
  const settings = normalizePresetSettings({
    stopWhenNoLeechers: true,
    stopWhenNoSeeders: false,
  });

  assert.equal(settings.idleWhenNoLeechers, true);
  assert.equal(settings.idleWhenNoSeeders, false);
});

test('normalizePresetSettings preserves canonical idleWhen keys', () => {
  const settings = normalizePresetSettings({
    stopWhenNoLeechers: false,
    idleWhenNoLeechers: true,
  });

  assert.equal(settings.idleWhenNoLeechers, true);
});

test('normalizePreset normalizes nested preset settings', () => {
  const preset = normalizePreset({
    id: 'legacy',
    settings: {
      stopWhenNoLeechers: true,
    },
  });

  assert.equal(preset.settings.idleWhenNoLeechers, true);
});
