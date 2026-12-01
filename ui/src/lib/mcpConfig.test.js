import assert from 'node:assert/strict';
import test from 'node:test';

import { maskSecret, tokenPreview } from './mcpConfig.js';

test('masks every occurrence of the secret', () => {
  const token = 'secret-token';
  const value = `Authorization: Bearer ${token}\nRepeat ${token}`;

  assert.equal(maskSecret(value, token), 'Authorization: Bearer ******\nRepeat ******');
  assert.equal(value.includes(token), true, 'the copied value must stay intact');
});

test('leaves values unchanged without a secret', () => {
  assert.equal(maskSecret('Bearer YOUR_AUTH_TOKEN', ''), 'Bearer YOUR_AUTH_TOKEN');
  assert.equal(maskSecret('Bearer YOUR_AUTH_TOKEN', null), 'Bearer YOUR_AUTH_TOKEN');
  assert.equal(maskSecret('Bearer YOUR_AUTH_TOKEN', undefined), 'Bearer YOUR_AUTH_TOKEN');
});

test('reveals a token only when visible', () => {
  assert.equal(tokenPreview('secret-token', false), '******');
  assert.equal(tokenPreview('secret-token', true), 'secret-token');
  assert.equal(tokenPreview('', true), 'Not available');
});
