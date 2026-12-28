<script>
  import Button from '$lib/components/ui/button.svelte';
  import Card from '$lib/components/ui/card.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import NumberStepper from '$lib/components/ui/number-stepper.svelte';
  import Switch from '$lib/components/ui/switch.svelte';
  import { cn } from '$lib/core/utils.js';
  import { roundPercent } from '$lib/core/format.js';
  import { ArrowUpDown, Clock, MonitorDown, RefreshCw, Settings, Timer } from '@lucide/svelte';
  import ClientSelect from './ClientSelect.svelte';
  import RateRamp from './RateRamp.svelte';
  import VersionSelect from './VersionSelect.svelte';
  import { PROGRESSIVE_HOURS, VARIANCE_PERCENT } from './rateLimits.js';
  import InlineHelp from '$lib/components/common/InlineHelp.svelte';
  import SettingField from '../common/SettingField.svelte';
  import VpnPortSyncMessages from '../common/VpnPortSyncMessages.svelte';
  import {
    getVpnPortSyncFlags,
    getVpnPortSyncUpdate,
    shouldSyncPort,
  } from '../common/vpnPortSync.js';

  let {
    clients,
    clientVersions,
    selectedClient = $bindable(),
    selectedClientVersion = $bindable(),
    port,
    vpnPortSyncVisible = false,
    currentForwardedPort = null,
    vpnPortSyncEnabled = true,
    networkStatusConfigured = true,
    networkStatusError = null,
    vpnPortSync = $bindable(),
    uploadRate = $bindable(),
    downloadRate = $bindable(),
    completionPercent,
    initialUploaded,
    updateIntervalSeconds = $bindable(),
    scrapeInterval,
    randomizeRates = $bindable(),
    randomRangePercent = $bindable(),
    idleWhenNoLeechers,
    idleWhenNoSeeders,
    progressiveRatesEnabled = $bindable(),
    targetUploadRate = $bindable(),
    targetDownloadRate = $bindable(),
    progressiveDurationHours = $bindable(),
    isRunning,
    onRefreshClientVersions = null,
    isRefreshingClientVersions = false,
    onUpdate,
  } = $props();

  // Locally validated inputs keep their own draft state while editing.
  let localPort = $state(6881);
  let localCompletionPercent = $state(0);
  let localInitialUploaded = $state(0);
  let localScrapeInterval = $state(60);

  // Track if we're currently editing to prevent external updates from interfering
  let isEditing = $state(false);

  // Update local draft state when props change (only when not actively editing)
  $effect(() => {
    if (!isEditing) {
      localPort =
        vpnPortSyncVisible && vpnPortSync && vpnPortSyncEnabled && currentForwardedPort
          ? currentForwardedPort
          : port;
      localCompletionPercent = roundPercent(completionPercent);
      localInitialUploaded = initialUploaded;
      localScrapeInterval = scrapeInterval;
    }
  });

  $effect(() => {
    if (
      shouldSyncPort({
        visible: vpnPortSyncVisible,
        synced: vpnPortSync,
        enabled: vpnPortSyncEnabled,
        port: localPort,
        forwarded: currentForwardedPort,
      })
    ) {
      localPort = currentForwardedPort;
    }
  });

  const vpnFlags = $derived(
    getVpnPortSyncFlags({
      visible: vpnPortSyncVisible,
      enabled: vpnPortSyncEnabled,
      configured: networkStatusConfigured,
      error: networkStatusError,
      synced: vpnPortSync,
      isRunning,
    })
  );

  // Helper to call onUpdate
  function updateValue(key, value) {
    if (onUpdate) {
      onUpdate({ [key]: value });
    }
  }

  function updateValues(values) {
    if (onUpdate) {
      onUpdate(values);
    }
  }

  let latestVersion = $derived(clientVersions[selectedClient]?.[0] ?? null);
  let versionOutdated = $derived(Boolean(latestVersion && selectedClientVersion !== latestVersion));
  let refreshError = $state('');

  async function refreshVersions() {
    if (!onRefreshClientVersions || isRefreshingClientVersions) return;

    refreshError = '';
    const error = await onRefreshClientVersions();
    if (error) refreshError = error;
  }

  function useLatestVersion() {
    if (!latestVersion || isRunning) return;

    selectedClientVersion = latestVersion;
    updateValue('selectedClientVersion', latestVersion);
  }

  // Validation constants
  const PORT_MIN = 1024;
  const PORT_MAX = 65535;
  const COMPLETION_MIN = 0;
  const COMPLETION_MAX = 100;
  const SCRAPE_INTERVAL_MIN = 10;
  const SCRAPE_INTERVAL_MAX = 3600;

  // Validate and sanitize port value
  function validatePort(value) {
    const parsed = parseInt(value, 10);
    if (isNaN(parsed) || parsed < PORT_MIN) {
      return PORT_MIN;
    }
    if (parsed > PORT_MAX) {
      return PORT_MAX;
    }
    return parsed;
  }

  // Validate and sanitize completion percent value
  function validateCompletionPercent(value) {
    const parsed = parseFloat(value);
    if (isNaN(parsed) || parsed < COMPLETION_MIN) {
      return COMPLETION_MIN;
    }
    if (parsed > COMPLETION_MAX) {
      return COMPLETION_MAX;
    }
    return parsed;
  }

  // Handle port input - only update if it's a valid number
  function handlePortInput() {
    const parsed = parseInt(localPort, 10);
    if (!isNaN(parsed)) {
      updateValue('port', parsed);
    }
  }

  // Handle port blur - validate and fix invalid values
  function handlePortBlur() {
    const validPort = validatePort(localPort);
    if (validPort !== localPort) {
      localPort = validPort;
      updateValue('port', validPort);
    }
    isEditing = false;
  }

  // Handle completion percent input
  function handleCompletionPercentInput() {
    const parsed = parseFloat(localCompletionPercent);
    if (!isNaN(parsed)) {
      updateValue('completionPercent', parsed);
    }
  }

  // Handle completion percent blur - validate and fix invalid values
  function handleCompletionPercentBlur() {
    const validPercent = validateCompletionPercent(localCompletionPercent);
    if (validPercent !== localCompletionPercent) {
      localCompletionPercent = validPercent;
      updateValue('completionPercent', validPercent);
    }
    isEditing = false;
  }

  function validateScrapeInterval(value) {
    const parsed = parseInt(value, 10);
    if (isNaN(parsed) || parsed < SCRAPE_INTERVAL_MIN) {
      return SCRAPE_INTERVAL_MIN;
    }
    if (parsed > SCRAPE_INTERVAL_MAX) {
      return SCRAPE_INTERVAL_MAX;
    }
    return parsed;
  }

  function handleScrapeIntervalInput() {
    const parsed = parseInt(localScrapeInterval, 10);
    if (!isNaN(parsed) && parsed >= SCRAPE_INTERVAL_MIN) {
      updateValue('scrapeInterval', parsed);
    }
  }

  function handleScrapeIntervalBlur() {
    const valid = validateScrapeInterval(localScrapeInterval);
    if (valid !== localScrapeInterval) {
      localScrapeInterval = valid;
      updateValue('scrapeInterval', valid);
    }
    isEditing = false;
  }

  // Focus/blur handlers to track editing state
  function handleFocus() {
    isEditing = true;
  }

  function handleBlur() {
    isEditing = false;
  }

  function handleVpnPortSyncChange(checked) {
    if (checked && vpnFlags.blocked) {
      return;
    }

    vpnPortSync = checked;
    const updates = getVpnPortSyncUpdate(checked, currentForwardedPort);

    if (updates.port !== undefined) {
      localPort = updates.port;
      updateValues(updates);
      return;
    }

    updateValue('vpnPortSync', checked);
  }

  // The spread is shown under the rate it changes
  function rateNote(rate) {
    if (!randomizeRates || !(rate > 0)) return '';
    const spread = rate * (randomRangePercent / 100);
    return `Varies ${(rate - spread).toFixed(0)}–${(rate + spread).toFixed(0)} KB/s`;
  }

  const NO_DOWNLOAD = 'No effect at 100% completion';
  let isComplete = $derived(localCompletionPercent >= 100);
  let downloadNote = $derived(
    downloadRate > 0 && isComplete ? NO_DOWNLOAD : rateNote(downloadRate)
  );
