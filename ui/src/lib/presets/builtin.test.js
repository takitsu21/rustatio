import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';

import { preview, validate } from '../core/workflow.js';
import { normalizePreset } from './customPreset.js';

const presets = Object.fromEntries(
  readdirSync(import.meta.dirname)
    .filter(file => file.endsWith('.json'))
    .map(file => JSON.parse(readFileSync(`${import.meta.dirname}/${file}`, 'utf8')))
    .map(preset => [preset.id, normalizePreset(preset)])
);

function run(id, { ratio = 0, hours = 0, completion = 100 } = {}) {
  const { settings } = presets[id];
  const stats = { elapsed_time: { secs: hours * 3600 }, torrent_completion: completion };
  return preview(settings.workflow, { ...settings, stats }, ratio);
}

test('built-in presets have valid workflows that match their stop settings', () => {
  const limits = {
    target: ['stopAtRatioEnabled', 'stopAtRatio'],
    uploaded: ['stopAtUploadedEnabled', 'stopAtUploadedGB'],
    downloaded: ['stopAtDownloadedEnabled', 'stopAtDownloadedGB'],
    hours: ['stopAtSeedTimeEnabled', 'stopAtSeedTimeHours'],
  };
  for (const { id, settings } of Object.values(presets)) {
    assert.equal(validate(settings.workflow), '', id);
    const rules = settings.workflow.blocks.flatMap(block => block.conditions ?? [block]);
    for (const [metric, [enabled, value]] of Object.entries(limits)) {
      const rule = rules.find(item => item.metric === metric);
      assert.equal(settings[enabled], Boolean(rule), `${id} ${enabled}`);
      if (rule) assert.equal(settings[value], rule.value, `${id} ${value}`);
    }
  }
});

test('built-in presets take breaks until they reach a limit', () => {
  for (const [id, ratio] of [
    ['balanced', 2],
    ['fast', 3],
    ['stealth', 1.5],
    ['partial', 1.5],
  ]) {
    assert.match(run(id, { ratio: ratio - 0.1 }), /Seed .+, pause .+ h$/, id);
    assert.match(run(id, { ratio }), /Stop seeding$/, id);
  }
  assert.match(run('stealth', { hours: 96 }), /Stop seeding$/);
});

test('seedbox runs without breaks and partial finishes downloading first', () => {
  assert.match(run('seedbox', { ratio: 4 }), /Continue$/);
  assert.match(run('seedbox', { hours: 168 }), /Stop seeding$/);
  assert.match(run('partial', { ratio: 2, completion: 90 }), /Continue$/);
});
