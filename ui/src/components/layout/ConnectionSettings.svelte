<script>
  import { onMount } from 'svelte';
  import { api } from '$lib/api.js';
  import {
    emptyProxyForm,
    errorText,
    formFromSettings,
    settingsFromForm,
    validateProxyForm,
  } from '$lib/proxy.js';
  import Button from '$lib/components/ui/button.svelte';
  import Switch from '$lib/components/ui/switch.svelte';
  import { Save } from '@lucide/svelte';
  import SettingGroup from '../common/SettingGroup.svelte';
  import SettingRow from '../common/SettingRow.svelte';
  import ProxyFields from './ProxyFields.svelte';
  import ProxyList from './ProxyList.svelte';

  let { hidden = false, dirty = $bindable(false) } = $props();

  let form = $state(emptyProxyForm());
  let saved = $state(snapshot(emptyProxyForm()));
  let saving = $state(false);
  let testing = $state(false);
  let message = $state('');
  let error = $state('');
  let invalid = $state(null);

  $effect(() => {
    dirty = snapshot(form) !== saved;
  });

  function snapshot(value) {
    return JSON.stringify(settingsFromForm(value));
  }

  function validate() {
    message = '';
    error = '';
    invalid = validateProxyForm(form);
    if (invalid) document.getElementById(`proxy-${invalid.field}`)?.focus();
    return !invalid;
  }

  async function save(event) {
    event.preventDefault();
    if (saving || !dirty || !validate()) return;

    saving = true;
    try {
      const payload = settingsFromForm(form);
      await api.setProxySettings(payload);
      saved = JSON.stringify(payload);
      // Removed credentials must not come back when authentication is turned on again
      if (!payload.username && !form.authentication) {
        form.username = '';
        form.password = '';
      }
      message = 'Proxy settings saved and applied to instances';
      window.dispatchEvent(new Event('rustatio:refresh-network-status'));
    } catch (e) {
      error = `Failed to save proxy settings: ${errorText(e)}`;
    } finally {
      saving = false;
    }
  }

  async function test() {
    if (testing || !validate()) return;

    testing = true;
    const tested = snapshot(form);
    try {
      const result = await api.testProxy(JSON.parse(tested));
      // The form can change during the test
      if (snapshot(form) !== tested) return;
      message = result?.ip
        ? `Proxy connected - egress IP: ${result.ip}`
        : 'Proxy connection succeeded';
    } catch (e) {
      if (snapshot(form) === tested) error = `Proxy test failed: ${errorText(e)}`;
    } finally {
      testing = false;
    }
  }

  onMount(async () => {
    try {
      form = formFromSettings(await api.getProxySettings());
      saved = snapshot(form);
    } catch (e) {
      error = `Failed to load proxy settings: ${errorText(e)}`;
    }
  });
</script>

<div {hidden} class="flex min-h-0 flex-1 flex-col">
  <div class="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
    <form
      id="default-proxy"
      novalidate
      aria-label="Default proxy"
      onsubmit={save}
      oninput={() => {
        message = '';
        invalid = null;
      }}
    >
      <SettingGroup
        title="Default proxy"
        description="Used by every torrent without a proxy of its own, and for IP and client version lookups."
      >
        <SettingRow
          id="proxy-enabled"
          label="Use a proxy for tracker traffic"
          description="Applies to new and running instances."
          inline
        >
          {#snippet children(helpId)}
            <Switch id="proxy-enabled" aria-describedby={helpId} bind:checked={form.enabled} />
          {/snippet}
        </SettingRow>

        {#if form.enabled}
          <ProxyFields bind:form {invalid} prefix="proxy" />
        {/if}
      </SettingGroup>
    </form>
    <ProxyList defaultEnabled={JSON.parse(saved).enabled} />
  </div>

  <div
    class="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-border px-4 py-2.5"
  >
    <div class="w-full min-w-0 text-xs wrap-anywhere sm:w-auto sm:flex-1">
      {#if error}
        <p role="alert" class="text-stat-danger">{error}</p>
      {/if}
      <p role="status" class={message ? 'text-stat-upload' : 'text-muted-foreground'}>
        {#if message}{message}{:else if dirty && !error}Unsaved changes{/if}
      </p>
    </div>
    {#if form.enabled}
      <Button variant="outline" onclick={test} aria-disabled={testing}>
        {testing ? 'Testing...' : 'Test connection'}
      </Button>
    {/if}
    <!-- aria-disabled instead of disabled, so saving does not drop keyboard focus -->
    <Button
      type="submit"
      form="default-proxy"
      aria-disabled={saving || !dirty}
      class="aria-disabled:cursor-default aria-disabled:opacity-40"
    >
      <Save size={12} aria-hidden="true" />
      {saving ? 'Saving...' : 'Save changes'}
    </Button>
  </div>
</div>
