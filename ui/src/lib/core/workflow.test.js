import assert from 'node:assert/strict';
import test from 'node:test';

import {
  activeFlow,
  changeBlock,
  convert,
  defaultCycle,
  describe,
  graph,
  impact,
  label,
  matchesWorkflow,
  outline,
  preview,
  removeBlocks,
  revise,
  serialize,
  templates,
  validate,
} from './workflow.js';

function branchFlow() {
  return {
    name: 'Limited',
    blocks: [
      { kind: 'update', next: 3 },
      { kind: 'idle' },
      { kind: 'stop' },
      { kind: 'condition', metric: 'ratio', op: '>=', value: 2, next: 2, otherwise: 1 },
    ],
  };
}

function targetFlow(op, value) {
  return {
    blocks: [
      { kind: 'update', next: 1 },
      { kind: 'condition', metric: 'target', op, value, next: 2, otherwise: 3 },
      { kind: 'stop' },
      { kind: 'idle' },
    ],
  };
}

test('outline and search summarize workflow branches', () => {
  const flow = branchFlow();
  const { path, branches } = outline(flow);
  assert.deepEqual(
    path.map(block => block.kind),
    ['update', 'condition']
  );
  assert.deepEqual(
    branches.map(branch => [branch.label, branch.block.kind]),
    [
      ['Yes', 'stop'],
      ['No', 'idle'],
    ]
  );
  delete flow.blocks[3].next;
  assert.deepEqual(
    outline(flow).branches.map(branch => branch.label),
    ['No']
  );
  assert.equal(matchesWorkflow(flow, ' RATIO '), true);
  assert.equal(matchesWorkflow(flow, 'limited'), true);
  assert.equal(matchesWorkflow(flow, 'seeders'), false);
});

test('preview routes groups and evaluates metric boundaries', () => {
  const conditions = [
    { metric: 'ratio', op: '>=', value: 2 },
    { metric: 'seeders', op: '>', value: 10 },
  ];
  const grouped = {
    blocks: [
      { kind: 'update', next: 1 },
      { kind: 'or', conditions, next: 2, otherwise: 3 },
      { kind: 'and', conditions, next: 4, otherwise: 5 },
      { kind: 'idle' },
      { kind: 'stop' },
      { kind: 'upload', value: 10 },
    ],
  };
  assert.match(preview(grouped, { stats: { seeders: 10 } }, 1), /Idle$/);
  assert.match(preview(grouped, { stats: { seeders: 10 } }, 2), /Set upload/);
  assert.match(preview(grouped, { stats: { seeders: 11 } }, 2), /Stop seeding$/);

  const points = {
    ratio: offset => ({ value: 2, ratio: 2 + offset * 0.01, stats: {} }),
    uploaded: offset => ({
      value: 2,
      ratio: 2,
      stats: { uploaded: 2 * 2 ** 30 + offset * 1024 },
    }),
    downloaded: offset => ({
      value: 2,
      ratio: 2,
      stats: { downloaded: 2 * 2 ** 30 + offset * 1024 },
    }),
    hours: offset => ({ value: 2, ratio: 2, stats: { elapsed_time: { secs: 7200 + offset } } }),
    seed_hours: offset => ({
      value: 2,
      ratio: 2,
      stats: { total_seed_time: { secs: 7200 + offset } },
    }),
    seeders: offset => ({ value: 10, ratio: 2, stats: { seeders: 10 + offset } }),
    leechers: offset => ({ value: 10, ratio: 2, stats: { leechers: 10 + offset } }),
    completion: offset => ({ value: 50, ratio: 2, stats: { torrent_completion: 50 + offset } }),
  };
  const operators = {
    '>=': [false, true, true],
    '<=': [true, true, false],
    '>': [false, false, true],
    '<': [true, false, false],
  };
  for (const [metric, point] of Object.entries(points)) {
    for (const [op, expected] of Object.entries(operators)) {
      for (const offset of [-1, 0, 1]) {
        const data = point(offset);
        const flow = {
          blocks: [
            { kind: 'update', next: 1 },
            { kind: 'condition', metric, op, value: data.value, next: 2, otherwise: 3 },
            { kind: 'stop' },
            { kind: 'idle' },
          ],
        };
        const result = preview(flow, { stats: data.stats }, data.ratio);
        assert.equal(
          result.endsWith('Stop seeding'),
          expected[offset + 1],
          `${metric} ${op} at offset ${offset}`
        );
      }
    }
  }
});

