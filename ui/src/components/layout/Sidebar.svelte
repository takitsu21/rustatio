<script>
  import { onDestroy, onMount, untrack } from 'svelte';
  import { api, getRunMode } from '$lib/api.js';
  import { getTrackerIssue, getInstanceState } from '$lib/core/status.js';
  import { instances, activeInstanceId, instanceActions } from '$lib/core/instanceStore.js';
  import { gridInstances, viewMode } from '$lib/grid/gridStore.js';
  import { getStateMeta } from '$lib/core/statusMeta.js';
  import { getWindow, getScrollTopForIndex } from '$lib/core/virtual.js';
  import { getZoom } from '$lib/core/zoomStore.svelte.js';
  import { cn, sameId } from '$lib/core/utils.js';
  import Button from '$lib/components/ui/button.svelte';
  import ConfirmDialog from '../common/ConfirmDialog.svelte';
  import Github from '../common/Github.svelte';
  import StatusIcon from '../common/StatusIcon.svelte';
  import ResizeHandle from '../common/ResizeHandle.svelte';
  import { loadWidth } from '$lib/core/width.js';
  import {
    PanelLeftClose,
    Play,
    StepForward,
    Square,
    Plus,
    Pause,
    Search,
    X,
    Trash2,
    FolderSearch,
    Settings,
    LayoutGrid,
    AlertTriangle,
  } from '@lucide/svelte';

  /* global __APP_VERSION__ */
  let appVersion = $state(__APP_VERSION__);
  const repository = 'https://github.com/takitsu21/rustatio';
  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

  let {
    onStartAll = () => {},
    onStopAll = () => {},
    onPauseAll = () => {},
    onResumeAll = () => {},
    onOpenSettings = () => {},
    isOpen = $bindable(false),
    isCollapsed = $bindable(false),
  } = $props();

  let forceDeleteConfirmVisible = $state(false);
  let forceDeleteTarget = $state(null);
  let forceDeleteBusy = $state(false);
  let isGridMode = $derived($viewMode === 'grid');
  // The grid shows starting/stopping before the backend confirms, so follow it while it is open
  let gridStates = $derived(
    new Map(isGridMode ? $gridInstances.map(row => [String(row.id), row.state]) : [])
  );
  // When opened via mobile overlay (isOpen=true), always treat as expanded
  let isCompact = $derived(isOpen ? false : isCollapsed);
  let isWatchMode = $derived($viewMode === 'watch');
  let isWatchRuntime = $derived(getRunMode() === 'server' || getRunMode() === 'desktop');
  let watchCount = $state(null);
  let watchLoadedCount = $state(null);
  let watchInterval = null;

  // Instance list virtualization + search
  const LIST_BUFFER_ROWS = 8;
  let search = $state('');
  let searchEl = $state(null);
  let listEl = $state(null);
  let listScrollTop = $state(0);
  let listViewportH = $state(0);

  let rootFontPx = $derived.by(() => {
    getZoom();
    if (typeof document === 'undefined') return 16;
    const value = parseFloat(getComputedStyle(document.documentElement).fontSize);
    return Number.isFinite(value) ? value : 16;
  });
  let rowHeight = $derived(1.75 * rootFontPx);
  let viewport = $state(window.innerWidth);
  let preferred = $state(loadWidth('sidebar'));
  let viewportRem = $derived(viewport / rootFontPx);
  // Leave room for the filters rail and compact toolbar in grid mode.
  let maximum = $derived(
    Math.max(11, Math.min(32, viewportRem * 0.45, isGridMode ? viewportRem - 30 : 32))
  );
  let width = $derived(Math.min(maximum, Math.max(11, preferred ?? 15)));

  let filteredInstances = $derived.by(() => {
    const query = search.trim().toLowerCase();
    if (!query) return $instances;
    return $instances.filter(instance => getInstanceLabel(instance).toLowerCase().includes(query));
  });

  let view = $derived(
    getWindow({
      total: filteredInstances.length,
      scrollTop: listScrollTop,
      viewportHeight: listViewportH,
      rowHeight,
      buffer: LIST_BUFFER_ROWS,
    })
  );
  let visibleInstances = $derived(filteredInstances.slice(view.startIndex, view.endIndex));
  let bottomSpacer = $derived(
    Math.max(0, view.totalHeight - view.offsetY - visibleInstances.length * rowHeight)
  );

  function handleListScroll(event) {
    listScrollTop = event.target.scrollTop;
  }

  let lastActiveId = null;

  // Selection changes scroll the active instance into view and clear a filter
  // that would hide it (e.g. a freshly created instance).
  // Deliberately untracked beyond the active id: data updates must never move the list.
  $effect(() => {
    const activeId = $activeInstanceId;
    if (activeId === lastActiveId) return;
    lastActiveId = activeId;
    if (activeId == null) return;

    untrack(() => {
      if (search && !filteredInstances.some(inst => sameId(inst.id, activeId))) {
        search = '';
      }
      scrollInstanceIntoView(activeId);
    });
  });

  function scrollInstanceIntoView(id) {
    if (!listEl) return;
    const index = filteredInstances.findIndex(inst => sameId(inst.id, id));
    if (index < 0) return;

    const target = getScrollTopForIndex({
      index,
      currentScrollTop: listEl.scrollTop,
      viewportHeight: listEl.clientHeight,
      rowHeight,
    });

    if (target !== listEl.scrollTop) {
      listEl.scrollTop = target;
      listScrollTop = target;
    }
  }

  // The search box is unavailable while collapsed
  $effect(() => {
    if (isCompact && search) {
      search = '';
    }
  });

  let hasMultipleInstancesWithTorrents = $derived(
    $instances.filter(inst => inst.torrent).length > 1
  );

  let hasRunningInstances = $derived($instances.some(inst => inst.isRunning));

  let hasStoppedInstancesWithTorrents = $derived(
    $instances.some(inst => inst.torrent && !inst.isRunning)
  );

  let hasPausedInstances = $derived($instances.some(inst => inst.isRunning && inst.isPaused));

  let hasUnpausedRunningInstances = $derived(
    $instances.some(inst => inst.isRunning && !inst.isPaused)
  );

  async function loadWatchStatus() {
    if (!isWatchRuntime) return;
    try {
      const status = await api.getWatchStatus();
      watchCount = status?.file_count ?? 0;
      watchLoadedCount = status?.loaded_count ?? 0;
    } catch (error) {
      console.warn('Failed to load watch status:', error);
      watchCount = null;
      watchLoadedCount = null;
    }
  }

  onMount(() => {
    if (isWatchRuntime) {
      loadWatchStatus();
      watchInterval = setInterval(loadWatchStatus, 30000);
    }

    if (isTauri) {
      import('@tauri-apps/api/app')
        .then(mod => mod.getVersion())
        .then(version => {
          appVersion = version;
        })
        .catch(error => {
          console.error('Failed to get app version:', error);
        });
    }
  });

  onDestroy(() => {
    if (watchInterval) {
      clearInterval(watchInterval);
      watchInterval = null;
    }
  });

  function getInstanceLabel(instance) {
    if (instance.torrent) {
      return instance.torrent.name;
    }
    return `Instance ${instance.id}`;
  }

  function getIssueMessage(instance) {
    return getTrackerIssue(instance.stats)?.statusMessage || null;
  }

  async function handleAddInstance() {
    try {
      await instanceActions.addInstance();
    } catch (error) {
      console.error('Failed to add instance:', error);
    }
  }

  async function handleRemoveInstance(id) {
    try {
      await instanceActions.removeInstance(id);
    } catch (error) {
      console.error('Failed to remove instance:', error);
    }
  }

  function handleForceRemoveInstance(id, name) {
    forceDeleteTarget = {
      id,
      name: name || 'this instance',
    };
    forceDeleteConfirmVisible = true;
  }

  function cancelForceRemoveInstance() {
    if (forceDeleteBusy) return;
    forceDeleteConfirmVisible = false;
    forceDeleteTarget = null;
  }

  async function confirmForceRemoveInstance() {
    if (!forceDeleteTarget || forceDeleteBusy) return;
    forceDeleteBusy = true;

    try {
      await instanceActions.removeInstance(forceDeleteTarget.id, true); // force=true
    } catch (error) {
      console.error('Failed to force remove instance:', error);
    } finally {
      forceDeleteBusy = false;
      forceDeleteConfirmVisible = false;
      forceDeleteTarget = null;
    }
  }

  function handleSelectInstance(id) {
    try {
      instanceActions.selectInstance(id);
      viewMode.set('standard');
    } catch (error) {
      console.error('Error switching instance:', error);
    }
  }
