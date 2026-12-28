<script>
  import { formatLastSeen, isClientActive } from '$lib/mcp.js';

  let {
    clients = [],
    now,
    emptyMessage = 'No clients have connected yet.',
    emptyClass = 'mt-2 text-xs text-muted-foreground',
  } = $props();
</script>

{#if clients.length}
  <div class="mt-2 space-y-2">
    {#each clients as client (client.key)}
      {const active = $derived(isClientActive(client.lastSeen, now))}
      <div class="flex items-start gap-2 text-xs">
        <span
          class="mt-1 h-1.5 w-1.5 shrink-0 rounded-full {active
            ? 'bg-stat-upload'
            : 'bg-muted-foreground'}"
        ></span>
        <div>
          <p class="text-foreground">
            {client.name || client.userAgent || 'Unknown client'}
            {#if client.version}<span class="text-muted-foreground">
                v{client.version}
              </span>{/if}
          </p>
          <p class="text-[0.6875rem] text-muted-foreground">
            {active ? 'Active now' : `Last active ${formatLastSeen(client.lastSeen, now)}`}
          </p>
        </div>
      </div>
    {/each}
  </div>
{:else}
  <p class={emptyClass}>{emptyMessage}</p>
{/if}
