import test from 'node:test';
import assert from 'node:assert/strict';
import { canLink, insertLink } from './links.js';
import { graph, serialize, validate } from './workflow.js';

const flow = {
  name: 'Ratio',
  blocks: [
    { kind: 'update', next: 1 },
    { kind: 'condition', metric: 'ratio', op: '>=', value: 1.15, next: 2, otherwise: 3 },
    { kind: 'stop' },
    { kind: 'idle' },
  ],
};

test('only the dragged link can relinquish its input or output', () => {
  const { edges } = graph(flow);
  const yes = edges[1];
  assert.ok(canLink(edges, '1', 'next', '4', yes));
  assert.ok(canLink(edges, '4', 'next', '2', yes));
  assert.ok(!canLink(edges, '1', 'otherwise', '2', yes));
  assert.ok(!canLink(edges, '1', 'next', '3', yes));
  assert.ok(!canLink(edges, '1', 'next', '0', yes));
});

test('rejects cycles even in disconnected branches', () => {
  const edges = graph(flow).edges.slice(1);
  assert.ok(!canLink(edges, '2', 'next', '1'));
  assert.ok(!canLink(edges, '2', 'next', '2'));
});

test('inserting AND on either branch keeps its destination and sibling intact', () => {
  for (const port of ['next', 'otherwise']) {
    const { nodes, edges } = graph(flow);
    const conditions = [flow.blocks[1], { metric: 'seeders', op: '>', value: 0 }];
    nodes.push({ id: '4', data: { kind: 'and', conditions }, position: { x: 0, y: 0 } });
    const link = edges.find(e => e.id === `1-${port}`);
    const result = serialize('Ratio', nodes, insertLink(edges, link, '4'));
    assert.equal(result.blocks[1][port], 4);
    assert.equal(result.blocks[4].next, Number(link.target));
    assert.ok(!validate(result));
    assert.deepEqual(
      serialize('Ratio', nodes.slice(0, 4), edges).blocks[1][port],
      Number(link.target)
    );
  }
});
