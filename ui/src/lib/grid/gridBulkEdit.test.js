import assert from 'node:assert/strict';
import test from 'node:test';
import { buildFakerConfig } from '../core/fakerConfig.js';
import { templates } from '../core/workflow.js';

import {
  applyPresetToBulkState,
  buildBulkUpdateEntries,
  createBulkEditState,
  mergeBulkSectionsIntoInstance,
  mapServerInstance,
} from './gridBulkEdit.js';

test('bulk idle settings apply without overwriting workflow thresholds', () => {
  const instance = makeInstance({ workflow: templates[0], stopAtRatio: 3 });
  const merged = mergeBulkSectionsIntoInstance(instance, {
    stopConditions: {
      apply: true,
      value: { idleWhenNoLeechers: true, idleWhenNoSeeders: true, stopAtRatio: 4 },
    },
  });
  assert.equal(merged.idleWhenNoLeechers, true);
  assert.equal(merged.idleWhenNoSeeders, true);
  assert.equal(merged.stopAtRatio, 3);
});

function makeInstance(overrides = {}) {
  return {
    id: overrides.id || 'a',
    selectedClient: 'qbittorrent',
    selectedClientVersion: '5.2.0',
    port: 6881,
    vpnPortSync: false,
    uploadRate: 50,
    downloadRate: 100,
    completionPercent: 100,
    initialUploaded: 0,
    updateIntervalSeconds: 5,
    scrapeInterval: 60,
    randomizeRates: true,
    randomRangePercent: 20,
    progressiveRatesEnabled: false,
    targetUploadRate: 100,
    targetDownloadRate: 200,
    progressiveDurationHours: 1,
    stopAtRatioEnabled: false,
    stopAtRatio: 2,
    randomizeRatio: false,
    randomRatioRangePercent: 10,
    stopAtUploadedEnabled: false,
    stopAtUploadedGB: 10,
    stopAtDownloadedEnabled: false,
    stopAtDownloadedGB: 10,
    stopAtSeedTimeEnabled: false,
    stopAtSeedTimeHours: 24,
    idleWhenNoLeechers: false,
    idleWhenNoSeeders: false,
    postStopAction: 'idle',
    ...overrides,
  };
}

test('bulk rate changes keep each backend workflow independent', () => {
  const instances = templates
    .slice(0, 2)
    .map((workflow, id) =>
      mapServerInstance({ id, config: buildFakerConfig(makeInstance({ workflow })) })
    );
  const { sections } = createBulkEditState(instances);
  sections.rates.apply = true;
  sections.rates.value.uploadRate = 999;
  const entries = buildBulkUpdateEntries(instances, sections, buildFakerConfig);
  for (const [i, entry] of entries.entries()) {
    assert.equal(entry.config.upload_rate, 999);
    assert.deepEqual(entry.config.workflow, templates[i]);
  }
});

test('applying a preset replaces existing workflows with its snapshot', () => {
  const existing = templates[1];
  const presetFlow = templates[0];
  const instances = [
    mapServerInstance({
      id: 'a',
      config: buildFakerConfig(
        makeInstance({ workflow: existing, stopAtRatioEnabled: true, stopAtRatio: 3 })
      ),
    }),
  ];
  const state = createBulkEditState(instances);
  const next = applyPresetToBulkState(state, {
    id: 'ratio-preset',
    settings: {
      uploadRate: 80,
      workflow: presetFlow,
      stopAtRatioEnabled: false,
      stopAtUploadedEnabled: false,
      stopAtDownloadedEnabled: false,
      stopAtSeedTimeEnabled: false,
    },
  });

  assert.equal(next.sections.automation.apply, true);
  assert.deepEqual(next.sections.automation.value.workflow, presetFlow);
  const entries = buildBulkUpdateEntries(instances, next.sections, buildFakerConfig);
  assert.equal(entries[0].config.upload_rate, 80);
  assert.deepEqual(entries[0].config.workflow, presetFlow);
});

test('a disabled preset workflow clears automation and legacy stop rules', () => {
  const instances = [
    mapServerInstance({
      id: 'a',
      config: buildFakerConfig(
        makeInstance({ workflow: templates[0], stopAtRatioEnabled: true, stopAtRatio: 2 })
      ),
    }),
  ];
  const state = createBulkEditState(instances);
  const next = applyPresetToBulkState(state, {
    id: 'off',
    settings: { workflow: null },
  });
  const [entry] = buildBulkUpdateEntries(instances, next.sections, buildFakerConfig);

  assert.equal(next.sections.automation.apply, true);
  assert.equal(next.sections.automation.value.workflow, null);
  assert.equal(entry.config.workflow, undefined);
  assert.equal(entry.config.stop_at_ratio, null);
});

test('manual stop-condition edits do not change instances that already have workflows', () => {
  const flow = templates[0];
  const withWorkflow = makeInstance({ workflow: flow, stopAtRatioEnabled: true, stopAtRatio: 2 });
  const withoutWorkflow = makeInstance({
    workflow: null,
    stopAtRatioEnabled: true,
    stopAtRatio: 2,
  });
  const sections = {
    automation: { apply: false, value: { workflow: flow } },
    stopConditions: {
      apply: true,
      value: { stopAtRatioEnabled: true, stopAtRatio: 4 },
    },
  };

  const kept = mergeBulkSectionsIntoInstance(withWorkflow, sections);
  assert.deepEqual(kept.workflow, flow);
  assert.equal(kept.stopAtRatio, 2);
  const updated = mergeBulkSectionsIntoInstance(withoutWorkflow, sections);
  assert.equal(updated.workflow, null);
  assert.equal(updated.stopAtRatio, 4);
});

