<script>
  import { onDestroy, onMount } from 'svelte';
  import { api, getRunMode } from '$lib/api.js';
  import { instanceActions } from '$lib/core/instanceStore.js';
  import {
    DEFAULT_PRESET_CHANGED_EVENT,
    getDefaultPreset,
    refreshDefaultPreset,
  } from '$lib/presets/defaultPreset.js';
  import { watchFocusQuery } from '$lib/watch/watchViewState.js';
  import {
    buildWatchTree,
    collectFolderIds,
    filterWatchFiles,
    flattenTree,
    folderId,
    isWithinPath,
    normalizePath,
  } from '$lib/watch/watchTree.js';
  import { findDuplicateFiles } from '$lib/watch/watchDuplicates.js';
  import { formatBytes } from '$lib/core/format.js';
  import { cn } from '$lib/core/utils.js';
  import Button from '$lib/components/ui/button.svelte';
  import ConfirmDialog from '../common/ConfirmDialog.svelte';
  import {
    ChevronRight,
    Folder,
    FolderOpen,
    File,
    CheckCircle2,
    Clock3,
    AlertTriangle,
    RefreshCw,
    RotateCw,
    Trash2,
    Search,
    HardDrive,
    FolderUp,
    Settings2,
    X,
  } from '@lucide/svelte';

  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  const uid = $props.id();
  let shiftSelection = false;

  let watchStatus = $state(null);
  let watchConfig = $state({ max_depth: 1, auto_start: false, watch_dir: '' });
  let watchDefaultPresetName = $state('Rustatio defaults');
  let watchFiles = $state([]);
  let isLoading = $state(false);
  let isReloading = $state(false);
  let reloadingFile = $state(null);
  let deletingFile = $state(null);
  let deletingFolder = $state(null);
  let pickingFolder = $state(false);
  let saveConfigBusy = $state(false);
  let error = $state('');
  let searchQuery = $state('');
  let statusFilter = $state('all');
  let expandedIds = $state(new Set());
  let isEmptyExpanded = $state(true);
  let lastWatchKey = $state('');
  let isWatchMode = $derived(getRunMode() === 'server' || getRunMode() === 'desktop');
  let pendingFocusQuery = $state('');
  let focusAppliedAt = 0;
  let actionConfirmVisible = $state(false);
  let actionConfirmTitle = $state('Confirm Action');
  let actionConfirmMessage = $state('');
  let actionConfirmOkLabel = $state('Confirm');
  let actionConfirmCancelLabel = $state('Cancel');
  let actionConfirmKind = $state('info');
  let actionConfirmResolve = null;
  let isLoadingGuard = false;
  let pollInterval = null;
  let removeDefaultPresetListener = null;
  let selectedPaths = $state(new Set());
  let deletingSelected = $state(false);
  let reloadingSelected = $state(false);
  let lastSelectedPath = $state('');
  let settingsOpen = $state(false);

  function getStatusBadge(status) {
    switch (status) {
      case 'loaded':
        return 'bg-stat-upload/20 text-stat-upload border-stat-upload/30';
      case 'pending':
        return 'bg-stat-ratio/20 text-stat-ratio border-stat-ratio/30';
      case 'invalid':
        return 'bg-stat-leecher/20 text-stat-leecher border-stat-leecher/30';
      default:
        return 'bg-muted/70 text-muted-foreground border-border';
    }
  }

  function getStatusIcon(status) {
    if (status === 'loaded') return CheckCircle2;
    if (status === 'pending') return Clock3;
    if (status === 'invalid') return AlertTriangle;
    return File;
  }

  function buildWatchKey(files = []) {
    return files
      .map(file => `${normalizePath(file?.filename)}:${file?.status || ''}`)
      .sort()
      .join('|');
  }

  function trimPath(path) {
    return String(path || '')
      .replace(/\\/g, '/')
      .replace(/\/+/g, '/')
      .trim();
  }

  function folderFiles(folderPath) {
    return watchFiles.filter(file => {
      const name = normalizePath(file?.filename);
      return isWithinPath(name, folderPath);
    });
  }

  function askActionConfirm({
    title,
    message,
    okLabel = 'Confirm',
    cancelLabel = 'Cancel',
    kind = 'info',
  }) {
    actionConfirmTitle = title;
    actionConfirmMessage = message;
    actionConfirmOkLabel = okLabel;
    actionConfirmCancelLabel = cancelLabel;
    actionConfirmKind = kind;
    actionConfirmVisible = true;
    return new Promise(resolve => {
      actionConfirmResolve = resolve;
    });
  }

  function resolveActionConfirm(result) {
    actionConfirmVisible = false;
    const resolve = actionConfirmResolve;
    actionConfirmResolve = null;
    if (resolve) {
      resolve(result);
    }
  }

  function indeterminate(node, value) {
    node.indeterminate = Boolean(value);
    return {
      update(next) {
        node.indeterminate = Boolean(next);
      },
    };
  }

  async function confirmFolderDelete(folderPath, count) {
    return askActionConfirm({
      title: 'Delete Folder Files',
      message: `Delete ${count} torrent file(s) in "${folderPath || 'Root'}"?`,
      okLabel: 'Delete All',
      cancelLabel: 'Cancel',
      kind: 'warning',
    });
  }

  async function confirmSelectedDelete(count) {
    return askActionConfirm({
      title: 'Delete Selected Files',
      message: `Delete ${count} selected torrent file(s)?`,
      okLabel: 'Delete Selected',
      cancelLabel: 'Cancel',
      kind: 'warning',
    });
  }

  async function loadWatchData() {
    if (!isWatchMode) return;
    if (isLoadingGuard) return;

    isLoadingGuard = true;
    isLoading = true;
    error = '';

    try {
      const timeout = new Promise((_, reject) => {
        setTimeout(() => reject(new Error('Watch folder request timed out')), 10000);
      });

      const [status, files, config] = await Promise.race([
        Promise.all([api.getWatchStatus(), api.listWatchFiles(), api.getWatchConfig()]),
        timeout,
      ]);

      watchStatus = status;
      watchFiles = files || [];
      watchConfig = {
        max_depth: Number(config?.max_depth ?? 1),
        auto_start: Boolean(config?.auto_start),
        watch_dir: String(config?.watch_dir || status?.watch_dir || ''),
      };

      await refreshDefaultPreset();
      watchDefaultPresetName = getDefaultPreset()?.name || 'Rustatio defaults';

      const nextKey = buildWatchKey(watchFiles);
      const needsReset = nextKey !== lastWatchKey;
      lastWatchKey = nextKey;

      if (needsReset && isEmptyExpanded) {
        expandedIds = collectFolderIds(buildWatchTree(watchFiles));
        isEmptyExpanded = expandedIds.size === 0;
      }
    } catch (e) {
      console.error('Failed to load watch folder data:', e);
      error = e.message;
    } finally {
      isLoading = false;
      isLoadingGuard = false;
    }
  }

  async function refreshAfterMutation() {
    await instanceActions.reconcileWithBackend();
    await loadWatchData();
  }

  async function persistAutoStart(next, previous, event, restoreCheckbox) {
    watchConfig.auto_start = next;
    const saved = await saveWatchConfig({ auto_start: next });
    if (!saved) {
      watchConfig.auto_start = previous;
      if (restoreCheckbox && event?.target) {
        event.target.checked = previous;
      }
    }
    return saved;
  }

  async function saveWatchConfig(partial) {
    const merged = {
      max_depth: Number(partial?.max_depth ?? watchConfig.max_depth ?? 1),
      auto_start: Boolean(partial?.auto_start ?? watchConfig.auto_start),
      watch_dir: trimPath(partial?.watch_dir ?? watchConfig.watch_dir ?? ''),
    };

    if (!Number.isFinite(merged.max_depth) || merged.max_depth < 0) {
      error = 'Max depth must be 0 or greater';
      return false;
    }

    saveConfigBusy = true;
    error = '';
    try {
      await api.setWatchConfig({
        max_depth: Math.floor(merged.max_depth),
        auto_start: merged.auto_start,
        watch_dir: merged.watch_dir,
      });
      watchConfig = { ...merged, max_depth: Math.floor(merged.max_depth) };
      await loadWatchData();
      return true;
    } catch (e) {
      console.error('Failed to save watch config:', e);
      error = e.message || 'Failed to save watch config';
      return false;
    } finally {
      saveConfigBusy = false;
    }
  }

  async function handleWatchDirCommit() {
    await saveWatchConfig({ watch_dir: watchConfig.watch_dir });
  }

  async function handleMaxDepthCommit() {
    await saveWatchConfig({ max_depth: watchConfig.max_depth });
  }

  async function handleAutoStartChange(event) {
    if (saveConfigBusy) {
      if (event?.target) {
        event.target.checked = Boolean(watchConfig.auto_start);
      }
      return;
    }

    const previous = Boolean(watchConfig.auto_start);
    const next = Boolean(event?.target?.checked);

    if (next === previous) return;

    let summaries;
    try {
      summaries = await api.listSummaries();
    } catch (e) {
      console.error('Failed to list summaries for auto-start prompt:', e);
      error = e.message || 'Failed to load watch-folder instances';
      watchConfig.auto_start = previous;
      if (event?.target) {
        event.target.checked = previous;
      }
      return;
    }

    const watchInstances = (summaries || []).filter(s => s.source === 'watch_folder');
    const targets = watchInstances.map(s => String(s.id)).filter(id => id.length > 0);

    if (next) {
      if (targets.length > 0) {
        const ask = await askActionConfirm({
          title: 'Start Watch Torrents Now',
          message: `Auto-start is enabled. Start ${targets.length} watch-folder torrent(s) now?`,
          okLabel: 'Start Now',
          cancelLabel: 'Later',
          kind: 'info',
        });

        if (ask) {
          await api.gridStart(targets);
          await refreshAfterMutation();
        }
      }

      await persistAutoStart(next, previous, event, false);
      return;
    }

    const runningTargets = watchInstances
      .filter(s =>
        ['running', 'starting', 'paused', 'idle'].includes(String(s.state || '').toLowerCase())
      )
      .map(s => String(s.id))
      .filter(id => id.length > 0);

    if (runningTargets.length === 0) {
      await persistAutoStart(next, previous, event, true);
      return;
    }

    const askStop = await askActionConfirm({
      title: 'Stop Watch Torrents Now',
      message: `Auto-start is disabled. Stop ${runningTargets.length} watch-folder torrent(s) now?`,
      okLabel: 'Stop Now',
      cancelLabel: 'Keep Running',
      kind: 'warning',
    });

    if (askStop) {
      await api.gridStop(runningTargets);
      await refreshAfterMutation();
    }

    await persistAutoStart(next, previous, event, true);
  }

  async function pickWatchDirectory() {
    if (!isTauri) return;
    pickingFolder = true;
    error = '';
    try {
      const dialog = await import('@tauri-apps/plugin-dialog');
      const selected = await dialog.open({
        directory: true,
        multiple: false,
        defaultPath: watchConfig.watch_dir || undefined,
      });
      if (!selected) return;

      const value = Array.isArray(selected) ? selected[0] : selected;
      if (!value) return;

      await saveWatchConfig({ watch_dir: String(value) });
    } catch (e) {
      console.error('Failed to pick watch directory:', e);
      error = e.message || 'Failed to pick watch directory';
    } finally {
      pickingFolder = false;
    }
  }

  async function handleDeleteFile(filename) {
    deletingFile = filename;
    try {
      await api.deleteWatchFile(filename);
      const next = new Set(selectedPaths);
      next.delete(String(filename));
      selectedPaths = next;
      if (lastSelectedPath === String(filename)) {
        lastSelectedPath = '';
      }
      await refreshAfterMutation();
    } catch (e) {
      console.error('Failed to delete file:', e);
      error = e.message;
    } finally {
      deletingFile = null;
    }
  }

  async function handleDeleteSelected() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;

    const confirmed = await confirmSelectedDelete(targets.length);
    if (!confirmed) return;

    deletingSelected = true;
    error = '';
    try {
      const jobs = targets.map(path => api.deleteWatchFile(path));
      await Promise.all(jobs);
      selectedPaths = new Set();
      lastSelectedPath = '';
      await refreshAfterMutation();
    } catch (e) {
      console.error('Failed to delete selected files:', e);
      error = e.message || 'Failed to delete selected files';
    } finally {
      deletingSelected = false;
    }
  }

  async function handleReloadSelected() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;

    reloadingSelected = true;
    error = '';
    try {
      const jobs = targets.map(path => api.reloadWatchFile(path));
      const results = await Promise.allSettled(jobs);
      const failed = results.filter(result => result.status === 'rejected');

      if (failed.length > 0) {
        const reason = failed[0]?.reason;
        const detail = reason?.message || String(reason || 'Unknown error');
        if (failed.length === targets.length) {
          error = `Failed to reload selected files: ${detail}`;
        } else {
          const okCount = targets.length - failed.length;
          error = `Reloaded ${okCount}/${targets.length} selected file(s). ${failed.length} failed: ${detail}`;
        }
      }

      await refreshAfterMutation();
    } catch (e) {
      console.error('Failed to reload selected files:', e);
      error = e.message || 'Failed to reload selected files';
    } finally {
      reloadingSelected = false;
    }
  }

  function rememberShift(event) {
    shiftSelection = Boolean(event.shiftKey);
  }

  function toggleFileSelected(path, checked, shiftKey) {
    const key = String(path || '');
    if (!key) return;

    if (shiftKey && lastSelectedPath && lastSelectedPath !== key) {
      const start = visibleFilePaths.indexOf(lastSelectedPath);
      const end = visibleFilePaths.indexOf(key);
      if (start !== -1 && end !== -1) {
        const from = Math.min(start, end);
        const to = Math.max(start, end);
        const next = new Set(selectedPaths);
        for (let i = from; i <= to; i += 1) {
          const rangePath = visibleFilePaths[i];
          if (checked) {
            next.add(rangePath);
          } else {
            next.delete(rangePath);
          }
        }
        selectedPaths = next;
        lastSelectedPath = key;
        return;
      }
    }

    const next = new Set(selectedPaths);
    if (checked) {
      next.add(key);
    } else {
      next.delete(key);
    }
    selectedPaths = next;
    lastSelectedPath = key;
  }

  function toggleVisibleSelection(checked) {
    const shouldSelect = Boolean(checked);
    const next = new Set(selectedPaths);
    for (const path of visibleFilePaths) {
      if (shouldSelect) {
        next.add(path);
      } else {
        next.delete(path);
      }
    }
    selectedPaths = next;
  }

  function clearSelection() {
    selectedPaths = new Set();
    lastSelectedPath = '';
  }

  function toggleFolderSelection(folderPath, checked) {
    const info = folderSelectionState.get(folderPath);
    if (!info || info.total === 0) return;

    const next = new Set(selectedPaths);
    for (const path of info.paths) {
      if (checked) {
        next.add(path);
      } else {
        next.delete(path);
      }
    }
    selectedPaths = next;
  }

  async function handleDeleteFolder(folderPath) {
    const currentFiles = folderFiles(folderPath);
    if (currentFiles.length === 0) return;

    const confirmed = await confirmFolderDelete(folderPath, currentFiles.length);
    if (!confirmed) return;

    const files = folderFiles(folderPath);
    if (files.length === 0) return;

    deletingFolder = folderPath || '/';
    error = '';
    try {
      const jobs = files.map(file => api.deleteWatchFile(file.filename));
      await Promise.all(jobs);
      await refreshAfterMutation();
    } catch (e) {
      console.error('Failed to delete folder files:', e);
      error = e.message || 'Failed to delete folder files';
    } finally {
      deletingFolder = null;
    }
  }

  async function handleReloadFile(filename) {
    reloadingFile = filename;
    try {
      await api.reloadWatchFile(filename);
      await refreshAfterMutation();
    } catch (e) {
      console.error('Failed to reload file:', e);
      error = e.message;
    } finally {
      reloadingFile = null;
    }
  }

  async function handleReloadAll() {
    isReloading = true;
    error = '';
    try {
      await api.reloadAllWatchFiles();
      await refreshAfterMutation();
    } catch (e) {
      console.error('Failed to reload all files:', e);
      error = e.message;
    } finally {
      isReloading = false;
    }
  }

  function toggleFolder(path) {
    const id = folderId(path);
    const next = new Set(expandedIds);
    if (next.has(id)) {
      next.delete(id);
    } else {
      next.add(id);
    }
    expandedIds = next;
    isEmptyExpanded = expandedIds.size === 0;
  }

  function expandAll() {
    expandedIds = collectFolderIds(buildWatchTree(filteredFiles));
    isEmptyExpanded = expandedIds.size === 0;
  }

  function collapseAll() {
    expandedIds = new Set([folderId('')]);
    isEmptyExpanded = expandedIds.size === 0;
  }

  let filteredFiles = $derived.by(() => filterWatchFiles(watchFiles, searchQuery, statusFilter));
  let watchTree = $derived.by(() => buildWatchTree(filteredFiles));
  let watchRows = $derived.by(() => flattenTree(watchTree, expandedIds));
  let displayRows = $derived.by(() =>
    watchRows.filter(row => !(row.type === 'folder' && row.path === ''))
  );
  let folderCount = $derived.by(() => Math.max(0, collectFolderIds(watchTree).size - 1));
  let loadedCount = $derived.by(
    () => watchFiles.filter(file => String(file?.status || '').toLowerCase() === 'loaded').length
  );
  let pendingCount = $derived.by(
    () => watchFiles.filter(file => String(file?.status || '').toLowerCase() === 'pending').length
  );
  let invalidCount = $derived.by(
    () => watchFiles.filter(file => String(file?.status || '').toLowerCase() === 'invalid').length
  );
  let totalOnDiskCount = $derived.by(() => watchFiles.length);
  let duplicateFiles = $derived(findDuplicateFiles(watchFiles));
  let visibleFilePaths = $derived.by(() =>
    displayRows.filter(row => row.type === 'file').map(row => String(row.path))
  );
  let selectedCount = $derived.by(() => selectedPaths.size);
  let statusTabs = $derived([
    { key: 'all', label: 'All', count: totalOnDiskCount },
    { key: 'pending', label: 'Pending', count: pendingCount },
    { key: 'loaded', label: 'Loaded', count: loadedCount },
    { key: 'invalid', label: 'Invalid', count: invalidCount },
  ]);
  let isBusy = $derived(
    isLoading ||
      isReloading ||
      reloadingSelected ||
      deletingSelected ||
      Boolean(reloadingFile) ||
      Boolean(deletingFile) ||
      Boolean(deletingFolder) ||
      saveConfigBusy
  );
  let allVisibleSelected = $derived.by(
    () => visibleFilePaths.length > 0 && visibleFilePaths.every(path => selectedPaths.has(path))
  );
  let someVisibleSelected = $derived.by(
    () => visibleFilePaths.some(path => selectedPaths.has(path)) && !allVisibleSelected
  );
  let folderSelectionState = $derived.by(() => {
    const state = new Map();

    for (const row of displayRows) {
      if (row.type !== 'folder') continue;

      const paths = visibleFilePaths.filter(path => isWithinPath(path, row.path));
      let selected = 0;
      for (const path of paths) {
        if (selectedPaths.has(path)) selected += 1;
      }

      const total = paths.length;
      const all = total > 0 && selected === total;
      const some = selected > 0 && !all;
      state.set(row.path, { paths, total, all, some });
    }

    return state;
  });
  let filteredMap = $derived.by(() => {
    const map = new Map();
    for (const file of filteredFiles) {
      map.set(file.filename, file);
    }
    return map;
  });

  function isSameSet(a, b) {
    if (a.size !== b.size) return false;
    for (const value of a) {
      if (!b.has(value)) return false;
    }
    return true;
  }

  $effect(() => {
    const safeExpanded = new Set();
    for (const id of expandedIds) {
      if (id === folderId('')) {
        safeExpanded.add(id);
        continue;
      }
      const path = id.replace('folder:', '');
      const exists = filteredFiles.some(file => isWithinPath(file.filename, path));
      if (exists) safeExpanded.add(id);
    }
    if (safeExpanded.size === 0) {
      safeExpanded.add(folderId(''));
    }
    if (!isSameSet(safeExpanded, expandedIds)) {
      expandedIds = safeExpanded;
      isEmptyExpanded = expandedIds.size === 0;
    }
  });

  $effect(() => {
    const available = new Set(visibleFilePaths);
    const next = new Set();
    for (const path of selectedPaths) {
      if (available.has(path)) {
        next.add(path);
      }
    }
    if (!isSameSet(next, selectedPaths)) {
      selectedPaths = next;
    }

    if (lastSelectedPath && !available.has(lastSelectedPath)) {
      lastSelectedPath = '';
    }
  });

  onMount(() => {
    const syncDefaultPresetName = async () => {
      await refreshDefaultPreset();
      watchDefaultPresetName = getDefaultPreset()?.name || 'Rustatio defaults';
    };

    syncDefaultPresetName();
    window.addEventListener(DEFAULT_PRESET_CHANGED_EVENT, syncDefaultPresetName);
    removeDefaultPresetListener = () => {
      window.removeEventListener(DEFAULT_PRESET_CHANGED_EVENT, syncDefaultPresetName);
    };

    if (!isWatchMode) return;
    loadWatchData();
    pollInterval = setInterval(loadWatchData, 15000);
  });

  $effect(() => {
    const query = $watchFocusQuery;
    if (!query) return;
    pendingFocusQuery = String(query);
    watchFocusQuery.set('');
  });

  $effect(() => {
    if (!pendingFocusQuery) return;
    if (isLoading) return;

    const now = Date.now();
    // Prevent rapid duplicate applications during re-renders
    if (now - focusAppliedAt < 100) return;
    focusAppliedAt = now;

    searchQuery = pendingFocusQuery;
    statusFilter = 'all';
    expandAll();
    pendingFocusQuery = '';
  });

  onDestroy(() => {
    if (actionConfirmResolve) {
      resolveActionConfirm(false);
    }

    if (removeDefaultPresetListener) {
      removeDefaultPresetListener();
      removeDefaultPresetListener = null;
    }

    isLoadingGuard = false;
    if (pollInterval) {
      clearInterval(pollInterval);
      pollInterval = null;
    }
  });
