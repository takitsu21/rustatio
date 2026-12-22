<script>
  import { onMount } from 'svelte';
  import { PlugZap } from '@lucide/svelte';
  import { isClientActive } from '$lib/mcp.js';
  import {
    getMcpNow,
    getMcpState,
    isMcpDesktop,
    isMcpSupported,
    refreshMcpStatus,
    subscribeMcpPolling,
  } from './mcpStatus.svelte.js';

  const isDesktop = isMcpDesktop();
  const supported = isMcpSupported();

  const state = $derived(getMcpState());
  const now = $derived(getMcpNow());
  const enabled = $derived(Boolean(state?.enabled));
  const running = $derived(Boolean(isDesktop ? state?.status?.running : state?.running));
  const clients = $derived.by(() => {
    const connected = isDesktop ? state?.status?.clients : state?.clients;
    return Array.isArray(connected) ? connected : [];
  });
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

  onMount(() => {
    if (!supported) return;
    refreshMcpStatus();
    return subscribeMcpPolling();
  });
</script>

{#if supported && enabled}
  <span
    class="inline-flex h-6 items-center gap-1 px-1 text-[0.6875rem] text-muted-foreground"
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
