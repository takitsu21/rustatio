<script>
  import { api } from '$lib/api.js';
  import BaseModal from '../common/BaseModal.svelte';
  import Button from '$lib/components/ui/button.svelte';
  import Checkbox from '$lib/components/ui/checkbox.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Label from '$lib/components/ui/label.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import RandomizationSettings from '../config/RandomizationSettings.svelte';
  import ProgressiveRateSettings from '../config/ProgressiveRateSettings.svelte';
  import StopConditionSettings from '../config/StopConditionSettings.svelte';
  import GridClientConfigFields from './GridClientConfigFields.svelte';
  import OverrideSection from './OverrideSection.svelte';
  import VpnPortSyncMessages from '../common/VpnPortSyncMessages.svelte';
  import { getVpnPortSyncFlags, getVpnPortSyncUpdate } from '../common/vpnPortSync.js';
  import { builtInPresets } from '$lib/presets/index.js';
  import { normalizePreset, normalizePresets } from '$lib/presets/customPreset.js';
  import {
    applyPresetToBulkState,
    buildBulkUpdateEntries,
    createBulkEditState,
    mergeBulkSectionsIntoInstance,
  } from '$lib/grid/gridBulkEdit.js';
  import { buildFakerConfig } from '$lib/core/fakerConfig.js';
  import { ArrowUpDown, Clock, LoaderCircle, Settings, Target, Timer, X } from '@lucide/svelte';

  let {
    isOpen = $bindable(false),
    selectedIds = [],
    selectedSummaries = [],
    fallbackInstances = [],
    clients = [],
    clientVersions = {},
    currentForwardedPort = null,
    vpnPortSyncVisible = false,
    vpnPortSyncEnabled = true,
    networkStatusConfigured = true,
    networkStatusError = null,
    isServerMode = false,
    onApply = async () => {},
  } = $props();

  let loading = $state(false);
  let saving = $state(false);
  let loadError = $state('');
  let saveError = $state('');
  let customPresets = $state([]);
  let hydratedInstances = $state([]);
  let sections = $state(createBulkEditState().sections);
  let selectedPresetId = $state('');

  let selectedCount = $derived(selectedIds.length);
  let allPresets = $derived([...builtInPresets, ...normalizePresets(customPresets)]);
  let presetOptions = $derived([
    { value: '', label: 'No preset' },
    ...allPresets.map(preset => ({ value: preset.id, label: preset.name })),
  ]);

  const clientSynced = $derived(Boolean(sections.client?.value?.vpnPortSync));
  const vpnFlags = $derived(
    getVpnPortSyncFlags({
      visible: vpnPortSyncVisible,
      enabled: vpnPortSyncEnabled,
      configured: networkStatusConfigured,
      error: networkStatusError,
      synced: clientSynced,
    })
  );

  let canSubmit = $derived(
    !loading &&
      !saving &&
      hydratedInstances.length > 0 &&
      Object.values(sections).some(section => section.apply)
  );

  function applyState(state) {
    sections = state.sections;
    selectedPresetId = state.selectedPresetId;
  }

  function setSectionApply(sectionKey, apply) {
    sections = {
      ...sections,
      [sectionKey]: {
        ...sections[sectionKey],
        apply,
      },
    };
  }

  function updateSection(sectionKey, updates) {
    sections = {
      ...sections,
      [sectionKey]: {
        ...sections[sectionKey],
        value: {
          ...sections[sectionKey].value,
          ...updates,
        },
      },
    };
  }

  function autoEnable(sectionKey, updates) {
    const nextUpdates =
      sectionKey === 'stopConditions' &&
      ('stopAtRatioEnabled' in updates ||
        'stopAtRatio' in updates ||
        'randomizeRatio' in updates ||
        'randomRatioRangePercent' in updates)
        ? { ...updates, effectiveStopAtRatio: null }
        : updates;

    setSectionApply(sectionKey, true);
    updateSection(sectionKey, nextUpdates);
  }

  function close() {
    isOpen = false;
    loadError = '';
    saveError = '';
  }

  function mapServerInstance(serverInst) {
    const config = serverInst.config || serverInst;
    return {
      id: String(serverInst.id),
      torrent: serverInst.torrent || null,
      selectedClient: config.client_type,
      selectedClientVersion: config.client_version,
      uploadRate: config.upload_rate,
      downloadRate: config.download_rate,
      port: config.port,
      vpnPortSync: config.vpn_port_sync || false,
      completionPercent: config.completion_percent,
      initialUploaded: Math.round((config.initial_uploaded || 0) / (1024 * 1024)),
      initialDownloaded: Math.round((config.initial_downloaded || 0) / (1024 * 1024)),
      effectiveStopAtRatio: config.effective_stop_at_ratio ?? null,
      randomizeRates: config.randomize_rates,
      randomRangePercent: config.random_range_percent,
      updateIntervalSeconds: config.update_interval_seconds ?? 5,
      scrapeInterval: config.scrape_interval ?? 60,
      stopAtRatioEnabled: config.stop_at_ratio !== null,
      stopAtRatio: config.stop_at_ratio || 2.0,
      randomizeRatio: config.randomize_ratio || false,
      randomRatioRangePercent: config.random_ratio_range_percent ?? 10,
      stopAtUploadedEnabled: config.stop_at_uploaded !== null,
      stopAtUploadedGB: (config.stop_at_uploaded || 0) / (1024 * 1024 * 1024),
      stopAtDownloadedEnabled: config.stop_at_downloaded !== null,
      stopAtDownloadedGB: (config.stop_at_downloaded || 0) / (1024 * 1024 * 1024),
      stopAtSeedTimeEnabled: config.stop_at_seed_time !== null,
      stopAtSeedTimeHours: (config.stop_at_seed_time || 0) / 3600,
      idleWhenNoLeechers: config.idle_when_no_leechers || false,
      idleWhenNoSeeders: config.idle_when_no_seeders || false,
      postStopAction: config.post_stop_action || 'idle',
      progressiveRatesEnabled: config.progressive_rates || false,
      targetUploadRate: config.target_upload_rate || 100,
      targetDownloadRate: config.target_download_rate || 200,
      progressiveDurationHours: (config.progressive_duration || 3600) / 3600,
    };
  }

  function mapSummaryInstance(summary = {}) {
    return {
      id: String(summary.id),
      torrent: null,
      selectedClient: 'qbittorrent',
      selectedClientVersion: clientVersions.qbittorrent?.[0] || '5.3.0',
      uploadRate: 50,
      downloadRate: 100,
      port: 6881,
      vpnPortSync: false,
      completionPercent: summary.torrentCompletion ?? 100,
      initialUploaded: Math.round((summary.uploaded || 0) / (1024 * 1024)),
      initialDownloaded: Math.round((summary.downloaded || 0) / (1024 * 1024)),
      effectiveStopAtRatio: null,
      randomizeRates: true,
      randomRangePercent: 20,
      updateIntervalSeconds: 5,
      scrapeInterval: 60,
      stopAtRatioEnabled: false,
      stopAtRatio: 2.0,
      randomizeRatio: false,
      randomRatioRangePercent: 10,
      stopAtUploadedEnabled: false,
      stopAtUploadedGB: 10,
      stopAtDownloadedEnabled: false,
      stopAtDownloadedGB: 10,
      stopAtSeedTimeEnabled: false,
      stopAtSeedTimeHours: 24,
      idleWhenNoLeechers: false,
      idleWhenNoSeeders: false,
      postStopAction: 'idle',
      progressiveRatesEnabled: false,
      targetUploadRate: 100,
      targetDownloadRate: 200,
      progressiveDurationHours: 1,
    };
  }

  function mapFallbackInstance(instance) {
    return {
      id: String(instance.id),
      torrent: instance.torrent || null,
      selectedClient: instance.selectedClient,
      selectedClientVersion: instance.selectedClientVersion,
      uploadRate: instance.uploadRate,
      downloadRate: instance.downloadRate,
      port: instance.port,
      vpnPortSync: instance.vpnPortSync ?? false,
      completionPercent: instance.completionPercent,
      initialUploaded: instance.initialUploaded,
      initialDownloaded: instance.initialDownloaded,
      effectiveStopAtRatio: instance.effectiveStopAtRatio ?? null,
      randomizeRates: instance.randomizeRates,
      randomRangePercent: instance.randomRangePercent,
      updateIntervalSeconds: instance.updateIntervalSeconds,
      scrapeInterval: instance.scrapeInterval,
      stopAtRatioEnabled: instance.stopAtRatioEnabled,
      stopAtRatio: instance.stopAtRatio,
      randomizeRatio: instance.randomizeRatio,
      randomRatioRangePercent: instance.randomRatioRangePercent,
      stopAtUploadedEnabled: instance.stopAtUploadedEnabled,
      stopAtUploadedGB: instance.stopAtUploadedGB,
      stopAtDownloadedEnabled: instance.stopAtDownloadedEnabled,
      stopAtDownloadedGB: instance.stopAtDownloadedGB,
      stopAtSeedTimeEnabled: instance.stopAtSeedTimeEnabled,
      stopAtSeedTimeHours: instance.stopAtSeedTimeHours,
      idleWhenNoLeechers: instance.idleWhenNoLeechers,
      idleWhenNoSeeders: instance.idleWhenNoSeeders,
      postStopAction: instance.postStopAction,
      progressiveRatesEnabled: instance.progressiveRatesEnabled,
      targetUploadRate: instance.targetUploadRate,
      targetDownloadRate: instance.targetDownloadRate,
      progressiveDurationHours: instance.progressiveDurationHours,
    };
  }

  function resolveHydratedInstance(id, byId) {
    const serverInst = byId.get(String(id));
    if (serverInst) {
      return mapServerInstance(serverInst);
    }

    const fallbackInst = fallbackInstances.find(item => String(item.id) === String(id));
    if (fallbackInst) {
      return mapFallbackInstance(fallbackInst);
    }

    return mapSummaryInstance(selectedSummaries.find(item => String(item.id) === String(id)));
  }

  async function hydrate() {
    if (!isOpen || selectedIds.length === 0) {
      hydratedInstances = [];
      applyState(createBulkEditState());
      return;
    }

    loading = true;
    loadError = '';
    saveError = '';

    try {
      customPresets = normalizePresets((await api.listCustomPresets()) || []);
      const serverInstances = (await api.listInstances()) || [];
      const byId = new Map(serverInstances.map(inst => [String(inst.id), inst]));
      hydratedInstances = selectedIds.map(id => resolveHydratedInstance(id, byId));
      applyState(createBulkEditState(hydratedInstances));
    } catch (error) {
      hydratedInstances = selectedIds.map(id => resolveHydratedInstance(id, new Map()));
      applyState(createBulkEditState(hydratedInstances));
      if (hydratedInstances.length === 0) {
        loadError = error.message || 'Failed to load selected instances.';
      }
    } finally {
      loading = false;
    }
  }

  function handlePresetChange(presetId) {
    selectedPresetId = presetId;
    if (!presetId) {
      return;
    }

    const preset = normalizePreset(allPresets.find(item => item.id === presetId));
    if (!preset) {
      return;
    }

    applyState(
      applyPresetToBulkState(
        {
          selectedPresetId,
          selectedCount,
          sections,
        },
        preset
      )
    );
  }

  async function handleApply() {
    if (!canSubmit) {
      return;
    }

    saving = true;
    saveError = '';

    try {
      const mergedInstances = hydratedInstances.map(instance =>
        mergeBulkSectionsIntoInstance(instance, sections)
      );
      const entries = buildBulkUpdateEntries(hydratedInstances, sections, instance =>
        buildFakerConfig(instance, clientVersions, {
          isServerMode,
          useCalculatedInitialDownloaded: true,
        })
      );
      await onApply(entries, mergedInstances);
      close();
    } catch (error) {
      saveError = error.message || 'Failed to apply changes.';
    } finally {
      saving = false;
    }
  }

  $effect(() => {
    if (isOpen) {
      hydrate();
    }
  });