</script>

<div class="flex h-full w-full max-w-none flex-col gap-2.5">
  <div class="rounded-md border border-border bg-card px-3 py-2.5">
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div class="flex min-w-0 items-start gap-2.5">
        <span
          class="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-border bg-muted text-muted-foreground"
          aria-hidden="true"
        >
          <HardDrive size={16} />
        </span>
        <div class="min-w-0">
          <h2 class="text-sm font-semibold text-foreground">Watch folder</h2>
          <div
            class="mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[0.6875rem] text-muted-foreground"
          >
            <span
              class="max-w-full truncate"
              title={watchStatus?.watch_dir || watchConfig.watch_dir}
            >
              {watchStatus?.watch_dir || watchConfig.watch_dir || 'Not configured'}
            </span>
            <span>
              {watchStatus?.loaded_count ?? 0}
              {(watchStatus?.loaded_count ?? 0) === 1 ? 'instance' : 'instances'}
            </span>
            <span>{watchConfig.auto_start ? 'Auto-start on' : 'Auto-start off'}</span>
          </div>
        </div>
      </div>
      <div class="flex flex-wrap items-center gap-1.5">
        <Button
          onclick={loadWatchData}
          disabled={isBusy}
          size="sm"
          variant="outline"
          class="gap-1.5"
        >
          {#snippet children()}
            <RefreshCw size={12} class={cn(isLoading && 'animate-spin')} aria-hidden="true" />
            {isLoading ? 'Loading' : 'Refresh'}
          {/snippet}
        </Button>
        <Button
          onclick={handleReloadAll}
          disabled={isBusy}
          size="sm"
          variant="outline"
          class="gap-1.5"
        >
          {#snippet children()}
            <RotateCw size={12} class={cn(isReloading && 'animate-spin')} aria-hidden="true" />
            {isReloading ? 'Reloading' : 'Reload all'}
          {/snippet}
        </Button>
      </div>
    </div>
  </div>

  {#if !isWatchMode}
    <div class="rounded-md border border-border bg-card p-3 text-xs text-muted-foreground">
      Watch folder is available in server and desktop modes.
    </div>
  {:else}
    <div class="grid w-full grid-cols-1 gap-2.5 xl:grid-cols-[280px_minmax(0,1fr)]">
      <section class="min-w-0">
        <div class="rounded-md border border-border bg-card">
          <button
            type="button"
            class="flex w-full cursor-pointer items-center gap-2 p-3 text-left xl:hidden"
            aria-expanded={settingsOpen}
            aria-controls="watch-settings-panel"
            onclick={() => (settingsOpen = !settingsOpen)}
          >
            <Settings2 size={15} class="text-muted-foreground" aria-hidden="true" />
            <span class="text-xs font-semibold">Watch settings</span>
            <ChevronRight
              size={15}
              class={cn(
                'ml-auto text-muted-foreground transition-transform',
                settingsOpen && 'rotate-90'
              )}
              aria-hidden="true"
            />
          </button>
          <div class="hidden items-center gap-2 p-3 pb-1 xl:flex">
            <Settings2 size={15} class="text-muted-foreground" aria-hidden="true" />
            <h3 class="text-xs font-semibold">Watch settings</h3>
          </div>
          <div
            id="watch-settings-panel"
            class="watch-settings-panel space-y-3 p-3 xl:pt-1"
            class:open={settingsOpen}
          >
            <div>
              <label
                for="watchDir"
                class="mb-1 block text-[0.6875rem] font-medium text-muted-foreground"
              >
                Directory
              </label>
              <div class="flex items-start gap-1.5">
                <input
                  id="watchDir"
                  bind:value={watchConfig.watch_dir}
                  onchange={handleWatchDirCommit}
                  onkeydown={event => event.key === 'Enter' && event.currentTarget.blur()}
                  class="h-8 min-w-0 flex-1 rounded-md border border-input bg-background px-2.5 text-xs text-foreground focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                  placeholder="/path/to/watch"
                  aria-describedby={watchStatus ? 'watchDirHelp' : undefined}
                  disabled={saveConfigBusy}
                />
                {#if isTauri}
                  <button
                    type="button"
                    class="flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border text-muted-foreground transition-colors hover:bg-muted hover:text-foreground focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:cursor-default disabled:opacity-50"
                    onclick={pickWatchDirectory}
                    disabled={pickingFolder || saveConfigBusy}
                    aria-label="Choose watch directory"
                    title="Choose folder"
                  >
                    <FolderUp
                      size={14}
                      class={cn(pickingFolder && 'opacity-60')}
                      aria-hidden="true"
                    />
                  </button>
                {/if}
              </div>
              {#if watchStatus}
                <p
                  id="watchDirHelp"
                  class="mt-1 break-all text-[0.625rem] leading-snug text-muted-foreground"
                >
                  Active: <span class="text-foreground">{watchStatus.watch_dir}</span>
                </p>
              {/if}
            </div>

            <div>
              <label
                for="watchDepth"
                class="mb-1 block text-[0.6875rem] font-medium text-muted-foreground"
              >
                Max depth
              </label>
              <input
                id="watchDepth"
                type="number"
                min="0"
                step="1"
                class="h-8 w-20 rounded-md border border-input bg-background px-2 text-xs tabular-nums text-foreground focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                bind:value={watchConfig.max_depth}
                onchange={handleMaxDepthCommit}
                aria-describedby="watchDepthHelp"
                disabled={saveConfigBusy}
              />
              <p
                id="watchDepthHelp"
                class="mt-1 text-[0.625rem] leading-snug text-muted-foreground"
              >
                Use 0 for unlimited depth.
              </p>
            </div>

            <label
              for="watchAutoStart"
              class="flex cursor-pointer items-start gap-2 text-[0.6875rem] leading-snug"
            >
              <input
                id="watchAutoStart"
                type="checkbox"
                class="mt-0.5 h-3.5 w-3.5 rounded-sm border border-primary/50 bg-background accent-primary"
                checked={watchConfig.auto_start}
                onchange={handleAutoStartChange}
                disabled={saveConfigBusy}
              />
              <span>
                <span class="font-medium text-foreground">
                  Auto-start on startup and torrent load
                </span>
                <span class="block text-[0.625rem] text-muted-foreground">
                  Watch-folder torrents start automatically when Rustatio starts.
                </span>
              </span>
            </label>

            <div class="border-t border-border pt-2.5 text-[0.6875rem]">
              <span class="block text-muted-foreground">Default preset</span>
              <span class="mt-0.5 block break-words font-medium text-foreground">
                {watchDefaultPresetName}
              </span>
            </div>
          </div>
        </div>
      </section>

      <section class="min-w-0 overflow-hidden rounded-md border border-border bg-card">
        <div class="space-y-2.5 border-b border-border p-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex flex-wrap items-baseline gap-2">
              <h3 class="text-xs font-semibold text-foreground">
                Files <span class="ml-1 text-muted-foreground">{filteredFiles.length}</span>
              </h3>
              <span class="text-[0.6875rem] text-muted-foreground">
                {folderCount}
                {folderCount === 1 ? 'folder' : 'folders'}
              </span>
            </div>
            <div class="flex items-center gap-1.5">
              <button type="button" class="secondary-btn" onclick={expandAll}>Expand</button>
              <button type="button" class="secondary-btn" onclick={collapseAll}>Collapse</button>
            </div>
          </div>

          <div role="search">
            <label
              for="watchSearch"
              class="flex items-center gap-2 rounded-md border border-border bg-background px-2.5 focus-within:ring-2 focus-within:ring-ring"
            >
              <Search size={14} class="shrink-0 text-muted-foreground" aria-hidden="true" />
              <input
                id="watchSearch"
                type="search"
                class="min-w-0 flex-1 bg-transparent py-1.5 text-xs outline-none"
                placeholder="Search name or path"
                bind:value={searchQuery}
              />
            </label>
          </div>

          <div class="flex flex-wrap gap-1.5" role="group" aria-label="Filter files by status">
            {#each statusTabs as tab (tab.key)}
              <button
                type="button"
                class="filter-tab"
                class:active={statusFilter === tab.key}
                aria-pressed={statusFilter === tab.key}
                onclick={() => (statusFilter = tab.key)}
              >
                {tab.label}
                <span class="count">{tab.count}</span>
              </button>
            {/each}
          </div>

          {#if selectedCount > 0}
            <div class="selection-bar">
              <p role="status" class="flex min-w-0 flex-1 items-center gap-2 text-[0.6875rem]">
                <CheckCircle2 size={14} class="shrink-0 text-primary" aria-hidden="true" />
                <span>
                  <strong>{selectedCount}</strong>
                  {selectedCount === 1 ? 'file' : 'files'} selected
                </span>
                <span class="hidden text-muted-foreground sm:inline">
                  Selection applies to visible files only
                </span>
              </p>
              <div class="flex flex-wrap items-center gap-1.5">
                <Button
                  onclick={handleReloadSelected}
                  disabled={isBusy}
                  size="sm"
                  variant="outline"
                  class="gap-1.5"
                >
                  {#snippet children()}
                    {#if reloadingSelected}
                      <RotateCw size={12} class="animate-spin" aria-hidden="true" />
                      Reloading ({selectedCount})
                    {:else}
                      <RotateCw size={12} aria-hidden="true" />Reload selected
                    {/if}
                  {/snippet}
                </Button>
                <Button
                  onclick={handleDeleteSelected}
                  disabled={isBusy}
                  size="sm"
                  variant="outline"
                  class="gap-1.5 border-stat-leecher/40 text-stat-leecher hover:bg-stat-leecher/10"
                >
                  {#snippet children()}
                    {#if deletingSelected}
                      <RotateCw size={12} class="animate-spin" aria-hidden="true" />
                      Deleting ({selectedCount})
                    {:else}
                      <Trash2 size={12} aria-hidden="true" />Delete
                    {/if}
                  {/snippet}
                </Button>
                <Button
                  onclick={clearSelection}
                  disabled={deletingSelected || reloadingSelected}
                  size="sm"
                  variant="outline"
                  class="gap-1"
                >
                  {#snippet children()}<X size={12} aria-hidden="true" />Clear{/snippet}
                </Button>
              </div>
            </div>
          {/if}
        </div>

        {#if error}
          <div
            role="alert"
            class="mx-3 mt-3 rounded-md border border-stat-leecher/40 bg-stat-leecher/10 px-2.5 py-1.5 text-xs text-stat-leecher"
          >
            {error}
          </div>
        {/if}

        {#if filteredFiles.length === 0 && !isLoading}
          <div class="flex flex-col items-center gap-2 px-4 py-10 text-center">
            <span class="empty-icon" aria-hidden="true"><FolderOpen size={24} /></span>
            <h4 class="text-xs font-semibold text-foreground">
              {watchFiles.length === 0
                ? 'No files in the watch folder'
                : 'No files match these filters'}
            </h4>
            <p class="max-w-sm text-[0.6875rem] leading-relaxed text-muted-foreground">
              {watchFiles.length === 0
                ? `Drop .torrent files into ${watchStatus?.watch_dir || watchConfig.watch_dir || 'the watch folder'} and Rustatio imports them automatically.`
                : 'Try a different search or status filter.'}
            </p>
            {#if watchFiles.length === 0}
              <Button onclick={loadWatchData} disabled={isBusy} size="sm" variant="outline">
                {#snippet children()}
                  <RefreshCw size={12} aria-hidden="true" />Refresh
                {/snippet}
              </Button>
            {:else}
              <button
                type="button"
                class="secondary-btn"
                onclick={() => {
                  searchQuery = '';
                  statusFilter = 'all';
                }}
              >
                Clear filters
              </button>
            {/if}
          </div>
        {:else if isLoading && watchFiles.length === 0}
          <p role="status" class="px-4 py-8 text-center text-xs text-muted-foreground">
            Loading watch folder…
          </p>
        {:else}
          <div class="max-h-[74vh] overflow-auto">
            <div role="table" aria-label="Watch folder files" class="watch-table">
              <div role="rowgroup" class="watch-head">
                <div role="row" class="watch-row">
                  <div
                    role="columnheader"
                    class="file-cell text-[0.6875rem] font-medium text-muted-foreground"
                  >
                    <input
                      use:indeterminate={someVisibleSelected}
                      type="checkbox"
                      checked={allVisibleSelected}
                      disabled={visibleFilePaths.length === 0 ||
                        deletingSelected ||
                        reloadingSelected}
                      onchange={event => toggleVisibleSelection(event.currentTarget.checked)}
                      class="h-3.5 w-3.5 rounded-sm border border-primary/50 bg-background accent-primary disabled:opacity-50"
                      aria-label="Select all visible files"
                    />
                    <span>Select visible</span>
                  </div>
                  <div
                    role="columnheader"
                    class="text-[0.6875rem] font-medium text-muted-foreground"
                  >
                    Status
                  </div>
                  <div
                    role="columnheader"
                    class="text-[0.6875rem] font-medium text-muted-foreground"
                  >
                    Size
                  </div>
                  <div
                    role="columnheader"
                    class="text-right text-[0.6875rem] font-medium text-muted-foreground"
                  >
                    Actions
                  </div>
                </div>
              </div>
              <div role="rowgroup">
                {#each displayRows as row, rowIndex (row.id)}
                  {#if row.type === 'folder'}
                    {@const folderPath = row.path}
                    {@const count = row.count || 0}
                    {@const busy = deletingFolder === (folderPath || '/')}
                    {@const select = folderSelectionState.get(folderPath)}
                    <div role="row" class="watch-row folder-row">
                      <div role="cell" class="file-cell" style="padding-left: {row.depth * 10}px">
                        <button
                          type="button"
                          class="chevron-btn"
                          onclick={() => toggleFolder(folderPath)}
                          aria-expanded={row.isExpanded}
                          aria-label={`${row.isExpanded ? 'Collapse' : 'Expand'} ${row.path || 'root'}`}
                        >
                          <ChevronRight
                            size={13}
                            class={cn('transition-transform', row.isExpanded && 'rotate-90')}
                            aria-hidden="true"
                          />
                        </button>
                        <input
                          use:indeterminate={Boolean(select?.some)}
                          type="checkbox"
                          checked={Boolean(select?.all)}
                          disabled={!select ||
                            select.total === 0 ||
                            busy ||
                            deletingSelected ||
                            reloadingSelected}
                          onchange={event =>
                            toggleFolderSelection(folderPath, event.currentTarget.checked)}
                          class="h-3.5 w-3.5 rounded-sm border border-primary/50 bg-background accent-primary disabled:opacity-50"
                          aria-label={`Select files in ${row.path || 'root'}`}
                          title="Select files in this folder (visible only)"
                        />
                        {#if row.isExpanded}
                          <FolderOpen size={14} class="shrink-0 text-primary" aria-hidden="true" />
                        {:else}
                          <Folder size={14} class="shrink-0 text-primary" aria-hidden="true" />
                        {/if}
                        <span class="truncate text-xs font-medium">{row.name}</span>
                        <span class="count">{count}</span>
                      </div>
                      <div role="cell" class="status-cell text-[0.6875rem] text-muted-foreground">
                        Folder
                      </div>
                      <div role="cell" class="size-cell text-[0.6875rem] text-muted-foreground">
                        —
                      </div>
                      <div role="cell" class="actions-cell">
                        <button
                          type="button"
                          class="icon-btn danger"
                          onclick={() => handleDeleteFolder(folderPath)}
                          disabled={count === 0 || busy || reloadingSelected}
                          aria-label={`Delete all files in ${row.path || 'root'}`}
                          title="Delete all files in this folder"
                        >
                          {#if busy}
                            <RotateCw size={12} class="animate-spin" aria-hidden="true" />
                          {:else}
                            <Trash2 size={12} aria-hidden="true" />
                          {/if}
                        </button>
                      </div>
                    </div>
                  {:else}
                    {@const file = filteredMap.get(row.path)}
                    {@const fileLabel = file?.name || row.name}
                    {@const fileCheckboxId = `${uid}-file-${rowIndex}`}
                    {@const StatusIcon = getStatusIcon(file?.status)}
                    {@const isSelected = selectedPaths.has(String(row.path))}
                    <div role="row" class="watch-row file-row" class:selected={isSelected}>
                      <div role="cell" class="file-cell" style="padding-left: {row.depth * 10}px">
                        <input
                          id={fileCheckboxId}
                          type="checkbox"
                          checked={isSelected}
                          onmousedown={rememberShift}
                          onkeydown={event => event.key === ' ' && rememberShift(event)}
                          onchange={event => {
                            const shift = shiftSelection;
                            shiftSelection = false;
                            toggleFileSelected(row.path, event.currentTarget.checked, shift);
                          }}
                          disabled={deletingSelected ||
                            reloadingSelected ||
                            deletingFile === row.path}
                          class="h-3.5 w-3.5 shrink-0 rounded-sm border border-primary/50 bg-background accent-primary disabled:opacity-50"
                          aria-label={`Select ${row.path}`}
                          title="Select file"
                        />
                        <label
                          for={fileCheckboxId}
                          class="flex min-w-0 flex-1 cursor-pointer items-center gap-2"
                        >
                          <File
                            size={13}
                            class="shrink-0 text-muted-foreground"
                            aria-hidden="true"
                          />
                          <div class="min-w-0">
                            <div class="truncate text-xs font-medium">{fileLabel}</div>
                            <div
                              class="truncate text-[0.625rem] leading-tight text-muted-foreground"
                              title={row.path}
                            >
                              {row.path}
                            </div>
                          </div>
                        </label>
                      </div>
                      <div role="cell" class="status-cell">
                        {#if duplicateFiles.has(row.path)}
                          <span
                            class="badge"
                            title="Same torrent as {duplicateFiles.get(
                              row.path
                            )} — shares its instance"
                          >
                            Duplicate
                          </span>
                        {/if}
                        <span class={cn('badge', getStatusBadge(file?.status))}>
                          <StatusIcon size={11} aria-hidden="true" />
                          <span class="capitalize">{file?.status || 'unknown'}</span>
                        </span>
                      </div>
                      <div role="cell" class="size-cell text-[0.6875rem] text-muted-foreground">
                        {formatBytes(file?.size || 0)}
                      </div>
                      <div role="cell" class="actions-cell">
                        <button
                          type="button"
                          class="icon-btn"
                          onclick={() => handleReloadFile(row.path)}
                          disabled={reloadingSelected ||
                            deletingSelected ||
                            reloadingFile === row.path}
                          aria-label={`Reload ${row.path}`}
                          title="Reload file"
                        >
                          {#if reloadingFile === row.path}
                            <RotateCw size={12} class="animate-spin" aria-hidden="true" />
                          {:else}
                            <RotateCw size={12} aria-hidden="true" />
                          {/if}
                        </button>
                        <button
                          type="button"
                          class="icon-btn danger"
                          onclick={() => handleDeleteFile(row.path)}
                          disabled={reloadingSelected ||
                            deletingSelected ||
                            deletingFile === row.path}
                          aria-label={`Delete ${row.path}`}
                          title="Delete file"
                        >
                          {#if deletingFile === row.path}
                            <X size={12} aria-hidden="true" />
                          {:else}
                            <Trash2 size={12} aria-hidden="true" />
                          {/if}
                        </button>
                      </div>
                    </div>
                  {/if}
                {/each}
              </div>
            </div>
          </div>
        {/if}
      </section>
    </div>
  {/if}
</div>

<ConfirmDialog
  bind:open={actionConfirmVisible}
  title={actionConfirmTitle}
  message={actionConfirmMessage}
  cancelLabel={actionConfirmCancelLabel}
  confirmLabel={actionConfirmOkLabel}
  kind={actionConfirmKind === 'warning' ? 'warning' : 'info'}
  titleId="watch-action-confirm-title"
  onCancel={() => resolveActionConfirm(false)}
  onConfirm={() => resolveActionConfirm(true)}
/>

<style>
  .watch-settings-panel {
    display: none;
  }
  .watch-settings-panel.open {
    display: block;
  }
  .watch-table {
    width: 100%;
    font-size: 0.75rem;
  }
  .watch-head {
    position: sticky;
    top: 0;
    z-index: 10;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-muted);
  }
  .watch-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 104px 82px 88px;
    align-items: center;
    gap: 8px;
    padding: 7px 12px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-card);
  }
  .watch-head .watch-row {
    padding-block: 8px;
    border-bottom: 0;
  }
  .folder-row {
    background: var(--color-muted);
  }
  .file-row:hover {
    background: var(--color-muted);
  }
  .file-row.selected {
    background: color-mix(in srgb, var(--color-primary) 12%, var(--color-card));
  }
  .file-cell {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .status-cell {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }
  .size-cell {
    white-space: nowrap;
  }
  .actions-cell {
    display: flex;
    justify-content: flex-end;
    gap: 4px;
  }
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 6px;
    border: 1px solid var(--color-border);
    border-radius: 4px;
    background: var(--color-muted);
    color: var(--color-muted-foreground);
    font-size: 0.625rem;
    font-weight: 600;
    white-space: nowrap;
  }
  .count {
    padding: 1px 5px;
    border: 1px solid var(--color-border);
    border-radius: 3px;
    background: var(--color-muted);
    color: var(--color-muted-foreground);
    font-size: 0.625rem;
    font-variant-numeric: tabular-nums;
  }
  .chevron-btn,
  .icon-btn {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    border: 1px solid var(--color-border);
    border-radius: 4px;
    background: transparent;
    color: var(--color-muted-foreground);
    cursor: pointer;
    transition: background-color 120ms ease;
  }
  .chevron-btn {
    width: 20px;
    border-color: transparent;
  }
  .chevron-btn:hover,
  .icon-btn:hover,
  .chevron-btn:focus-visible,
  .icon-btn:focus-visible {
    background: var(--color-muted);
    color: var(--color-foreground);
  }
  .chevron-btn:focus-visible,
  .icon-btn:focus-visible,
  .secondary-btn:focus-visible,
  .filter-tab:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }
  .icon-btn.danger {
    color: var(--color-stat-leecher);
    border-color: color-mix(in srgb, var(--color-stat-leecher) 35%, var(--color-border));
  }
  .icon-btn.danger:hover,
  .icon-btn.danger:focus-visible {
    background: color-mix(in srgb, var(--color-stat-leecher) 10%, var(--color-card));
    color: var(--color-stat-leecher);
  }
  .icon-btn:disabled,
  .chevron-btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .secondary-btn,
  .filter-tab {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-height: 28px;
    padding: 4px 8px;
    border: 1px solid var(--color-border);
    border-radius: 4px;
    background: transparent;
    color: var(--color-muted-foreground);
    font-size: 0.6875rem;
    font-weight: 500;
    cursor: pointer;
    transition:
      background-color 120ms ease,
      color 120ms ease;
  }
  .secondary-btn:hover,
  .filter-tab:hover {
    background: var(--color-muted);
    color: var(--color-foreground);
  }
  .filter-tab.active {
    border-color: color-mix(in srgb, var(--color-primary) 40%, var(--color-border));
    background: color-mix(in srgb, var(--color-primary) 12%, var(--color-card));
    color: var(--color-primary);
  }
  .filter-tab.active .count {
    border-color: color-mix(in srgb, var(--color-primary) 30%, var(--color-border));
    color: var(--color-primary);
  }
  .selection-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border: 1px solid color-mix(in srgb, var(--color-primary) 35%, var(--color-border));
    border-radius: 6px;
    background: color-mix(in srgb, var(--color-primary) 8%, var(--color-card));
  }
  .empty-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 48px;
    height: 48px;
    border: 1px solid var(--color-border);
    border-radius: 8px;
    background: var(--color-muted);
    color: var(--color-muted-foreground);
  }
  @media (min-width: 1280px) {
    .watch-settings-panel {
      display: block;
    }
  }
  @media (max-width: 767px) {
    .watch-head {
      display: none;
    }
    .watch-row {
      grid-template-columns: minmax(0, 1fr) auto;
      grid-template-areas:
        'file file'
        'status actions'
        'size actions';
      gap: 4px 8px;
      padding: 10px 12px;
    }
    .file-cell {
      grid-area: file;
    }
    .status-cell {
      grid-area: status;
    }
    .size-cell {
      grid-area: size;
    }
    .actions-cell {
      grid-area: actions;
    }
  }
</style>
