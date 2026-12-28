<script>
  import Card from '$lib/components/ui/card.svelte';
  import { getRunMode } from '$lib/api.js';
  import Button from '$lib/components/ui/button.svelte';
  import { copyText } from '$lib/clipboard.js';
  import {
    Calendar,
    Check,
    ChevronRight,
    Copy,
    File,
    Files,
    FileText,
    Fingerprint,
    FolderOpen,
    Globe,
    HardDrive,
    MessageSquare,
    Puzzle,
    Upload,
    Wrench,
  } from '@lucide/svelte';

  let { torrent, completionPercent = 100, selectTorrent, formatBytes } = $props();

  let copyState = $state('');
  let copyTimer;
  let isDragging = $state(false);
  let fileInput;

  // A remote server needs the file itself, not a path on this computer
  const usesLocalPaths = getRunMode() === 'desktop';

  function getAllTrackers(torrent) {
    if (!torrent) return [];
    const trackers = new Set();
    if (torrent.announce) trackers.add(torrent.announce);
    if (torrent.announce_list && Array.isArray(torrent.announce_list)) {
      torrent.announce_list.forEach(tier => {
        if (Array.isArray(tier)) {
          tier.forEach(url => trackers.add(url));
        }
      });
    }
    return Array.from(trackers).filter(Boolean);
  }

  async function handleFileSelect() {
    if (usesLocalPaths) {
      // Use Tauri file dialog
      const { open } = await import('@tauri-apps/plugin-dialog');
      const selected = await open({
        multiple: false,
        filters: [{ name: 'Torrent', extensions: ['torrent'] }],
      });
      if (selected) {
        await selectTorrent(selected);
      }
    } else {
      // Use HTML5 file input
      fileInput.click();
    }
  }

  async function handleFileChange(event) {
    const file = event.target.files?.[0];
    if (file) {
      await selectTorrent(file);
    }
  }

  function handleDragOver(event) {
    event.preventDefault();
    event.stopPropagation();
    isDragging = true;
  }

  function handleDragLeave(event) {
    event.preventDefault();
    event.stopPropagation();
    isDragging = false;
  }

  async function handleDrop(event) {
    event.preventDefault();
    event.stopPropagation();
    isDragging = false;

    const files = event.dataTransfer?.files;
    if (files && files.length > 0) {
      const file = files[0];
      // Check if it's a .torrent file
      if (file.name.endsWith('.torrent') || file.type === 'application/x-bittorrent') {
        await selectTorrent(file);
      } else {
        alert('Please drop a .torrent file');
      }
    }
  }

  // Announce URLs can hold a passkey, so the summary only shows the host
  function getHost(url) {
    try {
      return new URL(url).host || url;
    } catch {
      return url;
    }
  }

  function formatDate(seconds) {
    const date = new Date(seconds * 1000);
    if (!(seconds > 0) || Number.isNaN(date.getTime())) return '';
    return date.toLocaleDateString(undefined, { dateStyle: 'medium' });
  }

  async function copyHash() {
    try {
      await copyText(hash);
      copyState = 'copied';
    } catch {
      copyState = 'failed';
    }
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => (copyState = ''), 2000);
  }

  let trackers = $derived(getAllTrackers(torrent));
  let fileCount = $derived(torrent?.file_count || torrent?.files?.length || 1);
  let completion = $derived(Math.min(Math.max(completionPercent, 0), 100));
  // Rounded down, so 100% only shows once every piece is there
  let piecesDone = $derived(Math.floor(((torrent?.num_pieces ?? 0) * completion) / 100));
  let created = $derived(formatDate(torrent?.creation_date));
  let comment = $derived(torrent?.comment?.trim() ?? '');
  let createdBy = $derived(torrent?.created_by?.trim() ?? '');
  // Odd items are links, since splitting on a captured pattern keeps the matches
  let commentParts = $derived(comment.split(/(https?:\/\/\S*[^\s.,;:!?)])/i));
  let hash = $derived(
    Array.from(torrent?.info_hash ?? [], b => b.toString(16).padStart(2, '0')).join('')
  );
