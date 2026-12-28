<script>
  import Card from '$lib/components/ui/card.svelte';
  import Button from '$lib/components/ui/button.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Switch from '$lib/components/ui/switch.svelte';
  import { cn } from '$lib/core/utils.js';
  import { copyText } from '$lib/clipboard.js';
  import { instances } from '$lib/core/instanceStore.js';
  import {
    describeLog,
    formatLogLine,
    groupActivity,
    isProblem,
    matchesLog,
    redactSecrets,
    splitSource,
    torrentOf,
  } from '$lib/logs.js';
  import {
    AlertCircle,
    AlertTriangle,
    ArrowUp,
    Check,
    ChevronRight,
    Copy,
    History,
    Info,
    Pause,
    Play,
    Send,
    Square,
    Target,
    Trash2,
  } from '@lucide/svelte';

  let { logs = $bindable([]), showLogs = $bindable(false), instance = null, onUpdate } = $props();

  // Drawing more rows than this slows the page down and nobody scrolls that far.
  const MAX_ROWS = 300;

  const GREEN = { class: 'text-stat-upload', row: 'border-l-stat-upload/50' };
  const BLUE = { class: 'text-stat-download', row: 'border-l-stat-download/50' };
  const AMBER = { class: 'text-stat-ratio', row: 'border-l-stat-ratio bg-stat-ratio/5' };
  const RED = { class: 'text-stat-leecher', row: 'border-l-stat-leecher bg-stat-leecher/5' };
  const GRAY = { class: 'text-muted-foreground', row: 'border-l-border' };

  const KINDS = {
    start: { icon: Play, ...GREEN },
    stop: { icon: Square, ...GRAY },
    pause: { icon: Pause, ...GRAY },
    report: { icon: Send, ...BLUE },
    goal: { icon: Target, ...GREEN },
    info: { icon: Info, ...BLUE },
    warn: { icon: AlertTriangle, ...AMBER, label: 'Warning:' },
    error: { icon: AlertCircle, ...RED, label: 'Problem:' },
  };

  const LEVELS = { error: RED, warn: AMBER, info: BLUE, debug: GRAY, trace: GRAY };

  let toggleButton = $state();
  let allTorrents = $state(false);
  let onlyProblems = $state(false);
  let technical = $state(false);
  let query = $state('');
  let copyState = $state('');
  let copyTimer;
  let list = $state();
  // The lines as they were when the user scrolled down, so new ones don't move what they read.
  let held = $state.raw(null);

  // Compared as a string, so the stats that refresh every second don't redraw every line.
  let namePairs = $derived(
    JSON.stringify($instances.filter(i => i.torrent?.name).map(i => [`${i.id}`, i.torrent.name]))
  );
  let names = $derived(new Map(JSON.parse(namePairs)));
  let currentId = $derived(instance ? `${instance.id}` : '');
  let currentName = $derived(instance?.torrent?.name ?? '');

  // Lines never change, so each one is only read once.
  const parsed = new WeakMap();
  function parse(log) {
    let entry = parsed.get(log);
    if (!entry) {
      const { source, text } = splitSource(log.message);
      const { level, timestamp, instance = '' } = log;
      const line = { level, timestamp, instance, source, text };
      const event = describeLog(line);
      entry = { line, event: event && { ...line, detail: '', ...event } };
      parsed.set(log, entry);
    }
    return entry;
  }

  // The first name found is kept, since an instance can be given another torrent later.
  function named(entry) {
    entry.torrent ||= torrentOf(entry, names);
    return { ...entry, source: entry.torrent || entry.source };
  }

  // Lines without a torrent are about the whole app, so they concern every torrent.
  function inScope(entry) {
    if (allTorrents) return true;
    if (entry.instance) {
      const sameTorrent = !entry.torrent || !currentName || entry.torrent === currentName;
      return entry.instance === currentId && sameTorrent;
    }
    // Older servers only send the name
    return !entry.source || entry.source === currentName;
  }

  function eventsIn(lines) {
    return lines
      .map(log => parse(log).event)
      .filter(Boolean)
      .map(named)
      .filter(inScope);
  }

  let events = $derived(eventsIn(logs));
  let latest = $derived(events.at(-1));
  let problemCount = $derived(groupActivity(events.filter(isProblem)).length);

  function isShown(entry) {
    const problem = technical ? ['error', 'warn'].includes(entry.level) : isProblem(entry);
    return (!onlyProblems || problem) && matchesLog(entry, query);
  }

  function shownIn(lines) {
    if (!technical) return eventsIn(lines).filter(isShown);
    return lines
      .map(log => named(parse(log).line))
      .filter(entry => inScope(entry) && isShown(entry));
  }

  let matching = $derived.by(() => {
    if (!showLogs) return [];
    const shown = shownIn(held ?? logs);
    return technical ? shown.reverse() : groupActivity(shown);
  });
  let newCount = $derived(held ? shownIn(logs.slice(logs.lastIndexOf(held.at(-1)) + 1)).length : 0);
  let rows = $derived(matching.slice(0, MAX_ROWS));
  let filtered = $derived(Boolean(onlyProblems || query.trim()));

  $effect(() => {
    if (!list) held = null;
  });

  function holdWhileScrolled() {
    held = list.scrollTop > 0 ? (held ?? logs) : null;
  }

  // The button disappears once used, so focus moves to the list.
  function showLatest() {
    held = null;
    list.scrollTop = 0;
    list.focus({ preventScroll: true });
  }

  function setOpen(open) {
    showLogs = open;
    // The problems button stays visible when closed, so a filter must not stay on unseen.
    if (!open) clearFilters();
    onUpdate?.({ showLogs: open });
  }

  function clearFilters() {
    onlyProblems = false;
    query = '';
  }

  function toggleProblems() {
    if (!showLogs) setOpen(true);
    onlyProblems = !onlyProblems;
  }

  // These buttons disappear once used, so focus moves to something that stays.
  function clearLogs() {
    logs = [];
    held = null;
    clearFilters();
    toggleButton?.focus();
  }

  function copyLine(entry) {
    if (technical) return formatLogLine(entry);
    const { timestamp, source, text, detail, count } = entry;
    const parts = [new Date(timestamp).toLocaleString(), source, text, detail];
    return parts.filter(Boolean).join(' - ') + (count > 1 ? ` (${count} times)` : '');
  }

  async function copyLogs() {
    try {
      await copyText(redactSecrets(matching.toReversed().map(copyLine).join('\n')));
      copyState = 'copied';
    } catch {
      copyState = 'failed';
    }
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => (copyState = ''), 2000);
  }

  function formatTime(timestamp) {
    const date = new Date(timestamp);
    const time = date.toLocaleTimeString('en-US', {
      hourCycle: 'h23',
      hour: '2-digit',
      minute: '2-digit',
      second: technical ? '2-digit' : undefined,
    });
    if (date.toDateString() === new Date().toDateString()) return time;
    return `${date.toLocaleDateString('en-US', { month: 'short', day: 'numeric' })}, ${time}`;
  }