</script>

{#snippet heading(Icon, title)}
  <h3
    id="config-{title.split(' ')[0].toLowerCase()}"
    class="mb-2 flex items-center gap-2 text-xs font-semibold text-foreground"
  >
    <Icon size={14} class="text-muted-foreground" aria-hidden="true" />
    {title}
  </h3>
{/snippet}

{#snippet toggle(id, label, help, checked, onchange, disabled = isRunning)}
  <div class="flex h-8 items-center gap-2">
    <Switch
      {id}
      aria-describedby="{id}-help"
      {checked}
      {disabled}
      onchange={event => onchange(event.currentTarget.checked)}
    />
    <label for={id} class="text-xs text-foreground">{label}</label>
    <InlineHelp id="{id}-help" text={help} />
  </div>
{/snippet}

{#snippet slider(props)}
  <div class="flex h-8 grow basis-44 items-center gap-3">
    <input
      type="range"
      {...props}
      disabled={isRunning}
      class="h-1.5 min-w-0 flex-1 cursor-pointer appearance-none accent-primary disabled:cursor-not-allowed disabled:opacity-50"
      style:background="linear-gradient(to right, var(--color-primary) {((props.value - props.min) /
        (props.max - props.min)) *
        100}%, var(--color-border) 0)"
    />
    <span class="min-w-[7ch] text-right text-xs tabular-nums text-foreground" aria-hidden="true">
      {props['aria-valuetext']}
    </span>
  </div>
{/snippet}

