<script>
  import { onMount } from 'svelte';
  import { PlugZap } from '@lucide/svelte';
  import { api, getRunMode } from '$lib/api.js';
  import { isClientActive } from '$lib/mcp.js';

  const isDesktop = getRunMode() === 'desktop';
  const supported = getRunMode() !== 'wasm';

  let enabled = $state(false);
  let running = $state(false);
  let clients = $state([]);
  let now = $state(Date.now());
  const active = $derived(clients.filter(client => isClientActive(client.lastSeen, now)));

  const label = $derived.by(() => {
    if (!running) return 'MCP is enabled but not running';
    if (clients.length === 0) return 'MCP is enabled; no clients connected';

    const names = clients.map(client => client.name || client.userAgent || 'Unknown client');
    if (active.length === 0) {
      return `No active MCP clients in the last 5 minutes. Known clients: ${names.join(', ')}`;
    }

    return `Active MCP clients: ${active
      .map(client => client.name || client.userAgent || 'Unknown client')
      .join(', ')}`;
  });

  async function refresh() {
    if (!supported) return;

    try {
      const state = await api.getMcpStatus();
      enabled = Boolean(state?.enabled);
      running = Boolean(isDesktop ? state?.status?.running : state?.running);
      const connected = isDesktop ? state?.status?.clients : state?.clients;
      clients = Array.isArray(connected) ? connected : [];
    } catch {
      // The indicator is informational; keep the last known state.
    } finally {
      now = Date.now();
    }
  }

  onMount(() => {
    if (!supported) return;

    refresh();
    const timer = setInterval(refresh, 5000);
    return () => clearInterval(timer);
  });
</script>

{#if supported && enabled}
  <span
    class="inline-flex h-6 items-center gap-1 px-1 text-[0.625rem] text-muted-foreground"
    title={label}
  >
    {#if running && active.length > 0}
      <PlugZap size={12} class="text-stat-upload" />
      <span class="tabular-nums text-stat-upload">{active.length}</span>
      <span class="hidden md:inline">{active.length === 1 ? 'MCP client' : 'MCP clients'}</span>
    {:else}
      <PlugZap size={12} class={running ? '' : 'text-stat-ratio'} />
      <span class="hidden lg:inline">MCP</span>
    {/if}
  </span>
{/if}
