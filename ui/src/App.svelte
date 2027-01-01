<script>
  import { onMount, onDestroy } from 'svelte';
  import { get } from 'svelte/store';
  import { FolderOpen } from '@lucide/svelte';
  import Automation from './components/workflow/Automation.svelte';
  import {
    initWasm,
    api,
    listenToLogs,
    getRemoteServer,
    listenToInstanceEvents,
    getRunMode,
    checkAuthStatus,
    verifyAuthToken,
    getAuthToken,
    remoteConnected,
  } from './lib/api.js';

  // Import instance stores
  import {
    instances,
    activeInstance,
    activeInstanceId,
    instanceActions,
    saveSession,
  } from './lib/core/instanceStore.js';
  import {
    getPausedStatus,
    getRunningStatus,
    getStatusFromStats,
    isRetryableTrackerError,
  } from './lib/core/status.js';
  import { sameId } from './lib/core/utils.js';
  import { createVisibilityCheck, statsMode } from './lib/core/viewMode.js';
  import { devLog } from './lib/core/devLog.js';
  import { formatBytes as formatBytesBase } from './lib/core/format.js';
  import { getForwardedPort, isNetworkConfigured } from './lib/core/network.js';
  import { getVpnPortSyncEnabled } from './components/common/vpnPortSync.js';

  // Import components
  import Header from './components/layout/Header.svelte';
  import Sidebar from './components/layout/Sidebar.svelte';
  import DetailHeader from './components/layout/DetailHeader.svelte';
  import TransferRail from './components/layout/TransferRail.svelte';
  import ServersDialog from './components/layout/ServersDialog.svelte';
  import ServerUnavailable from './components/layout/ServerUnavailable.svelte';
  import SettingsDialog from './components/layout/SettingsDialog.svelte';
  import McpApproval from './components/common/McpApproval.svelte';
  import TorrentSelector from './components/common/TorrentSelector.svelte';
  import ConfigurationForm from './components/config/ConfigurationForm.svelte';
  import ProgressBars from './components/stats/ProgressBars.svelte';
  import SessionStats from './components/stats/SessionStats.svelte';
  import TotalStats from './components/stats/TotalStats.svelte';
  import RateGraph from './components/stats/RateGraph.svelte';
  import Logs from './components/common/Logs.svelte';
  import ProxySettings from './components/common/ProxySettings.svelte';
  import AuthPage from './components/common/AuthPage.svelte';
  import BaseModal from './components/common/BaseModal.svelte';
  import Button from './lib/components/ui/button.svelte';
  import ConfirmDialog from './components/common/ConfirmDialog.svelte';
  import GridView from './components/grid/GridView.svelte';
  import WatchView from './components/watch/WatchView.svelte';
  import {
    buildFakerConfig,
    getCalculatedInitialDownloaded,
    registerTorrent,
  } from './lib/core/fakerConfig.js';

  // Import grid store
  import { viewMode, gridActions, gridInstances } from './lib/grid/gridStore.js';
  import { focusWatchQuery } from './lib/watch/watchViewState.js';
  import { aggregateInstances, aggregateSummaries } from './lib/core/aggregate.js';
  import { resetZoom, zoomIn, zoomOut } from './lib/core/zoomStore.svelte.js';

  // Import theme store
  import { initializeTheme, handleClickOutside } from './lib/themes/themeStore.svelte.js';

  // Check if running in Tauri
  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  let isServerMode = $derived(getRunMode() === 'server');

  // Global transfer totals for the bottom rail (grid summaries in grid mode, stores elsewhere)
  let railTotals = $derived(
    $viewMode === 'grid' ? aggregateSummaries($gridInstances) : aggregateInstances($instances)
  );

  // Loading state to prevent UI flash during initialization
  let isInitialized = $state(false);

  // Authentication state
  let showAuthDialog = $state(false);
  let closePromptVisible = $state(false);
  let rememberCloseChoice = $state(false);
  let errorDialogOpen = $state(false);
  let errorDialogTitle = $state('Error');
  let errorDialogMessage = $state('');

  // Flag to prevent store subscriptions from firing during initialization
  let isInitializing = true;

  // Client information (populated from API during initialization)
  let clientInfos = $state([]);
  let clientInfosRefreshing = $state(false);

  // Derived lookup objects for client data
  let clientVersions = $derived(Object.fromEntries(clientInfos.map(c => [c.id, c.versions])));
  let clientDefaultPorts = $derived(
    Object.fromEntries(clientInfos.map(c => [c.id, c.default_port]))
  );
  let clients = $derived(clientInfos.map(c => ({ id: c.id, name: c.name })));

  // Logs
  // Every instance writes here, so keep enough lines for the history of a single torrent.
  const MAX_LOGS = 5000;
  let logs = $state.raw([]);
  let showLogs = $state(false);

  // RAF batching for log events — accumulate in plain array, flush once per frame
  let logBuffer = [];
  let logRafId = null;

  // Sidebar state
  let sidebarOpen = $state(false);
  let sidebarCollapsed = $state(false);

  // Settings dialog
  let showSettings = $state(false);
  let showServers = $state(false);
  let serverUnavailable = $state(false);
  let settingsTab = $state('general');

  // Store cleanup functions
  let unsubActiveInstance = null;
  let unsubSessionSave = null;
  let unsubViewMode = null;
  let unsubActiveInstanceId = null;
  let instanceEventsCleanup = null;
  let logsCleanup = null;
  let closeRequestedCleanup = null;
  let unsubRemoteConnected = null;
  let windowVisible = $state(true);
  let checkVisibility = null;
  let desktopReconcileIntervalId = null;
  let trackerRetryIntervalId = null;
  let networkStatusIntervalId = null;
  let networkStatus = $state(null);
  let networkStatusLoading = $state(false);
  let networkStatusError = $state(null);
  // Debounce timer for syncing config to server
  let configSyncTimeout = null;
  let editingWorkflow = $state(null);
  let syncingId = null;

  async function saveWorkflow(id, workflow, all = false, settings = null) {
    const targets = $instances.filter(instance => all || sameId(instance.id, id));
    if (!targets.length) throw new Error('Instance no longer exists.');
    const loaded = targets.filter(instance => instance.torrent);
    const saved = loaded.length && !settings ? await api.listInstances() : [];
    const configs = new Map(saved.map(item => [String(item.id), item.config]));
    const entries = loaded.map(instance => {
      // Keep backend-only settings intact unless the form has a pending edit.
      const pending = configSyncTimeout && sameId(instance.id, syncingId);
      const config =
        (!pending && configs.get(String(instance.id))) ||
        buildFakerConfig({ ...instance, ...settings }, clientVersions, {
          isServerMode,
          useCalculatedInitialDownloaded: true,
        });
      if (!workflow) {
        return {
          id: instance.id,
          config: {
            ...config,
            workflow: null,
            stop_at_ratio: null,
            effective_stop_at_ratio: null,
            stop_at_uploaded: null,
            stop_at_downloaded: null,
            stop_at_seed_time: null,
          },
        };
      }
      return { id: instance.id, config: { ...config, workflow } };
    });
    if (configSyncTimeout && targets.some(instance => sameId(instance.id, syncingId))) {
      clearTimeout(configSyncTimeout);
      configSyncTimeout = null;
    }
    const { failed } = entries.length ? await api.bulkUpdateConfigs(entries) : { failed: [] };
    for (const target of targets) {
      if (!failed.some(item => sameId(item.id, target.id))) {
        instanceActions.updateInstance(
          target.id,
          settings ??
            (workflow
              ? { workflow }
              : {
                  workflow: null,
                  stopAtRatioEnabled: false,
                  effectiveStopAtRatio: null,
                  stopAtUploadedEnabled: false,
                  stopAtDownloadedEnabled: false,
                  stopAtSeedTimeEnabled: false,
                })
        );
      }
    }
    if (!isTauri && !isServerMode) await saveSession($instances, $activeInstanceId);
    if (failed.length)
      throw new Error(`Could not update ${failed.length} instance(s): ${failed[0].error}`);
  }

  // Beforeunload handler reference for cleanup
  let beforeUnloadHandler = null;

  // Track previous client to detect changes
  let previousClient = null;
  let previousClientInstanceId = null;

  // Global error handler
  if (typeof window !== 'undefined') {
    window.addEventListener('error', event => {
      console.error('Global error caught:', event.error);
      console.error('Error message:', event.message);
      console.error('Error stack:', event.error?.stack);
    });

    window.addEventListener('unhandledrejection', event => {
      console.error('Unhandled promise rejection:', event.reason);
    });
  }

  async function refreshNetworkStatus() {
    networkStatusLoading = true;
    networkStatusError = null;

    try {
      const result = await api.getNetworkStatus();
      if (result) {
        networkStatus = result;
        if (isNetworkConfigured(result) === false && !result.proxy_enabled) {
          stopNetworkStatusPolling();
        }
      } else {
        networkStatus = null;
        networkStatusError = 'unavailable';
      }
    } catch (error) {
      networkStatusError = error.message || 'Failed to fetch';
    } finally {
      networkStatusLoading = false;
    }
  }

  function startNetworkStatusPolling() {
    if (networkStatusIntervalId) return;
    networkStatusIntervalId = setInterval(refreshNetworkStatus, 15000);
    refreshNetworkStatus();
  }

  function stopNetworkStatusPolling() {
    if (!networkStatusIntervalId) return;
    clearInterval(networkStatusIntervalId);
    networkStatusIntervalId = null;
  }

  function showErrorDialog(title, message) {
    errorDialogTitle = title;
    errorDialogMessage = message;
    errorDialogOpen = true;
  }

  // =============================================================================
  // Interface zoom: Ctrl/Cmd +, -, 0 and Ctrl/Cmd + wheel
  // =============================================================================

  let zoomWheelAccumulator = 0;
  let zoomWheelLockedUntil = 0;

  function handleZoomKeydown(event) {
    if (!(event.ctrlKey || event.metaKey) || event.altKey) return;

    const { key, code } = event;

    if (key === '+' || key === '=' || code === 'NumpadAdd') {
      event.preventDefault();
      event.stopPropagation();
      zoomIn();
      return;
    }

    if (key === '-' || key === '_' || code === 'NumpadSubtract') {
      event.preventDefault();
      event.stopPropagation();
      zoomOut();
      return;
    }

    if (key === '0' || code === 'Numpad0') {
      event.preventDefault();
      event.stopPropagation();
      resetZoom();
    }
  }

  function handleZoomWheel(event) {
    if (!(event.ctrlKey || event.metaKey)) return;

    event.preventDefault();
    // Let Svelte Flow zoom around the pointer, even at the app's zoom limits.
    if (event.target instanceof Element && event.target.closest('.svelte-flow')) return;

    const now = Date.now();
    if (now < zoomWheelLockedUntil) return;

    zoomWheelAccumulator += event.deltaY;
    if (Math.abs(zoomWheelAccumulator) < 24) return;

    zoomWheelAccumulator = 0;
    zoomWheelLockedUntil = now + 120;

    if (event.deltaY < 0) {
      zoomIn();
    } else {
      zoomOut();
    }
  }

  // The window must stay closable even when a remote server is unreachable
  async function listenForCloseRequests() {
    try {
      const { listen } = await import('@tauri-apps/api/event');
      closeRequestedCleanup = await listen('app-close-requested', () => {
        const behavior = localStorage.getItem('rustatio-close-behavior');
        if (behavior === 'tray') {
          handleCloseToTray();
        } else if (behavior === 'quit') {
          handleQuitFromPrompt();
        } else {
          closePromptVisible = true;
        }
      });
    } catch (error) {
      console.error('Failed to subscribe to close prompt events:', error);
    }
  }

  // Load configuration on mount
  onMount(async () => {
    if (isTauri) await listenForCloseRequests();

    try {
      // Initialize WASM/detect server mode
      await initWasm();

      // Check if authentication is required (server mode only)
      const status = await checkAuthStatus().catch(error => {
        console.error('Remote server is unreachable:', error);
      });
      if (!status) {
        showServerUnavailable();
        return;
      }
      const { authEnabled } = status;

      if (authEnabled) {
        // Check if we have a valid token stored
        const storedToken = getAuthToken();
        if (storedToken) {
          const { valid, rejected } = await verifyAuthToken();
          if (!valid && !rejected && getRemoteServer()) {
            showServerUnavailable();
            return;
          }
          if (!valid) {
            // Token is invalid, show auth dialog
            showAuthDialog = true;
            isInitialized = true;
            return; // Don't continue initialization until authenticated
          }
        } else {
          // No token stored, show auth dialog
          showAuthDialog = true;
          isInitialized = true;
          return; // Don't continue initialization until authenticated
        }
      } else {
        // Auth not enabled
      }

      // Continue with normal initialization
      await continueInitialization();
    } catch (error) {
      console.error('Failed to initialize app:', error);
      devLog('error', 'Failed to initialize:', error);
      if (getRemoteServer()) {
        showServerUnavailable();
        return;
      }
      // Still show UI even if there's an error
      isInitialized = true;
    }

    await finishSetup();
  });

  function showServerUnavailable() {
    serverUnavailable = true;
    isInitialized = true;
  }

  // Theme, shortcuts and store subscriptions, once the backend is ready
  async function finishSetup() {
    // Initialize theme
    initializeTheme();

    // Close dropdown when clicking outside
    document.addEventListener('click', handleClickOutside);

    // Interface zoom shortcuts
    window.addEventListener('keydown', handleZoomKeydown, true);
    window.addEventListener('wheel', handleZoomWheel, { passive: false, capture: true });

    // Set up reactive subscriptions using store.subscribe instead of $effect
    // This avoids the orphan effect error in Svelte 5
    unsubActiveInstance = activeInstance.subscribe(inst => {
      if (!inst || isInitializing) return;

      // Update client version when client changes
      if (inst.selectedClient && clientVersions[inst.selectedClient]) {
        if (
          !inst.selectedClientVersion ||
          !clientVersions[inst.selectedClient].includes(inst.selectedClientVersion)
        ) {
          instanceActions.updateInstance(inst.id, {
            selectedClientVersion: clientVersions[inst.selectedClient][0],
          });
        }
      }

      // Update port when client changes (only if not running and client actually changed)
      if (
        inst.selectedClient &&
        !inst.isRunning &&
        !inst.vpnPortSync &&
        clientDefaultPorts[inst.selectedClient] &&
        sameId(previousClientInstanceId, inst.id) &&
        previousClient !== null &&
        previousClient !== inst.selectedClient
      ) {
        instanceActions.updateInstance(inst.id, {
          port: clientDefaultPorts[inst.selectedClient],
        });
      }

      // Track current client for next comparison
      previousClient = inst.selectedClient;
      previousClientInstanceId = inst.id;
    });

    // Config save is handled by saveSession below, so we don't need a separate subscription

    // Auto-save session when instances change (throttled to prevent infinite loops)
    // Don't save session if any instance is currently running to avoid saves during faking
    let saveSessionTimeout = null;
    let hasCompletedFirstSave = false;

    unsubSessionSave = instances.subscribe(insts => {
      if (isInitializing) return;

      // Skip if any instance is running (faking)
      const hasRunningInstance = insts.some(inst => inst.isRunning);
      if (hasRunningInstance) return;

      const activeInst = get(activeInstance);
      if (insts.length > 0 && activeInst) {
        // Throttle session saves to prevent infinite loops
        clearTimeout(saveSessionTimeout);
        saveSessionTimeout = setTimeout(() => {
          // Skip the first save after initialization - this is just the initial load
          if (!hasCompletedFirstSave) {
            hasCompletedFirstSave = true;
            return;
          }

          saveSession(insts, activeInst.id);
        }, 500);
      }
    });

    // Re-sync standard store when switching away from grid mode
    unsubViewMode = viewMode.subscribe(mode => {
      if (isInitializing) return;

      if (mode === 'grid') {
        // Entering grid mode: stop live stats (grid has its own polling)
        stopLiveStats();
        return;
      }

      if (mode === 'watch') {
        stopLiveStats();
        return;
      }

      // Leaving grid mode: reconcile instances and restart polling
      instanceActions.reconcileWithBackend().then(() => {
        const currentInstances = get(instances);
        for (const inst of currentInstances) {
          if (inst.isRunning && !inst.updateInterval) {
            startPollingForInstance(inst.id, inst.updateIntervalSeconds ?? 5);
          }
        }
        // Start live stats for the active instance
        const currentActiveId = get(activeInstanceId);
        if (currentActiveId) {
          startLiveStatsForInstance(currentActiveId);
        }
      });
    });

    // Transfer live stats polling when the active instance changes
    unsubActiveInstanceId = activeInstanceId.subscribe(newActiveId => {
      if (isInitializing || !newActiveId) return;
      // Only manage live stats in standard view
      if (get(viewMode) !== 'standard') return;

      const instance = get(instances).find(i => sameId(i.id, newActiveId));
      if (instance && instance.isRunning && !instance.isPaused) {
        startLiveStatsForInstance(newActiveId);
      } else {
        stopLiveStats();
      }
    });

    // Changes made during an outage were never pushed to us
    let wasConnected = true;
    unsubRemoteConnected = remoteConnected.subscribe(connected => {
      if (connected && !wasConnected) {
        instanceActions.reconcileWithBackend({ pruneMissingLoaded: true });
        api
          .listInstances()
          .then(applyRemoteConfigs)
          .catch(error => console.warn('Failed to refresh instance settings:', error));
        if (get(viewMode) === 'grid') gridActions.fetchSummaries();
      }
      wasConnected = connected;
    });

    // Set up beforeunload warning for WASM mode only
    // In WASM mode, refreshing the page stops all running torrents
    // Server mode persists state, so no warning needed there
    const runMode = getRunMode();
    if (runMode === 'wasm') {
      beforeUnloadHandler = event => {
        const currentInstances = get(instances);
        const hasRunning = currentInstances.some(inst => inst.isRunning);

        if (hasRunning) {
          // Standard way to show beforeunload dialog
          event.preventDefault();
          // Chrome requires returnValue to be set
          event.returnValue = '';
          return '';
        }
      };
      window.addEventListener('beforeunload', beforeUnloadHandler);
    }

    if (isTauri) {
      import('@tauri-apps/api/window')
        .then(({ getCurrentWindow }) => {
          checkVisibility = createVisibilityCheck(getCurrentWindow(), setWindowVisible);
          refreshVisibility();
        })
        .catch(error => console.error('Failed to access desktop window:', error));
      window.addEventListener('focus', refreshVisibility);
      window.addEventListener('blur', refreshVisibility);

      desktopReconcileIntervalId = setInterval(() => {
        // The tray can hide an already unfocused window without a blur event.
        if (get(viewMode) === 'standard') refreshVisibility();
        // A remote server pushes its changes instead
        if (!isServerMode) instanceActions.reconcileWithBackend();
      }, 3000);
    }

    // Wait for stores to settle before allowing saves
    // This prevents initial subscription fires from triggering saves during app load
    await new Promise(resolve => setTimeout(resolve, 100));

    // Mark initialization as complete
    isInitializing = false;
  }

  function refreshVisibility() {
    checkVisibility?.().catch(error => console.warn('Failed to check window visibility:', error));
  }

  function setWindowVisible(visible) {
    windowVisible = visible;
    if (!visible) {
      stopLiveStats();
    } else if (get(viewMode) === 'standard') {
      const instance = getInstance(get(activeInstanceId));
      if (statsMode(instance) === 'snapshot') {
        refreshSnapshot(instance);
      } else {
        startLiveStatsForInstance(instance?.id);
      }
    }
  }

  // Summaries omit chart history and elapsed time. Paused and stopped sessions
  // won't get another live tick to fill those in after restore.
  async function refreshSnapshot(instance) {
    const stats = await api.getStats(instance.id).catch(error => {
      console.warn('Failed to refresh restored stats:', error);
    });
    if (!stats || !windowVisible || get(viewMode) !== 'standard') return;
    if (!sameId(get(activeInstanceId), instance.id)) return;
    const current = getInstance(instance.id);
    if (current?.stats !== instance.stats || current.manualStop) return;
    instanceActions.updateInstance(instance.id, { stats });
  }

  async function refreshClientInfos(force = false) {
    if (clientInfosRefreshing) return null;

    clientInfosRefreshing = true;
    try {
      const infos = await api.refreshClientInfos(force);
      if (Array.isArray(infos) && infos.length > 0) {
        clientInfos = infos;
      }
      return null;
    } catch (error) {
      console.warn('Failed to refresh client infos:', error);
      return 'Could not check for client updates.';
    } finally {
      clientInfosRefreshing = false;
    }
  }

  // Continue initialization after authentication (called after auth is verified)
  async function continueInitialization() {
    // Fetch client information from backend
    try {
      clientInfos = await api.getClientInfos();
    } catch (error) {
      console.error('Failed to load client infos:', error);
      // Fallback to empty - UI will be limited but won't crash
      clientInfos = [];
    }

    void refreshClientInfos(false);

    // Load config from localStorage
    const storedShowLogs = localStorage.getItem('rustatio-show-logs');
    showLogs = storedShowLogs ? JSON.parse(storedShowLogs) : false;

    // Log level priority for filtering
    const LOG_LEVELS = { error: 0, warn: 1, info: 2, debug: 3, trace: 4 };

    // Sync initial log level to backend (gates IPC emission on the Rust side)
    const initialLogLevel = localStorage.getItem('rustatio-log-level') || 'info';
    api.setLogLevel(initialLogLevel);

    // Set up log listener with RAF batching
    logsCleanup = await listenToLogs(logEvent => {
      // Filter logs based on configured log level
      const configuredLevel = localStorage.getItem('rustatio-log-level') || 'info';
      const eventPriority = LOG_LEVELS[logEvent.level] ?? 2;
      const configuredPriority = LOG_LEVELS[configuredLevel] ?? 2;

      if (eventPriority > configuredPriority) {
        return;
      }

      logBuffer.push(logEvent);

      // Schedule a single RAF flush if not already pending
      if (logRafId === null) {
        logRafId = requestAnimationFrame(() => {
          logRafId = null;
          if (logBuffer.length === 0) return;

          const newLogs = logs.concat(logBuffer);
          logBuffer = [];
          logs = newLogs.length > MAX_LOGS ? newLogs.slice(-MAX_LOGS) : newLogs;
        });
      }
    });

    // Initialize instance store (will restore session from localStorage)
    await instanceActions.initialize();
    startNetworkStatusPolling();
    window.addEventListener('rustatio:refresh-network-status', refreshNetworkStatus);
    // WASM has no backend scheduler, so the frontend drives tracker retries.
    // Desktop and server handle retries in their backend schedulers.
    if (getRunMode() === 'wasm') {
      startTrackerRetryPolling();
    }

    // Start polling for any instances that were restored in a running state (server mode)
    // This ensures UI updates after page refresh when instances are still running on server
    const restoredInstances = get(instances);
    for (const inst of restoredInstances) {
      if (inst.isRunning && !inst.isPaused) {
        devLog('log', `Starting polling for restored running instance ${inst.id}`);
        startPollingForInstance(inst.id, inst.updateIntervalSeconds ?? 5);
      }
    }

    // Set up instance events for real-time sync. Desktop receives scheduler
    // summaries directly; server receives SSE summaries. Watch-folder changes
    // without events are still caught by the desktop reconcile loop.
    const runMode = getRunMode();
    if (runMode === 'server' || runMode === 'desktop') {
      instanceEventsCleanup = listenToInstanceEvents(async event => {
        devLog('log', 'Received instance event:', event);

        if (event.type === 'created') {
          if (runMode !== 'server') return;

          // Fetch full instance info from server
          try {
            const serverInstances = await api.listInstances();
            const newInstance = serverInstances.find(inst => sameId(inst.id, event.id));

            if (newInstance) {
              const wasAdded = instanceActions.mergeServerInstance(newInstance);
              if (
                wasAdded &&
                (newInstance.stats.state === 'Running' || newInstance.stats.state === 'Starting')
              ) {
                // Start polling for the new running instance
                startPollingForInstance(event.id, newInstance.config.update_interval || 5);
              }
            }
          } catch (error) {
            console.error('Failed to fetch new instance:', error);
          }
        } else if (event.type === 'deleted') {
          // Remove instance from frontend store
          instanceActions.removeInstanceFromStore(event.id);
        } else if (event.type === 'updated') {
          applyRemoteConfigs(event.instances);
        } else if (event.type === 'summaries') {
          // Push update: merge all summaries, then run stop-condition handling
          // only for instances that actually changed.
          const changed = instanceActions.applySummaries(event.instances);
          for (const summary of changed) {
            const instance = getInstance(summary.id);
            if (!instance) continue;
            if (await handlePostStopDelete(instance.id, instance.stats)) continue;
            if (shouldAutoStop(instance.stats)) {
              await handleAutoStop(instance.id, instance.stats);
            }
          }
        }
      });
    }

    // Wait a tick for stores to update before showing UI
    await new Promise(resolve => setTimeout(resolve, 0));

    // Mark as initialized to show UI
    isInitialized = true;
  }

  // Handle successful authentication
  async function handleAuthenticated() {
    showAuthDialog = false;

    // Continue initialization after successful auth
    try {
      await continueInitialization();
    } catch (error) {
      if (!getRemoteServer()) throw error;
      console.error('Failed to initialize app:', error);
      showServerUnavailable();
      return;
    }

    await finishSetup();
  }

  // Config is saved via saveSession in instanceStore.js

  // Cleanup on unmount
  onDestroy(() => {
    // Clean up tracker announce interval for active instance
    if ($activeInstance) {
      if ($activeInstance.updateInterval) {
        clearInterval($activeInstance.updateInterval);
      }
    }

    // Clean up active live stats interval
    stopLiveStats();

    // Clean up store subscriptions
    if (unsubActiveInstance) {
      unsubActiveInstance();
    }
    if (unsubSessionSave) {
      unsubSessionSave();
    }
    if (unsubViewMode) {
      unsubViewMode();
    }
    if (unsubActiveInstanceId) {
      unsubActiveInstanceId();
    }
    if (unsubRemoteConnected) {
      unsubRemoteConnected();
    }

    // Clean up instance events subscription
    if (instanceEventsCleanup) {
      instanceEventsCleanup();
      instanceEventsCleanup = null;
    }

    // Clean up log subscription
    if (logsCleanup) {
      logsCleanup();
      logsCleanup = null;
    }

    if (closeRequestedCleanup) {
      closeRequestedCleanup();
      closeRequestedCleanup = null;
    }

    if (desktopReconcileIntervalId) {
      clearInterval(desktopReconcileIntervalId);
      desktopReconcileIntervalId = null;
    }

    // Clean up event listeners
    window.removeEventListener('focus', refreshVisibility);
    window.removeEventListener('blur', refreshVisibility);
    document.removeEventListener('click', handleClickOutside);
    window.removeEventListener('keydown', handleZoomKeydown, true);
    window.removeEventListener('wheel', handleZoomWheel, true);
    window.removeEventListener('rustatio:refresh-network-status', refreshNetworkStatus);

    // Clean up beforeunload handler
    if (beforeUnloadHandler) {
      window.removeEventListener('beforeunload', beforeUnloadHandler);
    }

    stopNetworkStatusPolling();
    stopTrackerRetryPolling();

    // Clean up config sync timeout
    if (configSyncTimeout) {
      clearTimeout(configSyncTimeout);
    }

    // Clean up log RAF batching
    if (logRafId !== null) {
      cancelAnimationFrame(logRafId);
    }
  });

  // Select torrent file (called from TorrentSelector with File object)
  async function selectTorrent(file) {
    if (!$activeInstance) {
      alert('No active instance');
      return;
    }

    if (!file) {
      // User cancelled - only update status if no torrent is loaded
      if (!$activeInstance.torrent) {
        instanceActions.updateInstance($activeInstance.id, {
          statusMessage: 'Select a torrent file to begin',
          statusType: 'warning',
        });
      } else {
        // Keep existing status (torrent still loaded)
        instanceActions.updateInstance($activeInstance.id, {
          statusMessage: 'Ready to start faking',
          statusType: 'idle',
        });
      }
      return;
    }

    const instanceId = $activeInstance.id;
    try {
      instanceActions.updateInstance(instanceId, {
        statusMessage: 'Loading torrent...',
        statusType: 'running',
      });

      // Register the torrent with the backend instance
      // This ensures the instance appears in grid view's listSummaries
      const torrent = await registerTorrent(
        api,
        $activeInstance,
        file,
        clientVersions,
        isServerMode
      );
      devLog('log', 'Loaded torrent:', torrent);

      // For desktop (Tauri): save the full file path
      // For web: save the torrent name (we'll serialize the torrent object itself)
      const torrentPath = getRunMode() === 'desktop' ? file : file.name;

      // Update instance with torrent info
      const summary = await api.getInstanceSummary(instanceId).catch(() => null);

      instanceActions.updateInstance(instanceId, {
        torrent: summary || torrent,
        torrentPath,
        statusMessage: 'Torrent loaded successfully',
        statusType: 'success',
      });

      setTimeout(() => {
        // Only update status if the instance is not running
        const instance = $instances.find(i => sameId(i.id, instanceId));
        if (instance && !instance.isRunning) {
          instanceActions.updateInstance(instanceId, {
            statusMessage: 'Ready to start faking',
            statusType: 'idle',
            statusIcon: null,
          });
        }
      }, 2000);
    } catch (error) {
      const message = 'Failed to load torrent: ' + error;
      instanceActions.updateInstance(instanceId, {
        statusMessage: message,
        statusType: 'error',
      });
      showErrorDialog('Could not load torrent', message);
    }
  }

  // =============================================================================
  // Polling Helper Functions
  // =============================================================================

  // Get instance by ID from the store
  function getInstance(instanceId) {
    return $instances.find(i => sameId(i.id, instanceId));
  }

  // Clear all polling intervals for an instance
  function clearInstanceIntervals(instanceId) {
    const instance = getInstance(instanceId);
    if (instance) {
      if (instance.updateInterval) clearInterval(instance.updateInterval);
    }
    // Clear active live stats if this instance owns it
    if (sameId(activeLiveStatsInstanceId, instanceId)) {
      stopLiveStats();
    }
  }

  // Handle auto-stop when a stop condition is met
  async function handleAutoStop(instanceId, stats) {
    if (stats?.tracker_error) {
      clearInstanceIntervals(instanceId);
      instanceActions.updateInstance(instanceId, {
        isRunning: false,
        isPaused: false,
        updateInterval: null,
        stats,
        ...getStatusFromStats(stats),
      });
      return;
    }

    // Desktop and server schedulers already called stop() when the condition
    // was met. Only WASM still needs the frontend to stop its faker.
    if (getRunMode() === 'wasm') {
      try {
        await api.stopFaker(instanceId);
      } catch (error) {
        console.warn('Failed to stop faker on backend:', error);
      }
    }

    clearInstanceIntervals(instanceId);

    // Save cumulative stats (convert bytes to MB)
    const cumulativeUploaded = Math.round(stats.uploaded / (1024 * 1024));
    const cumulativeDownloaded = Math.round(stats.downloaded / (1024 * 1024));

    instanceActions.updateInstance(instanceId, {
      isRunning: false,
      updateInterval: null,
      statusMessage: stats.stop_condition_met
        ? 'Stopped automatically - condition met'
        : 'Ready to start a new session',
      statusType: 'success',
      statusIcon: null,
      cumulativeUploaded,
      cumulativeDownloaded,
    });
  }

  // Handle post-stop delete action (delete_instance)
  // Backend stopped the faker; this removes the instance from the frontend store.
  async function handlePostStopDelete(instanceId, stats) {
    if (!stats.stop_condition_met || stats.post_stop_action !== 'delete_instance') {
      return false;
    }

    clearInstanceIntervals(instanceId);

    // Desktop and server workflows own deletion and emit a removal event.
    if (getRunMode() === 'desktop' || (isServerMode && getInstance(instanceId)?.workflow)) {
      return true;
    }

    // Use removeInstance which creates a replacement empty instance when deleting the last one
    try {
      await instanceActions.removeInstance(instanceId, true);
    } catch (error) {
      console.warn('Post-stop delete cleanup error:', error);
    }
    return true;
  }

  // Handle polling error
  function handlePollingError(instanceId, error) {
    devLog('error', 'Polling error:', error);
    clearInstanceIntervals(instanceId);

    instanceActions.updateInstance(instanceId, {
      isRunning: false,
      updateInterval: null,
      statusMessage: 'Error: ' + error,
      statusType: 'error',
      statusIcon: null,
    });
  }

  // Check if stats indicate the faker should auto-stop
  function shouldAutoStop(stats) {
    return stats.state === 'Stopped';
  }

  function shouldRetryTracker(stats) {
    return stats?.state === 'Stopped' && isRetryableTrackerError(stats?.tracker_error);
  }

  async function refreshTrackerRetryStatuses() {
    const currentInstances = get(instances);
    const retryable = currentInstances.filter(inst => shouldRetryTracker(inst.stats));

    for (const instance of retryable) {
      try {
        const stats = await api.getStats(instance.id);
        instanceActions.updateInstance(instance.id, {
          isRunning: stats.state !== 'Stopped',
          isPaused: false,
          stats,
          ...getStatusFromStats(stats),
        });

        if (!shouldRetryTracker(stats)) {
          if (stats.state !== 'Stopped') {
            startPollingForInstance(instance.id, instance.updateIntervalSeconds ?? 5);
          }
          continue;
        }

        if (getRunMode() !== 'server' && stats.tracker_retry_at_ms != null) {
          if (stats.tracker_retry_at_ms <= Date.now()) {
            const nextStats = await api.recoverTrackerFaker(instance.id);
            instanceActions.updateInstance(instance.id, {
              isRunning: nextStats.state !== 'Stopped',
              isPaused: false,
              stats: nextStats,
              ...getStatusFromStats(nextStats),
            });

            if (nextStats.state !== 'Stopped') {
              startPollingForInstance(instance.id, instance.updateIntervalSeconds ?? 5);
            }
          }
        }
      } catch (error) {
        console.debug('Tracker retry refresh error:', error);
      }
    }
  }

  function startTrackerRetryPolling() {
    if (trackerRetryIntervalId) return;
    trackerRetryIntervalId = setInterval(() => {
      refreshTrackerRetryStatuses();
    }, 1000);
    refreshTrackerRetryStatuses();
  }

  function stopTrackerRetryPolling() {
    if (!trackerRetryIntervalId) return;
    clearInterval(trackerRetryIntervalId);
    trackerRetryIntervalId = null;
  }

  // =============================================================================
  // Polling Intervals
  // =============================================================================

  function applyStatsUpdate(
    instanceId,
    stats,
    { includeStatus = true, includeCompletion = true } = {}
  ) {
    const updates = { stats };

    if (includeStatus) {
      Object.assign(updates, getStatusFromStats(stats));
    }

    if (includeCompletion && stats.torrent_completion !== undefined) {
      updates.completionPercent = stats.torrent_completion;
    }

    // Sync backend's effective ratio to frontend
    if (stats.effective_stop_at_ratio != null) {
      updates.effectiveStopAtRatio = stats.effective_stop_at_ratio;
    }

    instanceActions.updateInstance(instanceId, updates);
  }

  // Create tracker announce interval. Only WASM calls this; desktop and
  // server advance fakers in their backend schedulers.
  function createTrackerAnnounceInterval(instanceId, intervalMs) {
    return setInterval(async () => {
      const instance = getInstance(instanceId);

      if (!instance || !instance.isRunning || instance.manualStop) {
        devLog('log', 'Update skipped - not running');
        return;
      }

      if (instance.isPaused) {
        devLog('log', 'Update skipped - paused');
        return;
      }

      try {
        await api.updateFaker(instanceId);
        const stats = await api.getStats(instanceId);
        const current = getInstance(instanceId);
        if (!current?.isRunning || current.manualStop) return;

        applyStatsUpdate(instanceId, stats);

        if (await handlePostStopDelete(instanceId, stats)) {
          return;
        }
        if (shouldAutoStop(stats)) {
          await handleAutoStop(instanceId, stats);
        }
      } catch (error) {
        handlePollingError(instanceId, error);
      }
    }, intervalMs);
  }

  // Create live stats interval (updates UI every second for the active instance)
  // Desktop and server read stats while their backend schedulers advance them.
  // WASM still advances stats locally because it has no backend scheduler.
  function createLiveStatsInterval(instanceId) {
    const mode = getRunMode();
    const isServer = mode === 'server';

    return setInterval(
      async () => {
        const instance = getInstance(instanceId);

        if (!instance || !instance.isRunning || instance.isPaused || instance.manualStop) {
          return;
        }

        try {
          const stats =
            mode === 'wasm'
              ? await api.updateStatsOnly(instanceId)
              : await api.getStats(instanceId);

          const current = getInstance(instanceId);
          if (stats && current?.isRunning && !current.manualStop) {
            applyStatsUpdate(instanceId, stats);

            if (await handlePostStopDelete(instanceId, stats)) {
              return;
            }
            if (shouldAutoStop(stats)) {
              await handleAutoStop(instanceId, stats);
            }
          }
        } catch (error) {
          console.debug('Live stats fetch error:', error);
        }
      },
      isServer ? 5000 : 1000
    );
  }

  // =============================================================================
  // Main Polling Entry Point
  // =============================================================================

  // Track the current live stats interval (only one at a time — the active instance)
  let activeLiveStatsInstanceId = null;
  let activeLiveStatsIntervalId = null;

  // Function to save the "remember my choice" application setting
  function saveCloseBehaviorSetting(behavior) {
    if (rememberCloseChoice) {
      localStorage.setItem('rustatio-close-behavior', behavior);
    }
  }

  // Start live stats polling for a specific instance (only call for the active/visible instance)
  function startLiveStatsForInstance(instanceId) {
    if (!windowVisible) return;

    // Already polling this instance
    if (sameId(activeLiveStatsInstanceId, instanceId) && activeLiveStatsIntervalId) {
      return;
    }

    // Clear any existing live stats polling
    stopLiveStats();

    const instance = getInstance(instanceId);
    if (statsMode(instance) !== 'live') return;

    activeLiveStatsInstanceId = instanceId;
    activeLiveStatsIntervalId = createLiveStatsInterval(instanceId);
  }

  // Stop live stats polling (when switching instances or entering grid mode)
  function stopLiveStats() {
    if (activeLiveStatsIntervalId) {
      clearInterval(activeLiveStatsIntervalId);
      activeLiveStatsIntervalId = null;
    }
    activeLiveStatsInstanceId = null;
  }

  // Start tracker announce polling for an instance (created for ALL running instances)
  // Live stats polling is managed separately — only for the active instance
  function startPollingForInstance(instanceId, intervalSeconds = 5) {
    let updateIntervalId = null;

    // Desktop and server schedulers advance fakers in Rust. Only WASM still
    // needs a per-instance tracker interval from the frontend.
    if (getRunMode() === 'wasm') {
      const intervalMs = intervalSeconds * 1000;
      updateIntervalId = createTrackerAnnounceInterval(instanceId, intervalMs);

      // Store interval ID in instance for cleanup
      instanceActions.updateInstance(instanceId, {
        updateInterval: updateIntervalId,
      });
    }

    // Start live stats only if this is the currently active instance
    const currentActiveId = get(activeInstanceId);
    if (sameId(instanceId, currentActiveId) && get(viewMode) !== 'grid') {
      startLiveStatsForInstance(instanceId);
    }

    return { updateIntervalId };
  }

  // Start faking
  async function startFaking() {
    if (!$activeInstance) {
      alert('No active instance');
      return;
    }

    if (!$activeInstance.torrent) {
      instanceActions.updateInstance($activeInstance.id, {
        statusMessage: 'Please select a torrent file first',
        statusType: 'error',
      });
      alert('Please select a torrent file first');
      return;
    }

    try {
      // Calculate downloaded from completion percentage and torrent size
      const torrentSize = $activeInstance.torrent?.total_size || 0;
      const calculatedDownloaded = getCalculatedInitialDownloaded($activeInstance);

      // For display purposes (placeholder stats), use cumulative values if available
      // This ensures the UI shows the correct totals immediately while starting
      const hasCumulativeStats =
        $activeInstance.cumulativeUploaded > 0 || $activeInstance.cumulativeDownloaded > 0;
      const displayUploaded = hasCumulativeStats
        ? parseInt($activeInstance.cumulativeUploaded ?? 0) * 1024 * 1024
        : parseInt($activeInstance.initialUploaded ?? 0) * 1024 * 1024;
      const displayDownloaded = hasCumulativeStats
        ? parseInt($activeInstance.cumulativeDownloaded ?? 0) * 1024 * 1024
        : calculatedDownloaded;

      // Preserve cumulative stats display while starting
      // Create initial stats object to show cumulative values immediately
      const calculatedLeft = torrentSize - calculatedDownloaded;

      // Ratio progress is based on session ratio (starts at 0), not cumulative ratio
      // So initial ratio progress should always be 0 when starting a new session

      const placeholderStats = hasCumulativeStats
        ? {
            // Cumulative (from previous sessions)
            uploaded: displayUploaded,
            downloaded: displayDownloaded,
            ratio: 0,

            // Torrent state
            left: calculatedLeft,
            seeders: 0,
            leechers: 0,
            state: 'Starting',

            // Session (starts fresh)
            session_uploaded: 0,
            session_downloaded: 0,
            session_ratio: 0.0,
            elapsed_time: { secs: 0, nanos: 0 },

            // Rates
            current_upload_rate: 0,
            current_download_rate: 0,
            average_upload_rate: 0,
            average_download_rate: 0,

            // Progress (session-based)
            upload_progress: 0,
            download_progress: 0,
            ratio_progress: 0,
            seed_time_progress: 0,

            // ETA
            eta_ratio: null,
            eta_uploaded: null,
            eta_seed_time: null,

            // History
            upload_rate_history: [],
            download_rate_history: [],
            ratio_history: [],
          }
        : null;

      instanceActions.updateInstance($activeInstance.id, {
        stats: placeholderStats,
        statusMessage: 'Starting ratio faker...',
        statusType: 'running',
      });

      const fakerConfig = buildFakerConfig($activeInstance, clientVersions, {
        isServerMode,
        useCalculatedInitialDownloaded: true,
      });

      await api.startFaker($activeInstance.id, $activeInstance.torrent, fakerConfig);

      // Update instance status
      instanceActions.updateInstance($activeInstance.id, {
        manualStop: null,
        isRunning: true,
        isPaused: false,
        statusMessage: 'Actively faking ratio...',
        statusType: 'running',
        statusIcon: 'rocket',
      });

      // Start polling intervals for UI updates
      const intervalSeconds = $activeInstance.updateIntervalSeconds ?? 5;
      startPollingForInstance($activeInstance.id, intervalSeconds);

      // Get initial stats
      const initialStats = await api.getStats($activeInstance.id);
      applyStatsUpdate($activeInstance.id, initialStats, {
        includeStatus: false,
        includeCompletion: false,
      });
    } catch (error) {
      instanceActions.updateInstance($activeInstance.id, {
        statusMessage: 'Failed to start: ' + error,
        statusType: 'error',
      });
      alert('Failed to start faker: ' + error);
    }
  }

  // Stop faking
  async function stopFaking() {
    if (!$activeInstance) {
      alert('No active instance');
      return;
    }

    const { id: instanceId, stats, manualStop } = $activeInstance;
    if (manualStop === 'pending') return;
    try {
      instanceActions.updateInstance(instanceId, {
        manualStop: 'pending',
        statusMessage: 'Stopping faker...',
        statusType: 'running',
      });

      // Get final stats from backend before stopping to save cumulative totals
      let finalStats = null;
      try {
        finalStats = await api.getStats(instanceId);
      } catch (error) {
        console.warn('Failed to get final stats before stopping:', error);
        finalStats = stats;
      }

      await api.stopFaker(instanceId);
      clearInstanceIntervals(instanceId);

      // Save cumulative stats for next session
      const updates = {
        manualStop: getInstance(instanceId)?.manualStop === 'pending' ? 'confirmed' : null,
        isRunning: false,
        isPaused: false,
        updateInterval: null,
        statusMessage: 'Stopped successfully - Stats available for review',
        statusType: 'success',
        statusIcon: null,
      };

      // Update cumulative stats with final totals (convert bytes to MB)
      if (finalStats) {
        updates.cumulativeUploaded = Math.round(finalStats.uploaded / (1024 * 1024));
        updates.cumulativeDownloaded = Math.round(finalStats.downloaded / (1024 * 1024));
      }

      // Update instance - keep stats visible for review
      instanceActions.updateInstance(instanceId, updates);
      setTimeout(() => {
        // Only update status if the instance is not running
        const instance = $instances.find(i => sameId(i.id, instanceId));
        if (instance && !instance.isRunning) {
          instanceActions.updateInstance(instanceId, {
            statusMessage: 'Ready to start a new session',
            statusType: 'idle',
            statusIcon: null,
          });
        }
      }, 2000);
    } catch (error) {
      instanceActions.updateInstance(instanceId, {
        manualStop: null,
        statusMessage: 'Failed to stop: ' + error,
        statusType: 'error',
        statusIcon: null,
      });
      alert('Failed to stop faker: ' + error);
    }
  }

  // Pause faking
  async function pauseFaking() {
    if (!$activeInstance) {
      alert('No active instance');
      return;
    }

    try {
      await api.pauseFaker($activeInstance.id);
      instanceActions.updateInstance($activeInstance.id, {
        isPaused: true,
        ...getPausedStatus(),
      });
    } catch (error) {
      devLog('error', 'Pause error:', error);
      instanceActions.updateInstance($activeInstance.id, {
        statusMessage: 'Failed to pause: ' + error,
        statusType: 'error',
      });
    }
  }

  async function resumeInstance(id) {
    await api.resumeFaker(id);
    const stats = await api.getStats(id);
    instanceActions.updateInstance(id, {
      isRunning: true,
      isPaused: false,
      stats,
      ...getStatusFromStats(stats),
    });
    if (
      getRunMode() === 'desktop' &&
      get(viewMode) === 'standard' &&
      sameId(get(activeInstanceId), id)
    ) {
      startLiveStatsForInstance(id);
    }
  }

  // Resume faking
  async function resumeFaking() {
    if (!$activeInstance) {
      alert('No active instance');
      return;
    }

    const id = $activeInstance.id;
    try {
      await resumeInstance(id);
    } catch (error) {
      devLog('error', 'Resume error:', error);
      instanceActions.updateInstance(id, {
        statusMessage: 'Failed to resume: ' + error,
        statusType: 'error',
      });
    }
  }

  // Start all instances with torrents loaded (bulk)
  async function startAllInstances() {
    const currentInstances = get(instances);
    const instancesToStart = currentInstances.filter(inst => inst.torrent && !inst.isRunning);

    if (instancesToStart.length === 0) return;

    // Build per-instance configs and sync to backend
    const configEntries = instancesToStart.map(instance => ({
      id: instance.id,
      config: buildFakerConfig(instance, clientVersions, { isServerMode }),
    }));

    try {
      await api.bulkUpdateConfigs(configEntries);
    } catch (error) {
      console.error('Failed to sync configs before bulk start:', error);
      return;
    }

    // Start all instances via single bulk command
    const ids = instancesToStart.map(inst => inst.id);
    try {
      await api.gridStart(ids);
    } catch (error) {
      console.error('Failed to bulk start instances:', error);
      return;
    }

    // Update UI state and start polling for each
    for (const instance of instancesToStart) {
      instanceActions.updateInstance(instance.id, {
        isRunning: true,
        isPaused: false,
        statusMessage: 'Actively faking ratio...',
        statusType: 'running',
        statusIcon: 'rocket',
      });

      const intervalSeconds = instance.updateIntervalSeconds ?? 5;
      startPollingForInstance(instance.id, intervalSeconds);
    }
  }

  // Stop all running instances (bulk)
  async function stopAllInstances() {
    const currentInstances = get(instances);
    const instancesToStop = currentInstances.filter(inst => inst.isRunning);

    if (instancesToStop.length === 0) return;

    const ids = instancesToStop.map(inst => inst.id);
    try {
      await api.gridStop(ids);
    } catch (error) {
      console.error('Failed to bulk stop instances:', error);
      return;
    }

    // Update UI state and stop polling for each
    for (const instance of instancesToStop) {
      if (instance.updateInterval) clearInterval(instance.updateInterval);
      if (sameId(activeLiveStatsInstanceId, instance.id)) {
        stopLiveStats();
      }

      instanceActions.updateInstance(instance.id, {
        isRunning: false,
        updateInterval: null,
        statusMessage: 'Stopped successfully',
        statusType: 'success',
        statusIcon: null,
      });
    }
  }

  // Pause all running instances (parallel)
  async function pauseAllInstances() {
    const currentInstances = get(instances);
    const instancesToPause = currentInstances.filter(inst => inst.isRunning && !inst.isPaused);

    if (instancesToPause.length === 0) return;

    const results = await Promise.allSettled(
      instancesToPause.map(async instance => {
        await api.pauseFaker(instance.id);
        instanceActions.updateInstance(instance.id, {
          isPaused: true,
          ...getPausedStatus(),
        });
      })
    );

    results.forEach((result, index) => {
      if (result.status === 'rejected') {
        console.error(`Failed to pause instance ${instancesToPause[index].id}:`, result.reason);
      }
    });
  }

  // Resume all paused instances (parallel)
  async function resumeAllInstances() {
    const currentInstances = get(instances);
    const instancesToResume = currentInstances.filter(inst => inst.isRunning && inst.isPaused);

    if (instancesToResume.length === 0) return;

    const results = await Promise.allSettled(
      instancesToResume.map(instance => resumeInstance(instance.id))
    );

    results.forEach((result, index) => {
      if (result.status === 'rejected') {
        console.error(`Failed to resume instance ${instancesToResume[index].id}:`, result.reason);
      }
    });
  }

  // Manual update
  async function manualUpdate() {
    if (!$activeInstance || !$activeInstance.isRunning) {
      return;
    }

    try {
      const isPausedBeforeUpdate = $activeInstance.isPaused;

      instanceActions.updateInstance($activeInstance.id, {
        statusMessage: 'Manually updating stats...',
        statusType: 'running',
      });

      await api.updateFaker($activeInstance.id);
      const stats = await api.getStats($activeInstance.id);

      // Restore the correct status message based on paused state or idling
      let statusMessage, statusType, statusIcon;
      if (isPausedBeforeUpdate) {
        ({ statusMessage, statusType, statusIcon } = getPausedStatus());
      } else {
        const statusFromStats = getStatusFromStats(stats);
        statusMessage = statusFromStats.statusMessage;
        statusType = statusFromStats.statusType;
        statusIcon = statusFromStats.statusIcon;
      }

      instanceActions.updateInstance($activeInstance.id, {
        stats,
        statusMessage,
        statusType,
        statusIcon,
      });
    } catch (error) {
      devLog('error', 'Manual update error:', error);
      instanceActions.updateInstance($activeInstance.id, {
        statusMessage: 'Update failed: ' + error,
        statusType: 'error',
      });

      const instanceId = $activeInstance.id;
      setTimeout(() => {
        // Only update status if the instance is still running
        const instance = $instances.find(i => sameId(i.id, instanceId));
        if (instance && instance.isRunning) {
          let statusMessage, statusType, statusIcon;
          if (instance.isPaused) {
            ({ statusMessage, statusType, statusIcon } = getPausedStatus());
          } else if (instance.stats?.is_idling) {
            const statusFromStats = getStatusFromStats(instance.stats);
            statusMessage = statusFromStats.statusMessage;
            statusType = statusFromStats.statusType;
            statusIcon = statusFromStats.statusIcon;
          } else {
            ({ statusMessage, statusType, statusIcon } = getRunningStatus());
          }
          instanceActions.updateInstance(instanceId, {
            statusMessage,
            statusType,
            statusIcon,
          });
        }
      }, 2000);
    }
  }

  // Format bytes (two decimal places for the detail view)
  function formatBytes(bytes) {
    return formatBytesBase(bytes, 2);
  }

  // Format duration
  function formatDuration(seconds) {
    const h = Math.floor(seconds / 3600);
    const m = Math.floor((seconds % 3600) / 60);
    const s = Math.floor(seconds % 60);
    return `${h}h ${m}m ${s}s`;
  }

  // Settings changed by another client. An edit still waiting to be sent wins.
  function applyRemoteConfigs(updates) {
    // The client's default port must not replace the port that came with it
    previousClientInstanceId = null;
    instanceActions.applyConfigs(
      updates.filter(({ id }) => !(configSyncTimeout && sameId(id, syncingId)))
    );
    const active = get(activeInstance);
    previousClient = active?.selectedClient ?? null;
    previousClientInstanceId = active?.id ?? null;
  }

  // Sync instance config to server (debounced)
  // This ensures form changes persist across page refreshes in server mode
  function syncConfigToServer(instanceId) {
    const instance = $instances.find(i => sameId(i.id, instanceId));
    if (!instance) return;

    // Only sync if instance has a torrent loaded (exists on backend) and is not running
    if (!instance.torrent || instance.isRunning) return;

    // Clear existing timeout
    if (configSyncTimeout) {
      clearTimeout(configSyncTimeout);
    }

    // Debounce: wait 500ms after last change before syncing
    syncingId = instanceId;
    configSyncTimeout = setTimeout(async () => {
      configSyncTimeout = null;
      try {
        // Build FakerConfig from instance state
        const config = buildFakerConfig(instance, clientVersions, {
          isServerMode,
          useCalculatedInitialDownloaded: true,
        });

        await api.updateInstanceConfig(instanceId, config);
        devLog('log', `Synced config for instance ${instanceId} to server`);
      } catch (error) {
        console.warn('Failed to sync config to server:', error);
      }
    }, 500);
  }

  async function handleCloseToTray() {
    closePromptVisible = false;
    saveCloseBehaviorSetting('tray');
    try {
      await api.closeToTray();
      refreshVisibility();
    } catch (error) {
      console.error('Failed to close to tray:', error);
    }
  }

  async function handleQuitFromPrompt() {
    closePromptVisible = false;
    saveCloseBehaviorSetting('quit');
    try {
      await api.quitApp();
    } catch (error) {
      console.error('Failed to quit app:', error);
    }
  }

  async function handleCancelClosePrompt() {
    closePromptVisible = false;
    rememberCloseChoice = false;
    try {
      await api.cancelClosePrompt();
    } catch (error) {
      console.error('Failed to cancel close prompt:', error);
    }
  }
