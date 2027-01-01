import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  customName,
  defaultPortFor,
  describeProxy,
  emptyProxyForm,
  errorText,
  formFromSettings,
  formatProxyUrl,
  parseProxyUrl,
  portAfterTypeChange,
  proxyFromForm,
  proxyUsage,
  settingsFromForm,
  sharedProxy,
  validateProxyForm,
  withProxy,
  withoutProxy,
} from './proxy.js';

test('empty form defaults to a disabled SOCKS5 proxy with hostname lookup', () => {
  assert.deepEqual(emptyProxyForm(), {
    enabled: false,
    type: 'socks5',
    host: '',
    port: '1080',
    resolveHostnameViaProxy: true,
    authentication: false,
    username: '',
    password: '',
  });
});

test('defaultPortFor falls back to 1080 for unknown types', () => {
  assert.equal(defaultPortFor('socks5'), 1080);
  assert.equal(defaultPortFor('unknown'), 1080);
});

test('formatProxyUrl maps types and hostname lookup to schemes', () => {
  const base = { ...emptyProxyForm(), host: 'proxy.local', port: '1080' };
  assert.equal(
    formatProxyUrl({ ...base, type: 'socks5', resolveHostnameViaProxy: true }),
    'socks5h://proxy.local:1080'
  );
  assert.equal(
    formatProxyUrl({ ...base, type: 'socks5', resolveHostnameViaProxy: false }),
    'socks5://proxy.local:1080'
  );
  assert.equal(
    formatProxyUrl({ ...base, type: 'socks4', resolveHostnameViaProxy: true }),
    'socks4a://proxy.local:1080'
  );
  assert.equal(
    formatProxyUrl({ ...base, type: 'socks4', resolveHostnameViaProxy: false }),
    'socks4://proxy.local:1080'
  );
});

test('parseProxyUrl maps schemes back to form fields', () => {
  assert.deepEqual(parseProxyUrl('socks5h://proxy.local:1080'), {
    type: 'socks5',
    host: 'proxy.local',
    port: '1080',
    resolveHostnameViaProxy: true,
  });
  assert.deepEqual(parseProxyUrl('socks5://proxy.local:1080'), {
    type: 'socks5',
    host: 'proxy.local',
    port: '1080',
    resolveHostnameViaProxy: false,
  });
  assert.deepEqual(parseProxyUrl('socks4a://proxy.local:1080'), {
    type: 'socks4',
    host: 'proxy.local',
    port: '1080',
    resolveHostnameViaProxy: true,
  });
  assert.deepEqual(parseProxyUrl('socks4://proxy.local:1080'), {
    type: 'socks4',
    host: 'proxy.local',
    port: '1080',
    resolveHostnameViaProxy: false,
  });
});

test('parseProxyUrl handles missing URL and missing port', () => {
  assert.deepEqual(parseProxyUrl(''), {});
  assert.deepEqual(parseProxyUrl(null), {});
  assert.deepEqual(parseProxyUrl('socks5://proxy.local'), {
    type: 'socks5',
    host: 'proxy.local',
    port: '1080',
    resolveHostnameViaProxy: false,
  });
});

test('parseProxyUrl keeps credentials embedded in the URL', () => {
  assert.deepEqual(parseProxyUrl('socks4a://user:pass@proxy.local:1080'), {
    type: 'socks4',
    host: 'proxy.local',
    port: '1080',
    resolveHostnameViaProxy: true,
    username: 'user',
    password: 'pass',
  });
  assert.deepEqual(parseProxyUrl('socks5h://us%65r:pa%40ss@proxy.local:1080'), {
    type: 'socks5',
    host: 'proxy.local',
    port: '1080',
    resolveHostnameViaProxy: true,
    username: 'user',
    password: 'pa@ss',
  });
});

test('formFromSettings falls back to credentials embedded in the URL', () => {
  const form = formFromSettings({
    enabled: true,
    url: 'socks5h://alice:secret@proxy.local:1080',
    username: null,
    password: null,
  });
  assert.equal(form.authentication, true);
  assert.equal(form.username, 'alice');
  assert.equal(form.password, 'secret');
  assert.equal(form.type, 'socks5');
  assert.equal(form.host, 'proxy.local');
  assert.equal(form.port, '1080');
});

test('formFromSettings prefers explicit credentials over URL credentials', () => {
  const form = formFromSettings({
    enabled: true,
    url: 'socks5h://urluser:urlpass@proxy.local:1080',
    username: 'user',
    password: 'pass',
  });
  assert.equal(form.username, 'user');
  assert.equal(form.password, 'pass');
});

