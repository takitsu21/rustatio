<script>
  import { tick } from 'svelte';
  import { cn, sameId } from '$lib/core/utils.js';
  import { getGridLivePeers, getGridLiveRate } from '$lib/grid/gridMetrics.js';
  import { getGridIssue } from '$lib/core/status.js';
  import { instances } from '$lib/core/instanceStore.js';
  import IssueBadge from './IssueBadge.svelte';
  import { formatBytes, formatHours, formatRate } from '$lib/core/format.js';
  import { getZoom } from '$lib/core/zoomStore.svelte.js';
  import { getWindow } from '$lib/core/virtual.js';
  import ConfirmDialog from '../common/ConfirmDialog.svelte';
  import ResizeHandle from '../common/ResizeHandle.svelte';
  import { loadWidth } from '$lib/core/width.js';
  import StatusBadge from '../common/StatusBadge.svelte';
  import { selectedIds, gridActions, gridSort } from '$lib/grid/gridStore.js';
  import TagBadge from './TagBadge.svelte';
  import {
    ArrowUp,
    ArrowDown,
    ArrowUpDown,
    Play,
    StepForward,
    Pause,
    Trash2,
    Copy,
    Pencil,
    Maximize2,
    Square,
  } from '@lucide/svelte';

  let { data = [], oncontextaction = () => {} } = $props();

  // Context menu state
  let ctxVisible = $state(false);
  let ctxX = $state(0);
  let ctxY = $state(0);
  let ctxInstance = $state(null);
  let menuEl = $state(null);
  let ctxOpener = null;

  // Shift+click range select
  let lastSelectedIndex = $state(null);

  // Delete confirmation dialog state
  let deleteConfirmVisible = $state(false);
  let deleteTarget = $state(null);
  let deleteFiles = $state(false);

  async function openContextMenu(e, instance) {
    e.preventDefault();
    e.stopPropagation();
    ctxOpener = document.activeElement;
    ctxX = e.clientX;
    ctxY = e.clientY;
    ctxInstance = instance;
    ctxVisible = true;
    await tick();
    menuEl?.focus({ preventScroll: true });
  }

  function handleMenuKeydown(e) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const items = [...menuEl.querySelectorAll('[role=menuitem]')];
    const index = items.indexOf(document.activeElement);
    const next =
      index < 0 && step < 0 ? items.length - 1 : (index + step + items.length) % items.length;
    items[next].focus();
  }

  function closeContextMenu() {
    ctxVisible = false;
    ctxInstance = null;
  }

  function restoreCtxFocus() {
    if (ctxOpener?.isConnected) ctxOpener.focus({ preventScroll: true });
  }

  function handleCtxAction(actionId) {
    const inst = ctxInstance;
    closeContextMenu();
    // Before any dialog opens, so the dialog can return focus to the row
    restoreCtxFocus();
    if (actionId === 'delete') {
      deleteTarget = inst;
      deleteFiles = false;
      deleteConfirmVisible = true;
      return;
    }
    oncontextaction(actionId, inst);
  }

  function confirmDelete() {
    const inst = deleteTarget;
    deleteConfirmVisible = false;
    deleteTarget = null;
    oncontextaction('delete', inst, deleteFiles);
  }

  function cancelDelete() {
    deleteConfirmVisible = false;
    deleteTarget = null;
  }

  function getCtxActions(inst) {
    if (!inst) return [];
    const state = inst.state?.toLowerCase();
    const items = [];

    if (state === 'stopped') {
      items.push({ id: 'start', label: 'Start', icon: Play, color: 'text-stat-upload' });
    }
    if (state === 'running' || state === 'idle') {
      items.push({ id: 'pause', label: 'Pause', icon: Pause, color: 'text-stat-ratio' });
    }
    if (state === 'paused') {
      items.push({ id: 'resume', label: 'Resume', icon: StepForward, color: 'text-stat-upload' });
    }
    if (state === 'running' || state === 'idle' || state === 'paused' || state === 'starting') {
      items.push({ id: 'stop', label: 'Stop', icon: Square, color: 'text-stat-danger' });
    }

    items.push(null); // separator
    items.push({
      id: 'edit',
      label: 'Open detail',
      icon: Pencil,
      color: 'text-foreground',
    });
    items.push({
      id: 'copy_hash',
      label: 'Copy info hash',
      icon: Copy,
      color: 'text-muted-foreground',
    });
    items.push(null); // separator
    items.push({ id: 'delete', label: 'Delete', icon: Trash2, color: 'text-stat-danger' });

    return items;
  }

  let ctxActions = $derived(getCtxActions(ctxInstance));

  // Adjust position to stay within viewport
  let ctxStyle = $derived.by(() => {
    if (!ctxVisible) return '';
    const menuWidth = 180;
    const menuHeight = ctxActions.length * 36 + 40;
    const adjX = ctxX + menuWidth > window.innerWidth ? ctxX - menuWidth : ctxX;
    const adjY = ctxY + menuHeight > window.innerHeight ? ctxY - menuHeight : ctxY;
    return `left: ${adjX}px; top: ${adjY}px;`;
  });

  // Close on click outside / escape
  function handleWindowMousedown(e) {
    if (ctxVisible && menuEl && !menuEl.contains(e.target)) {
      closeContextMenu();
    }
  }

  function handleWindowKeydown(e) {
    if (ctxVisible && e.key === 'Escape') {
      closeContextMenu();
      restoreCtxFocus();
    }
  }

  const ROW_HEIGHT_REM = 2;
  const BUFFER_ROWS = 10;

  // Rows and columns are defined in rem so the interface zoom scales them with the text.
  // Virtualization math needs the rendered pixel height, re-measured when zoom changes.
  let rootFontPx = $derived.by(() => {
    getZoom();
    if (typeof document === 'undefined') return 16;
    const value = parseFloat(getComputedStyle(document.documentElement).fontSize);
    return Number.isFinite(value) ? value : 16;
  });
  let rowHeight = $derived(ROW_HEIGHT_REM * rootFontPx);

  let scrollContainer = $state(null);
  let scrollTop = $state(0);
  let containerHeight = $state(0);
  let containerWidth = $state(0);

  function onScroll(e) {
    scrollTop = e.target.scrollTop;
    if (e.target.scrollLeft === 0) deferPin = false;
  }

  let view = $derived(
    getWindow({
      total: data.length,
      scrollTop,
      viewportHeight: containerHeight,
      rowHeight,
      buffer: BUFFER_ROWS,
    })
  );
  let visibleData = $derived(data.slice(view.startIndex, view.endIndex));
  let offsetY = $derived(view.offsetY);
  let totalHeight = $derived(view.totalHeight);

  let details = $derived(new Map($instances.map(item => [String(item.id), item])));

  function getPrimaryAction(state) {
    switch (state?.toLowerCase()) {
      case 'stopped':
        return { id: 'start', icon: Play, title: 'Start', color: 'text-stat-upload' };
      case 'running':
      case 'idle':
        return { id: 'pause', icon: Pause, title: 'Pause', color: 'text-stat-ratio' };
      case 'paused':
        return { id: 'resume', icon: StepForward, title: 'Resume', color: 'text-stat-upload' };
      case 'starting':
        return { id: 'stop', icon: Square, title: 'Stop', color: 'text-stat-danger' };
      default:
        return null;
    }
  }

  const columns = [
    { id: 'select', header: '', width: 1.5, sortable: false },
    { id: 'name', header: 'Name', width: 10.25, min: 7, sortable: true },
    { id: 'state', header: 'State', width: 5.7, sortable: true },
    { id: 'progress', header: 'Progress', width: 5.2, sortable: true },
    { id: 'totalSize', header: 'Size', width: 4.75, sortable: true, numeric: true },
    { id: 'uploaded', header: 'Uploaded', width: 4.9, sortable: true, numeric: true },
    { id: 'downloaded', header: 'Downloaded', width: 5.6, sortable: true, numeric: true },
    { id: 'ratio', header: 'Ratio', width: 3.5, sortable: true, numeric: true },
    {
      id: 'seedTimeSecs',
      header: 'Seed time',
      title: 'Total time seeded with the full torrent, across all sessions',
      width: 4.9,
      sortable: true,
      numeric: true,
    },
    { id: 'currentUploadRate', header: 'Up rate', width: 5.2, sortable: true, numeric: true },
    { id: 'currentDownloadRate', header: 'Down rate', width: 5.2, sortable: true, numeric: true },
    {
      id: 'seeders',
      header: 'Peers',
      title: 'Seeders / leechers',
      width: 4.25,
      sortable: true,
      numeric: true,
    },
    { id: 'tags', header: 'Tags', width: 3.8, sortable: false },
    { id: 'actions', header: '', width: 3, sortable: false },
  ];

  const fields = columns.filter(col => col.header);
  const base = fields.reduce((sum, col) => sum + col.width, 0);
  const fixed = columns[0].width + columns.at(-1).width;
  const max = 64;
  let preferences = $state(Object.fromEntries(fields.map(col => [col.id, loadWidth(col.id)])));
  // Scale defaults independently of overrides so dragging never shifts earlier dividers.
  let scale = $derived(Math.max(1, (containerWidth / rootFontPx - fixed) / base));
  let widths = $derived(
    columns.map(col => {
      if (!col.header) return col.width;
      const value = preferences[col.id] ?? col.width * scale;
      return Math.min(max, Math.max(col.min ?? col.width, value));
    })
  );
  let totalWidth = $derived(widths.reduce((sum, width) => sum + width, 0));
  let fits = $derived((widths[1] + 8) * rootFontPx < containerWidth);
  let dragPin = $state(null);
  let deferPin = $state(false);
  let dragWidth = $state(0);
  let pinName = $derived(dragPin ?? (fits && !deferPin));
  let pinnedWidth = $derived(widths[0] + (pinName ? widths[1] : 0));

  function resizeColumn(id, value) {
    const pinned = pinName;
    preferences[id] = value;
    if (id === 'name' && pinned && !pinName) scrollContainer.scrollLeft = 0;
    // Re-pinning while scrolled would move the divider by the entire scroll offset.
    if (id === 'name' && !pinned && fits && scrollContainer.scrollLeft > 0) deferPin = true;
  }

  function startResize(id) {
    // Keep the browser from reducing scrollLeft as the table shrinks.
    dragWidth = scrollContainer.scrollLeft + containerWidth;
    if (id === 'name') dragPin = pinName;
  }

  function finishResize() {
    // Align the scrolling column with its sticky position before unpinning.
    if (dragPin && !fits) scrollContainer.scrollLeft = 0;
    dragPin = null;
    dragWidth = 0;
  }

  function reveal(event) {
    if (event.target.matches(':focus-visible')) {
      event.target.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
  }

  function setItemSelected(id, shouldSelect) {
    selectedIds.update(s => {
      const next = new Set(s);
      if (shouldSelect) {
        next.add(id);
      } else {
        next.delete(id);
      }
      return next;
    });
  }

  function setRangeSelected(fromIdx, toIdx, shouldSelect) {
    if (fromIdx == null || toIdx == null) return;

    const start = Math.max(0, Math.min(fromIdx, toIdx));
    const end = Math.min(data.length - 1, Math.max(fromIdx, toIdx));

    selectedIds.update(s => {
      const next = new Set(s);
      for (let i = start; i <= end; i++) {
        const id = data[i]?.id;
        if (id == null) continue;
        if (shouldSelect) {
          next.add(id);
        } else {
          next.delete(id);
        }
      }
      return next;
    });
  }

  function handleRowClick(e, instance) {
    const currentIndex = data.findIndex(d => sameId(d.id, instance.id));
    if (currentIndex < 0) return;

    const shouldSelect = !$selectedIds.has(instance.id);
    if (e.shiftKey && lastSelectedIndex !== null && lastSelectedIndex !== currentIndex) {
      setRangeSelected(lastSelectedIndex, currentIndex, shouldSelect);
    } else {
      setItemSelected(instance.id, shouldSelect);
    }
    lastSelectedIndex = currentIndex;
  }

  function handleCheckboxChange(e, instance) {
    const currentIndex = data.findIndex(d => sameId(d.id, instance.id));
    if (currentIndex < 0) return;

    const shouldSelect = Boolean(e.currentTarget.checked);
    if (e.shiftKey && lastSelectedIndex !== null && lastSelectedIndex !== currentIndex) {
      setRangeSelected(lastSelectedIndex, currentIndex, shouldSelect);
    } else {
      setItemSelected(instance.id, shouldSelect);
    }

    lastSelectedIndex = currentIndex;
  }

  function handleSelectAll() {
    const allIds = data.map(d => d.id);
    const currentSelected = $selectedIds;
    const everySelected = allIds.length > 0 && allIds.every(id => currentSelected.has(id));

    if (everySelected) {
      gridActions.deselectAll();
    } else {
      gridActions.selectAll();
    }
  }

  function handleSort(col) {
    if (!col.sortable) return;
    gridActions.toggleSort(col.id);
  }

  let allSelected = $derived(data.length > 0 && data.every(d => $selectedIds.has(d.id)));
  let someSelected = $derived(data.some(d => $selectedIds.has(d.id)) && !allSelected);

  $effect(() => {
    if (lastSelectedIndex === null) return;
    if (lastSelectedIndex >= data.length) {
      lastSelectedIndex = null;
    }
  });
</script>

<svelte:window onmousedown={handleWindowMousedown} onkeydown={handleWindowKeydown} />

<div
  bind:this={scrollContainer}
  bind:clientHeight={containerHeight}
  bind:clientWidth={containerWidth}
  style:scroll-padding-inline-start="{pinnedWidth}rem"
  class="min-h-0 min-w-0 flex-1 overflow-auto"
  onscroll={onScroll}
>
  <table
    class="min-w-full table-fixed border-separate border-spacing-0 text-xs"
    style:min-width={dragWidth ? `${dragWidth}px` : undefined}
    style:width="{totalWidth}rem"
  >
    <thead class="sticky top-0 z-20">
      <tr>
        {#each columns as col, index (col.id)}
          <th
            onfocusin={col.id === 'select' || (col.id === 'name' && pinName) ? undefined : reveal}
            ongotpointercapture={() => startResize(col.id)}
            onlostpointercapture={finishResize}
            class={cn(
              'whitespace-nowrap border-b border-border bg-card px-1.5 py-1.5 text-left text-[0.6875rem] font-medium text-muted-foreground',
              col.id === 'select'
                ? 'sticky left-0 z-30'
                : col.id === 'name' && pinName
                  ? 'sticky left-[1.5rem] z-30'
                  : 'relative'
            )}
            style:width={col.id === 'actions' ? 'auto' : `${widths[index]}rem`}
            aria-sort={col.sortable && $gridSort.column === col.id
              ? $gridSort.direction === 'asc'
                ? 'ascending'
                : 'descending'
              : undefined}
          >
            {#if col.id === 'select'}
              <input
                type="checkbox"
                aria-label="Select all instances"
                checked={allSelected}
                indeterminate={someSelected}
                onchange={handleSelectAll}
                class="h-3.5 w-3.5 cursor-pointer"
              />
            {:else if col.header}
              {#if col.sortable}
                <button
                  type="button"
                  class={cn(
                    'group/sort flex w-full cursor-pointer select-none items-center gap-1 transition-colors hover:text-foreground',
                    col.numeric && 'flex-row-reverse justify-start',
                    $gridSort.column === col.id && 'text-foreground'
                  )}
                  title={col.title}
                  onclick={() => handleSort(col)}
                >
                  <span>{col.header}</span>
                  {#if $gridSort.column === col.id && $gridSort.direction === 'asc'}
                    <ArrowUp size={11} />
                  {:else if $gridSort.column === col.id && $gridSort.direction === 'desc'}
                    <ArrowDown size={11} />
                  {:else}
                    <ArrowUpDown
                      size={11}
                      class="opacity-0 transition-opacity group-hover/sort:opacity-60 group-focus-visible/sort:opacity-60"
                    />
                  {/if}
                </button>
              {:else}
                {col.header}
              {/if}
              <ResizeHandle
                id={col.id}
                label="{col.header} column width"
                width={widths[index]}
                min={col.min ?? col.width}
                {max}
                rem={rootFontPx}
                onchange={value => resizeColumn(col.id, value)}
              />
            {/if}
          </th>
        {/each}
      </tr>
    </thead>
    <tbody>
      {#if data.length === 0}
        <tr>
          <td colspan={columns.length} class="px-2 py-12 text-center text-muted-foreground">
            No instances found. Import torrents to get started.
          </td>
        </tr>
      {:else}
        <!-- Spacer row for virtual scroll offset -->
        <tr style="height: {offsetY}px" aria-hidden="true">
          <td colspan={columns.length}></td>
        </tr>

        {#each visibleData as instance (instance.id)}
          {const isSelected = $derived($selectedIds.has(instance.id))}
          {const completionPct = $derived(instance.torrentCompletion ?? 100)}
          {const issue = $derived(getGridIssue(instance, details.get(String(instance.id))))}
          {const liveRateUp = $derived(getGridLiveRate(instance.state, instance.currentUploadRate))}
          {const liveRateDown = $derived(
            getGridLiveRate(instance.state, instance.currentDownloadRate)
          )}
          {const livePeers = $derived(
            getGridLivePeers(instance.state, instance.seeders, instance.leechers)
          )}
          {const primary = $derived(getPrimaryAction(instance.state))}
          <tr
            class={cn(
              'group cursor-pointer select-none transition-colors',
              isSelected ? 'bg-selected' : 'bg-card hover:bg-muted'
            )}
            style="height: {ROW_HEIGHT_REM}rem"
            onclick={e => handleRowClick(e, instance)}
            ondblclick={e => {
              // Fast clicks on the checkbox or action buttons are not a request to open
              if (!e.target.closest('input, button')) oncontextaction('edit', instance);
            }}
            oncontextmenu={e => openContextMenu(e, instance)}
          >
            <!-- Select -->
            <td
              class="sticky left-0 z-10 border-b border-border/60 bg-inherit whitespace-nowrap px-1.5 py-1"
            >
              <input
                type="checkbox"
                checked={isSelected}
                onclick={e => e.stopPropagation()}
                onchange={e => handleCheckboxChange(e, instance)}
                aria-label="Select {instance.name}"
                class="h-3.5 w-3.5 cursor-pointer"
              />
            </td>

            <!-- Name -->
            <td
              class={[
                'left-[1.5rem] z-10 overflow-hidden whitespace-nowrap border-b border-border/60 bg-inherit px-1.5 py-1',
                { sticky: pinName },
              ]}
            >
              <span class="flex items-center gap-1.5">
                <span
                  class="min-w-0 flex-1 truncate font-medium text-foreground"
                  title={instance.name}
                >
                  {instance.name}
                </span>
                {#if issue}
                  <IssueBadge {issue} />
                {/if}
              </span>
            </td>

            <!-- State -->
            <td class="whitespace-nowrap border-b border-border/60 px-1.5 py-1">
              <StatusBadge state={instance.state} size="xs" />
            </td>

            <!-- Progress -->
            <td class="whitespace-nowrap border-b border-border/60 px-1.5 py-1">
              <div class="flex items-center gap-1.5" title="{completionPct.toFixed(1)}%">
                <div
                  class="h-1 min-w-8 max-w-28 flex-1 overflow-hidden rounded-full bg-muted-foreground/20"
                >
                  <div
                    class={cn(
                      'h-full rounded-full',
                      completionPct >= 100 ? 'bg-stat-upload' : 'bg-stat-download'
                    )}
                    style="width: {Math.min(completionPct, 100)}%"
                  ></div>
                </div>
                <span
                  class="w-8 shrink-0 text-right tabular-nums text-[0.6875rem] text-muted-foreground"
                >
                  {completionPct.toFixed(0)}%
                </span>
              </div>
            </td>

            <!-- Size -->
            <td
              class="whitespace-nowrap border-b border-border/60 px-1.5 py-1 text-right tabular-nums text-muted-foreground"
            >
              {formatBytes(instance.totalSize)}
            </td>

            <!-- Uploaded -->
            <td
              class={cn(
                'whitespace-nowrap border-b border-border/60 px-1.5 py-1 text-right tabular-nums',
                'text-stat-upload',
                instance.uploaded > 0 && 'font-semibold'
              )}
            >
              {formatBytes(instance.uploaded)}
            </td>

            <!-- Downloaded -->
            <td
              class={cn(
                'whitespace-nowrap border-b border-border/60 px-1.5 py-1 text-right tabular-nums',
                'text-stat-download',
                instance.downloaded > 0 && 'font-semibold'
              )}
            >
              {formatBytes(instance.downloaded)}
            </td>

            <!-- Ratio -->
            <td class="whitespace-nowrap border-b border-border/60 px-1.5 py-1 text-right">
              <span
                class={cn(
                  'tabular-nums',
                  instance.ratio > 0 && 'font-semibold',
                  instance.ratio >= 1 ? 'text-stat-upload' : 'text-stat-ratio'
                )}
              >
                {instance.ratio?.toFixed(2) || '0.00'}
              </span>
            </td>

            <!-- Seed time -->
            <td
              class="whitespace-nowrap border-b border-border/60 px-1.5 py-1 text-right tabular-nums text-muted-foreground"
            >
              {formatHours(instance.seedTimeSecs)}
            </td>

            <!-- UL Rate -->
            <td
              class={cn(
                'overflow-hidden whitespace-nowrap border-b border-border/60 px-1.5 py-1 text-right tabular-nums',
                'text-stat-upload',
                liveRateUp > 0 && 'font-semibold'
              )}
            >
              {formatRate(liveRateUp)}
            </td>

            <!-- DL Rate -->
            <td
              class={cn(
                'overflow-hidden whitespace-nowrap border-b border-border/60 px-1.5 py-1 text-right tabular-nums',
                'text-stat-download',
                liveRateDown > 0 && 'font-semibold'
              )}
            >
              {formatRate(liveRateDown)}
            </td>

            <!-- Seeders / Leechers -->
            <td
              class="whitespace-nowrap border-b border-border/60 px-1.5 py-1 text-right tabular-nums text-muted-foreground"
            >
              {#if livePeers.seeders === null && livePeers.leechers === null}
                –
              {:else}
                <span class="text-foreground">{livePeers.seeders ?? '–'}</span>
                / {livePeers.leechers ?? '–'}
              {/if}
            </td>

            <!-- Tags -->
            <td class="whitespace-nowrap border-b border-border/60 px-1.5 py-1">
              <div class="flex items-center gap-0.5 overflow-hidden">
                {#each (instance.tags || []).slice(0, 2) as tag (tag)}
                  <TagBadge {tag} compact />
                {/each}
                {#if (instance.tags || []).length > 2}
                  <span class="text-[0.6875rem] text-muted-foreground">
                    +{instance.tags.length - 2}
                  </span>
                {/if}
              </div>
            </td>

            <!-- Actions -->
            <td class="whitespace-nowrap border-b border-border/60 px-1 py-0">
              <div class="flex items-center gap-0.5">
                {#if primary}
                  <button
                    class={cn(
                      'inline-flex h-6 w-6 items-center justify-center transition-colors hover:bg-foreground/10 rounded-sm cursor-pointer',
                      primary.color
                    )}
                    title={primary.title}
                    aria-label={primary.title}
                    onclick={e => {
                      e.stopPropagation();
                      oncontextaction(primary.id, instance);
                    }}
                  >
                    <primary.icon size={11} fill="currentColor" />
                  </button>
                {/if}
                <button
                  class="inline-flex h-6 w-6 items-center justify-center text-muted-foreground opacity-0 transition hover:bg-foreground/10 rounded-sm hover:text-foreground group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100 cursor-pointer"
                  title="Open detail"
                  aria-label="Open detail"
                  onclick={e => {
                    e.stopPropagation();
                    oncontextaction('edit', instance);
                  }}
                >
                  <Maximize2 size={11} />
                </button>
              </div>
            </td>
          </tr>
        {/each}

        <!-- Bottom spacer for remaining rows -->
        <tr
          style="height: {totalHeight - offsetY - visibleData.length * rowHeight}px"
          aria-hidden="true"
        >
          <td colspan={columns.length}></td>
        </tr>
      {/if}
    </tbody>
  </table>
</div>

<!-- Context menu -->
{#if ctxVisible && ctxInstance}
  <div
    bind:this={menuEl}
    class="fixed z-50 min-w-[11.25rem] rounded-lg border border-border bg-popover shadow-lg animate-pop py-1 outline-none"
    style={ctxStyle}
    role="menu"
    tabindex="-1"
    aria-label="Actions for {ctxInstance.name}"
    onmousedown={e => e.stopPropagation()}
    onkeydown={handleMenuKeydown}
  >
    <div class="mb-1 border-b border-border px-2.5 py-1">
      <span
        class="block max-w-[10rem] truncate text-[0.6875rem] text-muted-foreground"
        title={ctxInstance.name}
      >
        {ctxInstance.name}
      </span>
    </div>

    {#each ctxActions as action, i (i)}
      {#if action === null}
        <div class="mx-2 my-1 h-px bg-border"></div>
      {:else}
        {const Icon = $derived(action.icon)}
        <button
          class={cn(
            'flex w-full items-center gap-2.5 px-2.5 py-1.5 text-xs text-foreground transition-colors',
            'hover:bg-muted focus:bg-muted focus:outline-none cursor-pointer'
          )}
          role="menuitem"
          onclick={() => handleCtxAction(action.id)}
        >
          <Icon size={13} class={action.color} />
          <span class={action.id === 'delete' ? 'text-stat-danger' : ''}>{action.label}</span>
        </button>
      {/if}
    {/each}
  </div>
{/if}

<ConfirmDialog
  bind:open={deleteConfirmVisible}
  title="Delete instance"
  message={`${deleteTarget?.name || ''}\n\nThis action cannot be undone.`}
  confirmLabel="Delete"
  kind="danger"
  titleId="delete-confirm-title"
  showRememberChoice={deleteTarget?.source === 'watch_folder'}
  choiceLabel="Also delete the .torrent file from the watch folder"
  bind:rememberChoiceChecked={deleteFiles}
  onCancel={cancelDelete}
  onConfirm={confirmDelete}
/>
