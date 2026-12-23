import { writable } from 'svelte/store';
import { createEventStream } from './serverStream.js';
import { createFetchEventSource } from './fetchEventSource.js';
import { getActiveServer, saveServer } from './core/servers.js';
import { formatBytes } from './core/format.js';
import { readStorageJson, writeStorageJson, removeStorageItem } from './core/storage.js';

// Check if running in Tauri
const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

// Check if running in server mode (served by rustatio-server)
// We detect this by checking if /api/health endpoint responds
let isServerMode = false;
let runModeDetected = false;
// Relative, so the UI also works under a reverse proxy sub-path
let serverBaseUrl = '.';
// Saved server the desktop app is controlling, or null when it runs locally
let remoteServer = null;
// False while the desktop app has lost the live connection to its remote server
export const remoteConnected = writable(true);

let initialized = false;
let wasm = null;

// Log event listener registry for web version
let logListeners = [];

// One shared SSE connection for server mode. Browsers only allow a handful of
// concurrent HTTP/1.1 connections per origin, so logs and instance events must
// share a stream instead of each opening their own.
let eventStream = null;

function getEventStream() {
  if (!eventStream) {
    if (remoteServer) {
      const token = getAuthToken();
      const Source = createFetchEventSource(remoteFetch, {
        headers: token ? { Authorization: `Bearer ${token}` } : {},
        onStatus: connected => remoteConnected.set(connected),
      });
      eventStream = createEventStream(`${serverBaseUrl}/api/stream`, Source);
      return eventStream;
    }

    // Include auth token as query parameter since EventSource doesn't support headers
    const token = getAuthToken();
    const authQuery = token ? `?token=${encodeURIComponent(token)}` : '';
    eventStream = createEventStream(`${serverBaseUrl}/api/stream${authQuery}`);
  }

  return eventStream;
}

// Requests to a remote server go through Rust: the webview would block plain
// HTTP servers as mixed content.
async function remoteFetch(url, options = {}) {
  const { fetch } = await import('@tauri-apps/plugin-http');
  try {
    return await fetch(url, { connectTimeout: 10000, ...options });
  } catch (error) {
    // The plugin rejects with plain strings
    throw error instanceof Error ? error : new Error(String(error));
  }
}

// connectTimeout does not cover a server that accepts the connection and then
// stays silent. Writes are left alone: uploads and imports can take minutes.
function request(url, options = {}) {
  if (!remoteServer) return fetch(url, options);
  const isRead = (options.method ?? 'GET') === 'GET';
  const signal = options.signal ?? (isRead ? AbortSignal.timeout(30000) : undefined);
  return remoteFetch(url, { ...options, signal });
}

/** The saved server the desktop app is controlling, or null. */
export function getRemoteServer() {
  return remoteServer;
}

/** Address of the server behind the UI, with a trailing slash. */
export function getServerUrl() {
  return remoteServer ? `${remoteServer.url}/` : window.location.href;
}

// Base URL of the server that finally answered the status request
function redirectedBase(finalUrl) {
  const path = '/api/auth/status';
  if (!finalUrl) return null;
  const { origin, pathname } = new URL(finalUrl);
  return pathname.endsWith(path) ? origin + pathname.slice(0, -path.length) : null;
}

// The token may only follow a redirect within the same origin or to HTTPS on
// the same host; anywhere else is not the server the user entered.
function isTrustedRedirect(from, to) {
  const source = new URL(from);
  const target = new URL(to);
  if (source.origin === target.origin) return true;
  return source.hostname === target.hostname && target.protocol === 'https:';
}

/**
 * Ask the server at `url` for its version. No token is needed or sent.
 * @returns {Promise<{online: boolean, version: string|null}>} `version` is null for
 * servers too old to report it
 */
export async function getServerVersion(url, fetcher = remoteFetch) {
  try {
    const response = await fetcher(`${url}/api/auth/status`, {
      signal: AbortSignal.timeout(10000),
    });
    const { data } = await response.json();
    if (typeof data?.auth_enabled !== 'boolean') return { online: false, version: null };
    return { online: true, version: typeof data.version === 'string' ? data.version : null };
  } catch {
    return { online: false, version: null };
  }
}

/**
 * Check that a Rustatio server answers at `url` and accepts `token`.
 * Redirects are resolved here, because following them on every request would
 * drop the token and turn POST into GET.
 * @returns {Promise<{url: string}|{field: 'url'|'token', message: string}>} The address to
 * save, or the problem
 */
export async function testServer(url, token, fetcher = remoteFetch) {
  const signal = AbortSignal.timeout(15000);
  let status;
  let target;
  try {
    const response = await fetcher(`${url}/api/auth/status`, { signal });
    status = await response.json().catch(() => null);
    target = redirectedBase(response.url) ?? url;
  } catch (error) {
    console.warn('Server connection test failed:', error);
    return {
      field: 'url',
      message: `Could not reach ${url}. Check the address and that the server is running.`,
    };
  }
  if (typeof status?.data?.auth_enabled !== 'boolean') {
    return { field: 'url', message: `No Rustatio server found at ${url}.` };
  }
  if (!isTrustedRedirect(url, target)) {
    return {
      field: 'url',
      message: `This address redirects to ${target}. If you trust it, enter that address instead.`,
    };
  }
  url = target;
  if (!status.data.auth_enabled) return { url };
  if (!token) return { field: 'token', message: 'This server requires an access token.' };

  try {
    const response = await fetcher(`${url}/api/auth/verify`, {
      headers: { Authorization: `Bearer ${token}` },
      signal,
    });
    if (response.ok) return { url };
    if (response.status === 401 || response.status === 403) {
      return { field: 'token', message: 'The server rejected this access token.' };
    }
    return { field: 'url', message: `The server answered with HTTP ${response.status}.` };
  } catch (error) {
    console.warn('Server token check failed:', error);
    return { field: 'url', message: `Lost the connection to ${url}. Try again.` };
  }
}

