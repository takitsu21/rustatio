import test from 'node:test';
import assert from 'node:assert/strict';
import { groupOptions } from './selectOptions.js';

test('groupOptions returns an empty list for no options', () => {
  assert.deepEqual(groupOptions(), []);
  assert.deepEqual(groupOptions([]), []);
});

test('groupOptions keeps ungrouped options together without a label', () => {
  const options = [
    { value: 'a', label: 'A' },
    { value: 'b', label: 'B' },
  ];

  assert.deepEqual(groupOptions(options), [{ name: '', options }]);
});

test('groupOptions preserves option and group order', () => {
  const options = [
    { value: 'system', label: 'Automatic', group: 'Default' },
    { value: 'light', label: 'Light', group: 'Default' },
    { value: 'latte', label: 'Catppuccin Latte', group: 'Catppuccin' },
    { value: 'mocha', label: 'Catppuccin Mocha', group: 'Catppuccin' },
  ];

  assert.deepEqual(groupOptions(options), [
    {
      name: 'Default',
      options: [
        { value: 'system', label: 'Automatic', group: 'Default' },
        { value: 'light', label: 'Light', group: 'Default' },
      ],
    },
    {
      name: 'Catppuccin',
      options: [
        { value: 'latte', label: 'Catppuccin Latte', group: 'Catppuccin' },
        { value: 'mocha', label: 'Catppuccin Mocha', group: 'Catppuccin' },
      ],
    },
  ]);
});

test('groupOptions starts a new group when a label repeats non-consecutively', () => {
  const options = [
    { value: 'a', label: 'A', group: 'First' },
    { value: 'b', label: 'B', group: 'Second' },
    { value: 'c', label: 'C', group: 'First' },
  ];

  assert.deepEqual(
    groupOptions(options).map(group => group.name),
    ['First', 'Second', 'First']
  );
});