test('preview applies target thresholds and fallback', () => {
  const effective = { stopAtRatioEnabled: true, stopAtRatio: 2, effectiveStopAtRatio: 1.8 };
  const target = { stopAtRatioEnabled: true, stopAtRatio: 2, effectiveStopAtRatio: 2 };
  for (const [op, ratio, instance, stops] of [
    ['>=', 1.9985, target, false],
    ['>=', 1.999, target, true],
    ['<=', 2, target, true],
    ['<=', 2.001, target, false],
    ['<', 1.999, target, true],
    ['<', 2, target, false],
    ['>', 1.999, target, false],
    ['>', 2.001, target, true],
    ['>=', 1.799, effective, false],
    ['>=', 1.8 - 0.001, effective, true],
    ['>=', 1.997, {}, false],
    ['>=', 1.999, {}, true],
  ]) {
    const flow = targetFlow(op, instance.stopAtRatioEnabled ? 99 : 2);
    assert.equal(preview(flow, instance, ratio).endsWith('Stop seeding'), stops, `${op} ${ratio}`);
  }
});

test('validate rejects invalid groups and terminal outputs while delete_file stays terminal', () => {
  const conditions = [
    { metric: 'ratio', op: '>=', value: 2 },
    { metric: 'seeders', op: '>', value: 10 },
  ];
  const group = {
    name: 'Invalid',
    blocks: [{ kind: 'update', next: 1 }, { kind: 'or', conditions, next: 2 }, { kind: 'stop' }],
  };
  conditions[1].value = -1;
  assert.ok(validate(group));
  conditions.length = 0;
  assert.ok(validate(group));

  const file = {
    name: 'Cleanup',
    blocks: [{ kind: 'update', next: 1 }, { kind: 'delete_file' }],
  };
  assert.equal(validate(file), '');
  assert.equal(label(file.blocks[1]), 'Delete .torrent file');
  assert.deepEqual(impact(file), { file: true, instance: true });
  assert.match(preview(file, {}, 1), /Delete \.torrent file$/);
  assert.ok(
    validate({
      ...file,
      blocks: [file.blocks[0], { ...file.blocks[1], next: 2 }, { kind: 'stop' }],
    })
  );
});

test('cycle is terminal and its ranges are validated', () => {
  const flow = block => ({ name: 'Cycle', blocks: [{ kind: 'update', next: 1 }, block] });
  const cycle = { kind: 'cycle', ...defaultCycle };
  assert.equal(validate(flow(cycle)), '');
  assert.equal(label(cycle), 'Seed 3–6 h, pause 1–3 h');
  assert.equal(label({ ...cycle, seed_max: 3 }), 'Seed 3 h, pause 1–3 h');
  assert.match(preview(flow(cycle), {}, 1), /Seed 3–6 h, pause 1–3 h$/);
  for (const invalid of [
    { seed_min: 7 },
    { pause_min: 0 },
    { pause_max: 8761 },
    { seed_min: NaN },
    { seed_max: undefined },
  ])
    assert.match(validate(flow({ ...cycle, ...invalid })), /From no higher than To/);
  const linked = flow({ ...cycle, next: 2 });
  linked.blocks.push({ kind: 'stop' });
  assert.equal(validate(linked), 'Invalid connection.');
  const { nodes, edges } = graph(flow(cycle));
  assert.equal(serialize('Cycle', nodes, edges).blocks[1].pause_max, 3);
});

test('activeFlow and changeBlock keep converted workflows independent', () => {
  assert.equal(activeFlow({}), null);
  const instance = { stopAtRatioEnabled: true, stopAtRatio: 2, postStopAction: 'idle' };
  const flow = activeFlow(instance);
  assert.equal(flow.blocks[1].metric, 'target');
  const edited = changeBlock(flow, 1, '<', 1.5);
  assert.equal(edited.blocks[1].metric, 'ratio');
  assert.equal(flow.blocks[1].value, 2);
  assert.equal(activeFlow({ ...instance, workflow: edited }), edited);
  assert.match(preview(edited, instance, 1.4), /Yes → Idle$/);
});