// =============================================================================
// Authentication Token Management
// =============================================================================

const AUTH_TOKEN_KEY = 'rustatio-auth-token';
// Kept for the current page session only when the user does not ask to remember the token.
let memoryAuthToken = null;
const DEFAULT_PRESET_KEY = 'rustatio-default-preset';
const CUSTOM_PRESETS_KEY = 'rustatio-custom-presets';

async function getLocalDefaultPreset() {
  return readStorageJson(DEFAULT_PRESET_KEY, null);
}

async function setLocalDefaultPreset(preset) {
  writeStorageJson(DEFAULT_PRESET_KEY, preset);
}

async function clearLocalDefaultPreset() {
  removeStorageItem(DEFAULT_PRESET_KEY);
}

async function listLocalCustomPresets() {
  return readStorageJson(CUSTOM_PRESETS_KEY, []);
}

async function upsertLocalCustomPreset(preset) {
  const presets = readStorageJson(CUSTOM_PRESETS_KEY, []);
  const next = [...presets.filter(item => item.id !== preset.id), preset];
  writeStorageJson(CUSTOM_PRESETS_KEY, next);
}

async function deleteLocalCustomPreset(id) {
  const presets = readStorageJson(CUSTOM_PRESETS_KEY, []);
  writeStorageJson(
    CUSTOM_PRESETS_KEY,
    presets.filter(item => item.id !== id)
  );
}

/**
 * Get the stored authentication token
 * @returns {string|null} The stored token or null if not set
 */
export function getAuthToken() {
  if (remoteServer) return memoryAuthToken ?? (remoteServer.token || null);
  return memoryAuthToken ?? localStorage.getItem(AUTH_TOKEN_KEY);
}

/**
 * Set the authentication token
 * @param {string} token - The token to store
 * @param {boolean} remember - Persist to localStorage when true; otherwise keep it in memory only
 */
export function setAuthToken(token, remember = true) {
  const value = token && token.trim() ? token.trim() : null;
  memoryAuthToken = value;

  if (remoteServer) {
    remoteServer = saveServer({ ...remoteServer, token: remember ? value : null });
    return;
  }

  if (value && remember) {
    localStorage.setItem(AUTH_TOKEN_KEY, value);
  } else {
    localStorage.removeItem(AUTH_TOKEN_KEY);
  }
}

/**
 * Clear the stored authentication token
 */
export function clearAuthToken() {
  memoryAuthToken = null;
  if (remoteServer) {
    remoteServer = saveServer({ ...remoteServer, token: null });
    return;
  }
  localStorage.removeItem(AUTH_TOKEN_KEY);
}

/**
 * Check if authentication is enabled on the server
 * @returns {Promise<{authEnabled: boolean}>}
 */
export async function checkAuthStatus() {
  if (!isServerMode) {
    return { authEnabled: false };
  }

  try {
    const response = await request(`${serverBaseUrl}/api/auth/status`);
    const data = await response.json();
    if (remoteServer && typeof data?.data?.auth_enabled !== 'boolean') {
      throw new Error(`Unexpected answer from the server (HTTP ${response.status})`);
    }
    return { authEnabled: data.data?.auth_enabled || false };
  } catch (error) {
    // Never carry on against a remote server that does not answer
    if (remoteServer) throw error;
    console.warn('Failed to check auth status:', error);
    return { authEnabled: false };
  }
}

/**
 * Verify the current authentication token
 * @returns {Promise<{valid: boolean, rejected?: boolean, error?: string}>} `rejected` is
 * true only when the server refused the token, not when it could not be checked
 */
export async function verifyAuthToken() {
  if (!isServerMode) {
    return { valid: true };
  }

  const token = getAuthToken();
  if (!token) {
    return { valid: false, error: 'No token set' };
  }

  try {
    const response = await request(`${serverBaseUrl}/api/auth/verify`, {
      headers: {
        Authorization: `Bearer ${token}`,
      },
    });

    if (response.ok) {
      return { valid: true };
    }

    const rejected = response.status === 401 || response.status === 403;
    const data = await response.json().catch(() => null);
    const fallback = rejected
      ? 'Invalid token'
      : `The server answered with HTTP ${response.status}`;
    return { valid: false, rejected, error: data?.error || fallback };
  } catch (error) {
    return { valid: false, error: error.message };
  }
}

// =============================================================================
// Server Detection
// =============================================================================

// Detect server mode by checking the public /api/auth/status endpoint
async function detectServerMode() {
  try {
    const response = await fetch(`${serverBaseUrl}/api/auth/status`, { method: 'GET' });
    if (response.ok) {
      // Verify it's actually JSON (not Vite's HTML fallback)
      const contentType = response.headers.get('content-type');
      if (contentType && contentType.includes('application/json')) {
        isServerMode = true;
        return true;
      }
    }
  } catch {
    // Server not available, will use WASM
  }
  return false;
}

// Resolve the run mode before the app mounts so every component sees the
// correct getRunMode() value from its first render. Returns true in server mode.
export async function initRunMode() {
  if (runModeDetected) return isServerMode;
  runModeDetected = true;

  if (isTauri) {
    remoteServer = getActiveServer();
    if (remoteServer) {
      serverBaseUrl = remoteServer.url;
      isServerMode = true;
    }
    return isServerMode;
  }

  await detectServerMode();
  return isServerMode;
}

// Only import WASM if not in Tauri
if (!isTauri) {
  try {
    const wasmModule = await import('$lib/wasm/rustatio_wasm.js');
    wasm = wasmModule;
  } catch {
    // WASM not available, will use server mode
  }
}

