<script>
  import { onDestroy, onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { api } from '$lib/api.js';
  import ConfirmDialog from './ConfirmDialog.svelte';

  const isDesktop = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

  let queue = $state([]);
  let busy = $state(false);
  let error = $state('');
  let unlisten = null;

  const current = $derived(queue[0] ?? null);
  const open = $derived(Boolean(current));
  const clientLabel = $derived(
    current?.client?.name || current?.client?.userAgent || 'An AI agent'
  );

  const description = $derived(
    `${clientLabel} wants to connect to Rustatio's MCP server. It will be able to control instances until the server stops or you rotate the token.${error ? `\n\n${error}` : ''}`
  );

  function enqueue(event) {
    const request = event?.payload;
    if (!request?.id) return;
    error = '';
    queue = [...queue, request];
  }

  async function answer(allow) {
    if (!current) return;
    const id = current.id;
    busy = true;
    error = '';

    try {
      await api.respondMcpAccess(id, allow);
      queue = queue.filter(item => item.id !== id);
    } catch (e) {
      error = `Could not send the approval: ${e?.message || String(e)}`;
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    if (!isDesktop) return;

    listen('mcp://access-requested', enqueue)
      .then(stop => {
        unlisten = stop;
      })
      .catch(error => {
        console.error('Failed to listen for MCP access requests:', error);
      });
  });

  onDestroy(() => {
    unlisten?.();
  });
</script>

{#if isDesktop}
  <ConfirmDialog
    {open}
    title="Allow AI agent?"
    message={description}
    cancelLabel="Deny"
    confirmLabel="Allow"
    kind="warning"
    closeOnBackdrop={false}
    closeOnEscape={false}
    closeOnCancel={false}
    closeOnConfirm={false}
    disableCancel={busy}
    disableConfirm={busy}
    onCancel={() => answer(false)}
    onConfirm={() => answer(true)}
  />
{/if}
