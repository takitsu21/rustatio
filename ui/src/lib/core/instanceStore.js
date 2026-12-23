import { writable, get } from 'svelte/store';
import { api } from '$lib/api';
import { getDefaultPreset } from '$lib/presets/defaultPreset.js';
import { automation } from '$lib/presets/customPreset.js';
import { library, loadLibrary } from './library.js';
import { matchesConfig, registerTorrent } from './fakerConfig.js';
import { normalizePreset } from '$lib/presets/customPreset.js';
import { getRemoteServer, getRunMode } from '$lib/api.js';
import {
  getIdlingStatus,
  getRuntimeStatus,
  getStatusFromStats,
  getTrackerIssue,
} from '$lib/core/status.js';
import { mergeSummary } from '$lib/core/instanceSync.js';
import { hydrateInstances } from '$lib/core/instanceHydration.js';
import {
  getActiveInstanceIndex,
  getBackendInstanceStateFlags,
  normalizeId,
  sameId,
  selectActiveInstanceId,
  serializeSessionInstances,
  shouldRetryDesktopRestore,
} from '$lib/core/utils.js';

// Desktop app running its own instances, not controlling a remote server
function isLocalDesktop() {
  return getRunMode() === 'desktop';
}

function isServerMode() {
  return getRunMode() === 'server';
}

// Helper to convert bytes to MB (rounded to integer)
const bytesToMB = bytes => Math.round((bytes || 0) / (1024 * 1024));

// Compute the effective (randomized) stop ratio
export function computeEffectiveRatio(stopAtRatio, randomizeRatio, randomRatioRangePercent) {
  if (!randomizeRatio) {
    return null;
  }
  const base = parseFloat(stopAtRatio) || 2.0;
  const range = (parseFloat(randomRatioRangePercent) || 10) / 100;
  const variation = 1 + (Math.random() * 2 - 1) * range;
  return parseFloat((base * variation).toFixed(4));
}

// Create default instance state
function createDefaultInstance(id, defaults = {}) {
  const pick = (key, fallback) => (defaults[key] !== undefined ? defaults[key] : fallback);

  return {
    id: normalizeId(id),

    // Torrent state
    torrent: null,
    torrentPath: '',
    stats: null,
    isRunning: false,
    isPaused: false,

    // Instance source (manual or watch_folder)
    source: defaults.source || 'manual',

    // Intervals
    updateInterval: null,

    // Cumulative stats (preserved across sessions, not editable by user)
    cumulativeUploaded: pick('cumulativeUploaded', 0),
    cumulativeDownloaded: pick('cumulativeDownloaded', 0),

    // Form values
    selectedClient: defaults.selectedClient || 'qbittorrent',
    selectedClientVersion: defaults.selectedClientVersion || null,
    uploadRate: pick('uploadRate', 50),
    downloadRate: pick('downloadRate', 100),
    port: pick('port', 6881),
    numWant: pick('numWant', 50),
    vpnPortSync: pick('vpnPortSync', false),
    completionPercent: pick('completionPercent', 0),
    initialUploaded: pick('initialUploaded', 0),
    initialDownloaded: pick('initialDownloaded', 0),
    randomizeRates: pick('randomizeRates', true),
    randomRangePercent: pick('randomRangePercent', 20),
    updateIntervalSeconds: pick('updateIntervalSeconds', 5),

    // Stop conditions
    stopAtRatioEnabled: pick('stopAtRatioEnabled', false),
    stopAtRatio: pick('stopAtRatio', 2.0),
    randomizeRatio: pick('randomizeRatio', false),
    randomRatioRangePercent: pick('randomRatioRangePercent', 10),
    effectiveStopAtRatio:
      defaults.effectiveStopAtRatio !== undefined
        ? defaults.effectiveStopAtRatio
        : defaults.randomizeRatio && defaults.stopAtRatioEnabled
          ? computeEffectiveRatio(
              defaults.stopAtRatio ?? 2.0,
              true,
              defaults.randomRatioRangePercent ?? 10
            )
          : null,
    stopAtUploadedEnabled: pick('stopAtUploadedEnabled', false),
    stopAtUploadedGB: pick('stopAtUploadedGB', 10),
    stopAtDownloadedEnabled: pick('stopAtDownloadedEnabled', false),
    stopAtDownloadedGB: pick('stopAtDownloadedGB', 10),
    stopAtSeedTimeEnabled: pick('stopAtSeedTimeEnabled', false),
    stopAtSeedTimeHours: pick('stopAtSeedTimeHours', 24),
    idleWhenNoLeechers: pick('idleWhenNoLeechers', false),
    idleWhenNoSeeders: pick('idleWhenNoSeeders', false),

    // Post stop action
    postStopAction: pick('postStopAction', 'idle'),
    workflow: defaults.workflow ?? null,

    // Scrape interval
    scrapeInterval: pick('scrapeInterval', 60),

    // Progressive rates
    progressiveRatesEnabled: pick('progressiveRatesEnabled', false),
    targetUploadRate: pick('targetUploadRate', 100),
    targetDownloadRate: pick('targetDownloadRate', 200),
    progressiveDurationHours: pick('progressiveDurationHours', 1),

    // Status
    statusMessage: 'Select a torrent file to begin',
    statusType: 'warning',
  };
}