export async function initWasm() {
  if (isTauri) {
    // In Tauri, no WASM initialization needed
    initialized = true;
    return;
  }

  // The run mode is normally detected before the app mounts; detect it here
  // as a fallback so a component can never see a stale 'wasm' mode.
  if (!runModeDetected) {
    await initRunMode();
  }

  if (isServerMode) {
    initialized = true;
    return;
  }

  // Fall back to WASM
  if (!initialized && wasm) {
    const { default: init } = wasm;
    await init();
    wasm.init();

    // Set up log callback for WASM
    wasm.set_log_callback((level, message) => {
      emitLog(level, message);
    });

    initialized = true;
  }
}

// Proxy configuration helpers
export function getProxyUrl() {
  return localStorage.getItem('rustatio-proxy-url') || '';
}

export function setProxyUrl(url) {
  if (url && url.trim()) {
    localStorage.setItem('rustatio-proxy-url', url.trim());
  } else {
    localStorage.removeItem('rustatio-proxy-url');
  }
}

// Logging infrastructure
export async function listenToLogs(callback) {
  if (isTauri && !isServerMode) {
    // For Tauri, use event listener
    try {
      const { listen } = await import('@tauri-apps/api/event');
      await listen('log-event', event => {
        callback(event.payload);
      });
    } catch (error) {
      console.error('Failed to set up log listener:', error);
    }
  } else if (isServerMode) {
    // For server mode, use both:
    // 1. SSE for backend logs from rustatio-core
    // 2. logListeners for frontend-generated logs
    logListeners.push(callback);

    const unsubscribe = getEventStream().subscribeLogs(callback);

    // Return cleanup function
    return () => {
      logListeners = logListeners.filter(listener => listener !== callback);
      unsubscribe();
    };
  } else {
    // For WASM, register callback to receive web console logs
    logListeners.push(callback);
  }
}

// Instance events subscription (for real-time sync)
// Server mode: SSE for watch folder events and pushed summaries
// Tauri mode: listens for restored instances plus scheduler summaries/deletions.
export function listenToInstanceEvents(callback) {
  if (isTauri && !isServerMode) {
    let disposed = false;
    const unlisteners = [];

    import('@tauri-apps/api/event')
      .then(({ listen }) => {
        if (disposed) return;

        const register = (name, handler) => {
          listen(name, event => {
            if (!disposed) handler(event);
          })
            .then(unlisten => {
              if (disposed) {
                unlisten();
              } else {
                unlisteners.push(unlisten);
              }
            })
            .catch(error => {
              console.error(`Failed to listen for ${name}:`, error);
            });
        };

        register('instance-restored', event => {
          callback({ type: 'created', id: event.payload });
        });
        register('instance-summaries', event => {
          callback({ type: 'summaries', instances: event.payload });
        });
        register('instance-deleted', event => {
          callback({ type: 'deleted', id: event.payload });
        });
      })
      .catch(error => {
        console.error('Failed to set up Tauri instance event listener:', error);
      });

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) unlisten();
      unlisteners.length = 0;
    };
  }

  if (!isServerMode) {
    return () => {};
  }

  return getEventStream().subscribeInstances(callback);
}

// Web-version logging wrapper (called when WASM logs to console)
export function emitLog(level, message) {
  if (!isTauri || isServerMode) {
    const logEvent = {
      timestamp: Date.now(),
      level,
      message,
    };

    // Notify all registered listeners
    logListeners.forEach(listener => listener(logEvent));
  }
}

// Server API helper with logging and authentication
async function serverFetch(endpoint, options = {}, logMessage = null) {
  const url = `${serverBaseUrl}/api${endpoint}`;
  const token = getAuthToken();

  // Build headers with optional auth
  const headers = {
    'Content-Type': 'application/json',
    ...options.headers,
  };

  if (token) {
    headers['Authorization'] = `Bearer ${token}`;
  }

  try {
    const response = await request(url, {
      ...options,
      headers,
    });

    const type = response.headers.get('content-type') ?? '';
    const data =
      response.ok || type.includes('json')
        ? await response.json()
        : {
            error:
              (type.startsWith('text/plain') && (await response.text()).trim()) ||
              `HTTP ${response.status}`,
          };

    // Handle authentication errors
    if (response.status === 401 || response.status === 403) {
      const error = new Error(data.error || 'Authentication required');
      error.authRequired = true;
      error.statusCode = response.status;
      throw error;
    }

    if (!data.success) {
      emitLog('error', `API error: ${data.error || 'Unknown error'}`);
      throw new Error(data.error || 'Unknown error');
    }

    if (logMessage) {
      emitLog('info', logMessage);
    }

    return data.data;
  } catch (error) {
    if (error.message !== 'Unknown error') {
      emitLog('error', `Request failed: ${error.message}`);
    }
    throw error;
  }
}

async function serverUpload(
  endpoint,
  formData,
  { errorMessage = 'Failed to load torrent', errorLogPrefix = null, successMessage = null } = {}
) {
  const token = getAuthToken();
  const headers = {};
  if (token) {
    headers['Authorization'] = `Bearer ${token}`;
  }

  const response = await request(`${serverBaseUrl}/api${endpoint}`, {
    method: 'POST',
    body: formData,
    headers,
  });

  const data = await response.json();

  if (response.status === 401 || response.status === 403) {
    const error = new Error(data.error || 'Authentication required');
    error.authRequired = true;
    error.statusCode = response.status;
    throw error;
  }

  if (!data.success) {
    if (errorLogPrefix) {
      emitLog('error', `${errorLogPrefix}: ${data.error}`);
    }
    throw new Error(data.error || errorMessage);
  }

  if (successMessage) {
    const message =
      typeof successMessage === 'function' ? successMessage(data.data) : successMessage;
    emitLog('info', message);
  }

  return data.data;
}