</script>

{#snippet scopeButton(label, value)}
  <button
    type="button"
    aria-pressed={allTorrents === value}
    class={cn(
      'h-6.5 cursor-pointer px-2.5 text-[0.6875rem] transition-colors',
      allTorrents === value
        ? 'bg-muted font-medium text-foreground'
        : 'text-muted-foreground hover:text-foreground'
    )}
    onclick={() => (allTorrents = value)}
  >
    {label}
  </button>
{/snippet}

{#snippet when(timestamp)}
  <time
    class="shrink-0 text-[0.6875rem] text-muted-foreground tabular-nums"
    datetime={new Date(timestamp).toISOString()}
    title={new Date(timestamp).toLocaleString()}
  >
    {formatTime(timestamp)}
  </time>
{/snippet}

<Card>
  <div class="flex min-h-9 items-center gap-2 px-2.5 py-1">
    <button
      bind:this={toggleButton}
      type="button"
      class="flex h-7 min-w-0 flex-1 cursor-pointer items-center gap-2 text-left text-xs"
      aria-expanded={showLogs}
      aria-controls="logs-panel"
      onclick={() => setOpen(!showLogs)}
    >
      <ChevronRight
        size={13}
        class={cn('shrink-0 text-muted-foreground transition-transform', showLogs && 'rotate-90')}
      />
      <History size={13} class="shrink-0 text-muted-foreground" />
      <span class="shrink-0 font-semibold">Activity</span>
      {#if !showLogs && latest}
        <span class="truncate text-muted-foreground">
          {latest.text}, {formatTime(latest.timestamp)}
        </span>
      {/if}
    </button>

    {#if problemCount > 0 || onlyProblems}
      <button
        type="button"
        class={cn(
          'flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-md border border-transparent px-1.5 text-[0.6875rem] text-stat-ratio tabular-nums transition-colors hover:bg-muted',
          onlyProblems && 'border-current bg-muted'
        )}
        aria-pressed={onlyProblems}
        title="Show only problems"
        onclick={toggleProblems}
      >
        <AlertTriangle size={11} />
        {problemCount}
        {problemCount === 1 ? 'problem' : 'problems'}
      </button>
    {/if}
    <span class="sr-only" role="status">
      {copyState === 'copied' ? 'Activity copied' : copyState === 'failed' ? 'Copy failed' : ''}
    </span>
  </div>

  <div id="logs-panel" hidden={!showLogs} class="border-t border-border">
    {#if showLogs}
      <div class="flex flex-wrap items-center gap-2 border-b border-border px-2.5 py-1.5">
        <div
          role="group"
          aria-label="Torrents shown"
          class="flex divide-x divide-border overflow-hidden border border-input bg-background"
        >
          {@render scopeButton('This torrent', false)}
          {@render scopeButton('All torrents', true)}
        </div>
        <Input
          type="search"
          bind:value={query}
          placeholder="Search activity"
          aria-label="Search activity"
          class="h-7 min-w-32 flex-1 sm:max-w-64"
        />
        <div class="flex flex-wrap items-center gap-1 sm:ml-auto">
          <label
            class="mr-1 flex cursor-pointer items-center gap-2 text-[0.6875rem] whitespace-nowrap"
          >
            <Switch id="logs-technical" bind:checked={technical} />
            Technical details
          </label>
          <Button
            variant="ghost"
            size="sm"
            title={filtered ? 'Copy the lines shown' : 'Copy all lines'}
            disabled={matching.length === 0}
            onclick={copyLogs}
          >
            {#if copyState === 'copied'}
              <Check size={12} /> Copied
            {:else}
              <Copy size={12} /> {copyState === 'failed' ? 'Copy failed' : 'Copy'}
            {/if}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            title="Clear the activity of all torrents"
            disabled={logs.length === 0}
            onclick={clearLogs}
          >
            <Trash2 size={12} /> Clear all
          </Button>
        </div>
      </div>

      {#if rows.length === 0}
        <p class="flex flex-wrap items-center gap-x-2 px-3 py-4 text-xs text-muted-foreground">
          {#if filtered}
            Nothing matches.
            <Button
              variant="link"
              size="sm"
              class="px-0"
              onclick={() => {
                clearFilters();
                toggleButton?.focus();
              }}
            >
              Show everything
            </Button>
          {:else if allTorrents}
            Nothing to show yet.
          {:else}
            Nothing to show yet. What happens on this torrent will appear here.
          {/if}
        </p>
      {:else}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex (keyboard users need to scroll it) -->
        <div
          bind:this={list}
          onscroll={holdWhileScrolled}
          tabindex="0"
          role="region"
          aria-label="Activity, newest first"
          class="relative max-h-80 overflow-y-auto"
        >
          {#if held}
            <div class="sticky top-2 z-10 flex h-0 justify-center">
              <Button size="sm" class="shadow-md" onclick={showLatest}>
                <ArrowUp size={12} />
                {newCount > 0 ? `Paused, ${newCount} new` : 'Paused, back to latest'}
              </Button>
            </div>
          {/if}
          <ul class={technical ? 'py-1 font-mono text-[0.6875rem]' : 'divide-y divide-border'}>
            {#each rows as row, i (i)}
              {#if technical}
                {const color = $derived(LEVELS[row.level] ?? GRAY)}
                <li
                  class={cn(
                    'flex gap-2.5 border-l-2 px-3 py-0.5 leading-[1.125rem]',
                    color.class,
                    color.row
                  )}
                >
                  {@render when(row.timestamp)}
                  <span class="w-9 shrink-0 font-bold">{row.level}</span>
                  <span class="min-w-0 wrap-anywhere">
                    {#if row.source}
                      <span class="text-muted-foreground">{row.source}</span>
                    {/if}
                    {row.text}
                  </span>
                </li>
              {:else}
                {const kind = $derived(KINDS[row.kind])}
                <li class={cn('flex items-start gap-2.5 border-l-2 px-3 py-2 text-xs', kind.row)}>
                  <kind.icon size={14} class={cn('mt-px shrink-0', kind.class)} />
                  <div class="min-w-0 flex-1 wrap-anywhere">
                    <p>
                      {#if kind.label}<span class="sr-only">{kind.label}</span>{/if}
                      <span class={cn('font-medium', kind.class)}>{row.text}</span>
                      {#if row.count > 1}
                        <span class="text-[0.6875rem] whitespace-nowrap text-muted-foreground">
                          {row.count} times
                        </span>
                      {/if}
                    </p>
                    {#if row.detail}
                      <p class="text-[0.6875rem] text-muted-foreground">{row.detail}</p>
                    {/if}
                    {#if allTorrents && row.source}
                      <p class="truncate text-[0.6875rem] text-muted-foreground" title={row.source}>
                        {row.source}
                      </p>
                    {/if}
                  </div>
                  {@render when(row.timestamp)}
                </li>
              {/if}
            {/each}
          </ul>
          {#if matching.length > rows.length}
            <p class="border-t border-border px-3 py-2 text-[0.6875rem] text-muted-foreground">
              Showing the latest {rows.length} of {matching.length}. Copy includes all of them.
            </p>
          {/if}
        </div>
      {/if}
    {/if}
  </div>
</Card>