async function buildNewInstanceDefaults(defaults = {}) {
  const presetDefaults =
    normalizePreset(await api.getDefaultPreset())?.settings || getDefaultPreset()?.settings || {};
  const serverMode = isServerMode();
  const serverDefaults = serverMode
    ? buildInstanceConfigDefaultsFromServer(await api.getDefaultConfig())
    : {};
  const vpnPortSync = serverMode
    ? (defaults.vpnPortSync ?? presetDefaults.vpnPortSync ?? serverDefaults.vpnPortSync ?? false)
    : false;

  return {
    ...serverDefaults,
    ...presetDefaults,
    ...automation({ ...serverDefaults, ...presetDefaults }, get(library)),
    ...defaults,
    vpnPortSync,
  };
}

// Global lock to prevent concurrent config saves from different sources
export let isConfigSaving = false;

// Prevent overlapping backend reconciliation runs (avoids duplicate inserts)
let isReconcilingBackend = false;

// Save session (localStorage for web, Tauri config for desktop)
async function saveSession(instances, activeId) {
  // A remote server keeps its own session; a local copy could be restored onto another server
  if (getRemoteServer()) return;

  // Prevent concurrent saves
  if (isConfigSaving) return;

  try {
    isConfigSaving = true;

    if (isLocalDesktop()) {
      // Desktop: Save to Tauri config file
      const config = get(globalConfig);
      if (!config) return;

      config.instances = serializeSessionInstances(instances);
      config.active_instance_id = getActiveInstanceIndex(instances, activeId);
      await api.updateConfig(config);
    } else {
      // Web: Save to localStorage
      const sessionData = {
        instances: serializeSessionInstances(instances),
        active_instance_id: activeId,
      };

      // Save to localStorage
      localStorage.setItem('rustatio-session', JSON.stringify(sessionData));
    }
  } catch (error) {
    console.error('Failed to save session:', error);
  } finally {
    isConfigSaving = false;
  }
}

// Load session from storage (localStorage for web, Tauri config for desktop)
function loadSessionFromStorage(config = null) {
  if (getRemoteServer()) return null;

  try {
    let sessionData;

    if (isLocalDesktop() && config) {
      // Desktop: Load from Tauri config
      sessionData = config;
    } else {
      // Web: Load from localStorage
      const stored = localStorage.getItem('rustatio-session');
      if (!stored) return null;
      sessionData = JSON.parse(stored);
    }

    const hasInstances = Array.isArray(sessionData.instances) && sessionData.instances.length > 0;
    const hasActiveSelection =
      sessionData.active_instance_id !== null && sessionData.active_instance_id !== undefined;

    if (!hasInstances && !hasActiveSelection) {
      return null;
    }

    return {
      instances: (sessionData.instances || []).map(inst => ({
        torrentPath: inst.torrent_path,
        torrentName: inst.torrent_name || null,
        torrent: inst.torrent_data || null, // Restore torrent data for web
        selectedClient: inst.selected_client,
        selectedClientVersion: inst.selected_client_version,
        uploadRate: inst.upload_rate,
        downloadRate: inst.download_rate,
        port: inst.port,
        vpnPortSync: inst.vpn_port_sync || false,
        completionPercent: inst.completion_percent,
        initialUploaded: bytesToMB(inst.initial_uploaded),
        initialDownloaded: bytesToMB(inst.initial_downloaded),
        cumulativeUploaded: bytesToMB(inst.cumulative_uploaded),
        cumulativeDownloaded: bytesToMB(inst.cumulative_downloaded),
        randomizeRates: inst.randomize_rates,
        randomRangePercent: inst.random_range_percent,
        updateIntervalSeconds: inst.update_interval_seconds,
        scrapeInterval: inst.scrape_interval ?? 60,
        stopAtRatioEnabled: inst.stop_at_ratio_enabled,
        stopAtRatio: inst.stop_at_ratio,
        randomizeRatio: inst.randomize_ratio || false,
        randomRatioRangePercent: inst.random_ratio_range_percent ?? 10,
        effectiveStopAtRatio: inst.effective_stop_at_ratio ?? null,
        stopAtUploadedEnabled: inst.stop_at_uploaded_enabled,
        stopAtUploadedGB: inst.stop_at_uploaded_gb,
        stopAtDownloadedEnabled: inst.stop_at_downloaded_enabled,
        stopAtDownloadedGB: inst.stop_at_downloaded_gb,
        stopAtSeedTimeEnabled: inst.stop_at_seed_time_enabled,
        stopAtSeedTimeHours: inst.stop_at_seed_time_hours,
        idleWhenNoLeechers: inst.idle_when_no_leechers || false,
        idleWhenNoSeeders: inst.idle_when_no_seeders || false,
        postStopAction: inst.post_stop_action || 'idle',
        workflow: inst.workflow,
        progressiveRatesEnabled: inst.progressive_rates_enabled,
        targetUploadRate: inst.target_upload_rate,
        targetDownloadRate: inst.target_download_rate,
        progressiveDurationHours: inst.progressive_duration_hours,
      })),
      activeInstanceId: isLocalDesktop()
        ? sessionData.active_instance_real_id
        : sessionData.active_instance_id,
      activeInstanceIndex: isLocalDesktop()
        ? (sessionData.active_instance_id ?? sessionData.active_instance_index)
        : sessionData.active_instance_index,
    };
  } catch (error) {
    console.error('Failed to load session from storage:', error);
    return null;
  }
}

