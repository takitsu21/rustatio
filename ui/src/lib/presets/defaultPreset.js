import { api } from '$lib/api.js';
import { readStorageJson, writeStorageJson, removeStorageItem } from '$lib/core/storage.js';
import { normalizePreset } from '$lib/presets/customPreset.js';

const DEFAULT_PRESET_KEY = 'rustatio-default-preset';
export const DEFAULT_PRESET_CHANGED_EVENT = 'rustatio:default-preset-changed';

let cachedDefaultPreset = loadLocalDefaultPreset();

function loadLocalDefaultPreset() {
  if (typeof localStorage === 'undefined') {
    return null;
  }

  const stored = readStorageJson(DEFAULT_PRESET_KEY, null);
  return stored ? normalizePreset(stored) : null;
}

function saveLocalDefaultPreset(preset) {
  if (typeof localStorage === 'undefined') {
    return;
  }

  if (preset) {
    writeStorageJson(DEFAULT_PRESET_KEY, preset);
  } else {
    removeStorageItem(DEFAULT_PRESET_KEY);
  }
}

function emitDefaultPresetChanged() {
  if (
    typeof window === 'undefined' ||
    typeof window.dispatchEvent !== 'function' ||
    typeof Event !== 'function'
  ) {
    return;
  }

  window.dispatchEvent(new Event(DEFAULT_PRESET_CHANGED_EVENT));
}

export function getDefaultPreset() {
  return cachedDefaultPreset;
}

export function getDefaultPresetId() {
  return cachedDefaultPreset?.id ?? null;
}

export async function refreshDefaultPreset() {
  const next = normalizePreset(await api.getDefaultPreset());
  const changed = JSON.stringify(cachedDefaultPreset) !== JSON.stringify(next);
  cachedDefaultPreset = next;
  saveLocalDefaultPreset(cachedDefaultPreset);
  if (changed) {
    emitDefaultPresetChanged();
  }
  return cachedDefaultPreset;
}

export async function setDefaultPreset(preset) {
  if (!preset || !preset.id || !preset.settings) {
    throw new Error('Invalid preset object');
  }

  const data = normalizePreset({
    id: preset.id,
    name: preset.name,
    settings: preset.settings,
  });

  await api.setDefaultPreset(data);
  cachedDefaultPreset = data;
  saveLocalDefaultPreset(data);
  emitDefaultPresetChanged();
  return data;
}

export async function clearDefaultPreset() {
  await api.clearDefaultPreset();
  cachedDefaultPreset = null;
  saveLocalDefaultPreset(null);
  emitDefaultPresetChanged();
}
