import assert from 'node:assert/strict';
import test from 'node:test';
import { buildFakerConfig } from '../core/fakerConfig.js';
import { activeFlow, label, templates } from '../core/workflow.js';

import {
  applyPresetToBulkState,
  automationError,
  automationPreview,
  buildBulkUpdateEntries,
  createBulkEditState,
  mergeBulkSectionsIntoInstance,
  mapServerInstance,
  sectionSummary,
  undoSection,
} from './gridBulkEdit.js';

test('undo restores mixed settings independently, including after a preset', () => {
  const instances = [makeInstance(), makeInstance({ uploadRate: 75, idleWhenNoSeeders: true })];
  const original = createBulkEditState(instances);
  const { sections } = applyPresetToBulkState(original, {
    id: 'bulk',
    settings: { uploadRate: 800, idleWhenNoSeeders: false, workflow: templates[0] },
  });
  const restored = undoSection(sections, original.sections, 'rates');
  assert.deepEqual(restored.rates, original.sections.rates);
  assert.equal(restored.idleWhenNoSeeders.apply, true);
  assert.equal(restored.automation.apply, true);
  restored.rates.value.uploadRate = 999;
  assert.equal(original.sections.rates.value.uploadRate, 50);
  const idle = undoSection(restored, original.sections, 'idleWhenNoSeeders');
  assert.equal(idle.idleWhenNoSeeders.value.idleWhenNoSeeders, undefined);
  const reset = undoSection(idle, original.sections, 'automation');
  assert.deepEqual(mergeBulkSectionsIntoInstance(instances[1], reset), instances[1]);
});

test('unchecked summaries show the original selection without discarding drafts', () => {
  const first = makeInstance({ uploadRate: 500, downloadRate: 0 });
  const { rates } = createBulkEditState([first, makeInstance({ uploadRate: 100 })]).sections;
  rates.value.uploadRate = 750;
  const summary = () => sectionSummary('rates', rates, first);
  assert.equal(summary(), 'Mixed');
  rates.apply = true;
  assert.equal(summary(), '750 up · 0 down KB/s');
  rates.apply = false;
  rates.mixed = false;
  assert.equal(summary(), '500 up · 0 down KB/s');
  assert.equal(rates.value.uploadRate, 750);
});

test('summaries distinguish missing automation choices from clearing a workflow', () => {
  const first = makeInstance({ workflow: templates[0] });
  const { automation } = createBulkEditState([first, makeInstance({ workflow: null })]).sections;
  automation.apply = true;
  const summary = () => sectionSummary('automation', automation, first);
  assert.equal(summary(), 'Choose a workflow');
  automation.value.workflow = null;
  assert.equal(summary(), 'No automation');
  automation.value.workflow = templates[0];
  assert.equal(summary(), templates[0].name);
});

test('collapsed rows describe shared settings and preset overrides with units', () => {
  const first = makeInstance();
  const { sections } = createBulkEditState([first]);
  const clients = [{ id: 'qbittorrent', name: 'qBittorrent' }];
  const summary = key => sectionSummary(key, sections[key], first, clients);
  assert.equal(summary('client'), 'qBittorrent 5.2.0 · Port 6881');
  assert.equal(summary('timing'), 'Refresh 5s · Scrape 60s');
  assert.equal(summary('initial'), '100% complete · 0 MB uploaded');
  assert.equal(summary('randomization'), '±20%');
  assert.equal(summary('progressive'), 'Off');
  sections.progressive.apply = true;
  sections.progressive.value.progressiveRatesEnabled = true;
  assert.equal(summary('progressive'), '100 up · 200 down KB/s in 1 h');
});