// Store for all instances
export const instances = writable([]);

// Store for active instance ID
export const activeInstanceId = writable(null);

// Store for global config (set from App.svelte)
export const globalConfig = writable(null);

// Writable store for active instance (manually updated to avoid orphan effect in Svelte 5)
export const activeInstance = writable(null);

// Export saveSession for use in App.svelte
export { saveSession };

// Helper function to update activeInstance store
// Only fires set() if the active instance reference actually changed,
// preventing unnecessary subscription notifications.
function updateActiveInstanceStore() {
  const $instances = get(instances);
  const $activeInstanceId = get(activeInstanceId);
  const active =
    $instances.find(inst => sameId(inst.id, $activeInstanceId)) || $instances[0] || null;
  if (active !== get(activeInstance)) {
    activeInstance.set(active);
  }
}

function buildInstanceConfigDefaultsFromServer(serverInst) {
  const config = serverInst.config || serverInst;
  return {
    selectedClient: config.client_type,
    selectedClientVersion: config.client_version,
    uploadRate: config.upload_rate,
    downloadRate: config.download_rate,
    port: config.port,
    numWant: config.num_want,
    updateIntervalSeconds: config.update_interval_seconds,
    vpnPortSync: config.vpn_port_sync || false,
    completionPercent: config.completion_percent,
    initialUploaded: bytesToMB(config.initial_uploaded),
    initialDownloaded: bytesToMB(config.initial_downloaded),
    randomizeRates: config.randomize_rates,
    randomRangePercent: config.random_range_percent,
    stopAtRatioEnabled: config.stop_at_ratio != null,
    stopAtRatio: config.stop_at_ratio ?? 2.0,
    randomizeRatio: config.randomize_ratio || false,
    randomRatioRangePercent: config.random_ratio_range_percent ?? 10,
    effectiveStopAtRatio: null,
    stopAtUploadedEnabled: config.stop_at_uploaded != null,
    stopAtUploadedGB: (config.stop_at_uploaded || 0) / (1024 * 1024 * 1024),
    stopAtDownloadedEnabled: config.stop_at_downloaded != null,
    stopAtDownloadedGB: (config.stop_at_downloaded || 0) / (1024 * 1024 * 1024),
    stopAtSeedTimeEnabled: config.stop_at_seed_time != null,
    stopAtSeedTimeHours: (config.stop_at_seed_time || 0) / 3600,
    idleWhenNoLeechers: config.idle_when_no_leechers || false,
    idleWhenNoSeeders: config.idle_when_no_seeders || false,
    postStopAction: config.post_stop_action || 'idle',
    workflow: config.workflow ?? null,
    progressiveRatesEnabled: config.progressive_rates || false,
    targetUploadRate: config.target_upload_rate ?? 100,
    targetDownloadRate: config.target_download_rate ?? 200,
    progressiveDurationHours: (config.progressive_duration ?? 3600) / 3600,
    scrapeInterval: config.scrape_interval ?? 60,
  };
}

function buildInstanceDefaultsFromServer(serverInst) {
  return {
    source: serverInst.source || 'manual',
    ...buildInstanceConfigDefaultsFromServer(serverInst),
    cumulativeUploaded: bytesToMB(serverInst.stats.uploaded),
    cumulativeDownloaded: bytesToMB(serverInst.stats.downloaded),
  };
}

function buildRestoredInstance(serverInst, statusMessage = 'restored from server') {
  const instance = createDefaultInstance(
    serverInst.id,
    buildInstanceDefaultsFromServer(serverInst)
  );
  const summary = serverInst.torrent;
  instance.torrent = summary;
  instance.torrentPath = summary.name;
  instance.stats = serverInst.stats;

  const state = serverInst.stats.state;
  const flags = getBackendInstanceStateFlags(state);
  instance.isRunning = flags.isRunning;
  instance.isPaused = flags.isPaused;

  const trackerIssue = getTrackerIssue(serverInst.stats);
  let idleStatus = null;
  if (flags.isIdling) {
    const derived = getStatusFromStats(serverInst.stats);
    idleStatus = {
      statusMessage: derived.statusMessage || 'Idling',
      statusType: derived.statusType || 'idle',
      statusIcon: derived.statusIcon || null,
    };
  }
  Object.assign(
    instance,
    getRuntimeStatus({
      trackerIssue,
      isPaused: instance.isPaused,
      idleStatus,
      isRunning: instance.isRunning,
      pausedMessage: `Paused - ${statusMessage}`,
      runningMessage: `Running - ${statusMessage}`,
    })
  );

  return instance;
}

