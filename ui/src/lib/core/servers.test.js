import assert from 'node:assert/strict';
import test, { beforeEach } from 'node:test';
import {
  getActiveServer,
  listServers,
  normalizeServerUrl,
  removeServer,
  saveServer,
  setActiveServer,
} from './servers.js';

beforeEach(() => {
  const values = new Map();
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: {
      getItem: key => values.get(key) ?? null,
      setItem: (key, value) => values.set(key, value),
      removeItem: key => values.delete(key),
    },
  });
});

test('normalizes addresses and keeps a reverse proxy sub-path', () => {
  assert.equal(normalizeServerUrl(' 192.168.1.10:8080 '), 'http://192.168.1.10:8080');
  assert.equal(normalizeServerUrl('localhost:8080/'), 'http://localhost:8080');
  assert.equal(normalizeServerUrl('[::1]:8080'), 'http://[::1]:8080');
  assert.equal(
    normalizeServerUrl('HTTPS://NAS.example.com/rustatio//?a=1#b'),
    'https://nas.example.com/rustatio'
  );
});

test('rejects addresses it cannot use', () => {
  for (const input of ['', '   ', 'ftp://nas', 'http://', 'not a host', 'http://me:pw@nas']) {
    assert.throws(() => normalizeServerUrl(input), Error, input);
  }
});

test('adds, updates and activates servers', () => {
  const nas = saveServer({ name: 'NAS', url: 'http://nas', token: 'secret' });
  const vps = saveServer({ name: 'VPS', url: 'http://vps', token: '' });
  assert.equal(getActiveServer(), null);
  assert.equal(vps.token, null);

  setActiveServer(nas.id);
  saveServer({ ...nas, name: 'Home' });
  assert.equal(getActiveServer().name, 'Home');
  assert.deepEqual(
    listServers().map(server => server.name),
    ['Home', 'VPS']
  );

  setActiveServer(null);
  assert.equal(getActiveServer(), null);
});

test('removing the active server falls back to this computer', () => {
  const nas = saveServer({ name: 'NAS', url: 'http://nas' });
  const vps = saveServer({ name: 'VPS', url: 'http://vps' });
  setActiveServer(nas.id);
  removeServer(vps.id);
  assert.equal(getActiveServer().id, nas.id);
  removeServer(nas.id);
  assert.equal(getActiveServer(), null);
  assert.deepEqual(listServers(), []);
});
