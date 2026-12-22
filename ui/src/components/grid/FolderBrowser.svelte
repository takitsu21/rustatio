<script>
  import Button from '$lib/components/ui/button.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import { api } from '$lib/api.js';
  import { formatBytes } from '$lib/core/format.js';
  import BaseModal from '../common/BaseModal.svelte';
  import { Folder, FileText, ArrowUp, ChevronRight, X } from '@lucide/svelte';

  let { isOpen = $bindable(false), onSelect } = $props();

  let currentPath = $state('/');
  let pathInput = $state('/');
  let entries = $state([]);
  let parentPath = $state(null);
  let loading = $state(false);
  let error = $state('');
  let torrentCount = $derived(entries.filter(e => !e.is_dir).length);

  $effect(() => {
    if (isOpen) {
      browse(currentPath);
    }
  });

  async function browse(path) {
    loading = true;
    error = '';
    try {
      const result = await api.browseFolders(path);
      currentPath = result.path;
      pathInput = result.path;
      parentPath = result.parent || null;
      entries = result.entries || [];
    } catch (e) {
      error = e.message || 'Failed to browse directory';
    } finally {
      loading = false;
    }
  }

  function navigateTo(path) {
    browse(path);
  }

  function goUp() {
    if (parentPath) {
      browse(parentPath);
    }
  }

  function handlePathSubmit(e) {
    e.preventDefault();
    if (pathInput.trim()) {
      browse(pathInput.trim());
    }
  }

  function selectFolder() {
    onSelect?.(currentPath);
    isOpen = false;
  }

  function close() {
    isOpen = false;
  }
</script>

{#if isOpen}
  <BaseModal
    bind:open={isOpen}
    onClose={close}
    titleId="folder-browser-title"
    maxWidthClass="max-w-lg"
    panelClass="max-h-[70vh] flex flex-col"
  >
    <!-- Header -->
    <div class="flex flex-shrink-0 items-center justify-between border-b border-border px-3 py-2">
      <div class="flex items-center gap-2">
        <Folder size={14} class="text-muted-foreground" aria-hidden="true" />
        <h2 id="folder-browser-title" class="text-sm font-semibold text-foreground">
          Browse server folders
        </h2>
      </div>
      <button
        onclick={close}
        class="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        aria-label="Close dialog"
      >
        <X size={14} />
      </button>
    </div>

    <!-- Path bar -->
    <form onsubmit={handlePathSubmit} class="flex gap-2 px-3 py-2 border-b border-border">
      <button
        type="button"
        onclick={goUp}
        disabled={!parentPath}
        class="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-input bg-background hover:bg-muted disabled:opacity-40 cursor-pointer disabled:cursor-default"
        title="Go to parent directory"
        aria-label="Go to parent directory"
      >
        <ArrowUp size={14} />
      </button>
      <Input
        bind:value={pathInput}
        aria-label="Folder path"
        placeholder="/path/to/directory"
        class="flex-1"
      />
      <Button type="submit" variant="secondary">
        {#snippet children()}Go{/snippet}
      </Button>
    </form>

    <!-- Entries list -->
    <div class="flex-1 overflow-y-auto min-h-0">
      {#if loading}
        <div class="flex items-center justify-center p-8 text-muted-foreground text-xs">
          Loading...
        </div>
      {:else if error}
        <div role="alert" class="p-4 text-destructive text-xs">{error}</div>
      {:else if entries.length === 0}
        <div class="flex items-center justify-center p-8 text-muted-foreground text-xs">
          Empty directory
        </div>
      {:else}
        <div class="divide-y divide-border">
          {#each entries as entry (entry.path)}
            {#if entry.is_dir}
              <button
                class="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-muted text-left bg-transparent border-0 cursor-pointer text-xs"
                ondblclick={() => navigateTo(entry.path)}
                onclick={() => navigateTo(entry.path)}
              >
                <Folder size={14} class="text-primary shrink-0" />
                <span class="truncate text-foreground">{entry.name}</span>
                <ChevronRight size={12} class="text-muted-foreground ml-auto shrink-0" />
              </button>
            {:else}
              <div class="w-full flex items-center gap-2 px-3 py-1.5 text-xs">
                <FileText size={14} class="text-muted-foreground shrink-0" />
                <span class="truncate text-muted-foreground">{entry.name}</span>
                {#if entry.size != null}
                  <span class="text-xs text-muted-foreground ml-auto shrink-0">
                    {formatBytes(entry.size)}
                  </span>
                {/if}
              </div>
            {/if}
          {/each}
        </div>
      {/if}
    </div>

    <!-- Footer -->
    <div class="flex items-center justify-between gap-2 px-3 py-2 border-t border-border">
      <span class="text-xs text-muted-foreground">
        {torrentCount > 0
          ? `${torrentCount} .torrent file(s) found`
          : 'No .torrent files in this directory'}
      </span>
      <div class="flex gap-2">
        <Button onclick={close} size="sm" variant="secondary">
          {#snippet children()}Cancel{/snippet}
        </Button>
        <Button onclick={selectFolder} size="sm">
          {#snippet children()}Select folder{/snippet}
        </Button>
      </div>
    </div>
  </BaseModal>
{/if}
