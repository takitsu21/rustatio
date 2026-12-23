<script>
  import { ChevronDown, Menu, Monitor, Server, Settings } from '@lucide/svelte';
  import Github from '../common/Github.svelte';
  import ThemeDropdown from '../common/ThemeDropdown.svelte';
  import DownloadButton from '../common/DownloadButton.svelte';
  import McpClientsIndicator from '../common/McpClientsIndicator.svelte';
  import UpdateChecker from '../common/UpdateChecker.svelte';
  import { getRemoteServer, getRunMode, remoteConnected } from '$lib/api.js';
  import { viewMode } from '$lib/grid/gridStore.js';

  let {
    onToggleSidebar = () => {},
    onOpenSettings = () => {},
    onOpenServers = () => {},
  } = $props();

  const repository = 'https://github.com/takitsu21/rustatio';
  const titles = { grid: 'Instances', watch: 'Watch folder' };
  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  const remote = getRemoteServer();
</script>

<header class="flex h-11 shrink-0 items-center gap-2 border-b border-border bg-card px-3">
  <!-- Mobile menu -->
  <button
    class="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground lg:hidden cursor-pointer"
    onclick={onToggleSidebar}
    aria-label="Toggle menu"
  >
    <Menu size={15} />
  </button>

  <!-- The sidebar carries the brand on desktop, so the bar names the current view -->
  <h1 class="hidden truncate text-sm font-semibold text-foreground lg:block">
    {titles[$viewMode] ?? 'Instance'}
  </h1>
  <div class="flex min-w-0 items-center gap-2 lg:hidden">
    <img src="favicon-32x32.png" alt="Rustatio" width="16" height="16" class="flex-shrink-0" />
    <span class="truncate text-sm font-semibold text-foreground">Rustatio</span>
    <span class="hidden truncate text-[0.6875rem] text-muted-foreground md:inline">
      BitTorrent ratio faker
    </span>
  </div>

  <!-- Which backend the desktop app controls -->
  {#if isTauri}
    <button
      class="inline-flex h-7 min-w-0 cursor-pointer items-center gap-1.5 rounded-md border border-border px-2 text-xs text-foreground transition-colors hover:bg-muted"
      onclick={onOpenServers}
      title={remote ? `Connected to ${remote.url}` : 'Instances run on this computer'}
      aria-haspopup="dialog"
    >
      {#if remote}
        <Server size={13} class="shrink-0 text-primary" aria-hidden="true" />
      {:else}
        <Monitor size={13} class="shrink-0 text-muted-foreground" aria-hidden="true" />
      {/if}
      <span class="sr-only">Server:</span>
      <span class="max-w-48 truncate">{remote?.name ?? 'This computer'}</span>
      <ChevronDown size={11} class="shrink-0 text-muted-foreground" aria-hidden="true" />
    </button>
    <span role="status" class="truncate text-xs text-stat-ratio">
      {$remoteConnected ? '' : 'Connection lost, reconnecting…'}
    </span>
  {/if}

  <!-- Global actions -->
  <div class="ml-auto flex items-center gap-0.5">
    {#if isTauri ? !window.__RUSTATIO_PORTABLE__ : getRunMode() === 'server'}
      <UpdateChecker server={!isTauri} />
    {/if}
    <McpClientsIndicator />

    {#if !isTauri}
      <div class="hidden sm:block">
        <DownloadButton />
      </div>
      <span class="mx-1 hidden h-3 w-px bg-border sm:block" aria-hidden="true"></span>
    {/if}

    <a
      href={repository}
      target="_blank"
      rel="noopener noreferrer"
      class="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
      title="View Rustatio on GitHub"
      aria-label="GitHub repository"
    >
      <Github size={14} />
    </a>

    <button
      class="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground cursor-pointer"
      onclick={onOpenSettings}
      title="Settings"
      aria-label="Open settings"
    >
      <Settings size={14} />
    </button>

    <!-- Theme selector -->
    <ThemeDropdown />
  </div>
</header>
