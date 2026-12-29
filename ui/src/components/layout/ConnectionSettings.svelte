<script>
  import { onMount } from 'svelte';
  import { api } from '$lib/api.js';
  import {
    PROXY_TYPES,
    emptyProxyForm,
    errorText,
    formFromSettings,
    portAfterTypeChange,
    settingsFromForm,
    validateProxyForm,
  } from '$lib/proxy.js';
  import Button from '$lib/components/ui/button.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import Switch from '$lib/components/ui/switch.svelte';
  import { Save } from '@lucide/svelte';
  import SettingGroup from '../common/SettingGroup.svelte';
  import SettingRow from '../common/SettingRow.svelte';

  let { hidden = false, dirty = $bindable(false) } = $props();

  const PROXY_TYPE_OPTIONS = PROXY_TYPES.map(type => ({ value: type.id, label: type.label }));
  const FIELD_IDS = { host: 'proxyHost', port: 'proxyPort', username: 'proxyUsername' };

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

  function fieldError(field) {
    return invalid?.field === field ? invalid.message : '';
  }

  function changeType(type) {
    form.port = portAfterTypeChange(form.port, form.type, type);
    form.type = type;
  }

  function validate() {
    message = '';
    error = '';
    invalid = validateProxyForm(form);
    if (invalid) document.getElementById(FIELD_IDS[invalid.field])?.focus();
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
    try {
      const result = await api.testProxy(settingsFromForm(form));
      message = result?.ip
        ? `Proxy connected - egress IP: ${result.ip}`
        : 'Proxy connection succeeded';
    } catch (e) {
      error = `Proxy test failed: ${errorText(e)}`;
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

<form
  {hidden}
  novalidate
  aria-label="Connection"
  class="flex min-h-0 flex-1 flex-col"
  onsubmit={save}
  oninput={() => {
    message = '';
    invalid = null;
  }}
>
  <div class="min-h-0 flex-1 overflow-y-auto p-4">
    <SettingGroup
      title="Proxy"
      description="Route tracker traffic through a proxy instead of a full VPN."
    >
      <SettingRow
        id="proxyEnabled"
        label="Use a proxy for tracker traffic"
        description="Applies to new and running instances."
        inline
      >
        {#snippet children(helpId)}
          <Switch id="proxyEnabled" aria-describedby={helpId} bind:checked={form.enabled} />
        {/snippet}
      </SettingRow>

      {#if form.enabled}
        <SettingRow
          id="proxyType"
          label="Type"
          description={form.type === 'http'
            ? 'With http:// trackers, the proxy can read your passkey and may reveal your real IP to the tracker.'
            : ''}
        >
          {#snippet children(helpId)}
            <Select
              id="proxyType"
              describedBy={helpId}
              label="Proxy type"
              value={form.type}
              options={PROXY_TYPE_OPTIONS}
              onchange={changeType}
            />
          {/snippet}
        </SettingRow>
        <SettingRow
          id="proxyHost"
          label="Host"
          description="In Docker, use the host address (e.g. host.docker.internal) instead of localhost."
          error={fieldError('host')}
        >
          {#snippet children(helpId)}
            <Input
              id="proxyHost"
              bind:value={form.host}
              placeholder="127.0.0.1"
              aria-required="true"
              aria-invalid={Boolean(fieldError('host'))}
              aria-describedby={helpId}
            />
          {/snippet}
        </SettingRow>
        <SettingRow id="proxyPort" label="Port" error={fieldError('port')}>
          {#snippet children(helpId)}
            <Input
              id="proxyPort"
              inputmode="numeric"
              bind:value={form.port}
              aria-required="true"
              aria-invalid={Boolean(fieldError('port'))}
              aria-describedby={helpId}
            />
          {/snippet}
        </SettingRow>
        {#if form.type !== 'http'}
          <SettingRow
            id="proxyResolve"
            label="Look up hostnames via the proxy"
            description="Recommended. Tracker names are resolved by the proxy, not by your own DNS."
            inline
          >
            {#snippet children(helpId)}
              <Switch
                id="proxyResolve"
                aria-describedby={helpId}
                bind:checked={form.resolveHostnameViaProxy}
              />
            {/snippet}
          </SettingRow>
        {/if}
        <SettingRow
          id="proxyAuth"
          label="Authentication"
          description={form.type === 'http' && form.authentication
            ? 'Your username and password travel unencrypted to the HTTP proxy, even for HTTPS trackers.'
            : 'Turn on if the proxy asks for a username and password.'}
          inline
        >
          {#snippet children(helpId)}
            <Switch id="proxyAuth" aria-describedby={helpId} bind:checked={form.authentication} />
          {/snippet}
        </SettingRow>
        {#if form.authentication}
          <SettingRow id="proxyUsername" label="Username" error={fieldError('username')}>
            {#snippet children(helpId)}
              <Input
                id="proxyUsername"
                bind:value={form.username}
                autocomplete="off"
                aria-required="true"
                aria-invalid={Boolean(fieldError('username'))}
                aria-describedby={helpId}
              />
            {/snippet}
          </SettingRow>
          <SettingRow id="proxyPassword" label="Password" description="Saved unencrypted.">
            {#snippet children(helpId)}
              <Input
                id="proxyPassword"
                type="password"
                bind:value={form.password}
                autocomplete="off"
                aria-describedby={helpId}
              />
            {/snippet}
          </SettingRow>
        {/if}
      {/if}
    </SettingGroup>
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
      aria-disabled={saving || !dirty}
      class="aria-disabled:cursor-default aria-disabled:opacity-40"
    >
      <Save size={12} aria-hidden="true" />
      {saving ? 'Saving...' : 'Save changes'}
    </Button>
  </div>
</form>
