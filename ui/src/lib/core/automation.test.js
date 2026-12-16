import assert from 'node:assert/strict';
import test from 'node:test';

import { automationOptions, automationTarget, automationValue } from './automation.js';

test('default automation helpers handle missing workflow defaults', () => {
  const choices = [{ name: 'Mine' }];
  assert.equal(automationValue({ disabled: true, default: { name: 'Mine' } }), 'none');
  assert.equal(automationValue({ disabled: false, default: null }), 'preset');
  assert.equal(automationValue({ disabled: false, default: { name: 'Missing' } }), 'flow:Missing');
  assert.deepEqual(
    automationOptions(choices, { default: { name: 'Missing' } }).map(option => option.value),
    ['preset', 'none', 'flow:Mine', 'flow:Missing']
  );
  assert.deepEqual(automationOptions(choices, { default: { name: 'Mine' } }).length, 3);
  assert.deepEqual(automationTarget('none', choices), { flow: null, disabled: true });
  assert.deepEqual(automationTarget('preset', choices), { flow: null, disabled: false });
  assert.deepEqual(automationTarget('flow:Mine', choices), {
    flow: { name: 'Mine' },
    disabled: false,
  });
  assert.deepEqual(automationTarget('flow:Missing', choices), { flow: null, disabled: false });
});
