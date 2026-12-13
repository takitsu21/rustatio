import { writable, derived, get } from 'svelte/store';
import { api, getRunMode } from '$lib/api';
import { normalizeViewMode } from '$lib/core/viewMode.js';
import { sameId } from '$lib/core/utils.js';
import { instanceActions } from '$lib/core/instanceStore.js';
import { applyResult, mergeGridSummary } from './gridUpdates.js';
import {
  applyAllGridFilters,
  applyBaseGridFilters,
  applySearchFilter,
  applyStateFilter,
  buildStateFilterEntries,
  buildTagFilterEntries,
  buildTrackerFilterEntries,
} from '$lib/grid/gridFilters.js';

const VIEW_MODE_KEY = 'rustatio-view-mode';

function loadViewMode() {
  try {
    return normalizeViewMode(localStorage.getItem(VIEW_MODE_KEY));
  } catch {
    return 'standard';
  }
}

export const viewMode = writable(loadViewMode());

viewMode.subscribe(mode => {
  try {
    localStorage.setItem(VIEW_MODE_KEY, normalizeViewMode(mode));
  } catch {
    // localStorage unavailable
  }
});

// All instance summaries from the server
export const gridInstances = writable([]);

// Selected instance IDs
export const selectedIds = writable(new Set());

// Filter/search state
export const gridFilters = writable({
  search: '',
  stateFilter: 'all',
  tagFilter: [],
  trackerFilter: [],
  tagSearch: '',
  trackerSearch: '',
});

export const stateFilterEntries = derived(
  [gridInstances, gridFilters],
  ([$instances, $filters]) => {
    const scoped = applyBaseGridFilters(applySearchFilter($instances, $filters), {
      ...$filters,
      stateFilter: 'all',
    });
    return buildStateFilterEntries(scoped);
  }
);

export const tagFilterEntries = derived([gridInstances, gridFilters], ([$instances, $filters]) => {
  const scoped = applyStateFilter(applySearchFilter($instances, $filters), $filters);
  return buildTagFilterEntries(scoped, $filters);
});

export const trackerFilterEntries = derived(
  [gridInstances, gridFilters],
  ([$instances, $filters]) => {
    const scoped = applyBaseGridFilters($instances, { ...$filters, trackerFilter: [] });
    return buildTrackerFilterEntries(scoped, $filters);
  }
);

// Sorting state
export const gridSort = writable({
  column: 'name',
  direction: 'asc',
});

// Filtered + sorted instances (derived)
export const filteredGridInstances = derived(
  [gridInstances, gridFilters, gridSort],
  ([$instances, $filters, $sort]) => {
    let result = applyAllGridFilters($instances, $filters);

    // Sort
    result = [...result].sort((a, b) => {
      const sortKey = $sort.column === 'progress' ? 'torrentCompletion' : $sort.column;
      let aVal = a[sortKey];
      let bVal = b[sortKey];

      if (typeof aVal === 'string') {
        aVal = aVal.toLowerCase();
        bVal = (bVal || '').toLowerCase();
      }

      if (aVal < bVal) return $sort.direction === 'asc' ? -1 : 1;
      if (aVal > bVal) return $sort.direction === 'asc' ? 1 : -1;
      return 0;
    });

    return result;
  }
);

// Polling interval reference
let pollInterval = null;
let isFetching = false;

// Track IDs with in-flight background operations (start/stop).
// Maps id -> { optimistic: 'starting'|'stopping', target: 'running'|'stopped', ts: Date.now() }
// fetchSummaries preserves the optimistic state until the backend catches up or TTL expires.
const PENDING_TTL_MS = 30000;
const pendingStateIds = new Map();

// Preserve optimistic start/stop states until the backend catches up or the TTL expires.
function reconcileSummary(summary) {
  const key = String(summary.id);
  const pending = pendingStateIds.get(key);
  if (!pending) return summary;

  const backendState = summary.state?.toLowerCase();

  // Backend caught up to target state — clear pending
  if (backendState === pending.target) {
    pendingStateIds.delete(key);
    return summary;
  }

  // TTL expired — clear pending, use backend state
  if (Date.now() - pending.ts > PENDING_TTL_MS) {
    pendingStateIds.delete(key);
    return summary;
  }

  // Still pending — preserve optimistic state
  return { ...summary, state: pending.optimistic };
}