</script>

{#snippet row(Icon, label, value)}
  <dt class="flex items-center gap-1.5 self-start text-muted-foreground">
    <Icon size={12} class="shrink-0 text-primary" aria-hidden="true" />
    {label}
  </dt>
  <dd class="min-w-0 text-foreground [overflow-wrap:anywhere]">{@render value()}</dd>
{/snippet}

{#snippet stat(Icon, color, label, value, extra = '')}
  <div class="flex min-w-0 flex-col gap-0.5 p-2">
    <dt class="flex items-center gap-1.5 text-[0.6875rem] text-muted-foreground">
      <Icon size={12} class="shrink-0 {color}" aria-hidden="true" />
      {label}
    </dt>
    <dd class="text-sm font-semibold tabular-nums {color}">
      {value}
      {#if extra}
        <span class="text-[0.6875rem] font-normal whitespace-nowrap text-muted-foreground">
          {extra}
        </span>
      {/if}
    </dd>
  </div>
{/snippet}

{#snippet trackerList()}
  <ol class="max-h-40 space-y-1 overflow-y-auto">
    {#each trackers as url, index (url)}
      <li class={index === 0 ? '' : 'text-muted-foreground'}>{url}</li>
    {/each}
  </ol>
  {#if trackers.length > 1}
    <p class="mt-1 text-[0.6875rem] text-muted-foreground">Rustatio only uses the first one.</p>
  {/if}
{/snippet}

{#snippet author()}
  {createdBy}
{/snippet}

{#snippet note()}
  <div class="max-h-40 overflow-y-auto">
    {#each commentParts as part, index (index)}
      {#if index % 2 === 1}
        <a
          href={part}
          target="_blank"
          rel="noopener noreferrer"
          class="text-primary underline underline-offset-2"
        >
          {part}
        </a>
      {:else}{part}{/if}
    {/each}
  </div>
{/snippet}

{#snippet infoHash()}
  <span class="flex items-start gap-1.5">
    <code class="min-w-0">{hash}</code>
    <button
      type="button"
      class="-my-1 inline-flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-sm text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
      title="Copy info hash"
      aria-label="Copy info hash"
      onclick={copyHash}
    >
      {#if copyState === 'copied'}
        <Check size={12} class="text-stat-upload" />
      {:else}
        <Copy size={12} />
      {/if}
    </button>
  </span>
  <span role="status" class={copyState === 'failed' ? 'text-stat-danger' : 'sr-only'}>
    {copyState === 'copied' ? 'Info hash copied' : ''}
    {copyState === 'failed' ? 'Copy failed. Select the hash and copy it by hand.' : ''}
  </span>
{/snippet}

<Card>
  <div class="flex h-8 items-center gap-2 border-b border-border px-2.5">
    <FileText size={13} class="text-muted-foreground" />
    <span class="flex-1 text-xs font-semibold text-foreground"> Torrent </span>
    {#if torrent}
      <Button
        onclick={handleFileSelect}
        variant="outline"
        size="sm"
        class="h-6 px-2 text-[0.6875rem]"
      >
        {#snippet children()}
          <FolderOpen size={11} /> Change
        {/snippet}
      </Button>
    {/if}
  </div>

  <input
    type="file"
    accept=".torrent"
    bind:this={fileInput}
    onchange={handleFileChange}
    class="hidden"
  />

  {#if torrent}
    <!-- Torrent loaded state -->
    <div class="p-2.5">
      <div class="flex items-center gap-2.5">
        <div
          class="flex h-8 w-8 shrink-0 items-center justify-center border border-primary/40 bg-primary/10"
        >
          <File size={14} class="text-primary" />
        </div>
        <div class="min-w-0 flex-1">
          <div
            class="line-clamp-2 text-xs font-medium text-foreground [overflow-wrap:anywhere]"
            title={torrent.name}
          >
            {torrent.name || 'Unnamed torrent'}
          </div>
          <div
            class="mt-0.5 flex flex-wrap gap-x-3 text-[0.6875rem] text-muted-foreground [overflow-wrap:anywhere]"
          >
            {#if trackers.length > 0}
              <span class="flex items-center gap-1" title="Tracker">
                <Globe size={11} class="shrink-0" aria-hidden="true" />
                {getHost(trackers[0])}
              </span>
            {/if}
            {#if created}
              <span class="flex items-center gap-1">
                <Calendar size={11} class="shrink-0" aria-hidden="true" />
                Created {created}
              </span>
            {/if}
          </div>
        </div>
      </div>

      <dl class="mt-2.5 grid grid-cols-3 divide-x divide-border border border-border bg-background">
        {@render stat(HardDrive, 'text-primary', 'Size', formatBytes(torrent.total_size))}
        {@render stat(Files, 'text-stat-ratio', 'Files', fileCount.toLocaleString())}
        {@render stat(
          Puzzle,
          'text-stat-download',
          'Pieces',
          torrent.num_pieces?.toLocaleString() || 'N/A',
          torrent.piece_length ? `of ${formatBytes(torrent.piece_length)}` : ''
        )}
      </dl>

      {#if torrent.num_pieces}
        <div class="mt-2.5 text-[0.6875rem]">
          <div class="mb-1 flex flex-wrap justify-between gap-x-2 tabular-nums">
            <span class="text-muted-foreground">
              Downloaded
              <span class="font-semibold text-stat-download">{Math.floor(completion)}%</span>
            </span>
            <span class="text-muted-foreground">
              {piecesDone.toLocaleString()} of {torrent.num_pieces.toLocaleString()} pieces
            </span>
          </div>
          <div class="pieces h-2.5" aria-hidden="true">
            <div
              class="h-full bg-stat-download transition-[width] duration-300"
              style="width: {completion}%"
            ></div>
          </div>
        </div>
      {/if}
    </div>

    <details class="group border-t border-border text-xs">
      <summary
        class="flex cursor-pointer list-none items-center gap-1.5 px-2.5 py-1.5 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground [&::-webkit-details-marker]:hidden"
      >
        <ChevronRight
          size={12}
          class="transition-transform group-open:rotate-90"
          aria-hidden="true"
        />
        Details
      </summary>
      <dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-2 px-2.5 pt-1 pb-2.5">
        {#if comment}
          {@render row(MessageSquare, 'Comment', note)}
        {/if}
        {#if trackers.length > 0}
          {@render row(Globe, trackers.length === 1 ? 'Tracker' : 'Trackers', trackerList)}
        {/if}
        {#if createdBy}
          {@render row(Wrench, 'Made with', author)}
        {/if}
        {#if hash}
          {@render row(Fingerprint, 'Info hash', infoHash)}
        {/if}
      </dl>
    </details>
  {:else}
    <!-- Empty state with drag and drop -->
    <div class="p-2.5">
      <button
        onclick={handleFileSelect}
        ondragover={handleDragOver}
        ondragleave={handleDragLeave}
        ondrop={handleDrop}
        class="flex w-full flex-col items-center gap-2 border border-dashed p-5 transition-colors cursor-pointer
          {isDragging ? 'border-primary bg-primary/10' : 'border-border hover:bg-muted/50'}"
      >
        <Upload size={18} class={isDragging ? 'text-primary' : 'text-muted-foreground'} />
        <span class="text-xs font-medium">
          {isDragging ? 'Drop torrent file here' : 'Select torrent file'}
        </span>
        <span class="text-[0.6875rem] text-muted-foreground">
          {isDragging ? 'Release to load' : 'Click to browse or drag and drop'}
        </span>
      </button>
    </div>
  {/if}
</Card>

<style>
  /* Small blocks, like the piece bar of a torrent client */
  .pieces {
    background: var(--color-muted);
    mask-image: repeating-linear-gradient(to right, #000 0 0.375rem, transparent 0.375rem 0.5rem);
  }
</style>
