import test from 'node:test';
import assert from 'node:assert/strict';

import { getHue } from './hue.js';

test('getHue is stable for the same label', () => {
  assert.equal(getHue('tracker.example.net'), getHue('tracker.example.net'));
});

test('getHue spreads labels over several hues', () => {
  const hues = new Set(['linux', 'seedbox', 'media', 'books', 'archives'].map(getHue));
  assert.ok(hues.size > 1);
});

test('getHue handles missing labels', () => {
  for (const label of [undefined, null, '']) assert.ok(Number.isFinite(getHue(label)));
});
