<script>
  import { onMount } from 'svelte';
  import { Pencil, Plus, Trash2 } from '@lucide/svelte';
  import { api } from '$lib/api.js';
  import { gridInstances } from '$lib/grid/gridStore.js';
  import { describeProxy, errorText, proxyUsage, withProxy, withoutProxy } from '$lib/proxy.js';
  import Button from '$lib/components/ui/button.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import ConfirmDialog from '../common/ConfirmDialog.svelte';
  import SettingGroup from '../common/SettingGroup.svelte';
  import SettingRow from '../common/SettingRow.svelte';
  import ProxyDialog from './ProxyDialog.svelte';

  let { defaultEnabled = false } = $props();

  const ICON_BUTTON =
    'inline-flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground';
  const NEW_TORRENTS = [
    { value: 'default', label: 'Default proxy' },
    { value: 'spread', label: 'Spread evenly' },
  ];

  // Null until loaded, so a failed load can never overwrite the saved list
  let pool = $state(null);
  // Proxy being added ({}) or edited
  let editing = $state(null);
  let removing = $state(null);
  let message = $state('');
  let error = $state('');

  let usage = $derived(proxyUsage($gridInstances));

  async function update(next, done) {
    message = '';
    error = '';
    await api.setProxies(next);
    pool = next;
    message = done;
  }

  async function saveProxy(proxy) {
    await update(withProxy(pool, proxy), `Saved "${proxy.name}"`);
    editing = null;
  }

  async function removeProxy() {
    const { id, name } = removing;
    removing = null;
    try {
      await update(withoutProxy(pool, id), `Removed "${name}"`);
      // Its remove button is gone
      document.getElementById('proxy-add')?.focus();
    } catch (e) {
      error = errorText(e);
    }
  }

  async function changeNewTorrents(value) {
    try {
      await update({ ...pool, spread_new: value === 'spread' }, 'Saved for new torrents');
    } catch (e) {
      error = errorText(e);
    }
  }

  onMount(async () => {
    try {
      pool = await api.getProxies();
    } catch (e) {
      error = `Failed to load the proxies: ${errorText(e)}`;
    }
  });
</script>

<SettingGroup
  title="More proxies"
  description="Give torrents their own proxy, from the instance list or automatically when they are added."
>
  {#if pool}
    {#if pool.proxies.length > 0}
      <SettingRow
        id="proxy-new-torrents"
        label="New torrents use"
        description={pool.spread_new
          ? 'Each new torrent gets the least used proxy and keeps it.'
          : defaultEnabled
            ? ''
            : 'The default proxy is off, so new torrents connect directly.'}
      >
        {#snippet children(helpId)}
          <Select
            id="proxy-new-torrents"
            describedBy={helpId}
            label="New torrents use"
            value={pool.spread_new ? 'spread' : 'default'}
            options={NEW_TORRENTS}
            onchange={changeNewTorrents}
          />
        {/snippet}
      </SettingRow>
      <ul class="divide-y divide-border">
        {#each pool.proxies as proxy (proxy.id)}
          {const count = $derived(usage.get(proxy.id) ?? 0)}
          <li class="flex items-center gap-1 py-2">
            <div class="min-w-0 flex-1 text-xs">
              <p class="truncate font-medium text-foreground" title={proxy.name}>{proxy.name}</p>
              <p class="truncate text-muted-foreground" title={describeProxy(proxy.url)}>
                {describeProxy(proxy.url)}
              </p>
            </div>
            <span class="shrink-0 px-2 text-xs text-muted-foreground tabular-nums">
              {count}
              {count === 1 ? 'torrent' : 'torrents'}
            </span>
            <button
              type="button"
              class={ICON_BUTTON}
              aria-label={`Edit ${proxy.name}`}
              title="Edit"
              onclick={() => (editing = proxy)}
            >
              <Pencil size={13} aria-hidden="true" />
            </button>
            <button
              type="button"
              class="{ICON_BUTTON} hover:text-stat-danger"
              aria-label={`Remove ${proxy.name}`}
              title="Remove"
              onclick={() => (removing = proxy)}
            >
              <Trash2 size={13} aria-hidden="true" />
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
  <div class="flex items-center gap-3 py-2.5">
    <div class="min-w-0 flex-1 text-xs wrap-anywhere">
      {#if error}
        <p role="alert" class="text-stat-danger">{error}</p>
      {/if}
      <p role="status" class="text-stat-upload">{message}</p>
    </div>
    {#if pool}
      <Button id="proxy-add" variant="outline" onclick={() => (editing = {})}>
        <Plus size={13} aria-hidden="true" />
        Add proxy
      </Button>
    {/if}
  </div>
</SettingGroup>

{#if editing}
  <ProxyDialog proxy={editing} onSave={saveProxy} onClose={() => (editing = null)} />
{/if}

<ConfirmDialog
  open={removing !== null}
  title="Remove proxy?"
  message={`"${removing?.name}" and its saved login are removed.`}
  confirmLabel="Remove"
  kind="danger"
  titleId="remove-proxy-title"
  onCancel={() => (removing = null)}
  onConfirm={removeProxy}
/>
