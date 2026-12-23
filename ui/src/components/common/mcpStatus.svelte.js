import { api, getRunMode } from '$lib/api.js';

const POLL_MS = 5000;

let state = $state(null);
let error = $state('');
let now = $state(Date.now());
let subscribers = 0;
let timer = null;

export function isMcpDesktop() {
  return getRunMode() === 'desktop';
}

export function isMcpSupported() {
  return getRunMode() !== 'wasm';
}

export function getMcpState() {
  return state;
}

export function getMcpError() {
  return error;
}

export function getMcpNow() {
  return now;
}

export function setMcpState(next) {
  state = next;
  error = '';
  now = Date.now();
}

export async function refreshMcpStatus({ reportError = false } = {}) {
  if (!isMcpSupported()) return state;

  try {
    const next = await api.getMcpStatus();
    state = next;
    error = '';
    return next;
  } catch (e) {
    error = e?.message || String(e);
    if (reportError) throw e;
    return null;
  } finally {
    now = Date.now();
  }
}

export function subscribeMcpPolling() {
  if (!isMcpSupported()) return () => {};

  subscribers += 1;
  if (subscribers === 1) {
    timer = setInterval(() => {
      refreshMcpStatus();
    }, POLL_MS);
  }

  return () => {
    subscribers = Math.max(0, subscribers - 1);
    if (subscribers === 0 && timer) {
      clearInterval(timer);
      timer = null;
    }
  };
}
