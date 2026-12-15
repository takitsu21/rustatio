<script>
  import Card from '$lib/components/ui/card.svelte';
  import Label from '$lib/components/ui/label.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Checkbox from '$lib/components/ui/checkbox.svelte';
  import InlineHelp from '$lib/components/common/InlineHelp.svelte';
  import { cn } from '$lib/core/utils.js';
  import {
    Settings,
    ArrowUpDown,
    Clock,
    Timer,
    Upload,
    Download,
    Lock,
    RefreshCw,
  } from '@lucide/svelte';
  import ClientIcon from './ClientIcon.svelte';
  import ClientSelect from './ClientSelect.svelte';
  import VersionSelect from './VersionSelect.svelte';
  import RandomizationSettings from './RandomizationSettings.svelte';
  import ProgressiveRateSettings from './ProgressiveRateSettings.svelte';

  let {
    clients,
    clientVersions,
    selectedClient,
    selectedClientVersion,
    port,
    vpnPortSyncVisible = false,
    currentForwardedPort = null,
    vpnPortSyncEnabled = true,
    networkStatusConfigured = true,
    networkStatusError = null,
    vpnPortSync,
    uploadRate,
    downloadRate,
    completionPercent,
    initialUploaded,
    updateIntervalSeconds,
    scrapeInterval,
    randomizeRates,
    randomRangePercent,
    progressiveRatesEnabled,
    targetUploadRate,
    targetDownloadRate,
    progressiveDurationHours,
    isRunning,
    onRefreshClientVersions = null,
    isRefreshingClientVersions = false,
    onUpdate,
  } = $props();

  // Local state for form values (defaults match createDefaultInstance)
  let localSelectedClient = $state('qbittorrent');
  let localSelectedClientVersion = $state(null);
  let localPort = $state(6881);
  let localVpnPortSync = $state(false);
  let localUploadRate = $state(50);
  let localDownloadRate = $state(100);
  let localCompletionPercent = $state(0);
  let localInitialUploaded = $state(0);
  let localUpdateIntervalSeconds = $state(5);
  let localScrapeInterval = $state(60);
  let localRandomizeRates = $state(true);
  let localRandomRangePercent = $state(20);
  let localProgressiveRatesEnabled = $state(false);
  let localTargetUploadRate = $state(100);
  let localTargetDownloadRate = $state(200);
  let localProgressiveDurationHours = $state(1);

  // Track if we're currently editing to prevent external updates from interfering
  let isEditing = $state(false);

  // Update local state when props change (only when not actively editing)
  $effect(() => {
    if (!isEditing) {
      localSelectedClient = selectedClient;
      localSelectedClientVersion = selectedClientVersion;
      localVpnPortSync = vpnPortSyncVisible ? (vpnPortSync ?? false) : false;
      localPort =
        vpnPortSyncVisible && localVpnPortSync && vpnPortSyncEnabled && currentForwardedPort
          ? currentForwardedPort
          : port;
      localUploadRate = uploadRate;
      localDownloadRate = downloadRate;
      localCompletionPercent = completionPercent;
      localInitialUploaded = initialUploaded;
      localUpdateIntervalSeconds = updateIntervalSeconds;
      localScrapeInterval = scrapeInterval;
      localRandomizeRates = randomizeRates;
      localRandomRangePercent = randomRangePercent;
      localProgressiveRatesEnabled = progressiveRatesEnabled;
      localTargetUploadRate = targetUploadRate;
      localTargetDownloadRate = targetDownloadRate;
      localProgressiveDurationHours = progressiveDurationHours;
    }
  });

  $effect(() => {
    if (
      vpnPortSyncVisible &&
      localVpnPortSync &&
      vpnPortSyncEnabled &&
      currentForwardedPort &&
      localPort !== currentForwardedPort
    ) {
      localPort = currentForwardedPort;
    }
  });

  let networkStatusUnavailable = $derived(networkStatusError === 'unavailable');
  let vpnPortSyncBlocked = $derived(
    !networkStatusConfigured || !vpnPortSyncEnabled || networkStatusUnavailable
  );
  let useSyncedPort = $derived(
    vpnPortSyncVisible && localVpnPortSync && networkStatusConfigured && vpnPortSyncEnabled
  );
  let disableVpnPortSyncToggle = $derived(isRunning || (vpnPortSyncBlocked && !localVpnPortSync));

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

  let latestVersion = $derived(clientVersions[localSelectedClient]?.[0] ?? null);
  let versionOutdated = $derived(
    Boolean(latestVersion && localSelectedClientVersion !== latestVersion)
  );
  let refreshError = $state('');

  async function refreshVersions() {
    if (!onRefreshClientVersions || isRefreshingClientVersions) return;

    refreshError = '';
    const error = await onRefreshClientVersions();
    if (error) refreshError = error;
  }

  function useLatestVersion() {
    if (!latestVersion || isRunning) return;

    localSelectedClientVersion = latestVersion;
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
    if (checked && vpnPortSyncBlocked) {
      return;
    }

    localVpnPortSync = checked;

    if (checked && currentForwardedPort) {
      localPort = currentForwardedPort;
      updateValues({
        vpnPortSync: checked,
        port: currentForwardedPort,
      });
      return;
    }

    updateValue('vpnPortSync', checked);
  }