function getStoredConfig() {
  return readStorageJson('rustatio-config', null);
}

function setStoredConfig(config) {
  writeStorageJson('rustatio-config', config);
}

export function getServerUpdate() {
  return serverFetch('/updates', { cache: 'no-store', signal: AbortSignal.timeout(10000) });
}

export function installServerUpdate(version) {
  return serverFetch('/updates', {
    method: 'POST',
    body: JSON.stringify({ version }),
    signal: AbortSignal.timeout(10000),
  });
}

// Server API implementation
const serverApi = {
  createInstance: async () => {
    const result = await serverFetch('/instances', { method: 'POST' }, 'Created new instance');
    return result.id; // Return string ID (nanoid)
  },
  deleteInstance: async (id, force = false) => {
    const query = force ? '?force=true' : '';
    await serverFetch(
      `/instances/${id}${query}`,
      { method: 'DELETE' },
      `[Instance ${id}] Instance deleted`
    );
  },
  listInstances: async () => {
    return serverFetch('/instances', { method: 'GET' });
  },
  getMcpStatus: async () => {
    return serverFetch('/mcp/status', { method: 'GET' });
  },
  loadTorrent: async file => {
    const formData = new FormData();
    formData.append('file', file);

    emitLog('info', `Loading torrent: ${file.name}`);
    const torrent = await serverUpload('/torrent/load', formData, {
      errorLogPrefix: 'Failed to load torrent',
      successMessage: data =>
        `Torrent loaded: ${data.torrent.name} (${formatBytes(data.torrent.total_size)})`,
    });
    return torrent.torrent;
  },
  // Load torrent for a specific instance (creates idle instance on server)
  // This allows the instance to persist across page refreshes
  loadInstanceTorrent: async (id, file) => {
    const formData = new FormData();
    formData.append('file', file);

    const prefix = `[Instance ${id}] `;
    emitLog('info', `${prefix}Loading torrent: ${file.name}`);
    const torrent = await serverUpload(`/instances/${id}/torrent`, formData, {
      errorLogPrefix: `${prefix}Failed to load torrent`,
      successMessage: data =>
        `${prefix}Torrent loaded: ${data.torrent.name} (${formatBytes(data.torrent.total_size)})`,
    });
    return torrent.torrent;
  },
  startFaker: async (id, torrent, config) => {
    emitLog('info', `[Instance ${id}] Starting faker for ${torrent.name}`);
    await serverFetch(`/faker/${id}/start`, {
      method: 'POST',
      body: JSON.stringify({ torrent, config }),
    });
    emitLog(
      'info',
      `[Instance ${id}] Faker started - emulating ${config.client_type} v${config.client_version}`
    );
  },
  updateFaker: async id => {
    emitLog('debug', `[Instance ${id}] Sending tracker announce...`);
    const result = await serverFetch(`/faker/${id}/update`, { method: 'POST' });
    emitLog(
      'info',
      `[Instance ${id}] Tracker announce complete - Seeders: ${result.seeders}, Leechers: ${result.leechers}`
    );
    return result;
  },
  stopFaker: async id => {
    emitLog('info', `[Instance ${id}] Stopping faker...`);
    const result = await serverFetch(`/faker/${id}/stop`, { method: 'POST' });
    emitLog('info', `[Instance ${id}] Faker stopped`);
    return result;
  },
  pauseFaker: async id => {
    await serverFetch(`/faker/${id}/pause`, { method: 'POST' }, `[Instance ${id}] Faker paused`);
  },
  resumeFaker: async id => {
    await serverFetch(`/faker/${id}/resume`, { method: 'POST' }, `[Instance ${id}] Faker resumed`);
  },
  recoverTrackerFaker: async id => {
    return serverFetch(`/faker/${id}/recover-tracker`, { method: 'POST' });
  },
  updateStatsOnly: async id => {
    return serverFetch(`/faker/${id}/stats-only`, { method: 'POST' });
  },
  getStats: async id => {
    return serverFetch(`/faker/${id}/stats`, { method: 'GET' });
  },
  scrapeTracker: async _id => {
    emitLog('warn', 'scrapeTracker not implemented in server mode');
    return null;
  },
  getClientTypes: async () => {
    return serverFetch('/clients', { method: 'GET' });
  },
  getClientInfos: async () => {
    return serverFetch('/clients/info', { method: 'GET' });
  },
  refreshClientInfos: async (force = false) => {
    const suffix = force ? '?force=true' : '';
    await serverFetch(`/clients/refresh${suffix}`, { method: 'POST' });
    return serverFetch('/clients/info', { method: 'GET' });
  },
  getNetworkStatus: async () => {
    return serverFetch('/network/status', { method: 'GET' });
  },
  // Proxy settings for tracker traffic (server mode only)
  getProxySettings: async () => {
    return serverFetch('/network/proxy', { method: 'GET' });
  },
  setProxySettings: async settings => {
    await serverFetch('/network/proxy', {
      method: 'PUT',
      body: JSON.stringify(settings),
    });
  },
  testProxy: async settings => {
    return serverFetch('/network/proxy/test', {
      method: 'POST',
      body: JSON.stringify(settings),
    });
  },
  getConfig: getStoredConfig,
  updateConfig: setStoredConfig,
  // Watch folder endpoints (server mode only)
  getWatchStatus: async () => {
    return serverFetch('/watch/status', { method: 'GET' });
  },
  getWatchConfig: async () => {
    return serverFetch('/watch/config', { method: 'GET' });
  },
  setWatchConfig: async config => {
    await serverFetch('/watch/config', {
      method: 'PUT',
      body: JSON.stringify({
        max_depth: Number(config?.max_depth ?? 1),
        auto_start: Boolean(config?.auto_start),
      }),
    });
  },
  listWatchFiles: async () => {
    return serverFetch('/watch/files', { method: 'GET' });
  },
  deleteWatchFile: async filename => {
    const path = encodeURIComponent(filename);
    await serverFetch(`/watch/files?path=${path}`, { method: 'DELETE' });
  },
  reloadWatchFile: async filename => {
    const path = encodeURIComponent(filename);
    await serverFetch(`/watch/files/reload?path=${path}`, { method: 'POST' });
  },
  reloadAllWatchFiles: async () => {
    return serverFetch('/watch/reload', { method: 'POST' });
  },
  // Default config for new instances (watch folder, etc.)
  getDefaultConfig: async () => {
    return serverFetch('/config/default', { method: 'GET' });
  },
  setDefaultConfig: async config => {
    await serverFetch('/config/default', {
      method: 'PUT',
      body: JSON.stringify(config),
    });
  },
  clearDefaultConfig: async () => {
    await serverFetch('/config/default', { method: 'DELETE' });
  },
  getDefaultPreset: async () => {
    return serverFetch('/config/default-preset', { method: 'GET' });
  },
  setDefaultPreset: async preset => {
    await serverFetch('/config/default-preset', {
      method: 'PUT',
      body: JSON.stringify(preset),
    });
  },
  clearDefaultPreset: async () => {
    await serverFetch('/config/default-preset', { method: 'DELETE' });
  },
  getWorkflows: () => serverFetch('/workflows', { method: 'GET' }),
  saveWorkflows: library =>
    serverFetch('/workflows', { method: 'PUT', body: JSON.stringify(library) }),
  listCustomPresets: async () => {
    return serverFetch('/presets/custom', { method: 'GET' });
  },
  upsertCustomPreset: async preset => {
    await serverFetch(`/presets/custom/${encodeURIComponent(preset.id)}`, {
      method: 'PUT',
      body: JSON.stringify(preset),
    });
  },
  deleteCustomPreset: async id => {
    await serverFetch(`/presets/custom/${encodeURIComponent(id)}`, { method: 'DELETE' });
  },
  // Update instance config (without starting the faker)
  // Used to persist form changes before the user clicks Start
  updateInstanceConfig: async (id, config) => {
    await serverFetch(`/instances/${id}/config`, {
      method: 'PATCH',
      body: JSON.stringify(config),
    });
  },
  // Grid operations (server mode only)
  gridImport: async (files, config = {}) => {
    const formData = new FormData();
    for (const file of files) {
      formData.append('files', file);
    }
    formData.append('config', JSON.stringify(config));

    return serverUpload('/grid/import', formData, { errorMessage: 'Grid import failed' });
  },
  gridImportFolder: async (path, config = {}) => {
    return serverFetch('/grid/import-folder', {
      method: 'POST',
      body: JSON.stringify({ path, config }),
    });
  },
  gridStart: async ids => {
    return serverFetch('/grid/start', {
      method: 'POST',
      body: JSON.stringify({ ids }),
    });
  },
  gridStop: async ids => {
    return serverFetch('/grid/stop', {
      method: 'POST',
      body: JSON.stringify({ ids }),
    });
  },
  gridPause: async ids => {
    return serverFetch('/grid/pause', {
      method: 'POST',
      body: JSON.stringify({ ids }),
    });
  },
  gridResume: async ids => {
    return serverFetch('/grid/resume', {
      method: 'POST',
      body: JSON.stringify({ ids }),
    });
  },
  gridDelete: async ids => {
    return serverFetch('/grid/delete', {
      method: 'POST',
      body: JSON.stringify({ ids }),
    });
  },
  gridUpdateConfig: async (ids, config) => {
    return serverFetch('/grid/update-config', {
      method: 'POST',
      body: JSON.stringify({ ids, config }),
    });
  },
  bulkUpdateConfigs: async entries => {
    return serverFetch('/grid/bulk-update-configs', {
      method: 'POST',
      body: JSON.stringify(entries),
    });
  },
  gridTag: async (ids, addTags = [], removeTags = []) => {
    return serverFetch('/grid/tag', {
      method: 'POST',
      body: JSON.stringify({ ids, add_tags: addTags, remove_tags: removeTags }),
    });
  },
  listSummaries: async () => {
    return serverFetch('/instances/summary', { method: 'GET' });
  },
  setInstanceTags: async (id, tags) => {
    return serverFetch(`/instances/${id}/tags`, {
      method: 'PUT',
      body: JSON.stringify({ tags }),
    });
  },
  getInstanceTorrent: async id => {
    return serverFetch(`/instances/${id}/torrent`, { method: 'GET' });
  },
  getInstanceSummary: async id => {
    return serverFetch(`/instances/${id}/torrent-summary`, { method: 'GET' });
  },
  browseFolders: async (path = '/') => {
    return serverFetch(`/browse?path=${encodeURIComponent(path)}`, { method: 'GET' });
  },
  setLogLevel: async () => {
    // No-op for server mode — log filtering happens via SSE or frontend
  },
  closeToTray: async () => {},
  quitApp: async () => {},
  cancelClosePrompt: async () => {},
};