test('formFromSettings reads enabled flag and credentials', () => {
  const form = formFromSettings({
    enabled: true,
    url: 'socks5h://proxy.local:1080',
    username: 'user',
    password: 'pass',
  });
  assert.equal(form.enabled, true);
  assert.equal(form.type, 'socks5');
  assert.equal(form.host, 'proxy.local');
  assert.equal(form.port, '1080');
  assert.equal(form.authentication, true);
  assert.equal(form.username, 'user');
  assert.equal(form.password, 'pass');
});

test('formFromSettings keeps authentication off without credentials', () => {
  const form = formFromSettings({ enabled: true, url: 'socks5h://proxy.local:1080' });
  assert.equal(form.authentication, false);
  assert.equal(form.username, '');
  assert.equal(form.password, '');
});

test('settingsFromForm drops credentials when authentication is disabled', () => {
  const form = {
    ...emptyProxyForm(),
    enabled: true,
    host: 'proxy.local',
    username: 'user',
    password: 'pass',
    authentication: false,
  };
  assert.deepEqual(settingsFromForm(form), {
    enabled: true,
    url: 'socks5h://proxy.local:1080',
    username: null,
    password: null,
  });
});

test('settingsFromForm keeps credentials when authentication is enabled', () => {
  const form = {
    ...emptyProxyForm(),
    enabled: true,
    host: 'proxy.local',
    authentication: true,
    username: 'user',
    password: 'pass',
  };
  assert.deepEqual(settingsFromForm(form), {
    enabled: true,
    url: 'socks5h://proxy.local:1080',
    username: 'user',
    password: 'pass',
  });
});

test('validateProxyForm skips validation when the proxy is disabled', () => {
  assert.equal(validateProxyForm(emptyProxyForm()), null);
});

test('validateProxyForm requires a host and a valid port', () => {
  const enabled = { ...emptyProxyForm(), enabled: true };
  assert.equal(validateProxyForm(enabled).field, 'host');
  assert.equal(validateProxyForm({ ...enabled, host: 'proxy.local', port: '0' }).field, 'port');
  assert.equal(validateProxyForm({ ...enabled, host: 'proxy.local', port: '70000' }).field, 'port');
  assert.equal(validateProxyForm({ ...enabled, host: 'proxy.local', port: '1080' }), null);
});

test('validateProxyForm requires a username when authentication is enabled', () => {
  const form = {
    ...emptyProxyForm(),
    enabled: true,
    host: 'proxy.local',
    port: '1080',
    authentication: true,
  };
  assert.equal(validateProxyForm(form).field, 'username');
  assert.equal(validateProxyForm({ ...form, username: 'user' }), null);
});

test('form and settings round trip preserves fields', () => {
  const form = {
    ...emptyProxyForm(),
    enabled: true,
    type: 'socks4',
    host: 'proxy.local',
    port: '9050',
    resolveHostnameViaProxy: false,
    authentication: true,
    username: 'user',
    password: 'pass',
  };
  assert.deepEqual(formFromSettings(settingsFromForm(form)), form);
});

test('HTTP proxy round trip keeps the port, including port 80', () => {
  for (const port of ['80', '3128', '8080']) {
    const form = { ...emptyProxyForm(), enabled: true, type: 'http', host: 'proxy.local', port };
    const settings = settingsFromForm(form);
    assert.equal(settings.url, `http://proxy.local:${port}`);
    assert.deepEqual(formFromSettings(settings), form);
  }
  assert.equal(parseProxyUrl('http://proxy.local').port, '80');
});

test('changing the type replaces a default port but keeps a custom one', () => {
  assert.equal(portAfterTypeChange('1080', 'socks5', 'http'), '8080');
  assert.equal(portAfterTypeChange('8080', 'http', 'socks4'), '1080');
  assert.equal(portAfterTypeChange('', 'socks5', 'http'), '8080');
  assert.equal(portAfterTypeChange('3128', 'socks5', 'http'), '3128');
});

test('errorText passes through string errors from Tauri', () => {
  assert.equal(
    errorText('Proxy request failed: connection refused'),
    'Proxy request failed: connection refused'
  );
});

test('errorText reads Error messages', () => {
  assert.equal(errorText(new Error('boom')), 'boom');
});