</script>

{#if editingWorkflow}
  {#await import('./components/workflow/Workflow.svelte') then module}
    <module.default
      instance={editingWorkflow}
      count={$instances.length}
      save={(flow, all) => saveWorkflow(editingWorkflow.id, flow, all)}
      close={() => (editingWorkflow = null)}
    />
  {:catch error}
    <p role="alert">
      Could not load workflow editor: {String(error)}
      <button onclick={() => (editingWorkflow = null)}>Dismiss</button>
    </p>
  {/await}
{/if}

{#if !isInitialized}
  <div class="flex flex-col items-center justify-center min-h-screen gap-6 bg-background">
    <div class="w-15 h-15 border-4 border-muted border-t-primary rounded-full animate-spin"></div>
    <p class="text-xl text-muted-foreground">Loading Rustatio...</p>
  </div>
{:else if serverUnavailable}
  <ServerUnavailable onOpenServers={() => (showServers = true)} />
{:else if showAuthDialog}
  <!-- Authentication Page (shown when auth is required but not authenticated) -->
  <AuthPage onAuthenticated={handleAuthenticated} onOpenServers={() => (showServers = true)} />
{:else}
  <div class="flex h-screen bg-background text-foreground">
    <!-- Sidebar -->
    <Sidebar
      bind:isOpen={sidebarOpen}
      bind:isCollapsed={sidebarCollapsed}
      onStartAll={startAllInstances}
      onStopAll={stopAllInstances}
      onPauseAll={pauseAllInstances}
      onResumeAll={resumeAllInstances}
      onOpenSettings={() => (showSettings = true)}
    />

    <!-- Main Content -->
    <div class="flex min-w-0 flex-1 flex-col overflow-hidden">
      <!-- Top bar -->
      <Header
        onToggleSidebar={() => (sidebarOpen = !sidebarOpen)}
        onOpenServers={() => (showServers = true)}
        onOpenSettings={() => (showSettings = true)}
      />

      <!-- View content -->
      {#if $viewMode === 'grid'}
        <div class="flex min-h-0 flex-1 flex-col overflow-hidden">
          <GridView {clientInfos} />
        </div>
      {:else if $viewMode === 'watch'}
        <div class="relative min-h-0 flex-1 overflow-y-auto p-3">
          <WatchView />
        </div>
      {:else}
        <DetailHeader
          instance={$activeInstance}
          {startFaking}
          {stopFaking}
          {pauseFaking}
          {resumeFaking}
          {manualUpdate}
        />
        <div class="relative min-h-0 flex-1 overflow-y-auto p-3">
          <div class="max-w-7xl mx-auto">
            <!-- CORS Proxy Settings -->
            <ProxySettings />

            {#if $activeInstance?.source === 'watch_folder'}
              <div class="mb-2 flex flex-wrap items-center gap-2">
                <span
                  class="inline-flex items-center gap-1 border border-primary/40 bg-primary/10 px-1.5 py-0.5 text-[0.6875rem] text-primary"
                  title="This instance is managed by watch folder"
                >
                  <FolderOpen size={11} />
                  Watch folder instance
                </span>
                <button
                  class="inline-flex cursor-pointer items-center gap-1 border border-primary/40 bg-primary/10 px-1.5 py-0.5 text-[0.6875rem] text-primary transition-colors hover:bg-primary/20"
                  onclick={() => {
                    const name =
                      $activeInstance?.torrent?.name || $activeInstance?.torrentPath || '';
                    focusWatchQuery(name);
                    viewMode.set('watch');
                  }}
                  title="Open this torrent in watch explorer"
                >
                  <FolderOpen size={11} />
                  Open in Watch
                </button>
              </div>
            {/if}
            <!-- Wide: cards beside the configuration and graph. Below xl: cards in pairs, then the
                 configuration and graph at full width -->
            <div class="mb-2 grid grid-cols-1 gap-2 xl:grid-cols-2">
              <div
                class="grid min-w-0 grid-cols-1 gap-2 md:grid-cols-2 xl:flex xl:flex-col {$activeInstance?.workflow
                  ? 'md:grid-rows-[auto_auto_1fr]'
                  : ''}"
              >
                <TorrentSelector
                  torrent={$activeInstance?.torrent}
                  completionPercent={$activeInstance?.completionPercent ?? 100}
                  {selectTorrent}
                  {formatBytes}
                />
                {#if $activeInstance}
                  {#key $activeInstance.id}
                    <!-- The workflow diagram is as tall as the three other cards together -->
                    <div
                      class="flex min-w-0 flex-col {$activeInstance.workflow
                        ? 'md:col-start-2 md:row-span-3 md:row-start-1 md:self-start xl:self-stretch'
                        : ''}"
                    >
                      <Automation
                        instance={$activeInstance}
                        save={saveWorkflow}
                        edit={instance => (editingWorkflow = instance)}
                        manage={() => {
                          settingsTab = 'workflows';
                          showSettings = true;
                        }}
                      />
                    </div>
                  {/key}
                {/if}

                <!-- Legacy threshold and torrent progress -->
                {#if $activeInstance}
                  {const hasActiveStopCondition = $derived(
                    $activeInstance.stopAtRatioEnabled ||
                      $activeInstance.stopAtUploadedEnabled ||
                      $activeInstance.stopAtDownloadedEnabled ||
                      $activeInstance.stopAtSeedTimeEnabled
                  )}
                  {const isLeeching = $derived(($activeInstance.completionPercent ?? 100) < 100)}
                  {const showProgressBars = $derived(
                    !$activeInstance.workflow &&
                      (hasActiveStopCondition || isLeeching) &&
                      $activeInstance?.stats
                  )}

                  {#if showProgressBars}
                    <div class="md:col-span-2">
                      <ProgressBars
                        stats={$activeInstance.stats}
                        completionPercent={$activeInstance.completionPercent ?? 100}
                        torrentSize={$activeInstance.torrent?.total_size ?? 0}
                        stopAtRatioEnabled={$activeInstance.stopAtRatioEnabled}
                        stopAtRatio={$activeInstance.effectiveStopAtRatio ??
                          $activeInstance.stopAtRatio}
                        stopAtUploadedEnabled={$activeInstance.stopAtUploadedEnabled}
                        stopAtUploadedGB={$activeInstance.stopAtUploadedGB}
                        stopAtDownloadedEnabled={$activeInstance.stopAtDownloadedEnabled}
                        stopAtDownloadedGB={$activeInstance.stopAtDownloadedGB}
                        stopAtSeedTimeEnabled={$activeInstance.stopAtSeedTimeEnabled}
                        stopAtSeedTimeHours={$activeInstance.stopAtSeedTimeHours}
                        {formatBytes}
                        {formatDuration}
                      />
                    </div>
                  {/if}
                {/if}

                <!-- Session & Total Stats -->
                {#if $activeInstance?.stats}
                  <SessionStats stats={$activeInstance.stats} {formatBytes} {formatDuration} />
                  <TotalStats
                    stats={$activeInstance.stats}
                    torrent={$activeInstance.torrent}
                    {formatBytes}
                  />
                {/if}
              </div>

              {#if $activeInstance}
                <div class="flex min-w-0 flex-col gap-2">
                  <ConfigurationForm
                    {clients}
                    {clientVersions}
                    selectedClient={$activeInstance.selectedClient}
                    selectedClientVersion={$activeInstance.selectedClientVersion}
                    port={$activeInstance.port}
                    currentForwardedPort={getForwardedPort(networkStatus)}
                    vpnPortSyncVisible={isServerMode}
                    networkStatusConfigured={isServerMode
                      ? isNetworkConfigured(networkStatus)
                      : true}
                    vpnPortSyncEnabled={isServerMode ? getVpnPortSyncEnabled(networkStatus) : false}
                    {networkStatusError}
                    vpnPortSync={$activeInstance.vpnPortSync}
                    uploadRate={$activeInstance.uploadRate}
                    downloadRate={$activeInstance.downloadRate}
                    completionPercent={$activeInstance.completionPercent}
                    initialUploaded={$activeInstance.initialUploaded}
                    updateIntervalSeconds={$activeInstance.updateIntervalSeconds}
                    scrapeInterval={$activeInstance.scrapeInterval}
                    randomizeRates={$activeInstance.randomizeRates}
                    randomRangePercent={$activeInstance.randomRangePercent}
                    idleWhenNoLeechers={$activeInstance.idleWhenNoLeechers}
                    idleWhenNoSeeders={$activeInstance.idleWhenNoSeeders}
                    progressiveRatesEnabled={$activeInstance.progressiveRatesEnabled}
                    targetUploadRate={$activeInstance.targetUploadRate}
                    targetDownloadRate={$activeInstance.targetDownloadRate}
                    progressiveDurationHours={$activeInstance.progressiveDurationHours}
                    isRunning={$activeInstance.isRunning || false}
                    onRefreshClientVersions={() => refreshClientInfos(true)}
                    isRefreshingClientVersions={clientInfosRefreshing}
                    onUpdate={updates => {
                      // Reset cumulative stats if user changes initial values
                      if (
                        updates.initialUploaded !== undefined ||
                        updates.completionPercent !== undefined
                      ) {
                        updates.cumulativeUploaded = 0;
                        updates.cumulativeDownloaded = 0;
                      }
                      instanceActions.updateInstance($activeInstance.id, updates);
                      // Sync config to server (debounced) so it persists across page refreshes
                      syncConfigToServer($activeInstance.id);
                    }}
                  />
                  {#if $activeInstance.stats}
                    <!-- Performance & Peer Analytics (merged) -->
                    <RateGraph
                      stats={$activeInstance.stats}
                      {formatDuration}
                      visible={windowVisible}
                    />
                  {/if}
                </div>
              {/if}
            </div>

            <!-- Logs Section -->
            <Logs
              instance={$activeInstance}
              bind:logs
              bind:showLogs
              onUpdate={async updates => {
                if (updates.showLogs !== undefined) {
                  showLogs = updates.showLogs;
                  localStorage.setItem('rustatio-show-logs', JSON.stringify(updates.showLogs));
                }
              }}
            />
          </div>
        </div>
      {/if}

      <TransferRail
        totals={railTotals}
        {networkStatus}
        {networkStatusLoading}
        {networkStatusError}
        onRefreshNetworkStatus={refreshNetworkStatus}
      />
    </div>
  </div>
{/if}

<SettingsDialog
  bind:isOpen={showSettings}
  bind:activeTab={settingsTab}
  instance={$activeInstance}
  count={$instances.length}
  applyWorkflow={saveWorkflow}
/>

{#if isTauri}
  <ServersDialog bind:isOpen={showServers} />
{/if}

<McpApproval />

<BaseModal
  open={errorDialogOpen}
  onClose={() => {
    errorDialogOpen = false;
  }}
  titleId="app-error-dialog-title"
  maxWidthClass="max-w-md"
  panelClass="max-h-[85vh] flex flex-col"
>
  <div class="flex-shrink-0 border-b border-border px-3 py-2">
    <h2 id="app-error-dialog-title" class="text-sm font-semibold text-foreground">
      {errorDialogTitle}
    </h2>
  </div>
  <p
    class="min-h-0 flex-1 overflow-y-auto whitespace-pre-line p-3 text-xs leading-5 text-foreground wrap-anywhere"
  >
    {errorDialogMessage}
  </p>
  <div class="flex flex-shrink-0 items-center justify-end gap-2 border-t border-border px-3 py-2">
    <Button
      onclick={() => {
        errorDialogOpen = false;
      }}
      size="sm"
    >
      {#snippet children()}
        OK
      {/snippet}
    </Button>
  </div>
</BaseModal>

<ConfirmDialog
  bind:open={closePromptVisible}
  title="Close Rustatio?"
  message="Do you want to quit Rustatio or close it to the tray?"
  cancelLabel="Cancel"
  secondaryLabel="Close to tray"
  confirmLabel="Quit"
  kind="danger"
  titleId="app-close-prompt-title"
  showRememberChoice={true}
  bind:rememberChoiceChecked={rememberCloseChoice}
  onCancel={handleCancelClosePrompt}
  onSecondary={handleCloseToTray}
  onConfirm={handleQuitFromPrompt}
/>
