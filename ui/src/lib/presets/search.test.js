import assert from 'node:assert/strict';
import test from 'node:test';

import { groupPresets, matchesPreset } from './search.js';

const presets = {
  builtIn: [
    {
      id: 'balanced',
      name: 'Balanced Seeder',
      description: 'Good ratio building speed',
      settings: {
        selectedClient: 'qbittorrent',
        workflow: {
          name: 'Safe target',
          blocks: [
            { kind: 'update', next: 1 },
            { kind: 'condition', metric: 'ratio', op: '>=', value: 2, next: 2 },
            { kind: 'stop' },
          ],
        },
      },
    },
    {
      id: 'fast',
      name: 'Fast Seeder',
      description: 'Rapid ratio building',
      settings: { selectedClient: 'utorrent', workflow: null },
    },
  ],
  custom: [
    {
      id: 'custom-1',
      name: 'My private tracker',
      description: '',
      settings: { workflow: null },
    },
  ],
};

test('preset search matches metadata, clients, and workflow blocks', () => {
  assert.equal(matchesPreset(presets.builtIn[0], 'balanced'), true);
  assert.equal(matchesPreset(presets.builtIn[0], 'qbittorrent'), true);
  assert.equal(matchesPreset(presets.builtIn[0], 'stop seeding'), true);
  assert.equal(matchesPreset(presets.builtIn[0], 'utorrent'), false);
  assert.equal(matchesPreset(presets.builtIn[0], 'ratio private'), false);
  assert.equal(matchesPreset(presets.custom[0], '  PRIVATE  '), true);
  assert.equal(matchesPreset(presets.custom[0], ''), true);
});

test('preset filters group built-in, custom, and default presets', () => {
  assert.deepEqual(
    groupPresets(presets).map(group => [group.id, group.items.length]),
    [
      ['built', 2],
      ['custom', 1],
    ]
  );
  assert.deepEqual(
    groupPresets(presets, { filter: 'custom' }).map(group => group.id),
    ['custom']
  );
  assert.deepEqual(
    groupPresets(presets, { filter: 'default', defaultId: 'fast' })[0].items.map(item => item.id),
    ['fast']
  );
  assert.deepEqual(
    groupPresets(presets, { filter: 'built', query: 'rapid' })[0].items.map(item => item.id),
    ['fast']
  );
  assert.deepEqual(
    groupPresets(presets, { query: 'missing' }).map(group => group.items.length),
    [0, 0]
  );
});