</script>

{#if isOpen}
  <BaseModal
    bind:open={isOpen}
    onClose={close}
    titleId="grid-bulk-edit-title"
    maxWidthClass="max-w-4xl"
    panelClass="max-h-[90vh] overflow-y-auto"
  >
    <div class="flex items-center justify-between border-b border-border p-4">
      <div>
        <h2
          id="grid-bulk-edit-title"
          class="text-xs font-semibold uppercase tracking-wider text-foreground"
        >
          Edit Selected
        </h2>
        <p class="text-xs text-muted-foreground">
          Apply checked sections to {selectedCount} selected instance{selectedCount !== 1
            ? 's'
            : ''}.
        </p>
      </div>
      <button
        onclick={close}
        class="rounded p-1 hover:bg-muted bg-transparent border-0 cursor-pointer"
        aria-label="Close"
      >
        <X size={18} class="text-muted-foreground" />
      </button>
    </div>

    <div class="space-y-4 p-4">
      {#if loadError}
        <div
          class="rounded-lg border border-destructive/30 bg-destructive/10 p-3 text-sm text-destructive"
        >
          {loadError}
        </div>
      {/if}

      {#if saveError}
        <div
          class="rounded-lg border border-destructive/30 bg-destructive/10 p-3 text-sm text-destructive"
        >
          {saveError}
        </div>
      {/if}

      {#if loading}
        <div
          class="flex items-center gap-2 rounded-lg border border-border bg-muted/30 p-4 text-sm text-muted-foreground"
        >
          <LoaderCircle size={16} class="animate-spin" />
          Loading selected instance configs...
        </div>
      {:else if hydratedInstances.length > 0}
        <div class="rounded-lg border border-border bg-muted/20 p-4 space-y-2">
          <Label for="bulk-preset" class="text-sm font-medium">Preset</Label>
          <Select
            id="bulk-preset"
            label="Preset"
            value={selectedPresetId}
            options={presetOptions}
            onchange={handlePresetChange}
          />
          <p class="text-xs text-muted-foreground">
            Presets enable and fill the sections they define. Tags stay in the separate tag action.
          </p>
        </div>

        <OverrideSection
          sectionClass="relative z-10 rounded-lg border border-border"
          headerClass="rounded-t-lg"
          apply={sections.client.apply}
          mixed={sections.client.mixed}
          label="Client"
          ariaLabel="Override client settings"
          icon={Settings}
          onApplyChange={checked => setSectionApply('client', checked)}
        >
          <div class="p-4">
            <GridClientConfigFields
              {clients}
              versions={clientVersions[sections.client.value.selectedClient] || []}
              bind:selectedClient={sections.client.value.selectedClient}
              bind:selectedVersion={sections.client.value.selectedClientVersion}
              bind:port={sections.client.value.port}
              onClientChange={() =>
                autoEnable('client', {
                  selectedClient: sections.client.value.selectedClient,
                  selectedClientVersion:
                    clientVersions[sections.client.value.selectedClient]?.[0] ||
                    sections.client.value.selectedClientVersion,
                })}
              onVersionChange={() =>
                autoEnable('client', {
                  selectedClientVersion: sections.client.value.selectedClientVersion,
                })}
              portDisabled={vpnFlags.useSyncedPort}
              onPortInput={() =>
                autoEnable('client', {
                  port: parseInt(sections.client.value.port || '6881', 10) || 6881,
                })}
            >
              {#snippet versionFooter()}
                {@const latest = clientVersions[sections.client.value.selectedClient]?.[0]}
                {#if latest && sections.client.value.selectedClientVersion !== latest}
                  <div class="mt-1 flex items-center justify-between gap-2 text-[0.6875rem]">
                    <span class="text-muted-foreground">Latest: {latest}</span>
                    <button
                      type="button"
                      class="font-medium text-primary hover:underline"
                      onclick={() => {
                        autoEnable('client', { selectedClientVersion: latest });
                      }}
                    >
                      Use latest
                    </button>
                  </div>
                {/if}
              {/snippet}

              {#snippet portHeaderExtra()}
                {#if vpnPortSyncVisible}
                  <div class="flex items-center gap-1.5 text-[0.6875rem] text-muted-foreground">
                    <Checkbox
                      checked={sections.client.value.vpnPortSync}
                      disabled={vpnFlags.disableToggle}
                      onchange={checked => {
                        const updates = getVpnPortSyncUpdate(checked, currentForwardedPort);
                        autoEnable('client', updates);
                      }}
                    />
                    VPN sync
                  </div>
                {/if}
              {/snippet}

              {#snippet portFooter()}
                <VpnPortSyncMessages
                  variant="bulk"
                  visible={vpnPortSyncVisible}
                  configured={networkStatusConfigured}
                  enabled={vpnPortSyncEnabled}
                  unavailable={vpnFlags.unavailable}
                />
              {/snippet}
            </GridClientConfigFields>
          </div>
        </OverrideSection>

        <OverrideSection
          apply={sections.rates.apply}
          mixed={sections.rates.mixed}
          label="Transfer Rates"
          ariaLabel="Override transfer rates"
          icon={ArrowUpDown}
          onApplyChange={checked => setSectionApply('rates', checked)}
        >
          <div class="p-4">
            <GridClientConfigFields
              mode="rates"
              bind:uploadRate={sections.rates.value.uploadRate}
              bind:downloadRate={sections.rates.value.downloadRate}
              showUnit={true}
              onUploadInput={() =>
                autoEnable('rates', {
                  uploadRate: parseFloat(sections.rates.value.uploadRate || '0'),
                })}
              onDownloadInput={() =>
                autoEnable('rates', {
                  downloadRate: parseFloat(sections.rates.value.downloadRate || '0'),
                })}
            />
          </div>
        </OverrideSection>

        <OverrideSection
          apply={sections.initial.apply}
          mixed={sections.initial.mixed}
          label="Initial State"
          ariaLabel="Override initial state"
          icon={Clock}
          onApplyChange={checked => setSectionApply('initial', checked)}
        >
          <div class="grid gap-3 p-4 md:grid-cols-2">
            <div>
              <Label class="mb-1.5 block text-xs text-muted-foreground">Completion</Label>
              <div class="flex items-center gap-2">
                <Input
                  type="number"
                  bind:value={sections.initial.value.completionPercent}
                  min="0"
                  max="100"
                  oninput={() =>
                    autoEnable('initial', {
                      completionPercent: parseFloat(
                        sections.initial.value.completionPercent || '0'
                      ),
                    })}
                />
                <span class="text-sm text-muted-foreground">%</span>
              </div>
            </div>
            <div>
              <Label class="mb-1.5 block text-xs text-muted-foreground">Already Uploaded</Label>
              <div class="flex items-center gap-2">
                <Input
                  type="number"
                  bind:value={sections.initial.value.initialUploaded}
                  min="0"
                  step="1"
                  oninput={() =>
                    autoEnable('initial', {
                      initialUploaded: Math.round(
                        parseFloat(sections.initial.value.initialUploaded || '0')
                      ),
                    })}
                />
                <span class="text-sm text-muted-foreground">MB</span>
              </div>
            </div>
          </div>
        </OverrideSection>

        <OverrideSection
          apply={sections.timing.apply}
          mixed={sections.timing.mixed}
          label="Timing"
          ariaLabel="Override timing"
          icon={Timer}
          onApplyChange={checked => setSectionApply('timing', checked)}
        >
          <div class="p-4">
            <GridClientConfigFields
              mode="timing"
              bind:updateIntervalSeconds={sections.timing.value.updateIntervalSeconds}
              bind:scrapeInterval={sections.timing.value.scrapeInterval}
              showUnit={true}
              onRefreshInput={() =>
                autoEnable('timing', {
                  updateIntervalSeconds:
                    parseInt(sections.timing.value.updateIntervalSeconds || '5', 10) || 5,
                })}
              onScrapeInput={() =>
                autoEnable('timing', {
                  scrapeInterval: parseInt(sections.timing.value.scrapeInterval || '60', 10) || 60,
                })}
            />
          </div>
        </OverrideSection>

        <OverrideSection
          apply={sections.randomization.apply}
          mixed={sections.randomization.mixed}
          label="Randomization"
          ariaLabel="Override randomization"
          onApplyChange={checked => setSectionApply('randomization', checked)}
        >
          <div class="p-4">
            <RandomizationSettings
              bind:enabled={sections.randomization.value.randomizeRates}
              bind:rangePercent={sections.randomization.value.randomRangePercent}
              uploadRate={sections.rates.value.uploadRate}
              downloadRate={sections.rates.value.downloadRate}
              onchange={updates => autoEnable('randomization', updates)}
            />
          </div>
        </OverrideSection>

        <OverrideSection
          apply={sections.progressive.apply}
          mixed={sections.progressive.mixed}
          label="Progressive Rates"
          ariaLabel="Override progressive rates"
          onApplyChange={checked => setSectionApply('progressive', checked)}
        >
          <div class="p-4">
            <ProgressiveRateSettings
              bind:enabled={sections.progressive.value.progressiveRatesEnabled}
              bind:durationHours={sections.progressive.value.progressiveDurationHours}
              bind:targetUploadRate={sections.progressive.value.targetUploadRate}
              bind:targetDownloadRate={sections.progressive.value.targetDownloadRate}
              uploadRate={sections.rates.value.uploadRate}
              downloadRate={sections.rates.value.downloadRate}
              onchange={updates => autoEnable('progressive', updates)}
            />
          </div>
        </OverrideSection>

        <OverrideSection
          apply={sections.stopConditions.apply}
          mixed={sections.stopConditions.mixed}
          label="Stop Conditions"
          ariaLabel="Override stop conditions"
          icon={Target}
          onApplyChange={checked => setSectionApply('stopConditions', checked)}
        >
          <div class="p-4">
            <StopConditionSettings
              bind:stopAtRatioEnabled={sections.stopConditions.value.stopAtRatioEnabled}
              bind:stopAtRatio={sections.stopConditions.value.stopAtRatio}
              bind:randomizeRatio={sections.stopConditions.value.randomizeRatio}
              bind:randomRatioRangePercent={sections.stopConditions.value.randomRatioRangePercent}
              effectiveStopAtRatio={sections.stopConditions.value.effectiveStopAtRatio}
              bind:stopAtUploadedEnabled={sections.stopConditions.value.stopAtUploadedEnabled}
              bind:stopAtUploadedGB={sections.stopConditions.value.stopAtUploadedGB}
              bind:stopAtDownloadedEnabled={sections.stopConditions.value.stopAtDownloadedEnabled}
              bind:stopAtDownloadedGB={sections.stopConditions.value.stopAtDownloadedGB}
              bind:stopAtSeedTimeEnabled={sections.stopConditions.value.stopAtSeedTimeEnabled}
              bind:stopAtSeedTimeHours={sections.stopConditions.value.stopAtSeedTimeHours}
              bind:idleWhenNoLeechers={sections.stopConditions.value.idleWhenNoLeechers}
              bind:idleWhenNoSeeders={sections.stopConditions.value.idleWhenNoSeeders}
              bind:postStopAction={sections.stopConditions.value.postStopAction}
              completionPercent={sections.initial.value.completionPercent}
              onchange={updates => autoEnable('stopConditions', updates)}
            />
          </div>
        </OverrideSection>
      {/if}
    </div>

    <div class="flex items-center justify-between gap-3 border-t border-border p-4">
      <p class="text-xs text-muted-foreground">
        Only checked sections will be merged into each selected instance.
      </p>
      <div class="flex items-center gap-2">
        <Button onclick={close} size="sm" variant="secondary">
          {#snippet children()}Cancel{/snippet}
        </Button>
        <Button onclick={handleApply} size="sm" disabled={!canSubmit}>
          {#snippet children()}
            {#if saving}
              Applying...
            {:else}
              Apply Changes
            {/if}
          {/snippet}
        </Button>
      </div>
    </div>
  </BaseModal>
{/if}
