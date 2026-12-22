<script>
  import { Menu, Settings } from '@lucide/svelte';
  import Github from '../common/Github.svelte';
  import ThemeDropdown from '../common/ThemeDropdown.svelte';
  import DownloadButton from '../common/DownloadButton.svelte';
  import McpClientsIndicator from '../common/McpClientsIndicator.svelte';
  import UpdateChecker from '../common/UpdateChecker.svelte';
  import { getRunMode } from '$lib/api.js';

  let { onToggleSidebar = () => {}, onOpenSettings = () => {} } = $props();

  const repository = 'https://github.com/takitsu21/rustatio';
  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
</script>

<header class="flex h-9 shrink-0 items-center gap-2 border-b border-border bg-card px-2">
  <!-- Mobile menu -->
  <button
    class="inline-flex h-6 w-6 items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground lg:hidden cursor-pointer"
    onclick={onToggleSidebar}
    aria-label="Toggle menu"
  >
    <Menu size={15} />
  </button>

  <!-- Identity -->
  <div class="flex min-w-0 items-center gap-2">
    <img src="favicon-32x32.png" alt="Rustatio" width="16" height="16" class="flex-shrink-0" />
    <span class="truncate text-xs font-semibold text-foreground">Rustatio</span>
    <span class="hidden truncate text-[0.625rem] text-muted-foreground md:inline">
      BitTorrent ratio faker
    </span>
  </div>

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
      class="inline-flex h-6 w-6 items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
      title="View Rustatio on GitHub"
      aria-label="GitHub repository"
    >
      <Github size={14} />
    </a>

    <button
      class="inline-flex h-6 w-6 items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground cursor-pointer"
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