test('convert chains alternative rules and preserves the selected action', () => {
  const instance = {
    stopAtRatioEnabled: true,
    stopAtRatio: 2,
    effectiveStopAtRatio: 1.9,
    stopAtUploadedEnabled: true,
    stopAtUploadedGB: 3,
    postStopAction: 'delete_instance',
  };
  const flow = convert(instance);
  const { nodes, edges } = graph(flow);
  const saved = serialize(flow.name, nodes, edges);
  assert.equal(validate(saved), '');
  assert.match(preview(saved, instance, 1.9), /Yes → Delete instance$/);
  assert.match(preview(saved, instance, 1.8), /No → Continue$/);
  assert.match(
    preview(saved, { ...instance, stats: { uploaded: 3 * 2 ** 30 } }, 1.8),
    /No → Uploaded .*Yes → Delete instance$/
  );
  assert.ok(validate(serialize(flow.name, nodes, edges.slice(1))));
});

test('graph layout and removeBlocks preserve editor state', () => {
  const flow = convert({
    stopAtRatioEnabled: true,
    stopAtRatio: 2,
    stopAtUploadedEnabled: true,
    stopAtUploadedGB: 5,
  });
  const positions = flow.blocks.map(block => ({ x: block.x, y: block.y }));
  const { nodes, edges } = graph(flow, true);
  assert.ok(nodes[2].position.x < nodes[3].position.x);
  assert.equal(nodes[2].position.y, nodes[3].position.y);
  assert.deepEqual(
    flow.blocks.map(block => ({ x: block.x, y: block.y })),
    positions
  );
  const imported = graph({
    name: flow.name,
    blocks: flow.blocks.map(block => ({ ...block, x: 0, y: 0 })),
  });
  assert.ok(imported.nodes[1].position.x > imported.nodes[0].position.x);

  const result = removeBlocks(nodes, edges, [nodes[0], nodes[3], nodes[4]]);
  const saved = serialize(flow.name, result.nodes, result.edges);
  assert.equal(validate(saved), '');
  assert.deepEqual(
    saved.blocks.map(block => block.kind),
    ['update', 'condition', 'idle']
  );
  assert.equal(edges.length, 4);
});

test('templates are valid and preview their branches', () => {
  assert.deepEqual(
    templates.map(flow => flow.name),
    ['Ratio target 2', 'Stop at uploaded amount', 'One day of seeding', 'Ratio safety net']
  );
  assert.equal(describe(templates[0]), 'Ratio >= 2 → Stop seeding');
  assert.equal(describe(templates[1]), 'Uploaded (GiB) >= 10 → Stop seeding');
  assert.equal(describe(templates[2]), 'Session hours >= 24 → Stop seeding');
  assert.equal(describe(templates[3]), '2 conditions · 2 actions');
  assert.equal(templates[3].blocks.length, 5);
  assert.ok(templates[3].blocks.every(block => !['upload', 'download'].includes(block.kind)));
  for (const template of templates) assert.equal(validate(template), '');

  assert.match(preview(templates[3], { stats: { uploaded: 30 * 2 ** 30 } }, 1), /Stop seeding$/);
  assert.match(
    preview(templates[3], { stats: { elapsed_time: { secs: 24 * 3600 } } }, 1.5),
    /Session hours >= 24: Yes → Stop seeding$/
  );
  assert.match(
    preview(templates[3], { stats: { elapsed_time: { secs: 0 } } }, 1.2),
    /Session hours >= 24: No → Continue$/
  );
});

test('revise snapshots defaults and rejects duplicate names', () => {
  const first = convert({});
  const library = { items: [first], default: first };
  const renamed = revise(library, first.name, { ...first, name: 'Personal' });
  assert.equal(renamed.default.name, 'Personal');
  assert.equal(first.name, 'Stop at ratio');
  assert.throws(() => revise(renamed, null, { ...first, name: 'personal' }), /unique/);
  assert.throws(() => revise(renamed, null, templates[0]), /unique/);
  const deleted = revise(renamed, 'Personal', null);
  assert.equal(deleted.default, null);
  assert.deepEqual(deleted.items, []);
  assert.equal(renamed.items.length, 1);
});
