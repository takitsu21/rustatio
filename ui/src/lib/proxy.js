// Proxy settings helpers shared by the settings dialog.
// Pure functions only so they can be unit tested with node:test.

export const PROXY_TYPES = [
  { id: 'socks5', label: 'SOCKS5', scheme: 'socks5', defaultPort: 1080 },
  { id: 'socks4', label: 'SOCKS4', scheme: 'socks4', defaultPort: 1080 },
  { id: 'http', label: 'HTTP', scheme: 'http', defaultPort: 8080 },
];

export function defaultPortFor(type) {
  const found = PROXY_TYPES.find(entry => entry.id === type);
  return found ? found.defaultPort : 1080;
}

/** The port to show after a type change: a custom port stays, a default one follows the type. */
export function portAfterTypeChange(port, from, to) {
  const current = String(port ?? '').trim();
  return !current || current === String(defaultPortFor(from)) ? String(defaultPortFor(to)) : port;
}

export function emptyProxyForm() {
  return {
    enabled: false,
    type: 'socks5',
    host: '',
    port: String(defaultPortFor('socks5')),
    resolveHostnameViaProxy: true,
    authentication: false,
    username: '',
    password: '',
  };
}

export function parseProxyUrl(url) {
  const raw = String(url ?? '').trim();
  if (!raw) return {};

  const lower = raw.toLowerCase();
  let type = 'socks5';
  let resolve = true;
  if (lower.startsWith('socks5h://')) {
    type = 'socks5';
  } else if (lower.startsWith('socks5://')) {
    type = 'socks5';
    resolve = false;
  } else if (lower.startsWith('socks4a://')) {
    type = 'socks4';
  } else if (lower.startsWith('socks4://')) {
    type = 'socks4';
    resolve = false;
  } else if (lower.startsWith('http://')) {
    type = 'http';
  }

  let host = '';
  let port = '';
  let username = '';
  let password = '';
  if (URL.canParse(raw)) {
    const parsed = new URL(raw);
    host = parsed.hostname;
    port = parsed.port;
    username = decodeCredential(parsed.username);
    password = decodeCredential(parsed.password);
  }

  return {
    type,
    host,
    // URL leaves out port 80 for http, which is also what a missing port means there
    port: port || (type === 'http' ? '80' : String(defaultPortFor(type))),
    resolveHostnameViaProxy: resolve,
    ...(username ? { username } : {}),
    ...(password ? { password } : {}),
  };
}

// URL keeps credentials percent-encoded; fall back to the raw value when the
// encoding is malformed so the form never throws.
function decodeCredential(value) {
  if (!value) return '';
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

export function formFromSettings(settings) {
  const source = settings || {};
  const parsed = parseProxyUrl(source.url);
  const form = emptyProxyForm();
  form.enabled = Boolean(source.enabled);
  form.username = String(source.username ?? parsed.username ?? '');
  form.password = String(source.password ?? parsed.password ?? '');
  form.authentication = Boolean(form.username || form.password);
  return { ...form, ...parsed, username: form.username, password: form.password };
}

const NOT_IN_HOST = /[@/?#\\\s]/;

// An IPv6 address needs brackets in a URL, but is often typed without them. Hosts with letters
// such as "ü" are converted like the backend does, so the saved address is the one in use.
function urlHost(value) {
  const host = String(value ?? '').trim();
  if (/^[\da-f.]*:[\da-f.]*:[\da-f:.]*$/i.test(host)) return `[${host}]`;
  // Anything more than a host stays as it is, for the form to refuse it
  if (!/[^ -~]/.test(host) || host.includes(':') || NOT_IN_HOST.test(host)) return host;
  return URL.canParse(`http://${host}`) ? new URL(`http://${host}`).hostname : host;
}

export function formatProxyUrl(form) {
  const type = PROXY_TYPES.find(entry => entry.id === form.type) ?? PROXY_TYPES[0];
  let scheme = type.scheme;
  if (form.resolveHostnameViaProxy) {
    if (type.id === 'socks5') scheme = 'socks5h';
    if (type.id === 'socks4') scheme = 'socks4a';
  }

  const host = urlHost(form.host);
  const port = String(form.port ?? '').trim();
  return port ? `${scheme}://${host}:${port}` : `${scheme}://${host}`;
}

/** The first problem as `{ field, message }`, or null when the form can be saved. */
export function validateProxyForm(form) {
  if (!form.enabled) return null;
  const host = urlHost(form.host);
  if (!host) {
    return { field: 'host', message: 'Host is required when the proxy is enabled' };
  }
  if (NOT_IN_HOST.test(host) || !URL.canParse(`http://${host}:1080`)) {
    return {
      field: 'host',
      message: 'Enter only a hostname or IP address. Use the login fields for credentials.',
    };
  }

  const port = Number(form.port);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    return { field: 'port', message: 'Port must be a number between 1 and 65535' };
  }

  if (form.authentication && !String(form.username ?? '').trim()) {
    return { field: 'username', message: 'Username is required when authentication is enabled' };
  }

  return null;
}

export function settingsFromForm(form) {
  return {
    enabled: Boolean(form.enabled),
    url: formatProxyUrl(form),
    username: form.authentication ? String(form.username ?? '') || null : null,
    password: form.authentication ? String(form.password ?? '') || null : null,
  };
}

/** Short label such as `SOCKS5 10.0.0.2:1080`, without any credentials. */
export function describeProxy(url) {
  const { type, host, port } = parseProxyUrl(url);
  return host
    ? `${PROXY_TYPES.find(entry => entry.id === type).label} ${host}:${port}`
    : 'Invalid proxy';
}

function proxyAddress(url) {
  const { host, port } = parseProxyUrl(url);
  return host ? `${host}:${port}` : '';
}

/** The name the user chose, or nothing when it is only the address, which can change. */
export function customName({ name = '', url }) {
  return name === proxyAddress(url) ? '' : name;
}

/** A named proxy to save. Without a name, its address is used. */
export function proxyFromForm(id, name, form) {
  const { url, username, password } = settingsFromForm(form);
  return {
    id: id ?? `proxy-${Date.now()}`,
    name: name.trim() || proxyAddress(url),
    url,
    username,
    password,
  };
}

/** The pool with this proxy added, or replaced when it is already listed. */
export function withProxy(pool, proxy) {
  const listed = pool.proxies.some(item => item.id === proxy.id);
  const proxies = listed
    ? pool.proxies.map(item => (item.id === proxy.id ? proxy : item))
    : [...pool.proxies, proxy];
  return { ...pool, proxies };
}

/** Spreading stops with the last proxy, so adding one later does not turn it back on. */
export function withoutProxy(pool, id) {
  const proxies = pool.proxies.filter(item => item.id !== id);
  return { ...pool, proxies, spread_new: pool.spread_new && proxies.length > 0 };
}

/** How many torrents use each proxy, by proxy id. */
export function proxyUsage(instances) {
  const usage = new Map();
  for (const { proxyId } of instances) {
    if (proxyId) usage.set(proxyId, (usage.get(proxyId) ?? 0) + 1);
  }
  return usage;
}

/** The proxy id all instances share, null for the default proxy, undefined when they differ. */
export function sharedProxy(instances) {
  const ids = new Set(instances.map(({ proxyId }) => proxyId ?? null));
  return ids.size === 1 ? [...ids][0] : undefined;
}

// Tauri rejects commands with plain string errors, while server/browser code
// throws Error objects. Normalize both so dialogs never show "undefined".
export function errorText(error) {
  if (typeof error === 'string') return error || 'Unknown error';
  return error?.message || 'Unknown error';
}
