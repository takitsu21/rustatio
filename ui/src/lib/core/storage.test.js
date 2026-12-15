import assert from 'node:assert/strict';
import test from 'node:test';

import { readStorageJson, removeStorageItem, writeStorageJson } from './storage.js';

function withLocalStorage(run) {
  const previous = globalThis.localStorage;
  const values = new Map();
  globalThis.localStorage = {
    getItem: key => (values.has(key) ? values.get(key) : null),
    setItem: (key, value) => values.set(key, String(value)),
    removeItem: key => values.delete(key),
  };
  try {
    run(values);
  } finally {
    globalThis.localStorage = previous;
  }
}

test('storage helpers serialize, parse and remove JSON values', () => {
  withLocalStorage(() => {
    writeStorageJson('settings', { enabled: true });
    assert.deepEqual(readStorageJson('settings', null), { enabled: true });
    removeStorageItem('settings');
    assert.equal(readStorageJson('settings', null), null);
  });
});

test('readStorageJson falls back on invalid JSON and missing storage', () => {
  withLocalStorage(values => {
    values.set('broken', '{');
    assert.deepEqual(readStorageJson('broken', { safe: true }), { safe: true });
  });

  const previous = globalThis.localStorage;
  delete globalThis.localStorage;
  try {
    assert.equal(readStorageJson('missing', 'fallback'), 'fallback');
  } finally {
    globalThis.localStorage = previous;
  }
});