// Known VPN provider patterns for detection
const VPN_PROVIDERS = [
  ['proton', 'ProtonVPN'],
  ['mullvad', 'Mullvad'],
  ['nordvpn', 'NordVPN'],
  ['nord', 'NordVPN'],
  ['expressvpn', 'ExpressVPN'],
  ['express', 'ExpressVPN'],
  ['surfshark', 'Surfshark'],
  ['private internet access', 'Private Internet Access'],
  ['pia', 'Private Internet Access'],
  ['windscribe', 'Windscribe'],
  ['cyberghost', 'CyberGhost'],
  ['ipvanish', 'IPVanish'],
  ['tunnelbear', 'TunnelBear'],
  ['hotspot shield', 'Hotspot Shield'],
  ['vyprvpn', 'VyprVPN'],
  ['hide.me', 'Hide.me'],
  ['perfect privacy', 'Perfect Privacy'],
  ['airvpn', 'AirVPN'],
  ['privatevpn', 'PrivateVPN'],
  ['torguard', 'TorGuard'],
  ['ivpn', 'IVPN'],
  ['ovpn', 'OVPN'],
  ['m247', 'M247 (VPN Infrastructure)'],
  ['datacamp', 'Datacamp (VPN/Proxy)'],
  ['hostwinds', 'Hostwinds (VPN/VPS)'],
  ['choopa', 'Choopa/Vultr (VPN/VPS)'],
  ['linode', 'Linode (VPN/VPS)'],
  ['digitalocean', 'DigitalOcean (VPN/VPS)'],
];