</script>

<svelte:window bind:innerWidth={viewport} />

<!-- Mobile Overlay -->
{#if isOpen}
  <button
    class="fixed inset-0 z-40 border-0 bg-black/50 p-0 lg:hidden cursor-default"
    onclick={() => (isOpen = false)}
    aria-label="Close sidebar"
  ></button>
{/if}

<aside
  style:--sidebar-width="{width}rem"
  class={cn(
    'flex h-dvh shrink-0 flex-col overflow-hidden border-r border-border bg-card transition-transform duration-200 ease-out lg:h-screen',
    'fixed top-0 z-50 lg:sticky lg:z-[31]',
    // Mobile: slide in/out
    isOpen ? 'translate-x-0' : '-translate-x-full lg:translate-x-0',
    // Desktop: collapse/expand
    isCompact
      ? 'w-60 lg:w-12'
      : 'w-60 lg:w-[var(--sidebar-width)] lg:overflow-clip lg:border-r-0 lg:[overflow-clip-margin:1px]'
  )}
>
  <!-- Header -->
  <div class="flex h-11 shrink-0 items-center gap-1 border-b border-border px-1.5">
    <span
      class={cn(
        'flex flex-1 items-center gap-2 px-2 text-sm font-semibold text-foreground',
        isCompact && 'lg:hidden'
      )}
    >
      <img src="favicon-32x32.png" alt="" width="18" height="18" />
      Rustatio
    </span>
    <button
      class="hidden h-6 w-6 items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground lg:inline-flex cursor-pointer"
      onclick={() => (isCollapsed = !isCollapsed)}
      title={isCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
      aria-label={isCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
    >
      <span class={cn('block transition-transform duration-200', isCollapsed && 'rotate-180')}>
        <PanelLeftClose size={14} />
      </span>
    </button>
  </div>

  <!-- Navigation -->
  <nav class="shrink-0 space-y-0.5 p-1.5">
    <button
      class={cn(
        'flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-xs font-medium transition-colors cursor-pointer',
        isGridMode
          ? 'bg-selected text-foreground'
          : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground',
        isCompact && 'lg:justify-center lg:px-0'
      )}
      onclick={() => viewMode.set('grid')}
      title="Instances"
      aria-current={isGridMode ? 'page' : undefined}
    >
      <LayoutGrid size={14} class={cn('flex-shrink-0', isGridMode && 'text-primary')} />
      <span class={cn('flex-1 text-left', isCompact && 'lg:hidden')}>Instances</span>
      {#if $instances.length > 0}
        <span
          class={cn(
            'tabular-nums text-[0.6875rem] text-muted-foreground',
            isCompact && 'lg:hidden'
          )}
        >
          {$instances.length}
        </span>
      {/if}
    </button>

    <button
      class={cn(
        'flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-xs font-medium transition-colors cursor-pointer',
        isWatchMode
          ? 'bg-selected text-foreground'
          : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground',
        !isWatchRuntime && 'cursor-not-allowed opacity-50',
        isCompact && 'lg:justify-center lg:px-0'
      )}
      onclick={() => (isWatchRuntime ? viewMode.set('watch') : null)}
      title="Watch folder"
      aria-current={isWatchMode ? 'page' : undefined}
      disabled={!isWatchRuntime}
      aria-disabled={!isWatchRuntime}
    >
      <FolderSearch size={14} class={cn('flex-shrink-0', isWatchMode && 'text-primary')} />
      <span class={cn('flex-1 text-left', isCompact && 'lg:hidden')}>Watch</span>
      {#if isWatchRuntime && watchCount !== null && watchCount > 0}
        <span
          class={cn(
            'inline-flex h-4 min-w-4 items-center justify-center rounded-sm px-1 text-[0.6875rem] font-semibold leading-none',
            (watchLoadedCount ?? 0) > 0
              ? 'bg-primary text-primary-foreground'
              : 'border border-stat-ratio/40 text-stat-ratio',
            isCompact && 'lg:hidden'
          )}
          title="{watchLoadedCount ?? 0} loaded · {watchCount} watch files"
        >
          {watchLoadedCount ?? 0}
        </span>
      {/if}
    </button>

    <button
      class={cn(
        'flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-muted/60 hover:text-foreground cursor-pointer',
        isCompact && 'lg:justify-center lg:px-0'
      )}
      onclick={onOpenSettings}
      title="Settings"
    >
      <Settings size={14} class="flex-shrink-0" />
      <span class={cn('flex-1 text-left', isCompact && 'lg:hidden')}>Settings</span>
    </button>
  </nav>

  <!-- Find or add an instance -->
  <div
    class={cn(
      'flex shrink-0 items-center gap-1 px-1.5 pt-1 pb-2',
      isCompact && 'lg:justify-center'
    )}
  >
    {#if !isCompact}
      <div class="relative min-w-0 flex-1">
        <Search
          size={12}
          class="absolute left-2 top-1/2 -translate-y-1/2 text-muted-foreground"
          aria-hidden="true"
        />
        <input
          bind:this={searchEl}
          value={search}
          oninput={e => (search = e.target.value)}
          placeholder="Search instances…"
          aria-label="Search sidebar instances"
          class={cn(
            'h-7 w-full border border-input bg-background pl-6.5 text-xs text-foreground text-ellipsis placeholder:text-muted-foreground transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/35 focus-visible:outline-none',
            search ? 'pr-18' : 'pr-2'
          )}
        />
        {#if search}
          <div class="absolute inset-y-0 right-0.5 flex items-center">
            <span class="tabular-nums text-[0.6875rem] text-muted-foreground" aria-hidden="true">
              {filteredInstances.length}/{$instances.length}
            </span>
            <button
              class="inline-flex h-6 w-6 items-center justify-center rounded-sm text-muted-foreground transition-colors hover:text-foreground cursor-pointer"
              onclick={() => {
                search = '';
                // This button unmounts, so hand focus back to the field
                searchEl?.focus();
              }}
              title="Clear search"
              aria-label="Clear search"
            >
              <X size={11} />
            </button>
          </div>
        {/if}
        <span class="sr-only" role="status">
          {search.trim() ? `${filteredInstances.length} of ${$instances.length} instances` : ''}
        </span>
      </div>
    {/if}
    <button
      class="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground cursor-pointer"
      onclick={handleAddInstance}
      title="New instance"
      aria-label="New instance"
    >
      <Plus size={14} strokeWidth={2.5} />
    </button>
  </div>

  <!-- Instance list -->
  <div
    class="min-h-0 flex-1 overflow-y-auto overscroll-y-contain"
    bind:this={listEl}
    bind:clientHeight={listViewportH}
    onscroll={handleListScroll}
  >
    {#if filteredInstances.length === 0}
      <div class={cn('px-3.5 py-2 text-xs text-muted-foreground', isCompact && 'lg:hidden')}>
        {search.trim()
          ? 'No instances match your search.'
          : 'No instances yet. Import torrents in the Instances view.'}
      </div>
    {/if}

    <ul
      aria-label="Instances"
      class="px-1.5"
      style:padding-top="{view.offsetY}px"
      style:padding-bottom="{bottomSpacer}px"
    >
      {#each visibleInstances as instance, index (instance.id)}
        {const state = $derived(gridStates.get(String(instance.id)) ?? getInstanceState(instance))}
        {const meta = $derived(getStateMeta(state))}
        {const label = $derived(getInstanceLabel(instance))}
        {const ratio = $derived(
          instance.stats?.ratio > 0 ? `${instance.stats.ratio.toFixed(2)}x` : null
        )}
        <!-- Only the detail view shows this instance, so other views leave the nav entry selected -->
        {const isActive = $derived(
          $viewMode === 'standard' && sameId($activeInstanceId, instance.id)
        )}
        {const issueMessage = $derived(getIssueMessage(instance))}
        {const isWatched = $derived(instance.source === 'watch_folder')}

        <li
          class={cn(
            'group relative flex h-7 items-center rounded-md transition-colors',
            isActive ? 'bg-selected' : 'hover:bg-muted/60'
          )}
          aria-setsize={filteredInstances.length}
          aria-posinset={view.startIndex + index + 1}
        >
          <button
            class={cn(
              'flex h-full min-w-0 flex-1 items-center gap-2.5 rounded-md px-2 text-left -outline-offset-2 cursor-pointer',
              isCompact
                ? 'lg:justify-center lg:px-0'
                : [
                    '[@media(hover:none)]:pr-8',
                    !ratio && 'group-hover:pr-8 group-has-focus-visible:pr-8',
                  ]
            )}
            onclick={() => handleSelectInstance(instance.id)}
            title={[label, meta.label, ratio && `Ratio ${ratio}`, issueMessage]
              .filter(Boolean)
              .join(' · ')}
            aria-current={isActive ? 'true' : undefined}
          >
            <!-- As wide as the nav icons, so names line up with the nav labels -->
            <span class="flex w-3.5 shrink-0 items-center justify-center" aria-hidden="true">
              {#if state === 'stopped'}
                <!-- Most rows are stopped, so they stay quiet and live ones stand out -->
                <span class="h-1.5 w-1.5 rounded-full border border-muted-foreground/70"></span>
              {:else}
                <StatusIcon {meta} size={meta.spin ? 10 : 8} solid />
              {/if}
            </span>

            <span
              class={cn(
                'min-w-0 flex-1 truncate text-xs',
                isActive && 'font-medium',
                isActive || state !== 'stopped' ? 'text-foreground' : 'text-muted-foreground',
                isCompact && 'lg:sr-only'
              )}
            >
              {label}
            </span>
            <span class="sr-only">{meta.label}</span>

            {#if issueMessage}
              <span class={cn('shrink-0 text-stat-ratio', isCompact && 'lg:sr-only')}>
                <AlertTriangle size={11} aria-hidden="true" />
                <span class="sr-only">{issueMessage}</span>
              </span>
            {/if}

            {#if !isCompact && ratio}
              <!-- Hidden in place while the close button covers it, so nothing shifts -->
              <span
                class={cn(
                  'shrink-0 tabular-nums text-[0.6875rem] [@media(hover:hover)]:group-hover:opacity-0 [@media(hover:hover)]:group-has-focus-visible:opacity-0',
                  instance.stats.ratio >= 1 ? 'text-stat-upload' : 'text-stat-ratio'
                )}
              >
                {ratio}
              </span>
            {/if}
          </button>

          {#if !isCompact}
            <!-- Appears on hover or keyboard focus, over the ratio.
                 Always shown beside it on touch screens, which cannot hover. -->
            <button
              class="absolute right-1 flex h-6 w-0 items-center justify-center overflow-hidden rounded-sm text-muted-foreground transition-colors hover:text-stat-danger group-hover:w-6 group-has-focus-visible:w-6 [@media(hover:none)]:w-6 cursor-pointer"
              onclick={() =>
                isWatched
                  ? handleForceRemoveInstance(instance.id, instance.torrent?.name || instance.name)
                  : handleRemoveInstance(instance.id)}
              title={isWatched ? 'Force delete (file may be missing)' : 'Close instance'}
              aria-label="{isWatched ? 'Force delete' : 'Close'} {label}"
            >
              {#if isWatched}
                <Trash2 size={11} />
              {:else}
                <X size={12} strokeWidth={2.5} />
              {/if}
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  </div>

  <!-- Bulk actions -->
  {#if hasMultipleInstancesWithTorrents}
    <div
      class={cn(
        'flex shrink-0 items-center border-t border-border px-1.5 pt-1.5',
        isCompact && 'lg:justify-center'
      )}
      role="group"
      aria-label="All instances"
    >
      <span
        class={cn(
          'min-w-0 flex-1 truncate px-2 text-[0.6875rem] text-muted-foreground',
          isCompact && 'lg:hidden'
        )}
        aria-hidden="true"
      >
        All instances
      </span>
      <div class={cn('flex shrink-0', isCompact && 'lg:flex-col')}>
        <Button
          onclick={onStartAll}
          disabled={!hasStoppedInstancesWithTorrents}
          size="icon"
          class="h-6 w-6 hover:text-stat-upload"
          variant="ghost"
          title="Start all instances"
          aria-label="Start all instances"
        >
          {#snippet children()}
            <Play size={11} fill="currentColor" />
          {/snippet}
        </Button>

        <Button
          onclick={onPauseAll}
          disabled={!hasUnpausedRunningInstances}
          size="icon"
          class="h-6 w-6 hover:text-stat-ratio"
          variant="ghost"
          title="Pause all running instances"
          aria-label="Pause all running instances"
        >
          {#snippet children()}
            <Pause size={11} fill="currentColor" />
          {/snippet}
        </Button>

        <Button
          onclick={onResumeAll}
          disabled={!hasPausedInstances}
          size="icon"
          class="h-6 w-6 hover:text-stat-upload"
          variant="ghost"
          title="Resume all paused instances"
          aria-label="Resume all paused instances"
        >
          {#snippet children()}
            <StepForward size={12} fill="currentColor" />
          {/snippet}
        </Button>

        <Button
          onclick={onStopAll}
          disabled={!hasRunningInstances}
          size="icon"
          class="h-6 w-6 hover:text-stat-danger"
          variant="ghost"
          title="Stop all instances"
          aria-label="Stop all instances"
        >
          {#snippet children()}
            <Square size={11} fill="currentColor" />
          {/snippet}
        </Button>
      </div>
    </div>
  {/if}

  <!-- Footer -->
  <div class={cn('shrink-0 p-1.5', !hasMultipleInstancesWithTorrents && 'border-t border-border')}>
    <a
      href={repository}
      target="_blank"
      rel="noopener noreferrer"
      class={cn(
        'flex items-center gap-2 rounded-md px-2 py-1 text-muted-foreground transition-colors hover:bg-muted/60 hover:text-foreground',
        isCompact && 'lg:justify-center lg:px-0'
      )}
      title="View Rustatio on GitHub · v{appVersion}"
    >
      <Github size={13} class="flex-shrink-0" />
      <span class={cn('text-[0.6875rem]', isCompact && 'lg:hidden')}>
        v{appVersion}
      </span>
    </a>
  </div>
  {#if !isCompact}
    <div class="hidden lg:contents">
      <ResizeHandle
        id="sidebar"
        label="Instances sidebar width"
        {width}
        min={11}
        max={maximum}
        rem={rootFontPx}
        onchange={value => (preferred = value)}
      />
    </div>
  {/if}
</aside>

<ConfirmDialog
  bind:open={forceDeleteConfirmVisible}
  title="Force delete instance"
  message={`Force delete "${forceDeleteTarget?.name || 'this instance'}"? This instance was created from the watch folder but the torrent file may no longer exist.`}
  cancelLabel="Cancel"
  confirmLabel={forceDeleteBusy ? 'Deleting...' : 'Force Delete'}
  kind="danger"
  titleId="force-delete-title"
  onCancel={cancelForceRemoveInstance}
  onConfirm={confirmForceRemoveInstance}
  disableCancel={forceDeleteBusy}
  disableConfirm={forceDeleteBusy}
  closeOnBackdrop={!forceDeleteBusy}
  closeOnEscape={!forceDeleteBusy}
/>
