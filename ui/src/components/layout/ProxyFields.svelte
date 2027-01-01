<script>
  import { PROXY_TYPES, portAfterTypeChange } from '$lib/proxy.js';
  import Input from '$lib/components/ui/input.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import Switch from '$lib/components/ui/switch.svelte';
  import SettingRow from '../common/SettingRow.svelte';

  // Field ids are `${prefix}-host`, `${prefix}-port` and so on
  let { form = $bindable(), invalid = null, prefix } = $props();

  const PROXY_TYPE_OPTIONS = PROXY_TYPES.map(type => ({ value: type.id, label: type.label }));

  function fieldError(field) {
    return invalid?.field === field ? invalid.message : '';
  }

  function changeType(type) {
    form.port = portAfterTypeChange(form.port, form.type, type);
    form.type = type;
  }
</script>

<SettingRow
  id="{prefix}-type"
  label="Type"
  description={form.type === 'http'
    ? 'With http:// trackers, the proxy can read your passkey and may reveal your real IP to the tracker.'
    : ''}
>
  {#snippet children(helpId)}
    <Select
      id="{prefix}-type"
      describedBy={helpId}
      label="Proxy type"
      value={form.type}
      options={PROXY_TYPE_OPTIONS}
      onchange={changeType}
    />
  {/snippet}
</SettingRow>
<SettingRow
  id="{prefix}-host"
  label="Host"
  description="In Docker, use the host address (e.g. host.docker.internal) instead of localhost."
  error={fieldError('host')}
>
  {#snippet children(helpId)}
    <Input
      id="{prefix}-host"
      bind:value={form.host}
      placeholder="127.0.0.1"
      aria-required="true"
      aria-invalid={Boolean(fieldError('host'))}
      aria-describedby={helpId}
    />
  {/snippet}
</SettingRow>
<SettingRow id="{prefix}-port" label="Port" error={fieldError('port')}>
  {#snippet children(helpId)}
    <Input
      id="{prefix}-port"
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
    id="{prefix}-resolve"
    label="Look up hostnames via the proxy"
    description="Recommended. Tracker names are resolved by the proxy, not by your own DNS."
    inline
  >
    {#snippet children(helpId)}
      <Switch
        id="{prefix}-resolve"
        aria-describedby={helpId}
        bind:checked={form.resolveHostnameViaProxy}
      />
    {/snippet}
  </SettingRow>
{/if}
<SettingRow
  id="{prefix}-auth"
  label="Authentication"
  description={form.type === 'http' && form.authentication
    ? 'Your username and password travel unencrypted to the HTTP proxy, even for HTTPS trackers.'
    : 'Turn on if the proxy asks for a username and password.'}
  inline
>
  {#snippet children(helpId)}
    <Switch id="{prefix}-auth" aria-describedby={helpId} bind:checked={form.authentication} />
  {/snippet}
</SettingRow>
{#if form.authentication}
  <SettingRow id="{prefix}-username" label="Username" error={fieldError('username')}>
    {#snippet children(helpId)}
      <Input
        id="{prefix}-username"
        bind:value={form.username}
        autocomplete="off"
        aria-required="true"
        aria-invalid={Boolean(fieldError('username'))}
        aria-describedby={helpId}
      />
    {/snippet}
  </SettingRow>
  <SettingRow id="{prefix}-password" label="Password" description="Saved unencrypted.">
    {#snippet children(helpId)}
      <Input
        id="{prefix}-password"
        type="password"
        bind:value={form.password}
        autocomplete="off"
        aria-describedby={helpId}
      />
    {/snippet}
  </SettingRow>
{/if}
