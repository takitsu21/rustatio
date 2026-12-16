import assert from 'node:assert/strict';
import test from 'node:test';
import { getServerUpdate } from '../api.js';

test('server requests preserve plain-text errors and JSON authentication failures', async t => {
  const storage = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: { getItem: () => null },
  });
  t.after(() => {
    if (storage) Object.defineProperty(globalThis, 'localStorage', storage);
    else delete globalThis.localStorage;
  });
  const message = 'Failed to deserialize the JSON body: unknown variant `or`';
  const fetch = t.mock.method(
    globalThis,
    'fetch',
    async () => new Response(message, { status: 422 })
  );
  await assert.rejects(getServerUpdate(), { message });
  fetch.mock.mockImplementation(async () => Response.json({ error: 'Expired' }, { status: 401 }));
  await assert.rejects(getServerUpdate(), {
    message: 'Expired',
    authRequired: true,
    statusCode: 401,
  });
});
