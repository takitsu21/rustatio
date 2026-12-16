import assert from 'node:assert/strict';
import test from 'node:test';

import { groupTips } from './tips.js';

test('detection tips group by severity and keep their order', () => {
  const tips = [
    { title: 'Critical one', importance: 'critical' },
    { title: 'Important one', importance: 'high' },
    { title: 'Recommended one', importance: 'medium' },
    { title: 'Important two', importance: 'high' },
  ];
  assert.deepEqual(
    groupTips(tips).map(group => [group.id, group.title, group.items.map(tip => tip.title)]),
    [
      ['critical', 'Critical', ['Critical one']],
      ['high', 'Important', ['Important one', 'Important two']],
      ['medium', 'Recommended', ['Recommended one']],
    ]
  );
  assert.deepEqual(
    groupTips([{ title: 'Only recommended', importance: 'medium' }]).map(g => g.id),
    ['medium']
  );
  assert.deepEqual(groupTips([]), []);
});