async function runAction(ids, request, onSuccess) {
  const result = await request(ids).catch(async error => {
    const message = error?.message || String(error);
    recordResult(ids, { failed: ids.map(id => ({ id, error: message })) });
    await gridActions.fetchSummaries();
    throw error;
  });
  const successful = recordResult(ids, result);
  await gridActions.fetchSummaries();
  await onSuccess(successful);
  return result;
}

function recordResult(ids, result) {
  const { updated, successful } = applyResult(get(gridInstances), ids, result);
  for (const { id } of result.failed) {
    pendingStateIds.delete(String(id));
  }
  gridInstances.set(updated);
  return successful;
}

function changeState(ids, request, isRunning, isPaused = false) {
  return runAction(ids, request, successful =>
    Promise.all(
      successful.map(id => instanceActions.syncInstanceState(id, { isRunning, isPaused }))
    )
  );
}

function transition(ids, starting) {
  const optimistic = starting ? 'starting' : 'stopping';
  const target = starting ? 'running' : 'stopped';
  const keys = new Set(ids.map(String));
  const ts = Date.now();
  for (const key of keys) pendingStateIds.set(key, { optimistic, target, ts });
  gridInstances.update(rows =>
    rows.map(row => (keys.has(String(row.id)) ? { ...row, state: optimistic } : row))
  );
  return changeState(ids, starting ? api.gridStart : api.gridStop, starting);
}

function remove(ids) {
  return runAction(ids, api.gridDelete, successful => {
    selectedIds.update(selected => {
      const next = new Set(selected);
      for (const id of successful) next.delete(id);
      return next;
    });
    return Promise.all(successful.map(id => instanceActions.removeInstanceFromStore(id)));
  });
}

// After grid import, fetch actual backend configs so the standard view shows
// the real per-instance rates (randomized from range) instead of default preset values.
async function syncImportedInstances(imported, importConfig = {}) {
  const importedIds = new Set(imported.map(inst => String(inst.id)));
  try {
    const serverInstances = await api.listInstances();
    if (serverInstances?.length > 0) {
      const matched = serverInstances.filter(inst => importedIds.has(String(inst.id)));
      instanceActions.mergeServerInstances(matched);
      for (const inst of matched) {
        importedIds.delete(String(inst.id));
      }
    }
  } catch {
    // listInstances may not return config (Tauri/WASM)
  }
  // Fallback for instances not found in listInstances — use the import config
  // so the standard view reflects the actual rates/client/settings from the import dialog
  const defaults = importConfig.baseConfig || {};
  if (importConfig.autoStart) defaults.autoStart = true;
  for (const id of importedIds) {
    const inst = imported.find(i => String(i.id) === id);
    await instanceActions.addInstanceToStore(id, inst?.name || '', defaults);
  }
}

