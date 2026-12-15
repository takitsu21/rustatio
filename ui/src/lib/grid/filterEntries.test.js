import assert from 'node:assert/strict';
import test from 'node:test';

import { compareFilterEntries } from './filterEntries.js';

test('compareFilterEntries sorts by count descending then label ascending', () => {
  const entries = [
    { label: 'zeta', count: 2 },
    { label: 'alpha', count: 1 },
    { label: 'beta', count: 2 },
  ].sort(compareFilterEntries);

  assert.deepEqual(
    entries.map(entry => entry.label),
    ['beta', 'zeta', 'alpha']
  );
});