function buildMergedInstance(serverInst) {
  const instance = createDefaultInstance(
    String(serverInst.id),
    buildInstanceDefaultsFromServer(serverInst)
  );

  instance.torrent = serverInst.torrent;
  instance.torrentPath = serverInst.torrent.name;
  instance.stats = serverInst.stats;

  const state = serverInst.stats.state;
  const flags = getBackendInstanceStateFlags(state);
  instance.isRunning = flags.isRunning;
  instance.isPaused = flags.isPaused;

  const idleStatus = flags.isIdling
    ? serverInst.stats?.is_idling
      ? getStatusFromStats(serverInst.stats)
      : getIdlingStatus()
    : null;
  Object.assign(
    instance,
    getRuntimeStatus({
      isPaused: instance.isPaused,
      idleStatus,
      isRunning: instance.isRunning,
      pausedMessage: 'Paused - added from watch folder',
      runningMessage: 'Running - added from watch folder',
      readyMessage: 'Ready to start - added from watch folder',
    })
  );

  return instance;
}

async function loadDesktopRestoredInstances(config) {
  const savedSession = loadSessionFromStorage(config);
  const maxAttempts = shouldRetryDesktopRestore(savedSession) ? 10 : 1;

  for (let attempt = 0; attempt < maxAttempts; attempt++) {
    const serverInstances = await api.listInstances();
    if (serverInstances && serverInstances.length > 0) {
      return {
        restoredInstances: serverInstances.map(serverInst =>
          buildRestoredInstance(serverInst, 'restored from desktop state')
        ),
        savedSession,
      };
    }

    const summaries = await api.listSummaries();
    if (Array.isArray(summaries) && summaries.length > 0) {
      await instanceActions.reconcileWithBackend();
      const currentInstances = get(instances);
      if (currentInstances.length > 0) {
        return {
          restoredInstances: currentInstances,
          savedSession,
        };
      }
    }

    if (attempt < maxAttempts - 1) {
      await new Promise(r => setTimeout(r, 300));
    }
  }

  return {
    restoredInstances: null,
    savedSession,
  };
}

