<script>
  import { setContext } from 'svelte';
  import { api } from '$lib/api.js';
  import Button from '$lib/components/ui/button.svelte';
  import Checkbox from '$lib/components/ui/checkbox.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Label from '$lib/components/ui/label.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import RandomizationSettings from '../config/RandomizationSettings.svelte';
  import ProgressiveRateSettings from '../config/ProgressiveRateSettings.svelte';
  import GridClientConfigFields from './GridClientConfigFields.svelte';
  import OverrideSection from './OverrideSection.svelte';
  import Automation from '../workflow/Automation.svelte';
  import { impact } from '$lib/core/workflow.js';
  import VpnPortSyncMessages from '../common/VpnPortSyncMessages.svelte';
  import { getVpnPortSyncFlags, getVpnPortSyncUpdate } from '../common/vpnPortSync.js';
  import { builtInPresets } from '$lib/presets/index.js';
  import { normalizePreset, normalizePresets } from '$lib/presets/customPreset.js';
  import {
    applyPresetToBulkState,
    automationError,
    automationPreview,
    buildBulkUpdateEntries,
    createBulkEditState,
    mapServerInstance,
    sectionSummary,
    undoSection,
  } from '$lib/grid/gridBulkEdit.js';
  import { buildFakerConfig } from '$lib/core/fakerConfig.js';
  import { X } from '@lucide/svelte';

  let {
    isOpen = $bindable(false),
    selectedIds = [],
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
  let original;
  let selectedPresetId = $state('');
  let editing = $state(null);
  const issue = $derived(automationError(sections.automation));
  const flow = $derived(sections.automation.value.workflow);
  const preview = $derived(automationPreview(hydratedInstances, sections.automation.value));
  setContext('bulkAutomation', {
    get mixedTarget() {
      return preview.mixedTarget;
    },
  });
  const idleOptions = [
    { key: 'idleWhenNoLeechers', label: 'Idle when no leechers' },
    { key: 'idleWhenNoSeeders', label: 'Idle when no seeders' },
  ];

  async function stage(workflow) {
    autoEnable('automation', { workflow });
  }

  let selectedCount = $derived(selectedIds.length);
  const selection = $derived(`${selectedCount} instance${selectedCount === 1 ? '' : 's'}`);
  const changes = $derived(Object.values(sections).filter(section => section.apply).length);

  function row(key) {
    const section = sections[key];
    return {
      section,
      summary: sectionSummary(key, section, hydratedInstances[0], clients),
      useValues: key === 'automation' ? undefined : () => (section.apply = true),
      undo: () => undo(key),
    };
  }

  function show(dialog) {
    const previous = document.activeElement;
    dialog.showModal();
    return {
      destroy() {
        dialog.close();
        previous?.focus();
      },
    };
  }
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
    !loading && !issue && !saving && hydratedInstances.length > 0 && changes > 0
  );

  function applyState(state) {
    sections = state.sections;
    selectedPresetId = state.selectedPresetId;
  }

  function undo(key) {
    sections = undoSection(sections, original, key);
    selectedPresetId = '';
    saveError = '';
  }

  function autoEnable(sectionKey, updates) {
    sections[sectionKey].apply = true;
    Object.assign(sections[sectionKey].value, updates);
  }

  function close() {
    editing = null;
    isOpen = false;
    loadError = '';
    saveError = '';
  }

  async function hydrate() {
    editing = null;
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
      hydratedInstances = selectedIds.map(id => {
        const backend = byId.get(String(id));
        if (backend) return mapServerInstance(backend);
        const fallback = fallbackInstances.find(item => String(item.id) === String(id));
        if (fallback && 'workflow' in fallback) return fallback;
        throw new Error(`Could not load configuration for instance ${id}. Try again.`);
      });
      applyState(createBulkEditState(hydratedInstances));
      original = $state.snapshot(sections);
    } catch (error) {
      hydratedInstances = [];
      loadError = error.message || 'Failed to load selected instances.';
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
        preset,
        clientVersions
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
      const { entries, mergedInstances } = buildBulkUpdateEntries(
        hydratedInstances,
        sections,
        instance =>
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
  <dialog
    use:show
    aria-labelledby="grid-bulk-edit-title"
    aria-describedby="bulk-instructions"
    class="m-auto flex h-[40rem] max-h-[92dvh] w-[calc(100%-1rem)] max-w-3xl flex-col overflow-hidden rounded-xl border border-border bg-card p-0 text-card-foreground shadow-lg backdrop:bg-black/50"
    oncancel={event => {
      event.preventDefault();
      if (!saving) close();
    }}
    closedby="any"
  >
    <div class="flex shrink-0 items-start justify-between gap-2 px-3 py-2">
      <div>
        <h2 id="grid-bulk-edit-title" class="text-sm font-semibold text-foreground">
          Edit {selection}
        </h2>
        <p id="bulk-instructions" class="text-xs text-muted-foreground">
          When you apply changes, all values in each edited section update every selected instance.
        </p>
      </div>
      <button
        onclick={close}
        disabled={saving}
        class="flex shrink-0 h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        aria-label="Close dialog"
      >
        <X size={14} aria-hidden="true" />
      </button>
    </div>

    {#if !loading && hydratedInstances.length}
      <div class="flex shrink-0 items-center gap-3 px-3 pb-2">
        <Label for="bulk-preset" class="text-xs font-medium">Preset</Label>
        <Select
          class="min-w-0 flex-1"
          id="bulk-preset"
          label="Preset"
          value={selectedPresetId}
          options={presetOptions}
          onchange={handlePresetChange}
          disabled={saving}
        />
      </div>
    {/if}
    <div
      class="min-h-0 flex-1 divide-y divide-border overflow-y-auto overscroll-contain border-y border-border [scrollbar-gutter:stable]"
      inert={saving}
    >
      {#if loadError}
        <div role="alert" class="p-3 text-xs text-destructive">
          {loadError}
        </div>
      {/if}

      {#if loading}
        <div role="status" class="p-3 text-xs text-muted-foreground">
          Loading selected instances…
        </div>
      {:else if hydratedInstances.length > 0}
        <OverrideSection {...row('client')} label="Client">
          <div class="p-3">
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
                  <div class="mt-1 flex items-center justify-between gap-2 text-xs">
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
                  <div class="flex items-center gap-1.5 text-xs text-muted-foreground">
                    <Checkbox
                      aria-label="VPN sync"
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

        <OverrideSection {...row('rates')} label="Transfer rates">
          <div class="p-3">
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

        <OverrideSection {...row('initial')} label="Initial state">
          <div class="grid gap-3 p-3 md:grid-cols-2">
            <div>
              <Label
                for="bulk-completion"
                class="mb-1 flex h-4 items-center text-[0.6875rem] text-muted-foreground"
              >
                Completion
              </Label>
              <div class="flex items-center gap-2">
                <Input
                  type="number"
                  id="bulk-completion"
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
                <span class="text-[0.6875rem] text-muted-foreground">%</span>
              </div>
            </div>
            <div>
              <Label
                for="bulk-uploaded"
                class="mb-1 flex h-4 items-center text-[0.6875rem] text-muted-foreground"
              >
                Already uploaded
              </Label>
              <div class="flex items-center gap-2">
                <Input
                  type="number"
                  id="bulk-uploaded"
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
                <span class="text-[0.6875rem] text-muted-foreground">MB</span>
              </div>
            </div>
          </div>
        </OverrideSection>

        <OverrideSection {...row('timing')} label="Timing">
          <div class="p-3">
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

        <OverrideSection {...row('randomization')} label="Randomization">
          <div class="p-3">
            <RandomizationSettings
              bind:enabled={sections.randomization.value.randomizeRates}
              bind:rangePercent={sections.randomization.value.randomRangePercent}
              uploadRate={sections.rates.value.uploadRate}
              downloadRate={sections.rates.value.downloadRate}
              onchange={updates => autoEnable('randomization', updates)}
            />
          </div>
        </OverrideSection>

        {#each idleOptions as { key, label } (key)}
          <div
            class="flex min-h-10 items-center gap-x-3 pl-8 pr-3 text-xs font-medium {sections[key]
              .apply
              ? 'bg-background text-primary'
              : ''}"
          >
            <label class="flex-1 cursor-pointer py-2" for="bulk-{key}">{label}</label>
            <select
              id="bulk-{key}"
              class="ml-auto h-8 cursor-pointer rounded border border-input bg-background px-2 text-xs hover:bg-muted focus-visible:ring-1 focus-visible:ring-ring"
              value={String(sections[key].value[key])}
              onchange={event => autoEnable(key, { [key]: event.currentTarget.value === 'true' })}
            >
              {#if sections[key].value[key] === undefined}
                <option value="undefined" disabled>Mixed</option>
              {/if}
              <option value="true">On</option>
              <option value="false">Off</option>
            </select>
            {#if sections[key].apply}
              <button
                type="button"
                class="cursor-pointer px-2 py-2 text-xs text-primary hover:underline focus-visible:outline-ring"
                aria-label="Undo {label}"
                onclick={() => {
                  document.getElementById(`bulk-${key}`)?.focus();
                  undo(key);
                }}
              >
                Undo
              </button>
            {/if}
          </div>
        {/each}
        <OverrideSection {...row('progressive')} label="Progressive rates">
          <div class="p-3">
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

        <OverrideSection {...row('automation')} label="Automation" error={issue}>
          <div class="p-2">
            <Automation
              instance={preview}
              save={(_, workflow) => stage(workflow)}
              edit={instance => (editing = instance)}
            />
          </div>
          {#snippet notice()}
            <div role="status" class="px-3 text-xs text-foreground sm:pl-8">
              {#if preview.mixedTarget && flow}
                <p class="pb-2">Ratio targets vary across selected instances.</p>
              {/if}
              {#if sections.automation.apply && !issue}
                {#if flow}
                  {@const risk = impact(flow)}
                  {#if risk.instance}<p class="pb-2">This workflow deletes instances.</p>{/if}
                  {#if risk.file}<p class="pb-2">
                      This workflow deletes watch-folder .torrent files.
                    </p>{/if}
                {:else}
                  <p class="pb-2">This will clear workflows and stop rules for {selection}.</p>
                {/if}
              {/if}
            </div>
          {/snippet}
        </OverrideSection>
      {/if}
    </div>

    {#if saveError}
      <p role="alert" class="px-3 pt-2 text-xs text-destructive">{saveError}</p>
    {/if}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 px-3 py-2">
      <p role="status" class="text-xs text-muted-foreground">
        {changes} change{changes === 1 ? '' : 's'} · {selection}
      </p>
      <div class="ml-auto flex items-center gap-2">
        <Button onclick={close} disabled={saving} size="sm" variant="secondary">
          {#snippet children()}Cancel{/snippet}
        </Button>
        <Button onclick={handleApply} size="sm" disabled={!canSubmit}>
          {#snippet children()}
            {#if saving}
              Applying…
            {:else}
              Apply changes
            {/if}
          {/snippet}
        </Button>
      </div>
    </div>
    {#if editing}
      {#await import('../workflow/Workflow.svelte') then module}
        <module.default instance={editing} count={0} save={stage} close={() => (editing = null)} />
      {:catch error}
        <p role="alert" class="fixed inset-x-0 top-0 z-[90] bg-card p-4">
          Could not load workflow editor: {String(error)}
          <button onclick={() => (editing = null)}>Dismiss</button>
        </p>
      {/await}
    {/if}
  </dialog>
{/if}
