<script>
  import { untrack } from 'svelte';
  import { X } from '@lucide/svelte';
  import { api } from '$lib/api.js';
  import {
    customName,
    errorText,
    formFromSettings,
    proxyFromForm,
    settingsFromForm,
    validateProxyForm,
  } from '$lib/proxy.js';
  import Button from '$lib/components/ui/button.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import BaseModal from '../common/BaseModal.svelte';
  import SettingRow from '../common/SettingRow.svelte';
  import ProxyFields from './ProxyFields.svelte';

  // `proxy` is {} for a new one. `onSave` rejects when the proxy cannot be saved.
  let { proxy, onSave, onClose } = $props();

  let name = $state(untrack(() => customName(proxy)));
  let form = $state(untrack(() => formFromSettings({ ...proxy, enabled: true })));
  let busy = $state('');
  // Result of the last test, with the settings it was for
  let tested = $state(null);
  let error = $state('');
  let invalid = $state(null);

  let settings = $derived(JSON.stringify(settingsFromForm(form)));
  // The form can change during or after a test, whose result says nothing about the new settings
  let result = $derived(tested?.settings === settings ? tested : null);

  function validate() {
    tested = null;
    error = '';
    invalid = validateProxyForm(form);
    if (invalid) document.getElementById(`named-proxy-${invalid.field}`)?.focus();
    return !invalid;
  }

  async function save(event) {
    event.preventDefault();
    if (busy || !validate()) return;
    busy = 'save';
    try {
      await onSave(proxyFromForm(proxy.id, name, form));
    } catch (e) {
      error = `Could not save the proxy: ${errorText(e)}`;
    } finally {
      busy = '';
    }
  }

  async function test() {
    if (busy || !validate()) return;
    busy = 'test';
    const current = settings;
    try {
      const { ip } = await api.testProxy(JSON.parse(current));
      tested = { settings: current, message: `Proxy connected - egress IP: ${ip}` };
    } catch (e) {
      tested = { settings: current, error: `Proxy test failed: ${errorText(e)}` };
    } finally {
      busy = '';
    }
  }
</script>

<BaseModal
  open={true}
  titleId="named-proxy-title"
  maxWidthClass="max-w-xl"
  panelClass="flex max-h-[85vh] flex-col"
  closeOnBackdrop={false}
  {onClose}
>
  <div class="flex shrink-0 items-center gap-2 border-b border-border px-4 py-2.5">
    <h2 id="named-proxy-title" class="min-w-0 flex-1 truncate text-sm font-semibold">
      {proxy.id ? `Edit ${proxy.name}` : 'Add a proxy'}
    </h2>
    <button
      type="button"
      class="flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
      aria-label="Close dialog"
      onclick={onClose}
    >
      <X size={14} aria-hidden="true" />
    </button>
  </div>

  <form
    novalidate
    class="flex min-h-0 flex-1 flex-col"
    onsubmit={save}
    oninput={() => (invalid = null)}
  >
    <div class="min-h-0 flex-1 divide-y divide-border overflow-y-auto px-4 py-1">
      <SettingRow
        id="named-proxy-name"
        label="Name (optional)"
        description="Shown when you choose a proxy for a torrent."
      >
        {#snippet children(helpId)}
          <Input
            id="named-proxy-name"
            bind:value={name}
            autocomplete="off"
            aria-describedby={helpId}
          />
        {/snippet}
      </SettingRow>
      <ProxyFields bind:form {invalid} prefix="named-proxy" />
    </div>
    <div
      class="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-border px-4 py-2.5"
    >
      <div class="w-full min-w-0 text-xs wrap-anywhere sm:w-auto sm:flex-1">
        {#if error || result?.error}
          <p role="alert" class="text-stat-danger">{error || result.error}</p>
        {/if}
        <p role="status" class="text-stat-upload">{result?.message ?? ''}</p>
      </div>
      <Button variant="outline" onclick={test} aria-disabled={Boolean(busy)}>
        {busy === 'test' ? 'Testing...' : 'Test connection'}
      </Button>
      <Button type="submit" aria-disabled={Boolean(busy)}>
        {busy === 'save' ? 'Saving...' : 'Save proxy'}
      </Button>
    </div>
  </form>
</BaseModal>