// Actions
export const instanceActions = {
  // Initialize - create first instance or restore from storage/server
  initialize: async () => {
    await loadLibrary();
    try {
      // Load config if in Tauri mode
      let config = null;
      if (isLocalDesktop()) {
        config = await api.getConfig();
        globalConfig.set(config);
      }

      // For server mode and desktop, try to restore from backend first.
      if (typeof api.listInstances === 'function') {
        try {
          let savedSession = null;
          let restoredInstances = null;

          if (isLocalDesktop()) {
            const restored = await loadDesktopRestoredInstances(config);
            restoredInstances = restored.restoredInstances;
            savedSession = restored.savedSession;
          } else {
            const serverInstances = await api.listInstances();
            if (serverInstances && serverInstances.length > 0) {
              restoredInstances = serverInstances.map(serverInst =>
                buildRestoredInstance(serverInst, 'restored from server')
              );
            }
          }

          if (restoredInstances && restoredInstances.length > 0) {
            instances.set(restoredInstances);
            activeInstanceId.set(selectActiveInstanceId(restoredInstances, savedSession));

            updateActiveInstanceStore();

            return restoredInstances[0].id;
          }
        } catch (error) {
          // Falling back would create a blank instance on a server that has others
          if (getRemoteServer()) throw error;
          console.warn(
            isLocalDesktop()
              ? 'Failed to restore instances from Tauri backend, falling back to config:'
              : 'Failed to fetch instances from server, falling back to localStorage:',
            error
          );
        }
      }

      // Fall back to localStorage/config restoration (web/WASM mode, or backend had no instances)
      const savedSession = loadSessionFromStorage(config);

      if (savedSession && savedSession.instances && savedSession.instances.length > 0) {
        // Restore from saved session
        const restoredInstances = [];
        for (const savedInst of savedSession.instances) {
          // Create backend instance
          const instanceId = await api.createInstance();

          // Create frontend instance with saved settings
          const instance = createDefaultInstance(instanceId, savedInst);

          // Try to restore torrent file
          if (savedInst.torrentPath) {
            if (isLocalDesktop() || (getRunMode() === 'wasm' && savedInst.torrent)) {
              instance.torrent = await registerTorrent(
                api,
                { ...instance, torrent: savedInst.torrent },
                isLocalDesktop() ? savedInst.torrentPath : null
              ).catch(error => {
                instance.statusMessage = `Failed to restore torrent: ${error}`;
                instance.statusType = 'warning';
                return null;
              });
              if (instance.torrent) {
                instance.torrentPath = savedInst.torrentPath;
                instance.statusMessage = 'Ready to start faking';
                instance.statusType = 'idle';
              }
            } else {
              instance.statusMessage = 'Please re-upload your torrent file';
              instance.statusType = 'warning';
            }
          }

          restoredInstances.push(instance);
        }

        instances.set(restoredInstances);

        // Set active instance based on saved id, then index as a fallback.
        activeInstanceId.set(selectActiveInstanceId(restoredInstances, savedSession));

        updateActiveInstanceStore();
        return restoredInstances[0].id;
      } else {
        // No saved session - create first instance with default preset if available
        const instanceId = await api.createInstance();

        const effectiveDefaults = await buildNewInstanceDefaults();

        const newInstance = createDefaultInstance(instanceId, effectiveDefaults);
        instances.set([newInstance]);
        activeInstanceId.set(newInstance.id);
        updateActiveInstanceStore();
        return newInstance.id;
      }
    } catch (error) {
      console.error('Failed to initialize:', error);
      throw error;
    }
  },

  // Add a new instance
  addInstance: async (defaults = {}) => {
    try {
      const instanceId = await api.createInstance();

      const effectiveDefaults = await buildNewInstanceDefaults(defaults);

      const newInstance = createDefaultInstance(instanceId, effectiveDefaults);

      // Newest first so freshly created instances stay visible at the top
      instances.update(insts => [newInstance, ...insts]);
      activeInstanceId.set(newInstance.id);
      updateActiveInstanceStore();

      // Save session after adding instance
      await saveSession(get(instances), newInstance.id);

      return newInstance.id;
    } catch (error) {
      console.error('Failed to create instance:', error);
      throw error;
    }
  },

  // Remove an instance
  // Set force=true to delete watch folder instances (when the file is missing)
  removeInstance: async (id, force = false) => {
    const currentInstances = get(instances);

    // Find the instance to check its source
    const instanceToRemove = currentInstances.find(inst => sameId(inst.id, id));
    if (!force && instanceToRemove && instanceToRemove.source === 'watch_folder') {
      throw new Error(
        'Cannot delete watch folder instance. Delete the torrent file from the watch folder instead.'
      );
    }

    try {
      // If this is the last instance, create a new empty one on the backend first
      let newInstanceId = null;
      let newInstance = null;
      if (currentInstances.length === 1) {
        newInstanceId = await api.createInstance();
        const effectiveDefaults = await buildNewInstanceDefaults();
        newInstance = createDefaultInstance(newInstanceId, effectiveDefaults);
      }

      // Delete the instance on the backend
      // Ignore "not found" errors - the instance may have been lost on server restart
      try {
        await api.deleteInstance(id, force);
      } catch (deleteError) {
        // Only log, don't throw - we still want to clean up the frontend
        console.warn(
          `Backend delete failed (may be expected after restart): ${deleteError.message}`
        );
      }

      let newActiveId = newInstanceId;

      // Atomically remove old instance and add new one (if last instance) in single update
      instances.update(insts => {
        const filtered = insts.filter(inst => !sameId(inst.id, id));

        // If we're removing the active instance, switch to the new one or first available
        const currentActiveId = get(activeInstanceId);
        if (sameId(currentActiveId, id)) {
          newActiveId = newActiveId || filtered[0]?.id || null;
          activeInstanceId.set(newActiveId);
        }

        // Add new instance in the same update to avoid flicker
        if (newInstance) {
          return [newInstance, ...filtered];
        }
        return filtered;
      });

      updateActiveInstanceStore();

      // Save session after removing instance
      await saveSession(get(instances), newActiveId || get(activeInstanceId));
    } catch (error) {
      console.error('Failed to remove instance:', error);
      throw error;
    }
  },

  // Select/switch to an instance
  selectInstance: id => {
    activeInstanceId.set(normalizeId(id));
    updateActiveInstanceStore();
  },

  // Update a specific instance
  updateInstance: (id, updates) => {
    // Don't update if no changes
    const currentInstances = get(instances);
    const currentInst = currentInstances.find(i => sameId(i.id, id));
    if (!currentInst) return;

    // Check if updates are actually different
    let hasChanges = false;
    for (const key in updates) {
      if (currentInst[key] !== updates[key]) {
        hasChanges = true;
        break;
      }
    }

    if (!hasChanges) return;

    instances.update(insts => {
      return insts.map(inst => {
        if (sameId(inst.id, id)) {
          return { ...inst, ...updates };
        }
        return inst;
      });
    });

    // Only update active instance store if the modified instance is the active one
    if (sameId(get(activeInstanceId), id)) {
      updateActiveInstanceStore();
    }
  },

  // Update the currently active instance
  updateActiveInstance: updates => {
    const currentId = get(activeInstanceId);
    if (currentId !== null) {
      instanceActions.updateInstance(currentId, updates);
    }
  },

  // Get instance by ID
  getInstance: id => {
    const currentInstances = get(instances);
    return currentInstances.find(inst => sameId(inst.id, id));
  },

  // Get current active instance
  getActiveInstance: () => {
    return get(activeInstance);
  },

  // Merge a new instance from server (used for real-time sync with watch folder)
  // Returns true if a new instance was added, false if it already existed
  mergeServerInstance: serverInst => {
    const serverId = String(serverInst.id);
    const currentInstances = get(instances);
    const existingInstance = currentInstances.find(inst => String(inst.id) === serverId);

    if (existingInstance) {
      // Instance already exists, no need to merge
      return false;
    }

    // Add to instances store (newest first)
    instances.update(insts => [buildMergedInstance(serverInst), ...insts]);
    updateActiveInstanceStore();

    return true;
  },

  // Merge multiple server instances in one store update.
  // Used after a bulk import so adding N instances does not trigger N full-array copies.
  mergeServerInstances: serverInstances => {
    if (!Array.isArray(serverInstances) || serverInstances.length === 0) {
      return 0;
    }

    const currentInstances = get(instances);
    const knownIds = new Set(currentInstances.map(inst => String(inst.id)));
    const added = [];

    for (const serverInst of serverInstances) {
      const serverId = String(serverInst.id);
      if (knownIds.has(serverId)) continue;
      knownIds.add(serverId);
      added.push(buildMergedInstance(serverInst));
    }

    if (added.length === 0) return 0;

    // Match the newest-first order produced by repeated mergeServerInstance calls.
    added.reverse();
    instances.update(insts => [...added, ...insts]);
    updateActiveInstanceStore();

    return added.length;
  },

  // Reconcile frontend instances with backend instances.
  // Adds missing backend instances and removes stale watch-folder instances.
  // Uses listSummaries so it works for both server and desktop backends.
  reconcileWithBackend: async (opts = {}) => {
    if (isReconcilingBackend) {
      return;
    }

    isReconcilingBackend = true;

    try {
      const pruneMissingLoaded = Boolean(opts.pruneMissingLoaded);
      const summaries = await api.listSummaries();
      if (!Array.isArray(summaries)) return;

      const backendIds = new Set(summaries.map(summary => String(summary.id)));

      const currentActive = get(activeInstanceId);
      const currentActiveKey = currentActive === null ? null : String(currentActive);
      let nextActive = currentActive;
      let removedAny = false;

      instances.update(current => {
        const filtered = current.filter(inst => {
          if (backendIds.has(String(inst.id))) return true;

          const hasLoadedTorrent = Boolean(inst.torrent) || Boolean(inst.torrentPath);
          if (inst.source === 'watch_folder') {
            removedAny = true;
            return false;
          }

          if (pruneMissingLoaded && hasLoadedTorrent) {
            removedAny = true;
            return false;
          }

          return true;
        });

        const hasActive =
          currentActiveKey !== null && filtered.some(inst => String(inst.id) === currentActiveKey);
        if (!hasActive) {
          nextActive = filtered[0]?.id ?? null;
        }

        return filtered;
      });

      const nextActiveKey = nextActive === null ? null : String(nextActive);
      if (nextActiveKey !== currentActiveKey) {
        activeInstanceId.set(nextActive);
      }

      // Ensure all backend instances exist in the standard store.
      // Build the missing list first so a single backend read hydrates all of them.
      const knownIds = new Set(get(instances).map(inst => String(inst.id)));
      const missing = summaries.filter(summary => !knownIds.has(String(summary.id)));
      if (missing.length > 0) {
        await instanceActions.ensureInstances(
          missing.map(summary => summary.id),
          missing
        );
      }

      // Defensive dedupe in case overlapping UI actions inserted same id twice.
      let dedupedAny = false;
      instances.update(current => {
        const seen = new Set();
        const deduped = [];
        for (const inst of current) {
          const key = String(inst.id);
          if (seen.has(key)) {
            dedupedAny = true;
            continue;
          }
          seen.add(key);
          deduped.push(inst);
        }
        return deduped;
      });

      if (dedupedAny) {
        const currentActiveAfterDedup = get(activeInstanceId);
        const hasActive =
          currentActiveAfterDedup !== null &&
          get(instances).some(inst => String(inst.id) === String(currentActiveAfterDedup));
        if (!hasActive) {
          activeInstanceId.set(get(instances)[0]?.id ?? null);
        }
      }

      // Refresh runtime state and stats for all existing instances using the
      // summaries we already fetched instead of issuing a second backend read.
      await instanceActions.syncAllInstanceStates(summaries);

      if (removedAny || nextActiveKey !== currentActiveKey) {
        updateActiveInstanceStore();
      }
    } catch (error) {
      console.warn('Failed to reconcile instances with backend:', error);
    } finally {
      isReconcilingBackend = false;
    }
  },

  // Ensure an instance exists in the standard store (used when switching from grid to standard view)
  // If the instance doesn't exist, fetch it from the server or create a default entry.
  // Pass a pre-fetched serverInstance to avoid one backend read per instance.
  // Returns the instance ID if successfully ensured.
  ensureInstance: async (id, gridSummary = null, serverInstance) => {
    const normalizedId = String(id);
    const currentInstances = get(instances);
    const existing = currentInstances.find(inst => String(inst.id) === normalizedId);

    // Use the caller-provided server instance when available (bulk paths read once).
    // undefined means "read the backend once"; null means "known absent".
    let serverInst = serverInstance;
    if (serverInst === undefined) {
      try {
        const serverInstances = await api.listInstances();
        serverInst = (serverInstances || []).find(inst => String(inst.id) === normalizedId) ?? null;
      } catch {
        // listInstances may not be available or may return [] (Tauri/WASM)
        serverInst = null;
      }
    }

    if (serverInst) {
      if (existing) {
        // Update existing instance with actual backend config
        instanceActions.updateInstance(
          normalizedId,
          buildInstanceConfigDefaultsFromServer(serverInst)
        );
        if (
          gridSummary?.source &&
          (gridSummary.source === 'watch_folder' || gridSummary.source === 'manual')
        ) {
          instanceActions.updateInstance(existing.id, {
            source: gridSummary.source,
          });
        }
        return String(existing.id);
      }
      instanceActions.mergeServerInstance(serverInst);
      return normalizedId;
    }

    if (existing) {
      if (
        gridSummary?.source &&
        (gridSummary.source === 'watch_folder' || gridSummary.source === 'manual')
      ) {
        instanceActions.updateInstance(existing.id, {
          source: gridSummary.source,
        });
      }
      return String(existing.id);
    }

    // Fallback: create a frontend instance and hydrate torrent from backend
    if (gridSummary) {
      const defaults = await buildNewInstanceDefaults();
      const source = gridSummary.source === 'watch_folder' ? 'watch_folder' : 'manual';
      const instance = createDefaultInstance(normalizedId, { ...defaults, source });
      instance.torrentPath = gridSummary.name || '';

      // Apply backend state from grid summary
      const summaryState = gridSummary.state?.toLowerCase();
      if (summaryState === 'running' || summaryState === 'starting' || summaryState === 'idle') {
        instance.isRunning = true;
        instance.isPaused = false;
      } else if (summaryState === 'paused') {
        instance.isRunning = true;
        instance.isPaused = true;
      }

      try {
        const torrent = await api.getInstanceSummary(id);
        if (torrent) {
          instance.torrent = torrent;
          instance.torrentPath = gridSummary.name || torrent.name || '';
        }
      } catch {
        instance.torrentPath = gridSummary.name || '';
      }

      const trackerIssue = getTrackerIssue(gridSummary);
      if (trackerIssue) {
        instance.trackerMessage = trackerIssue.statusMessage;
      }
      const idleStatus =
        summaryState === 'idle'
          ? gridSummary?.isIdling
            ? getStatusFromStats(gridSummary)
            : getIdlingStatus()
          : null;
      const status = getRuntimeStatus({
        trackerIssue,
        isPaused: instance.isPaused,
        idleStatus,
        isRunning: instance.isRunning,
        includeReady: false,
      });
      if (status) {
        Object.assign(instance, status);
      } else if (instance.torrent) {
        instance.statusMessage = 'Ready to start faking';
        instance.statusType = 'idle';
      } else {
        instance.statusMessage = gridSummary.name
          ? 'Loaded from grid view'
          : 'Select a torrent file to begin';
        instance.statusType = gridSummary.name ? 'idle' : 'warning';
      }

      instances.update(insts => [...insts, instance]);
      updateActiveInstanceStore();
      return String(instance.id);
    }

    return null;
  },

  // Ensure multiple instances exist in the standard store with a single backend read.
  // Used by grid bulk edit and reconciliation so N instances don't trigger N list calls.
  ensureInstances: async (ids, summaries = []) => {
    return hydrateInstances(
      ids,
      summaries,
      () => api.listInstances(),
      (normalizedId, summary, serverInst) =>
        instanceActions.ensureInstance(normalizedId, summary, serverInst)
    );
  },

  // Add an instance to the standard store from grid import data
  addInstanceToStore: async (id, name, importDefaults = {}) => {
    const currentInstances = get(instances);
    if (currentInstances.some(inst => sameId(inst.id, id))) return;

    const defaults = await buildNewInstanceDefaults(importDefaults);
    const instance = createDefaultInstance(id, defaults);

    try {
      const torrent = await api.getInstanceSummary(id);
      if (torrent) {
        instance.torrent = torrent;
        instance.torrentPath = name || torrent.name || '';
        const trackerIssue = getTrackerIssue(instance.stats);
        if (trackerIssue) {
          instance.statusMessage = trackerIssue.statusMessage;
          instance.statusType = trackerIssue.statusType;
          instance.statusIcon = trackerIssue.statusIcon;
        } else {
          instance.statusMessage = 'Ready to start faking';
          instance.statusType = 'idle';
        }
      }
    } catch {
      instance.torrentPath = name || '';
      instance.statusMessage = name ? 'Loaded from grid view' : 'Select a torrent file to begin';
      instance.statusType = name ? 'idle' : 'warning';
    }

    // If the import auto-started the instance, reflect that in the standard view
    if (importDefaults.autoStart) {
      instance.isRunning = true;
      instance.statusMessage = 'Actively faking ratio...';
      instance.statusType = 'running';
    }

    instances.update(insts => [instance, ...insts]);
    updateActiveInstanceStore();
  },

  // Sync runtime state (isRunning, isPaused, stats) for a single instance from the backend.
  // Used by grid actions to propagate state changes to the standard view store.
  syncInstanceState: async (id, { isRunning, isPaused, stats } = {}) => {
    const currentInstances = get(instances);
    const existing = currentInstances.find(inst => sameId(inst.id, id));
    if (!existing) return;

    const updates = {};
    if (isRunning !== undefined) updates.isRunning = isRunning;
    if (isPaused !== undefined) updates.isPaused = isPaused;
    if (stats !== undefined) updates.stats = stats;

    const status = getRuntimeStatus({
      trackerIssue: getTrackerIssue(stats),
      isPaused,
      isRunning,
      includeReady: isRunning === false,
    });
    if (status) {
      Object.assign(updates, status);
    }

    instanceActions.updateInstance(id, updates);
  },

  // Sync all instance states and stats from the backend summaries.
  // Called when switching from grid view back to standard view.
  syncAllInstanceStates: async (summaries = null) => {
    try {
      const list = Array.isArray(summaries) ? summaries : await api.listSummaries();
      if (!list) return;

      const summaryMap = new Map(list.map(s => [String(s.id), s]));
      const currentInstances = get(instances);

      let changedAny = false;
      const updatedInstances = currentInstances.map(inst => {
        const summary = summaryMap.get(String(inst.id));
        if (!summary) return inst;

        const next = mergeSummary(inst, summary);
        if (next !== inst) changedAny = true;
        return next;
      });

      // Only notify subscribers when at least one instance actually changed,
      // so idle polls stay free for large instance lists.
      if (changedAny) {
        instances.set(updatedInstances);
        updateActiveInstanceStore();
      }
    } catch (error) {
      console.warn('Failed to sync instance states:', error);
    }
  },

  // Take over settings changed by another client, given as [{ id, config }]
  applyConfigs: updates => {
    const configs = new Map(updates.map(({ id, config }) => [String(id), config]));
    const current = get(instances);
    const next = current.map(inst => {
      const config = configs.get(String(inst.id));
      if (!config || matchesConfig(inst, config)) return inst;
      const settings = buildInstanceConfigDefaultsFromServer({ config });
      // Live stats are ahead of the saved completion while running
      if (inst.isRunning) settings.completionPercent = inst.completionPercent;
      settings.effectiveStopAtRatio = config.effective_stop_at_ratio ?? null;
      return { ...inst, ...settings };
    });
    if (next.every((inst, index) => inst === current[index])) return;

    instances.set(next);
    updateActiveInstanceStore();
  },

  // Apply pushed summaries (SSE) to the standard store.
  // Returns the summaries that actually changed their instance.
  applySummaries: (summaries = []) => {
    const currentInstances = get(instances);
    if (currentInstances.length === 0 || !Array.isArray(summaries) || summaries.length === 0) {
      return [];
    }

    const summaryMap = new Map(
      summaries.filter(s => s && s.id != null).map(s => [String(s.id), s])
    );
    if (summaryMap.size === 0) return [];

    const changed = [];
    const updatedInstances = currentInstances.map(inst => {
      const summary = summaryMap.get(String(inst.id));
      if (!summary) return inst;

      const next = mergeSummary(inst, summary);
      if (next === inst) return inst;
      changed.push(summary);
      return next;
    });

    if (changed.length > 0) {
      instances.set(updatedInstances);
      updateActiveInstanceStore();
    }
    return changed;
  },

  // Remove instance from frontend (used when server sends delete event)
  removeInstanceFromStore: async id => {
    const currentInstances = get(instances);

    const exists = currentInstances.some(inst => sameId(inst.id, id));
    if (!exists) {
      return false;
    }

    // If this is the last instance, create a new empty replacement first
    let newInstance = null;
    if (currentInstances.length === 1) {
      const newId = await api.createInstance();
      const defaults = await buildNewInstanceDefaults();
      newInstance = createDefaultInstance(newId, defaults);
    }

    instances.update(insts => {
      const filtered = insts.filter(inst => !sameId(inst.id, id));

      const currentActiveId = get(activeInstanceId);
      if (sameId(currentActiveId, id)) {
        activeInstanceId.set(newInstance?.id || filtered[0]?.id || null);
      }

      if (newInstance) {
        return [...filtered, newInstance];
      }
      return filtered;
    });

    updateActiveInstanceStore();
    return true;
  },
};