test('errorText falls back for empty or unknown errors', () => {
  assert.equal(errorText(''), 'Unknown error');
  assert.equal(errorText(null), 'Unknown error');
  assert.equal(errorText(undefined), 'Unknown error');
  assert.equal(errorText({}), 'Unknown error');
});

test('proxies are described without their credentials', () => {
  assert.equal(describeProxy('socks5h://10.0.0.2:1080'), 'SOCKS5 10.0.0.2:1080');
  assert.equal(describeProxy('http://user:secret@proxy.test:8080'), 'HTTP proxy.test:8080');
  assert.equal(describeProxy('nonsense'), 'Invalid proxy');
  assert.equal(describeProxy('http://alice:secret@'), 'Invalid proxy');
});

test('credentials pasted into the host never become a proxy name', () => {
  const form = { ...emptyProxyForm(), enabled: true, host: 'alice:secret@proxy.local' };
  assert.equal(validateProxyForm(form)?.field, 'host');
  assert.equal(proxyFromForm('a', '', form).name, 'proxy.local:1080');
  assert.equal(validateProxyForm({ ...form, host: '[::1]' }), null);
});

test('a proxy without a name is called by its address', () => {
  const form = { ...emptyProxyForm(), enabled: true, host: ' 10.0.0.2 ' };
  const proxy = proxyFromForm('a', ' ', form);
  assert.deepEqual(proxy, {
    id: 'a',
    name: '10.0.0.2:1080',
    url: 'socks5h://10.0.0.2:1080',
    username: null,
    password: null,
  });
  assert.equal(proxyFromForm('a', ' Home ', form).name, 'Home');
  assert.match(proxyFromForm(undefined, '', form).id, /^proxy-\d+$/);
});

test('an address used as the name follows the proxy when it is edited', () => {
  const form = { ...emptyProxyForm(), enabled: true, host: '10.0.0.2' };
  const unnamed = proxyFromForm('a', '', form);
  assert.equal(customName(unnamed), '');
  const moved = proxyFromForm('a', customName(unnamed), { ...form, host: '10.0.0.3' });
  assert.equal(moved.name, '10.0.0.3:1080');
  assert.equal(customName(proxyFromForm('a', 'Home', form)), 'Home');
  assert.equal(customName({}), '');
});

test('IPv6 addresses work with or without brackets', () => {
  const form = { ...emptyProxyForm(), enabled: true };
  for (const host of ['::1', '[::1]']) {
    assert.equal(validateProxyForm({ ...form, host }), null);
    assert.equal(formatProxyUrl({ ...form, host }), 'socks5h://[::1]:1080');
  }
  for (const host of ['1:2:3', 'proxy.local:8080', 'alice:secret:extra']) {
    assert.equal(validateProxyForm({ ...form, host })?.field, 'host', host);
  }
});

test('international hosts are saved in their ASCII form', () => {
  const form = { ...emptyProxyForm(), enabled: true, host: 'münchen.example' };
  assert.equal(validateProxyForm(form), null);
  assert.equal(formatProxyUrl(form), 'socks5h://xn--mnchen-3ya.example:1080');
  assert.equal(describeProxy(formatProxyUrl(form)), 'SOCKS5 xn--mnchen-3ya.example:1080');
  for (const host of ['münchen.example/a', 'ü@proxy.local', 'münchen.example:8080']) {
    assert.equal(validateProxyForm({ ...form, host })?.field, 'host', host);
  }
});

test('proxies are added, replaced and removed in the pool', () => {
  const pool = { revision: 3, spread_new: true, proxies: [{ id: 'a', name: 'A' }] };
  const added = withProxy(pool, { id: 'b', name: 'B' });
  assert.deepEqual(
    added.proxies.map(item => item.name),
    ['A', 'B']
  );
  assert.deepEqual(
    withProxy(added, { id: 'a', name: 'A2' }).proxies.map(item => item.name),
    ['A2', 'B']
  );
  assert.deepEqual(withoutProxy(added, 'b'), pool);
  assert.deepEqual(withoutProxy(pool, 'a'), { revision: 3, spread_new: false, proxies: [] });
});

test('usage and shared proxy follow the instances', () => {
  const instances = [{ proxyId: 'a' }, { proxyId: 'a' }, {}];
  assert.deepEqual([...proxyUsage(instances)], [['a', 2]]);
  assert.equal(sharedProxy(instances), undefined);
  assert.equal(sharedProxy(instances.slice(0, 2)), 'a');
  assert.equal(sharedProxy([{}]), null);
  assert.equal(sharedProxy([]), undefined);
});