test('each idle override preserves other idle settings, workflows and legacy rules', () => {
  const instances = [
    makeInstance({ workflow: templates[0], idleWhenNoSeeders: true }),
    makeInstance({
      idleWhenNoLeechers: true,
      stopAtRatioEnabled: true,
      randomizeRatio: true,
      effectiveStopAtRatio: 2.15,
      stopAtUploadedEnabled: true,
      postStopAction: 'stop_seeding',
    }),
  ];
  for (const key of ['idleWhenNoLeechers', 'idleWhenNoSeeders']) {
    const { sections } = createBulkEditState(instances);
    assert.equal(sections[key].mixed, true);
    sections[key].apply = true;
    sections[key].value[key] = true;
    for (const instance of instances) {
      assert.deepEqual(mergeBulkSectionsIntoInstance(instance, sections), {
        ...instance,
        [key]: true,
      });
    }
  }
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

test('checking a shared workflow keeps the displayed automation', () => {
  const instance = makeInstance({ workflow: templates[0] });
  const { sections } = createBulkEditState([instance, structuredClone(instance)]);
  assert.equal(sections.automation.mixed, false);
  assert.deepEqual(sections.automation.value.workflow, instance.workflow);
  sections.automation.apply = true;
  assert.deepEqual(mergeBulkSectionsIntoInstance(instance, sections).workflow, instance.workflow);
});

test('a Rust round trip does not make equivalent legacy and saved workflows mixed', () => {
  const legacy = makeInstance({ stopAtRatioEnabled: true });
  const flow = activeFlow(legacy);
  const blocks = flow.blocks.map(block => ({ next: null, otherwise: null, ...block }));
  const saved = { ...legacy, workflow: { blocks, name: flow.name } };
  const { automation } = createBulkEditState([legacy, saved]).sections;
  assert.equal(automation.mixed, false);
  assert.deepEqual(automation.value.workflow, flow);
});

test('mixed targets display per-instance behavior for standalone and grouped rules', () => {
  const first = makeInstance({ stopAtRatioEnabled: true, stopAtRatio: 3 });
  const instances = [first, { ...first, stopAtRatio: 4 }];
  const { mixedTarget } = automationPreview(instances, {});
  const rule = { kind: 'condition', metric: 'target', op: '>=', value: 2 };
  assert.equal(label({ ...rule, mixedTarget }), 'Ratio reaches per-instance target');
  assert.equal(
    label({ kind: 'or', conditions: [rule], mixedTarget }),
    'Ratio reaches per-instance target'
  );
  assert.equal(automationPreview(instances, { stopAtRatio: 2 }).mixedTarget, false);
  assert.equal(automationPreview([makeInstance()], {}).mixedTarget, false);
});

test('legacy rules display like single-instance automation without changing skipped rules', () => {
  const instance = makeInstance({ stopAtRatioEnabled: true });
  const { sections } = createBulkEditState([instance]);
  assert.deepEqual(sections.automation.value.workflow, activeFlow(instance));
  assert.deepEqual(mergeBulkSectionsIntoInstance(instance, sections), instance);
});

test('automation preview shows only a shared effective ratio and honors a preset change', () => {
  const instance = makeInstance({ stopAtRatioEnabled: true, effectiveStopAtRatio: 2.15 });
  const instances = [instance, { ...instance, effectiveStopAtRatio: 2.2 }];
  assert.equal(automationPreview([instance], {}).stopAtRatio, 2.15);
  assert.equal(automationPreview(instances, {}).stopAtRatioEnabled, false);
  assert.equal(automationPreview(instances, { stopAtRatio: 3 }).stopAtRatio, 3);
});

test('omitted stop rules do not create a phantom workflow', () => {
  const instance = mapServerInstance({ id: 'a', config: {} });
  assert.equal(createBulkEditState([instance]).sections.automation.value.workflow, null);
});

test('mixed automation requires an explicit workflow or No automation', () => {
  const instances = [makeInstance({ workflow: templates[0] }), makeInstance({ id: 'b' })];
  const { sections } = createBulkEditState(instances);
  assert.equal(sections.automation.mixed, true);
  assert.equal(sections.automation.value.workflow, undefined);
  assert.equal(automationError(sections.automation), '');
  sections.automation.apply = true;
  assert.throws(() => buildBulkUpdateEntries(instances, sections, buildFakerConfig), /Choose/);
  sections.automation.value.workflow = { name: '', blocks: [] };
  assert.match(automationError(sections.automation), /Name/);
  sections.automation.value.workflow = templates[1];
  assert.equal(automationError(sections.automation), '');
  const { entries } = buildBulkUpdateEntries(instances, sections, buildFakerConfig);
  for (const entry of entries) assert.deepEqual(entry.config.workflow, templates[1]);
  sections.automation.value.workflow = null;
  assert.equal(automationError(sections.automation), '');
  for (const instance of instances) {
    assert.equal(mergeBulkSectionsIntoInstance(instance, sections).workflow, null);
  }
});

test('bulk rate changes keep each backend workflow independent', () => {
  const instances = templates
    .slice(0, 2)
    .map((workflow, id) =>
      mapServerInstance({ id, config: buildFakerConfig(makeInstance({ workflow })) })
    );
  const { sections } = createBulkEditState(instances);
  sections.rates.apply = true;
  sections.rates.value.uploadRate = 999;
  const { entries } = buildBulkUpdateEntries(instances, sections, buildFakerConfig);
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
  const { entries } = buildBulkUpdateEntries(instances, next.sections, buildFakerConfig);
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
  const {
    entries: [entry],
  } = buildBulkUpdateEntries(instances, next.sections, buildFakerConfig);

  assert.equal(next.sections.automation.apply, true);
  assert.equal(next.sections.automation.value.workflow, null);
  assert.equal(entry.config.workflow, undefined);
  assert.equal(entry.config.stop_at_ratio, null);
});

test('skipping preset automation preserves every original ratio and stop action', () => {
  const instances = [
    makeInstance({ workflow: templates[0] }),
    makeInstance({ stopAtRatioEnabled: true, randomizeRatio: true, effectiveStopAtRatio: 2.1 }),
  ];
  const { sections } = applyPresetToBulkState(createBulkEditState(instances), {
    settings: {
      stopAtRatioEnabled: true,
      stopAtRatio: 4,
      postStopAction: 'stop_seeding',
      idleWhenNoSeeders: true,
    },
  });
  sections.automation.apply = false;
  for (const instance of instances) {
    assert.deepEqual(mergeBulkSectionsIntoInstance(instance, sections), {
      ...instance,
      idleWhenNoSeeders: true,
    });
  }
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

test('a collapsed client section submits a compatible version after a preset change', () => {
  const instances = [makeInstance()];
  const state = createBulkEditState(instances);
  const versions = { transmission: ['4.0.6', '4.0.5'] };
  for (const [requested, expected] of [
    [undefined, '4.0.6'],
    ['obsolete', '4.0.6'],
    ['4.0.5', '4.0.5'],
  ]) {
    const settings = { selectedClient: 'transmission', selectedClientVersion: requested };
    const { sections } = applyPresetToBulkState(state, { settings }, versions);
    const { entries } = buildBulkUpdateEntries(instances, sections, buildFakerConfig);
    assert.equal(entries[0].config.client_type, 'transmission');
    assert.equal(entries[0].config.client_version, expected);
  }
  assert.equal(state.sections.client.value.selectedClientVersion, '5.2.0');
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
  assert.equal(next.sections.automation.apply, true);
  assert.equal(next.sections.rates.value.uploadRate, 80);
  assert.equal(next.sections.client.value.selectedClient, 'transmission');
  const merged = mergeBulkSectionsIntoInstance(
    makeInstance({ effectiveStopAtRatio: 2.1 }),
    next.sections
  );
  assert.equal(merged.workflow.blocks[1].value, 2.5);
  assert.equal(merged.stopAtRatio, 2.5);
  assert.equal(merged.effectiveStopAtRatio, null);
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
  assert.equal(next.sections.idleWhenNoLeechers.apply, true);
  assert.equal(next.sections.idleWhenNoSeeders.apply, false);
  assert.equal(next.sections.rates.value.uploadRate, 25);
  assert.equal(next.sections.rates.value.downloadRate, 100);
  assert.equal(next.sections.idleWhenNoLeechers.value.idleWhenNoLeechers, true);
  assert.equal(next.sections.idleWhenNoSeeders.value.idleWhenNoSeeders, true);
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

  const merged = mergeBulkSectionsIntoInstance(makeInstance(), next.sections);
  assert.equal(merged.idleWhenNoLeechers, true);
  assert.equal(merged.idleWhenNoSeeders, true);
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
  });

  assert.equal(merged.selectedClient, 'qbittorrent');
  assert.equal(merged.uploadRate, 80);
  assert.equal(merged.downloadRate, 120);
});

test('buildBulkUpdateEntries builds one payload per instance', () => {
  const { entries, mergedInstances } = buildBulkUpdateEntries(
    [makeInstance({ id: 'a' }), makeInstance({ id: 'b' })],
    {
      client: { apply: false, value: {} },
      rates: { apply: true, value: { uploadRate: 70, downloadRate: 90 } },
      initial: { apply: false, value: {} },
      timing: { apply: false, value: {} },
      randomization: { apply: false, value: {} },
      progressive: { apply: false, value: {} },
    },
    instance => ({ upload_rate: instance.uploadRate, download_rate: instance.downloadRate })
  );

  assert.deepEqual(
    mergedInstances.map(instance => instance.uploadRate),
    [70, 70]
  );
  assert.deepEqual(entries, [
    { id: 'a', config: { upload_rate: 70, download_rate: 90 } },
    { id: 'b', config: { upload_rate: 70, download_rate: 90 } },
  ]);
});