// Detect VPN provider from organization string
function detectVpnProvider(org) {
  if (!org) return null;
  const orgLower = org.toLowerCase();
  for (const [pattern, provider] of VPN_PROVIDERS) {
    if (orgLower.includes(pattern)) {
      return provider;
    }
  }
  return null;
}

// Fetch network status with fallback providers
async function fetchNetworkStatusWithFallbacks() {
  // Try ip-api.com first (more reliable, HTTP only but CORS-friendly)
  try {
    const response = await fetch('http://ip-api.com/json', {
      method: 'GET',
    });
    if (response.ok) {
      const data = await response.json();
      if (data.query) {
        const org = data.isp || data.org;
        const vpnProvider = detectVpnProvider(org);
        return {
          ip: data.query,
          country: data.countryCode || data.country,
          city: data.city,
          org: org,
          is_vpn: !!vpnProvider,
          vpn_provider: vpnProvider,
          detection_method: 'heuristic',
        };
      }
    }
  } catch (e) {
    console.warn('ip-api.com failed, trying fallback:', e.message);
  }

  // Fallback to ipinfo.io
  try {
    const response = await fetch('https://ipinfo.io/json', {
      method: 'GET',
      headers: { Accept: 'application/json' },
    });
    if (response.ok) {
      const data = await response.json();
      const vpnProvider = detectVpnProvider(data.org);
      return {
        ip: data.ip,
        country: data.country,
        city: data.city,
        org: data.org,
        is_vpn: !!vpnProvider,
        vpn_provider: vpnProvider,
        detection_method: 'heuristic',
      };
    }
  } catch (e) {
    console.warn('ipinfo.io failed, trying fallback:', e.message);
  }

  // Last resort: ipify (just IP, no other info)
  try {
    const response = await fetch('https://api.ipify.org?format=json', {
      method: 'GET',
    });
    if (response.ok) {
      const data = await response.json();
      return {
        ip: data.ip,
        country: null,
        city: null,
        org: null,
        is_vpn: false,
        vpn_provider: null,
        detection_method: 'heuristic',
      };
    }
  } catch (e) {
    console.warn('ipify.org failed:', e.message);
  }

  throw new Error('All IP lookup services failed');
}