{#snippet rateField(id, label, value, note, onchange)}
  <SettingField {id} {label} {note}>
    {#snippet children(describedBy)}
      <NumberStepper
        {id}
        label={label.toLowerCase()}
        {describedBy}
        bind:value={() => value, onchange}
        unit="KB/s"
        step={50}
        disabled={isRunning}
        onfocus={handleFocus}
        onblur={handleBlur}
      />
    {/snippet}
  </SettingField>
{/snippet}

<Card>
  <div class="flex min-h-8 items-center gap-2 border-b border-border px-2.5">
    <Settings size={13} class="text-muted-foreground" />
    <h2 class="flex-1 text-xs font-semibold text-foreground">Configuration</h2>
    {#if isRunning}
      <span class="text-xs text-muted-foreground">Stop the instance to edit</span>
    {/if}
  </div>

  <div class="@container divide-y divide-border px-3 [&>section]:py-3">
    <section aria-labelledby="config-client">
      {@render heading(MonitorDown, 'Client')}
      <div class="grid grid-cols-2 gap-x-3 gap-y-2">
        <SettingField id="client" label="Client type">
          <ClientSelect
            id="client"
            label="Client type"
            {clients}
            bind:value={selectedClient}
            disabled={isRunning}
            onchange={() => updateValue('selectedClient', selectedClient)}
          />
        </SettingField>
        <SettingField id="clientVersion" label="Version">
          <div class="flex gap-2">
            <VersionSelect
              id="clientVersion"
              label="Version"
              describedBy="clientVersion-status"
              class="min-w-0 flex-1"
              versions={clientVersions[selectedClient] || []}
              bind:value={selectedClientVersion}
              disabled={isRunning}
              onchange={() => updateValue('selectedClientVersion', selectedClientVersion)}
            />
            <Button
              variant="outline"
              size="icon"
              class="h-8 w-8 shrink-0"
              aria-label="Refresh client versions"
              title="Refresh client versions"
              disabled={isRefreshingClientVersions || !onRefreshClientVersions}
              onclick={refreshVersions}
            >
              <RefreshCw size={12} class={isRefreshingClientVersions ? 'animate-spin' : ''} />
            </Button>
          </div>
          <div id="clientVersion-status" class="text-xs">
            {#if versionOutdated}
              <div class="mt-1 flex flex-wrap justify-between gap-x-2 text-muted-foreground">
                <span>Latest: {latestVersion}</span>
                {#if isRunning}
                  <span>Stop to update</span>
                {:else}
                  <button
                    type="button"
                    class="cursor-pointer font-medium text-primary hover:underline"
                    onclick={useLatestVersion}
                  >
                    Use latest
                  </button>
                {/if}
              </div>
            {/if}
            {#if refreshError}
              <p role="alert" class="mt-1 text-stat-danger">{refreshError}</p>
            {/if}
          </div>
        </SettingField>
        <SettingField
          id="port"
          label="Port"
          help="The port announced to trackers, from 1024 to 65535."
        >
          {#snippet children(describedBy)}
            <Input
              id="port"
              type="number"
              aria-describedby={describedBy}
              bind:value={localPort}
              disabled={isRunning || vpnFlags.useSyncedPort}
              min="1024"
              max="65535"
              class={cn(
                'tabular-nums',
                vpnFlags.useSyncedPort &&
                  currentForwardedPort &&
                  'border-stat-upload/50 bg-stat-upload/10 text-stat-upload [appearance:textfield] disabled:opacity-100'
              )}
              onfocus={handleFocus}
              onblur={handlePortBlur}
              oninput={handlePortInput}
            />
          {/snippet}
        </SettingField>
        {#if vpnPortSyncVisible}
          <div class="self-end">
            {@render toggle(
              'vpn-port-sync',
              'Sync with VPN',
              'Follow the port forwarded by Gluetun.',
              vpnPortSync,
              handleVpnPortSyncChange,
              vpnFlags.disableToggle
            )}
          </div>
          {#if !(vpnFlags.useSyncedPort && currentForwardedPort)}
            <div class="col-span-2 -mt-1 empty:hidden">
              <VpnPortSyncMessages
                variant="config"
                visible={vpnPortSyncVisible}
                configured={networkStatusConfigured}
                enabled={vpnPortSyncEnabled}
                unavailable={vpnFlags.unavailable}
                synced={vpnFlags.useSyncedPort}
                checked={vpnPortSync}
                forwarded={currentForwardedPort}
              />
            </div>
          {/if}
        {/if}
      </div>
    </section>

    <section aria-labelledby="config-transfer">
      {@render heading(ArrowUpDown, 'Transfer rates')}
      <div class="grid grid-cols-2 gap-x-3">
        {@render rateField('upload', 'Upload', uploadRate, rateNote(uploadRate), value => {
          uploadRate = value;
          updateValue('uploadRate', value);
        })}
        {@render rateField('download', 'Download', downloadRate, downloadNote, value => {
          downloadRate = value;
          updateValue('downloadRate', value);
        })}
      </div>
      <div class="mt-2 flex flex-wrap gap-x-6">
        {@render toggle(
          'randomize',
          'Randomize rates',
          'Vary both rates around the values above, so they look realistic.',
          randomizeRates,
          checked => {
            randomizeRates = checked;
            updateValue('randomizeRates', checked);
          }
        )}
        {#if randomizeRates}
          {@render slider({
            id: 'randomRange',
            ...VARIANCE_PERCENT,
            value: randomRangePercent,
            'aria-label': 'Variance',
            'aria-valuetext': `±${randomRangePercent}%`,
            oninput: event => {
              randomRangePercent = event.currentTarget.valueAsNumber;
              updateValue('randomRangePercent', randomRangePercent);
            },
          })}
        {/if}
      </div>
      {@render toggle(
        'progressive-enabled',
        'Progressive rates',
        'Start at the rates above, move steadily to the targets, then stay there.',
        progressiveRatesEnabled,
        checked => {
          progressiveRatesEnabled = checked;
          updateValue('progressiveRatesEnabled', checked);
        }
      )}
      {#if progressiveRatesEnabled}
        <div class="mt-1 mb-2 border border-border p-2.5">
          <div class="mb-1 flex flex-wrap items-center gap-x-3">
            <label for="progressiveDuration" class="text-xs text-muted-foreground">
              Reach targets after
            </label>
            {@render slider({
              id: 'progressiveDuration',
              ...PROGRESSIVE_HOURS,
              value: progressiveDurationHours,
              'aria-valuetext': `${progressiveDurationHours} ${progressiveDurationHours === 1 ? 'hour' : 'hours'}`,
              oninput: event => {
                progressiveDurationHours = event.currentTarget.valueAsNumber;
                updateValue('progressiveDurationHours', progressiveDurationHours);
              },
            })}
          </div>
          <div class="grid grid-cols-2 gap-x-3">
            <div class="min-w-0">
              {@render rateField('targetUpload', 'Target upload', targetUploadRate, '', value => {
                targetUploadRate = value;
                updateValue('targetUploadRate', value);
              })}
              <RateRamp
                name="Upload"
                start={uploadRate}
                target={targetUploadRate}
                hours={progressiveDurationHours}
                color="text-stat-upload"
              />
            </div>
            <div class="min-w-0">
              {@render rateField(
                'targetDownload',
                'Target download',
                targetDownloadRate,
                isComplete ? NO_DOWNLOAD : '',
                value => {
                  targetDownloadRate = value;
                  updateValue('targetDownloadRate', value);
                }
              )}
              {#if !isComplete}
                <RateRamp
                  name="Download"
                  start={downloadRate}
                  target={targetDownloadRate}
                  hours={progressiveDurationHours}
                  color="text-stat-download"
                />
              {/if}
            </div>
          </div>
        </div>
      {/if}
      <div class="grid gap-x-3 @sm:grid-cols-2">
        {@render toggle(
          'instance-idle-leechers',
          'Idle when no leechers',
          'Stop uploading while nobody is downloading.',
          idleWhenNoLeechers,
          checked => updateValue('idleWhenNoLeechers', checked)
        )}
        {@render toggle(
          'instance-idle-seeders',
          'Idle when no seeders',
          'Stop downloading while nobody is seeding.',
          idleWhenNoSeeders,
          checked => updateValue('idleWhenNoSeeders', checked)
        )}
      </div>
    </section>

    <section aria-labelledby="config-initial">
      {@render heading(Clock, 'Initial state')}
      <div class="grid grid-cols-2 gap-x-3">
        <SettingField
          id="completion"
          label="Completion"
          help="How much of the torrent is already downloaded when the instance starts."
        >
          {#snippet children(describedBy)}
            <NumberStepper
              id="completion"
              label="completion"
              {describedBy}
              bind:value={localCompletionPercent}
              unit="%"
              max={100}
              step={5}
              disabled={isRunning}
              onfocus={handleFocus}
              onblur={handleCompletionPercentBlur}
              oninput={handleCompletionPercentInput}
            />
          {/snippet}
        </SettingField>
        <SettingField id="initialUp" label="Already uploaded">
          <NumberStepper
            id="initialUp"
            label="already uploaded"
            bind:value={localInitialUploaded}
            unit="MB"
            step={100}
            disabled={isRunning}
            onfocus={handleFocus}
            onblur={handleBlur}
            oninput={() => updateValue('initialUploaded', Math.round(localInitialUploaded || 0))}
          />
        </SettingField>
      </div>
    </section>

    <section aria-labelledby="config-timing">
      {@render heading(Timer, 'Timing')}
      <div class="grid grid-cols-2 gap-x-3">
        <SettingField
          id="updateInterval"
          label="Refresh interval"
          help="How often the stats update, from 1 to 300 seconds."
        >
          {#snippet children(describedBy)}
            <NumberStepper
              id="updateInterval"
              label="refresh interval"
              {describedBy}
              bind:value={updateIntervalSeconds}
              unit="sec"
              min={1}
              max={300}
              disabled={isRunning}
              onfocus={handleFocus}
              onblur={handleBlur}
              oninput={() => updateValue('updateIntervalSeconds', updateIntervalSeconds)}
            />
          {/snippet}
        </SettingField>
        <SettingField
          id="scrapeInterval"
          label="Scrape interval"
          help="How often to ask the tracker for peer counts, from 10 to 3600 seconds."
        >
          {#snippet children(describedBy)}
            <NumberStepper
              id="scrapeInterval"
              label="scrape interval"
              {describedBy}
              bind:value={localScrapeInterval}
              unit="sec"
              min={10}
              max={3600}
              step={10}
              disabled={isRunning}
              onfocus={handleFocus}
              onblur={handleScrapeIntervalBlur}
              oninput={handleScrapeIntervalInput}
            />
          {/snippet}
        </SettingField>
      </div>
    </section>
  </div>
</Card>