test('createBulkEditState marks mixed sections correctly', () => {
  const state = createBulkEditState([
    makeInstance({ id: 'a', uploadRate: 50 }),
    makeInstance({ id: 'b', uploadRate: 75 }),
  ]);

  assert.equal(state.selectedCount, 2);
  assert.equal(state.sections.rates.mixed, true);
  assert.equal(state.sections.client.mixed, false);
});

test('applyPresetToBulkState enables matching sections', () => {
  const state = createBulkEditState([makeInstance()]);
  const next = applyPresetToBulkState(state, {
    id: 'balanced',
    settings: {
      uploadRate: 80,
      selectedClient: 'transmission',
      stopAtRatioEnabled: true,
      stopAtRatio: 2.5,
    },
  });

  assert.equal(next.selectedPresetId, 'balanced');
  assert.equal(next.sections.rates.apply, true);
  assert.equal(next.sections.client.apply, true);
  assert.equal(next.sections.stopConditions.apply, true);
  assert.equal(next.sections.rates.value.uploadRate, 80);
  assert.equal(next.sections.client.value.selectedClient, 'transmission');
  assert.equal(next.sections.stopConditions.value.stopAtRatio, 2.5);
});

test('applyPresetToBulkState overwrites only preset fields', () => {
  const state = createBulkEditState([
    makeInstance({
      uploadRate: 50,
      downloadRate: 100,
      idleWhenNoLeechers: false,
      idleWhenNoSeeders: true,
      postStopAction: 'stop_seeding',
    }),
  ]);
  const next = applyPresetToBulkState(state, {
    id: 'stealth-like',
    settings: {
      uploadRate: 25,
      idleWhenNoLeechers: true,
    },
  });

  assert.equal(next.sections.rates.apply, true);
  assert.equal(next.sections.stopConditions.apply, true);
  assert.equal(next.sections.rates.value.uploadRate, 25);
  assert.equal(next.sections.rates.value.downloadRate, 100);
  assert.equal(next.sections.stopConditions.value.idleWhenNoLeechers, true);
  assert.equal(next.sections.stopConditions.value.idleWhenNoSeeders, true);
  assert.equal(next.sections.stopConditions.value.postStopAction, 'stop_seeding');
});

test('applyPresetToBulkState supports legacy stopWhenNo aliases', () => {
  const state = createBulkEditState([makeInstance()]);
  const next = applyPresetToBulkState(state, {
    id: 'legacy-preset',
    settings: {
      stopWhenNoLeechers: true,
      stopWhenNoSeeders: true,
    },
  });

  assert.equal(next.sections.stopConditions.apply, true);
  assert.equal(next.sections.stopConditions.value.idleWhenNoLeechers, true);
  assert.equal(next.sections.stopConditions.value.idleWhenNoSeeders, true);
});

test('applyPresetToBulkState does not mutate the original state', () => {
  const state = createBulkEditState([makeInstance({ uploadRate: 50, downloadRate: 100 })]);
  const next = applyPresetToBulkState(state, {
    id: 'fast',
    settings: {
      uploadRate: 80,
    },
  });

  assert.equal(state.sections.rates.apply, false);
  assert.equal(state.sections.rates.value.uploadRate, 50);
  assert.equal(next.sections.rates.apply, true);
  assert.equal(next.sections.rates.value.uploadRate, 80);
});

test('mergeBulkSectionsIntoInstance only applies enabled sections', () => {
  const instance = makeInstance({ uploadRate: 50, downloadRate: 100 });
  const merged = mergeBulkSectionsIntoInstance(instance, {
    client: { apply: false, value: { selectedClient: 'transmission' } },
    rates: { apply: true, value: { uploadRate: 80, downloadRate: 120 } },
    initial: { apply: false, value: {} },
    timing: { apply: false, value: {} },
    randomization: { apply: false, value: {} },
    progressive: { apply: false, value: {} },
    stopConditions: { apply: false, value: {} },
  });

  assert.equal(merged.selectedClient, 'qbittorrent');
  assert.equal(merged.uploadRate, 80);
  assert.equal(merged.downloadRate, 120);
});

test('buildBulkUpdateEntries builds one payload per instance', () => {
  const entries = buildBulkUpdateEntries(
    [makeInstance({ id: 'a' }), makeInstance({ id: 'b' })],
    {
      client: { apply: false, value: {} },
      rates: { apply: true, value: { uploadRate: 70, downloadRate: 90 } },
      initial: { apply: false, value: {} },
      timing: { apply: false, value: {} },
      randomization: { apply: false, value: {} },
      progressive: { apply: false, value: {} },
      stopConditions: { apply: false, value: {} },
    },
    instance => ({ upload_rate: instance.uploadRate, download_rate: instance.downloadRate })
  );

  assert.deepEqual(entries, [
    { id: 'a', config: { upload_rate: 70, download_rate: 90 } },
    { id: 'b', config: { upload_rate: 70, download_rate: 90 } },
  ]);
});