// Tauri API implementation
const tauriApi = {
  createInstance: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    const id = await invoke('create_instance');
    return String(id);
  },
  deleteInstance: async (id, force = false) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('delete_instance', { instanceId: Number(id), force });
  },
  listInstances: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('list_instances');
  },
  loadTorrent: async file => {
    const { invoke } = await import('@tauri-apps/api/core');
    // For Tauri, we need file path not file object
    // This will be called from TorrentSelector with file path
    return invoke('load_torrent', { path: file });
  },
  loadInstanceTorrent: async (id, file) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('load_instance_torrent', { instanceId: Number(id), path: file });
  },
  startFaker: async (id, torrent, config) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('start_faker', {
      instanceId: Number(id),
      torrent: torrent,
      config: config,
    });
  },
  updateFaker: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('update_faker', { instanceId: Number(id) });
  },
  stopFaker: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('stop_faker', { instanceId: Number(id) });
  },
  pauseFaker: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('pause_faker', { instanceId: Number(id) });
  },
  resumeFaker: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('resume_faker', { instanceId: Number(id) });
  },
  recoverTrackerFaker: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('recover_tracker_faker', { instanceId: Number(id) });
  },
  updateStatsOnly: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('update_stats_only', { instanceId: Number(id) });
  },
  getStats: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_stats', { instanceId: Number(id) });
  },
  scrapeTracker: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('scrape_tracker', { instanceId: Number(id) });
  },
  getClientTypes: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_client_types');
  },
  getClientInfos: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_client_infos');
  },
  refreshClientInfos: async (force = false) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('refresh_client_infos', { force });
  },
  getNetworkStatus: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    const local = await invoke('get_network_status');
    try {
      const remote = await fetchNetworkStatusWithFallbacks();
      return { ...remote, ...local };
    } catch {
      return local;
    }
  },
  // Proxy settings for tracker traffic (desktop mode)
  getProxySettings: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_proxy_settings');
  },
  setProxySettings: async settings => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('set_proxy_settings', { settings });
  },
  testProxy: async settings => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('test_proxy', { settings });
  },
  getConfig: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_config');
  },
  updateConfig: async config => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('update_config', { config });
  },
  // Watch folder support in Tauri
  getWatchStatus: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_watch_status');
  },
  getWatchConfig: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_watch_config');
  },
  setWatchConfig: async config => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('set_watch_config', {
      config: {
        max_depth: Number(config?.max_depth ?? 1),
        auto_start: Boolean(config?.auto_start),
        watch_dir: config?.watch_dir,
      },
    });
  },
  listWatchFiles: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('list_watch_files');
  },
  deleteWatchFile: async filename => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('delete_watch_file', { path: filename });
  },
  reloadWatchFile: async filename => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('reload_watch_file', { path: filename });
  },
  reloadAllWatchFiles: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    const reloaded = await invoke('reload_all_watch_files');
    return { reloaded };
  },
  // Default config for watch folder instances
  getDefaultConfig: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_default_config');
  },
  setDefaultConfig: async config => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('set_default_config', { config });
  },
  clearDefaultConfig: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('clear_default_config');
  },
  getDefaultPreset: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    const remote = await invoke('get_default_preset');
    if (remote) return remote;

    const local = await getLocalDefaultPreset();
    if (local) {
      await invoke('set_default_preset', { preset: local });
      return local;
    }
    return null;
  },
  setDefaultPreset: async preset => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('set_default_preset', { preset });
  },
  clearDefaultPreset: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('clear_default_preset');
  },
  getWorkflows: async () => (await import('@tauri-apps/api/core')).invoke('get_workflows'),
  saveWorkflows: async library =>
    (await import('@tauri-apps/api/core')).invoke('save_workflows', { library }),
  listCustomPresets: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    const remote = await invoke('list_custom_presets');
    const local = await listLocalCustomPresets();
    if (local.length === 0) return remote;

    const remoteIds = new Set(remote.map(preset => preset.id));
    const missing = local.filter(preset => !remoteIds.has(preset.id));
    for (const preset of missing) {
      await invoke('upsert_custom_preset', { preset });
    }

    return [...remote, ...missing];
  },
  upsertCustomPreset: async preset => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('upsert_custom_preset', { preset });
  },
  deleteCustomPreset: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('delete_custom_preset', { id });
  },
  updateInstanceConfig: async (id, config) => {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('update_instance_config', { instanceId: Number(id), config });
  },
  // Grid operations
  gridImport: async (files, config = {}) => {
    // For Tauri desktop, convert File objects to paths via dialog if needed
    // Files from Tauri's file dialog come with path property
    const paths = files.map(f => f.path || f.name).filter(p => p && !p.startsWith('blob:'));
    if (paths.length === 0) {
      return {
        imported: [],
        errors: ['No valid file paths available. Use folder import or file dialog.'],
      };
    }
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_import_files', { paths, config });
  },
  gridImportFolder: async (path, config = {}) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_import_folder', { path, config });
  },
  gridStart: async ids => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_start', { ids: ids.map(Number) });
  },
  gridStop: async ids => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_stop', { ids: ids.map(Number) });
  },
  gridPause: async ids => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_pause', { ids: ids.map(Number) });
  },
  gridResume: async ids => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_resume', { ids: ids.map(Number) });
  },
  gridDelete: async ids => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_delete', { ids: ids.map(Number) });
  },
  gridUpdateConfig: async (ids, config) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_update_config', { ids: ids.map(Number), config });
  },
  bulkUpdateConfigs: async entries => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('bulk_update_configs', {
      entries: entries.map(e => ({ id: Number(e.id), config: e.config })),
    });
  },
  gridTag: async (ids, addTags, removeTags) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('grid_tag', {
      ids: ids.map(Number),
      addTags: addTags || [],
      removeTags: removeTags || [],
    });
  },
  listSummaries: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('list_summaries');
  },
  setInstanceTags: async (id, tags) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('set_instance_tags', { instanceId: Number(id), tags });
  },
  getInstanceTorrent: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_instance_torrent', { instanceId: Number(id) });
  },
  // MCP server for AI agents (desktop only)
  getMcpStatus: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_mcp_status');
  },
  setMcpEnabled: async enabled => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('set_mcp_enabled', { enabled: Boolean(enabled) });
  },
  setMcpReadOnly: async readOnly => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('set_mcp_read_only', { readOnly: Boolean(readOnly) });
  },
  getMcpConnectionConfigs: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_mcp_connection_configs');
  },
  rotateMcpToken: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('rotate_mcp_token');
  },
  respondMcpAccess: async (id, allow) => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('respond_mcp_access', { id: Number(id), allow: Boolean(allow) });
  },
  getInstanceSummary: async id => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('get_instance_summary', { instanceId: Number(id) });
  },
  browseFolders: async () => ({ path: '/', parent: null, entries: [] }),
  setLogLevel: async level => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('set_log_level', { level });
  },
  closeToTray: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('close_to_tray');
  },
  quitApp: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('quit_app');
  },
  cancelClosePrompt: async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('cancel_close_prompt');
  },
};

