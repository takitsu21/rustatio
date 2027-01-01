<script>
  import { tick } from 'svelte';
  import { Check, Shield } from '@lucide/svelte';
  import { api } from '$lib/api.js';
  import { gridActions, gridInstances, selectedIds } from '$lib/grid/gridStore.js';
  import { describeProxy, errorText, sharedProxy } from '$lib/proxy.js';
  import Button from '$lib/components/ui/button.svelte';

  let open = $state(false);
  let proxies = $state(null);
  let defaultDetail = $state('');
  let error = $state('');
  let saving = $state(false);
  let rootEl = $state(null);

  // Undefined when the selected torrents use different proxies
  let current = $derived(sharedProxy($gridInstances.filter(item => $selectedIds.has(item.id))));

  async function toggle() {
    open = !open;
    if (!open) return;
    error = '';
    proxies = null;
    try {
      const [pool, fallback] = await Promise.all([api.getProxies(), api.getProxySettings()]);
      // Without a default proxy, choosing it reveals the real IP, unless the environment sets one
      defaultDetail = fallback?.enabled ? describeProxy(fallback.url) : 'Off, may connect directly';
      proxies = pool.proxies;
      await tick();
      rootEl?.querySelector('[role="dialog"] button')?.focus();
    } catch (e) {
      error = `Failed to load the proxies: ${errorText(e)}`;
    }
  }

  function close() {
    open = false;
    rootEl?.querySelector('button')?.focus({ preventScroll: true });
  }

  async function assign(target) {
    if (saving) return;
    saving = true;
    error = '';
    try {
      await gridActions.gridProxy(target);
      close();
    } catch (e) {
      error = errorText(e);
    } finally {
      saving = false;
    }
  }
</script>

<svelte:window
  onclick={event => {
    if (open && !rootEl?.contains(event.target)) open = false;
  }}
/>

{#snippet choice(label, detail, target, selected)}
  <button
    type="button"
    class="flex w-full cursor-pointer items-center gap-2 px-2.5 py-1 text-left text-xs text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
    aria-pressed={selected}
    onclick={() => assign(target)}
  >
    <span class="min-w-0 flex-1">
      <span class="block truncate text-foreground">{label}</span>
      {#if detail}
        <span class="block truncate text-[0.6875rem]">{detail}</span>
      {/if}
    </span>
    {#if selected}
      <Check size={12} class="shrink-0" aria-hidden="true" />
    {/if}
  </button>
{/snippet}

<div class="relative" bind:this={rootEl}>
  <Button
    onclick={toggle}
    size="icon"
    variant="outline"
    class="h-7 w-7"
    title="Choose proxy"
    aria-label="Choose proxy"
    aria-haspopup="dialog"
    aria-expanded={open}
  >
    <Shield size={12} aria-hidden="true" />
  </Button>

  {#if open}
    <div
      class="absolute right-0 top-full z-50 mt-1 w-52 animate-pop rounded-lg border border-border bg-popover py-1 shadow-lg"
      onkeydown={event => {
        if (event.key !== 'Escape') return;
        event.stopPropagation();
        close();
      }}
      role="dialog"
      tabindex="-1"
      aria-label="Choose proxy"
    >
      {#if proxies?.length === 0}
        <p class="px-2.5 py-1 text-xs text-muted-foreground">
          Add proxies in Settings, under Connection, to use them here.
        </p>
      {/if}
      {#if proxies}
        <div class="max-h-64 overflow-y-auto">
          {@render choice('Default proxy', defaultDetail, { type: 'default' }, current === null)}
          {#each proxies as proxy (proxy.id)}
            {@render choice(
              proxy.name,
              describeProxy(proxy.url),
              { type: 'proxy', id: proxy.id },
              current === proxy.id
            )}
          {/each}
        </div>
        {#if proxies.length > 1 && $selectedIds.size > 1}
          <div class="mx-2 my-1 h-px bg-border"></div>
          {@render choice('Spread evenly', '', { type: 'spread' }, undefined)}
        {/if}
      {/if}
      {#if error}
        <p role="alert" class="px-2.5 py-1 text-xs text-stat-danger">{error}</p>
      {/if}
    </div>
  {/if}
</div>