export const gridActions = {
  fetchSummaries: async () => {
    if (isFetching) return;
    isFetching = true;
    try {
      // Desktop and server advance fakers in backend schedulers. WASM has no
      // scheduler, so its grid still advances running fakers before reading.
      if (getRunMode() === 'wasm') {
        const running = get(gridInstances).filter(i => i.state === 'running');
        await Promise.allSettled(running.map(i => api.updateStatsOnly(i.id)));
      }
      const summaries = await api.listSummaries();
      if (!summaries) return;

      // Reconcile pending optimistic states with backend reality
      const previous = new Map(get(gridInstances).map(row => [String(row.id), row]));
      gridInstances.set(
        summaries.map(row => mergeGridSummary(previous.get(String(row.id)), reconcileSummary(row)))
      );
    } catch (error) {
      console.error('Failed to fetch summaries:', error);
    } finally {
      isFetching = false;
    }
  },

  // Apply pushed summaries (SSE) to the grid without an extra fetch.
  applySummaries: (summaries = []) => {
    const current = get(gridInstances);
    if (current.length === 0 || !Array.isArray(summaries) || summaries.length === 0) return;

    const byId = new Map(
      summaries.filter(s => s && s.id != null).map(s => [String(s.id), reconcileSummary(s)])
    );
    if (byId.size === 0) return;

    let matched = false;
    const next = current.map(inst => {
      const summary = byId.get(String(inst.id));
      if (!summary) return inst;
      matched = true;
      return mergeGridSummary(inst, summary);
    });

    if (matched) gridInstances.set(next);
  },

  startPolling: (intervalMs = 1000) => {
    gridActions.stopPolling();
    gridActions.fetchSummaries();
    pollInterval = setInterval(() => gridActions.fetchSummaries(), intervalMs);
  },

  stopPolling: () => {
    if (pollInterval) {
      clearInterval(pollInterval);
      pollInterval = null;
    }
  },

  selectAll: () => {
    const all = get(filteredGridInstances);
    selectedIds.set(new Set(all.map(i => i.id)));
  },

  deselectAll: () => {
    selectedIds.set(new Set());
  },

  getSelectedIds: () => {
    return [...get(selectedIds)];
  },

  toggleSort: column => {
    gridSort.update(s => {
      if (s.column === column) {
        return { column, direction: s.direction === 'asc' ? 'desc' : 'asc' };
      }
      return { column, direction: 'asc' };
    });
  },

  gridStart: async () => {
    const ids = gridActions.getSelectedIds();
    if (ids.length === 0) return;
    const instances = get(gridInstances);
    const startable = ids.filter(id => {
      const inst = instances.find(i => sameId(i.id, id));
      return inst?.state?.toLowerCase() === 'stopped';
    });
    if (startable.length === 0) return;
    return transition(startable, true);
  },

  gridStop: async () => {
    const ids = gridActions.getSelectedIds();
    if (ids.length === 0) return;
    const instances = get(gridInstances);
    const stoppable = ids.filter(id => {
      const inst = instances.find(i => sameId(i.id, id));
      const s = inst?.state?.toLowerCase();
      return s === 'running' || s === 'idle' || s === 'paused' || s === 'starting';
    });
    if (stoppable.length === 0) return;
    return transition(stoppable, false);
  },

  gridPause: async () => {
    const ids = gridActions.getSelectedIds();
    if (ids.length === 0) return;
    const instances = get(gridInstances);
    const pauseable = ids.filter(id => {
      const inst = instances.find(i => sameId(i.id, id));
      const s = inst?.state?.toLowerCase();
      return s === 'running' || s === 'idle';
    });
    if (pauseable.length === 0) return;
    return changeState(pauseable, api.gridPause, true, true);
  },

  gridResume: async () => {
    const ids = gridActions.getSelectedIds();
    if (ids.length === 0) return;
    const instances = get(gridInstances);
    const resumable = ids.filter(id => {
      const inst = instances.find(i => sameId(i.id, id));
      return inst?.state?.toLowerCase() === 'paused';
    });
    if (resumable.length === 0) return;
    return changeState(resumable, api.gridResume, true);
  },

  gridDelete: async () => {
    const ids = gridActions.getSelectedIds();
    if (ids.length === 0) return;
    return remove(ids);
  },

  gridTag: async (addTags, removeTags) => {
    const ids = gridActions.getSelectedIds();
    if (ids.length === 0) return;
    const result = await api.gridTag(ids, addTags, removeTags);
    await gridActions.fetchSummaries();
    return result;
  },

  import: async (files, config = {}) => {
    const result = await api.gridImport(files, config);
    if (result?.imported?.length > 0) {
      await syncImportedInstances(result.imported, config);
    }
    await gridActions.fetchSummaries();
    return result;
  },

  importFolder: async (path, config = {}) => {
    const result = await api.gridImportFolder(path, config);
    if (result?.imported?.length > 0) {
      await syncImportedInstances(result.imported, config);
    }
    await gridActions.fetchSummaries();
    return result;
  },

  // Single-instance actions (used by context menu)
  startInstance: id => transition([id], true),
  stopInstance: id => transition([id], false),
  pauseInstance: id => changeState([id], api.gridPause, true, true),
  resumeInstance: id => changeState([id], api.gridResume, true),
  deleteInstance: id => remove([id]),

  selectByState: state => {
    const all = get(filteredGridInstances);
    const matching = all.filter(i => i.state?.toLowerCase() === state);
    selectedIds.set(new Set(matching.map(i => i.id)));
  },

  selectByTag: tag => {
    const all = get(filteredGridInstances);
    const matching = all.filter(i => i.tags?.includes(tag));
    selectedIds.set(new Set(matching.map(i => i.id)));
  },

  invertSelection: () => {
    const all = get(filteredGridInstances);
    const current = get(selectedIds);
    const inverted = new Set();
    for (const inst of all) {
      if (!current.has(inst.id)) inverted.add(inst.id);
    }
    selectedIds.set(inverted);
  },
};