// WASM API implementation
const wasmApi = {
  createInstance: () => String(wasm.create_instance()),
  deleteInstance: (id, force = false) => wasm.delete_instance(Number(id), force),
  listInstances: async () => wasm.list_instances(),
  restoreInstance: async (id, torrent, config) => {
    wasm.restore_instance(Number(id), torrent, config);
    return torrent;
  },
  loadTorrent: async file => {
    const bytes = new Uint8Array(await file.arrayBuffer());
    return wasm.load_torrent(bytes);
  },
  loadInstanceTorrent: async (id, file) => {
    const bytes = new Uint8Array(await file.arrayBuffer());
    return wasm.load_instance_torrent(Number(id), bytes);
  },
  startFaker: async (id, torrent, config) => {
    return wasm.start_faker(Number(id), torrent, config);
  },
  updateFaker: async id => {
    return wasm.update_faker(Number(id));
  },
  stopFaker: async id => {
    return wasm.stop_faker(Number(id));
  },
  pauseFaker: async id => {
    return wasm.pause_faker(Number(id));
  },
  resumeFaker: async id => {
    return wasm.resume_faker(Number(id));
  },
  recoverTrackerFaker: async id => {
    return wasm.recover_tracker_faker(Number(id));
  },
  updateStatsOnly: async id => {
    return wasm.update_stats_only(Number(id));
  },
  getStats: async id => {
    return wasm.get_stats(Number(id));
  },
  scrapeTracker: async id => {
    return wasm.scrape_tracker(Number(id));
  },
  getClientTypes: async () => {
    return wasm.get_client_types();
  },
  getClientInfos: async () => {
    return wasm.get_client_infos();
  },
  refreshClientInfos: async (_force = false) => {
    return wasm.get_client_infos();
  },
  getNetworkStatus: async () => {
    // Use fallback function for WASM
    // Note: Some services may have CORS issues on GitHub Pages
    try {
      return await fetchNetworkStatusWithFallbacks();
    } catch (error) {
      // CORS may block this on GitHub Pages - return null to indicate unavailable
      console.warn('Network status unavailable:', error.message);
      return null;
    }
  },
  // Proxy settings are not available in WASM/browser mode
  getProxySettings: async () => null,
  setProxySettings: async () => {},
  testProxy: async () => null,
  getConfig: getStoredConfig,
  updateConfig: setStoredConfig,
  // Watch folder not available in WASM
  getWatchStatus: async () => null,
  getWatchConfig: async () => null,
  setWatchConfig: async () => {},
  listWatchFiles: async () => [],
  deleteWatchFile: async () => {},
  reloadWatchFile: async () => {},
  reloadAllWatchFiles: async () => ({ reloaded: 0 }),
  // Default config (use localStorage for WASM since there's no server)
  getDefaultConfig: async () => {
    const preset = readStorageJson('rustatio-default-preset', null);
    return preset?.settings || null;
  },
  setDefaultConfig: async () => {
    // No-op for WASM - localStorage is managed by defaultPreset.js
  },
  clearDefaultConfig: async () => {
    // No-op for WASM - localStorage is managed by defaultPreset.js
  },
  getDefaultPreset: getLocalDefaultPreset,
  setDefaultPreset: setLocalDefaultPreset,
  clearDefaultPreset: clearLocalDefaultPreset,
  getWorkflows: async () => JSON.parse(localStorage.getItem('rustatio-workflows') || 'null'),
  saveWorkflows: async library => {
    const stored = JSON.parse(localStorage.getItem('rustatio-workflows') || 'null');
    if ((stored?.revision ?? 0) !== library.revision)
      throw new Error('Workflows changed in another tab. Reload before saving.');
    localStorage.setItem(
      'rustatio-workflows',
      JSON.stringify({ ...library, revision: library.revision + 1 })
    );
  },
  listCustomPresets: listLocalCustomPresets,
  upsertCustomPreset: upsertLocalCustomPreset,
  deleteCustomPreset: deleteLocalCustomPreset,
  updateInstanceConfig: async (id, config) => {
    await wasm.update_instance_config(Number(id), config);
  },
  // Grid operations
  gridImport: async (files, config = {}) => {
    const fileBytes = [];
    for (const file of files) {
      const bytes = new Uint8Array(await file.arrayBuffer());
      fileBytes.push(Array.from(bytes));
    }
    const library = config.overrideWorkflow ? null : await wasmApi.getWorkflows();
    return wasm.grid_import(fileBytes, config, library ?? {});
  },
  gridImportFolder: async () => ({
    imported: [],
    errors: ['Folder import not available in WASM mode'],
  }),
  gridStart: async ids => wasm.grid_start(ids.map(Number)),
  gridStop: async ids => wasm.grid_stop(ids.map(Number)),
  gridPause: async ids => wasm.grid_pause(ids.map(Number)),
  gridResume: async ids => wasm.grid_resume(ids.map(Number)),
  gridDelete: async ids => wasm.grid_delete(ids.map(Number)),
  gridUpdateConfig: async (ids, config) => wasm.grid_update_config(ids.map(Number), config),
  bulkUpdateConfigs: async entries => {
    const succeeded = [];
    const failed = [];
    for (const { id, config } of entries) {
      try {
        await wasm.update_instance_config(Number(id), config);
        succeeded.push(id);
      } catch (e) {
        failed.push({ id, error: e?.toString() });
      }
    }
    return { succeeded, failed };
  },
  gridTag: async (ids, addTags, removeTags) =>
    wasm.grid_tag(ids.map(Number), addTags || [], removeTags || []),
  listSummaries: async () => wasm.list_summaries(),
  setInstanceTags: async (id, tags) => wasm.set_instance_tags(Number(id), tags),
  getInstanceTorrent: async id => wasm.get_instance_torrent(Number(id)),
  getInstanceSummary: async id => wasm.get_instance_summary(Number(id)),
  browseFolders: async () => ({ path: '/', parent: null, entries: [] }),
  setLogLevel: async () => {
    // No-op for WASM — no IPC overhead concern
  },
  closeToTray: async () => {},
  quitApp: async () => {},
  cancelClosePrompt: async () => {},
};

// Dynamic API getter that returns the appropriate implementation
// based on the detected runtime environment
function getApi() {
  if (isServerMode) {
    return serverApi;
  }
  if (isTauri) {
    return tauriApi;
  }
  return wasmApi;
}

// The window and the local MCP server belong to this app, whichever backend it controls
const SHELL_METHODS = new Set(['closeToTray', 'quitApp', 'cancelClosePrompt', 'respondMcpAccess']);

// Export a proxy that always uses the correct API
export const api = new Proxy(
  {},
  {
    get(_, prop) {
      const currentApi = isTauri && SHELL_METHODS.has(prop) ? tauriApi : getApi();
      return currentApi[prop];
    },
  }
);

// Export mode detection for UI
export function getRunMode() {
  if (isServerMode) return 'server';
  if (isTauri) return 'desktop';
  return 'wasm';
}