</script>

<Card>
  <div class="flex h-8 items-center gap-2 border-b border-border px-2.5">
    <Settings size={13} class="text-muted-foreground" />
    <span
      class="flex-1 text-[0.625rem] font-semibold uppercase tracking-[0.16em] text-muted-foreground"
    >
      Configuration
    </span>
  </div>

  <div class="space-y-3 p-2.5">
    <!-- Client Settings -->
    <div>
      <div
        class="mb-2 flex items-center gap-2 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
      >
        <ClientIcon clientId={localSelectedClient} size={14} />
        <span>Client</span>
        <button
          type="button"
          class="ml-auto rounded p-0.5 text-muted-foreground transition-colors hover:text-foreground disabled:opacity-50"
          aria-label="Refresh client versions"
          title="Refresh client versions"
          disabled={isRefreshingClientVersions || !onRefreshClientVersions}
          onclick={refreshVersions}
        >
          <RefreshCw size={12} />
        </button>
      </div>
      {#if refreshError}
        <p class="mb-2 text-[0.6875rem] text-amber-400" role="alert">{refreshError}</p>
      {/if}
      <div class="border border-border bg-background p-2.5">
        <div class="grid grid-cols-3 gap-3">
          <div>
            <Label
              for="client"
              class="mb-1 block text-[0.625rem] uppercase tracking-wider text-muted-foreground"
            >
              Type
            </Label>
            <ClientSelect
              {clients}
              bind:value={localSelectedClient}
              disabled={isRunning}
              onchange={() => updateValue('selectedClient', localSelectedClient)}
            />
          </div>
          <div>
            <Label
              for="clientVersion"
              class="mb-1 block text-[0.625rem] uppercase tracking-wider text-muted-foreground"
            >
              Version
            </Label>
            <VersionSelect
              versions={clientVersions[localSelectedClient] || []}
              bind:value={localSelectedClientVersion}
              disabled={isRunning}
              onchange={() => updateValue('selectedClientVersion', localSelectedClientVersion)}
            />
            {#if versionOutdated}
              <div class="mt-1 flex items-center justify-between gap-2 text-[0.6875rem]">
                <span class="text-muted-foreground">Latest: {latestVersion}</span>
                {#if isRunning}
                  <span class="text-muted-foreground">Stop to update</span>
                {:else}
                  <button
                    type="button"
                    class="font-medium text-primary hover:underline"
                    onclick={useLatestVersion}
                  >
                    Use latest
                  </button>
                {/if}
              </div>
            {/if}
          </div>
          <div>
            <div class="mb-1.5 flex items-center justify-between gap-2">
              <Label for="port" class="text-xs text-muted-foreground">Port</Label>
              {#if vpnPortSyncVisible}
                <div class="flex items-center gap-1.5 text-[0.6875rem] text-muted-foreground">
                  <Checkbox
                    id="vpn-port-sync"
                    bind:checked={localVpnPortSync}
                    disabled={disableVpnPortSyncToggle}
                    onchange={handleVpnPortSyncChange}
                  />
                  <Label for="vpn-port-sync" class="cursor-pointer flex items-center gap-1">
                    <Lock size={11} /> VPN sync
                  </Label>
                  <InlineHelp text="Use Gluetun's current forwarded port when available." />
                </div>
              {/if}
            </div>
            <Input
              id="port"
              type="number"
              bind:value={localPort}
              disabled={isRunning || useSyncedPort}
              min="1024"
              max="65535"
              class={cn(
                'h-8 tabular-nums transition-colors',
                useSyncedPort &&
                  'border-stat-upload/50 bg-stat-upload/10 text-stat-upload placeholder:text-stat-upload/60',
                useSyncedPort &&
                  currentForwardedPort &&
                  'ring-1 ring-stat-upload/30 focus-visible:ring-stat-upload'
              )}
              onfocus={handleFocus}
              onblur={handlePortBlur}
              oninput={handlePortInput}
            />
            {#if vpnPortSyncVisible && !networkStatusConfigured}
              <p class="mt-1 text-[0.6875rem] text-amber-400">No VPN configured.</p>
            {:else if vpnPortSyncVisible && useSyncedPort && currentForwardedPort}
              <p class="mt-1 text-[0.6875rem] text-foreground/80">
                Current forwarded port: <span class="font-mono">{currentForwardedPort}</span>
              </p>
            {:else if vpnPortSyncVisible && !vpnPortSyncEnabled && localVpnPortSync}
              <p class="mt-1 text-[0.6875rem] text-amber-400">
                VPN sync is disabled on the server. Uncheck it for this instance or set
                <span class="font-mono">VPN_PORT_SYNC=on</span> and restart Rustatio.
              </p>
            {:else if vpnPortSyncVisible && !vpnPortSyncEnabled}
              <p class="mt-1 text-[0.6875rem] text-amber-400">
                VPN sync is disabled on the server. Set <span class="font-mono">
                  VPN_PORT_SYNC=on
                </span>
                and restart Rustatio to enable it.
              </p>
            {:else if vpnPortSyncVisible && networkStatusUnavailable}
              <p class="mt-1 text-[0.6875rem] text-amber-400">
                Gluetun status is unavailable. Check that Gluetun is running with port forwarding
                enabled.
              </p>
            {:else if vpnPortSyncVisible && useSyncedPort && !currentForwardedPort}
              <p class="mt-1 text-[0.6875rem] text-amber-400">
                Waiting for a forwarded port from Gluetun. Make sure <span class="font-mono">
                  VPN_PORT_FORWARDING=on
                </span>
                is enabled and the VPN provider supports it.
              </p>
            {/if}
          </div>
        </div>
      </div>
    </div>

    <!-- Transfer Rates -->
    <div>
      <div
        class="mb-2 flex items-center gap-2 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
      >
        <ArrowUpDown size={14} />
        <span>Transfer rates</span>
      </div>
      <div class="overflow-hidden border border-border bg-background">
        <div class="grid grid-cols-2">
          <div class="p-3 border-r border-border">
            <div class="flex items-center gap-2 mb-2">
              <Upload size={14} class="text-stat-upload" />
              <span class="text-xs text-muted-foreground">Upload</span>
            </div>
            <div class="flex items-center gap-2">
              <Input
                id="upload"
                type="number"
                bind:value={localUploadRate}
                disabled={isRunning}
                min="0"
                step="0.1"
                class="flex-1 h-8 text-center tabular-nums"
                onfocus={handleFocus}
                onblur={handleBlur}
                oninput={() => updateValue('uploadRate', localUploadRate)}
              />
              <span class="text-[0.625rem] text-muted-foreground">KB/s</span>
            </div>
          </div>
          <div class="p-3">
            <div class="flex items-center gap-2 mb-2">
              <Download size={14} class="text-stat-download" />
              <span class="text-xs text-muted-foreground">Download</span>
            </div>
            <div class="flex items-center gap-2">
              <Input
                id="download"
                type="number"
                bind:value={localDownloadRate}
                disabled={isRunning}
                min="0"
                step="0.1"
                class="flex-1 h-8 text-center tabular-nums"
                onfocus={handleFocus}
                onblur={handleBlur}
                oninput={() => updateValue('downloadRate', localDownloadRate)}
              />
              <span class="text-[0.625rem] text-muted-foreground">KB/s</span>
            </div>
            {#if localDownloadRate > 0 && localCompletionPercent >= 100}
              <p class="text-[0.625rem] text-orange-500 mt-1">No effect at 100% completion</p>
            {/if}
          </div>
        </div>
      </div>
    </div>

    <!-- Initial State -->
    <div>
      <div
        class="mb-2 flex items-center gap-2 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
      >
        <Clock size={14} />
        <span>Initial state</span>
      </div>
      <div class="border border-border bg-background p-2.5">
        <div class="grid grid-cols-2 gap-3">
          <div>
            <Label
              for="completion"
              class="mb-1 block text-[0.625rem] uppercase tracking-wider text-muted-foreground"
            >
              Completion
            </Label>
            <div class="flex items-center gap-2">
              <Input
                id="completion"
                type="number"
                bind:value={localCompletionPercent}
                disabled={isRunning}
                min="0"
                max="100"
                class="flex-1 h-8 text-center tabular-nums"
                onfocus={handleFocus}
                onblur={handleCompletionPercentBlur}
                oninput={handleCompletionPercentInput}
              />
              <span class="text-[0.625rem] text-muted-foreground">%</span>
            </div>
          </div>
          <div>
            <Label
              for="initialUp"
              class="mb-1 block text-[0.625rem] uppercase tracking-wider text-muted-foreground"
            >
              Already uploaded
            </Label>
            <div class="flex items-center gap-2">
              <Input
                id="initialUp"
                type="number"
                bind:value={localInitialUploaded}
                disabled={isRunning}
                min="0"
                step="1"
                class="flex-1 h-8 text-center tabular-nums"
                onfocus={handleFocus}
                onblur={handleBlur}
                oninput={() =>
                  updateValue('initialUploaded', Math.round(localInitialUploaded || 0))}
              />
              <span class="text-[0.625rem] text-muted-foreground">MB</span>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Timing -->
    <div>
      <div
        class="mb-2 flex items-center gap-2 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
      >
        <Timer size={14} />
        <span>Timing</span>
      </div>
      <div class="border border-border bg-background p-2.5">
        <div class="grid grid-cols-2 gap-3">
          <div>
            <Label
              for="updateInterval"
              class="mb-1 block text-[0.625rem] uppercase tracking-wider text-muted-foreground"
            >
              Refresh interval
            </Label>
            <div class="flex items-center gap-2">
              <Input
                id="updateInterval"
                type="number"
                bind:value={localUpdateIntervalSeconds}
                disabled={isRunning}
                min="1"
                max="300"
                step="1"
                class="flex-1 h-8 text-center tabular-nums"
                onfocus={handleFocus}
                onblur={handleBlur}
                oninput={() => updateValue('updateIntervalSeconds', localUpdateIntervalSeconds)}
              />
              <span class="text-[0.625rem] text-muted-foreground">sec</span>
            </div>
          </div>
          <div>
            <Label
              for="scrapeInterval"
              class="mb-1 block text-[0.625rem] uppercase tracking-wider text-muted-foreground"
            >
              Scrape interval
            </Label>
            <div class="flex items-center gap-2">
              <Input
                id="scrapeInterval"
                type="number"
                bind:value={localScrapeInterval}
                disabled={isRunning}
                min="10"
                max="3600"
                step="1"
                class="flex-1 h-8 text-center tabular-nums"
                onfocus={handleFocus}
                onblur={handleScrapeIntervalBlur}
                oninput={handleScrapeIntervalInput}
              />
              <span class="text-[0.625rem] text-muted-foreground">sec</span>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Randomization -->
    <div>
      <RandomizationSettings
        bind:enabled={localRandomizeRates}
        bind:rangePercent={localRandomRangePercent}
        uploadRate={localUploadRate}
        downloadRate={localDownloadRate}
        disabled={isRunning}
        onchange={updates => {
          for (const [key, value] of Object.entries(updates)) updateValue(key, value);
        }}
      />
    </div>

    <!-- Progressive Rates -->
    <div>
      <ProgressiveRateSettings
        bind:enabled={localProgressiveRatesEnabled}
        bind:durationHours={localProgressiveDurationHours}
        bind:targetUploadRate={localTargetUploadRate}
        bind:targetDownloadRate={localTargetDownloadRate}
        uploadRate={localUploadRate}
        downloadRate={localDownloadRate}
        disabled={isRunning}
        onchange={updates => {
          for (const [key, value] of Object.entries(updates)) updateValue(key, value);
        }}
      />
    </div>
  </div>
</Card>
