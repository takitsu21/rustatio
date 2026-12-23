import assert from 'node:assert/strict';
import test from 'node:test';
import { getServerVersion, testServer } from '../api.js';

const server =
  (enabled, verify = 200) =>
  async url =>
    url.endsWith('/api/auth/status')
      ? Response.json({ success: true, data: { auth_enabled: enabled } })
      : new Response('{}', { status: verify });

test('reports which field stops a server from connecting', async t => {
  t.mock.method(console, 'warn', () => {});
  const check = async (token, fetcher) => (await testServer('http://nas', token, fetcher))?.field;

  assert.equal(await check(null, server(false)), undefined);
  assert.equal(await check('good', server(true)), undefined);
  assert.equal(await check(null, server(true)), 'token');
  assert.equal(await check('bad', server(true, 401)), 'token');
  assert.equal(await check('good', server(true, 502)), 'url');
  assert.equal(await check(null, async () => new Response('<html>')), 'url');
  assert.equal(await check(null, () => Promise.reject(new Error('refused'))), 'url');
});

test('checks the token against, and returns, the address it was redirected to', async () => {
  const requested = [];
  const result = await testServer('http://nas/app', 'good', async url => {
    requested.push(url);
    const response = await server(true)(url);
    Object.defineProperty(response, 'url', { value: url.replace('http://', 'https://') });
    return response;
  });

  assert.deepEqual(result, { url: 'https://nas/app' });
  assert.deepEqual(requested, [
    'http://nas/app/api/auth/status',
    'https://nas/app/api/auth/verify',
  ]);
});

test('refuses to follow a redirect to another server', async () => {
  const redirect = async (from, to) => {
    const requested = [];
    const result = await testServer(from, 'secret', async url => {
      requested.push(url);
      const response = await server(true)(url);
      Object.defineProperty(response, 'url', { value: url.replace(from, to) });
      return response;
    });
    return { field: result.field, requests: requested.length };
  };
  const refused = { field: 'url', requests: 1 };

  assert.deepEqual(await redirect('http://nas', 'http://evil'), refused);
  assert.deepEqual(await redirect('http://nas', 'https://evil'), refused);
  assert.deepEqual(await redirect('https://nas', 'http://nas'), refused);
  assert.deepEqual(await redirect('http://nas', 'http://nas:9000'), refused);
  assert.equal((await redirect('http://nas:8080', 'https://nas')).field, undefined);
  assert.equal((await redirect('http://nas', 'http://nas/app')).field, undefined);
});

test('reads the version of current, older and unreachable servers', async () => {
  const version = body => getServerVersion('http://nas', async () => new Response(body));
  const offline = { online: false, version: null };

  assert.deepEqual(await version('{"data":{"auth_enabled":true,"version":"1.2.3"}}'), {
    online: true,
    version: '1.2.3',
  });
  assert.deepEqual(await version('{"data":{"auth_enabled":true}}'), {
    online: true,
    version: null,
  });
  assert.deepEqual(await version('<html>'), offline);
  assert.deepEqual(await version('null'), offline);
  assert.deepEqual(
    await getServerVersion('http://nas', () => Promise.reject(new Error('refused'))),
    offline
  );
});
