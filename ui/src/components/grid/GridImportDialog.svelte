<script>
  import { setContext } from 'svelte';
  import { library, loadError, loadLibrary } from '$lib/core/library.js';
  import { impact } from '$lib/core/workflow.js';
  import { cn } from '$lib/core/utils.js';
  import Button from '$lib/components/ui/button.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Label from '$lib/components/ui/label.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import Checkbox from '$lib/components/ui/checkbox.svelte';
  import BaseModal from '../common/BaseModal.svelte';
  import { gridActions } from '$lib/grid/gridStore.js';
  import { api, getRunMode } from '$lib/api.js';
  import FolderBrowser from './FolderBrowser.svelte';
  import { builtInPresets } from '$lib/presets/index.js';
  import { getDefaultPreset, refreshDefaultPreset } from '$lib/presets/defaultPreset.js';
  import {
    importAutomation,
    normalizePreset,
    normalizePresets,
  } from '$lib/presets/customPreset.js';
  import {
    ChevronDown,
    FileText,
    FolderOpen,
    Gauge,
    Settings,
    Timer,
    Upload,
    Workflow,
    X,
  } from '@lucide/svelte';
  import PresetIcon from '../config/PresetIcon.svelte';
  import ClientIcon from '../config/ClientIcon.svelte';
  import RandomizationSettings from '../config/RandomizationSettings.svelte';
  import ProgressiveRateSettings from '../config/ProgressiveRateSettings.svelte';
  import Automation from '../workflow/Automation.svelte';
  import GridClientConfigFields from './GridClientConfigFields.svelte';
  import VpnPortSyncMessages from '../common/VpnPortSyncMessages.svelte';
  import VpnPortSyncToggle from '../common/VpnPortSyncToggle.svelte';
  import {
    getVpnPortSyncFlags,
    getVpnPortSyncUpdate,
    shouldSyncPort,
  } from '../common/vpnPortSync.js';

  let {
    isOpen = $bindable(false),
    vpnPortSyncVisible = false,
    currentForwardedPort = null,
    vpnPortSyncEnabled = true,
    networkStatusConfigured = true,
    networkStatusError = null,
    onRefreshNetworkStatus = () => {},
  } = $props();

  const FIELD_LABEL = 'mb-1 flex h-4 items-center text-[0.6875rem] text-muted-foreground';
  const SECTION_TITLE =
    'mb-2 flex items-center gap-2 text-[0.6875rem] font-semibold text-muted-foreground';

  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  // A remote server needs the files themselves, not paths on this computer
  const isDesktop = getRunMode() === 'desktop';
  const isServer = getRunMode() === 'server';
  const isWasm = getRunMode() === 'wasm';
  const MODE_OPTIONS = [
    { value: 'seed', label: 'Seed (100% complete)' },
    { value: 'leech', label: 'Leech (0% complete)' },
    { value: 'custom', label: 'Custom' },
  ];

  // Import mode: 'files' or 'folder'
  let importMode = $state('files');

  // Folder source: 'local' (upload from browser) or 'server' (browse server filesystem)
  let folderSource = $state('local');

  // File upload state
  let selectedFiles = $state([]);
  let localFolderFiles = $state([]);
  let folderPath = $state('');
  let folderBrowserOpen = $state(false);

  // Config
  let mode = $state('seed');
  let customPercent = $state(50);
  let uploadRate = $state(50);
  let downloadRate = $state(0);
  let autoStart = $state(false);
  let staggerSecs = $state(5);
  let tagsInput = $state('');
  let updateIntervalSeconds = $state(5);
  let scrapeInterval = $state(60);

  // Client selection
  let clientTypes = $state([]);
  let selectedClient = $state('');
  let selectedVersion = $state('');
  let port = $state(6881);
  let vpnPortSync = $state(false);

  // Preset selection
  let selectedPresetId = $state('');

  // Advanced settings
  let randomizeRates = $state(true);
  let randomRangePercent = $state(20);
  let progressiveRatesEnabled = $state(false);
  let targetUploadRate = $state(500);
  let targetDownloadRate = $state(0);
  let progressiveDurationHours = $state(1);
  setContext('bulkAutomation', { mixedTarget: false });
  let presetSettings = $state({});
  let workflowChoice = $state();
  let editing = $state(null);
  const automation = $derived(importAutomation(presetSettings, $library, workflowChoice));
  const missingLibrary = $derived(!!$loadError && workflowChoice === undefined);

  async function stage(workflow) {
    workflowChoice = workflow;
  }

  let idleWhenNoLeechers = $state(false);
  let idleWhenNoSeeders = $state(false);
  let advancedOpen = $state(false);

  // Import state
  let importing = $state(false);
  let importResult = $state(null);

  // Set once the default preset was considered, so reopening a kept draft does not overwrite it
  let defaultPresetHandled = false;
  let customPresets = $state([]);
  let allPresets = $derived([...builtInPresets, ...normalizePresets(customPresets)]);

  async function loadPresetState() {
    try {
      customPresets = normalizePresets((await api.listCustomPresets()) || []);
      await refreshDefaultPreset();
    } catch (e) {
      console.warn('Failed to load presets:', e);
    }
  }

  let completionPercent = $derived(
    mode === 'seed' ? 100 : mode === 'leech' ? 0 : parseFloat(customPercent) || 50
  );

  // Folder import uses browser webkitdirectory in WASM and server local modes
  let useLocalFolderPicker = $derived(isWasm || (isServer && folderSource === 'local'));

  let clientVersions = $derived(clientTypes.find(c => c.id === selectedClient)?.versions || []);

  let showVersion = $derived(!!selectedClient && clientVersions.length > 0);

  let advancedActiveCount = $derived(
    [randomizeRates, progressiveRatesEnabled, idleWhenNoLeechers, idleWhenNoSeeders].filter(Boolean)
      .length
  );

  // Fetch client types and apply default preset on open
  $effect(() => {
    if (isOpen && clientTypes.length === 0) {
      api
        .getClientInfos()
        .then(infos => {
          clientTypes = infos || [];
        })
        .catch(() => {});
    }
    if (isOpen) {
      loadPresetState().then(() => {
        if (!isOpen || defaultPresetHandled) return;
        defaultPresetHandled = true;
        const defaultPreset = getDefaultPreset();
        if (defaultPreset && !selectedPresetId && workflowChoice === undefined) {
          applyPreset(defaultPreset);
          selectedPresetId = defaultPreset.id;
        }
      });
    }
  });

  function applyPreset(preset) {
    const s = normalizePreset(preset)?.settings || {};
    presetSettings = s;
    workflowChoice = undefined;

    if (s.uploadRate != null) uploadRate = s.uploadRate;
    if (s.downloadRate != null) downloadRate = s.downloadRate;
    if (s.port != null) port = s.port;
    if (s.vpnPortSync != null) vpnPortSync = s.vpnPortSync;
    if (s.selectedClient != null) selectedClient = s.selectedClient;
    if (s.selectedClientVersion != null) selectedVersion = s.selectedClientVersion;

    if (s.completionPercent != null) {
      if (s.completionPercent === 100) mode = 'seed';
      else if (s.completionPercent === 0) mode = 'leech';
      else {
        mode = 'custom';
        customPercent = s.completionPercent;
      }
    }

    if (s.randomizeRates != null) randomizeRates = s.randomizeRates;
    if (s.randomRangePercent != null) randomRangePercent = s.randomRangePercent;
    if (s.progressiveRatesEnabled != null) progressiveRatesEnabled = s.progressiveRatesEnabled;
    if (s.targetUploadRate != null) targetUploadRate = s.targetUploadRate;
    if (s.targetDownloadRate != null) targetDownloadRate = s.targetDownloadRate;
    if (s.progressiveDurationHours != null) progressiveDurationHours = s.progressiveDurationHours;
    if (s.idleWhenNoLeechers != null) idleWhenNoLeechers = s.idleWhenNoLeechers;
    if (s.idleWhenNoSeeders != null) idleWhenNoSeeders = s.idleWhenNoSeeders;
    if (s.updateIntervalSeconds != null) updateIntervalSeconds = s.updateIntervalSeconds;
    if (s.scrapeInterval != null) scrapeInterval = s.scrapeInterval;
  }

  function handlePresetChange() {
    applyPreset(selectedPreset);
  }

  const presetOptions = $derived([
    { value: '', label: 'None (manual config)' },
    ...allPresets.map(preset => ({ value: preset.id, label: preset.name, icon: preset.icon })),
  ]);
  const selectedPreset = $derived(allPresets.find(p => p.id === selectedPresetId));

  async function handleFileSelect(e) {
    if (isDesktop) {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const selected = await open({
        multiple: true,
        filters: [{ name: 'Torrent', extensions: ['torrent'] }],
      });
      if (selected) {
        const paths = Array.isArray(selected) ? selected : [selected];
        selectedFiles = [
          ...selectedFiles,
          ...paths.map(p => ({ name: p.split(/[/\\]/).pop(), path: p })),
        ];
      }
    } else {
      const files = Array.from(e?.target?.files || []);
      selectedFiles = files.filter(f => f.name.endsWith('.torrent'));
    }
  }

  function handleDrop(e) {
    e.preventDefault();
    const files = Array.from(e.dataTransfer?.files || []);
    selectedFiles = [...selectedFiles, ...files.filter(f => f.name.endsWith('.torrent'))];
  }

  function handleDragOver(e) {
    e.preventDefault();
  }

  function removeFile(index) {
    selectedFiles = selectedFiles.filter((_, i) => i !== index);
  }

  function handleLocalFolderSelect(e) {
    const files = Array.from(e?.target?.files || []);
    localFolderFiles = files.filter(f => f.name.endsWith('.torrent'));
  }

  async function handleBrowseFolder() {
    if (isDesktop) {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const selected = await open({ directory: true });
      if (selected) {
        folderPath = selected;
      }
    } else if (isServer && folderSource === 'server') {
      folderBrowserOpen = true;
    }
  }

  function handleFolderSelected(path) {
    folderPath = path;
  }

  function parseNumber(value, fallback) {
    const parsed = parseFloat(value);
    return Number.isFinite(parsed) ? parsed : fallback;
  }

  const vpnFlags = $derived(
    getVpnPortSyncFlags({
      visible: vpnPortSyncVisible,
      enabled: vpnPortSyncEnabled,
      configured: networkStatusConfigured,
      error: networkStatusError,
      synced: vpnPortSync,
    })
  );

  function handleVpnPortSyncChange(checked) {
    if (!vpnPortSyncVisible) {
      return;
    }

    if (checked && vpnFlags.blocked) {
      return;
    }

    vpnPortSync = checked;
    const updates = getVpnPortSyncUpdate(checked, currentForwardedPort);
    if (updates.port !== undefined) {
      port = updates.port;
    }
  }

  $effect(() => {
    if (
      shouldSyncPort({
        visible: vpnPortSyncVisible,
        synced: vpnPortSync,
        enabled: vpnPortSyncEnabled,
        port,
        forwarded: currentForwardedPort,
      })
    ) {
      port = currentForwardedPort;
    }
  });

  function buildConfig() {
    const tags = tagsInput
      .split(',')
      .map(t => t.trim())
      .filter(Boolean);

    const resolvedUploadRate = parseNumber(uploadRate, 50);
    const resolvedDownloadRate = parseNumber(downloadRate, 0);

    const config = {
      // Import exactly the preview, even if another tab changes the default.
      overrideWorkflow: true,
      tags,
      autoStart,
      mode:
        mode === 'seed'
          ? 'seed'
          : mode === 'leech'
            ? 'leech'
            : { custom: parseFloat(customPercent) },
    };

    if (autoStart && staggerSecs > 0) {
      config.staggerStartSecs = parseInt(staggerSecs);
    }
    if (selectedClient) {
      config.clientType = selectedClient;
    }
    if (selectedVersion) {
      config.clientVersion = selectedVersion;
    }

    config.baseConfig = {
      ...$state.snapshot(automation),
      uploadRate: resolvedUploadRate,
      downloadRate: resolvedDownloadRate,
      port: parseInt(port) || 6881,
      vpnPortSync,
      selectedClient: selectedClient || undefined,
      selectedClientVersion: selectedVersion || undefined,
      completionPercent,
      randomizeRates,
      randomRangePercent: parseFloat(randomRangePercent),
      idleWhenNoLeechers,
      idleWhenNoSeeders,
      progressiveRatesEnabled,
      targetUploadRate: progressiveRatesEnabled ? parseFloat(targetUploadRate) : undefined,
      targetDownloadRate: progressiveRatesEnabled ? parseFloat(targetDownloadRate) : undefined,
      progressiveDurationHours: progressiveRatesEnabled
        ? parseFloat(progressiveDurationHours)
        : undefined,
      updateIntervalSeconds: parseInt(updateIntervalSeconds) || 5,
      scrapeInterval: parseInt(scrapeInterval) || 60,
    };

    return config;
  }

  async function handleImport() {
    importing = true;
    importResult = null;

    try {
      const config = buildConfig();
      let result;

      if (importMode === 'files') {
        if (selectedFiles.length === 0) {
          importResult = { error: 'No files selected' };
          return;
        }
        result = await gridActions.import(selectedFiles, config);
      } else if (useLocalFolderPicker) {
        if (localFolderFiles.length === 0) {
          importResult = { error: 'No .torrent files found in selected folder' };
          return;
        }
        result = await gridActions.import(localFolderFiles, config);
      } else {
        if (!folderPath.trim()) {
          importResult = { error: 'No folder path specified' };
          return;
        }
        result = await gridActions.importFolder(folderPath.trim(), config);
      }

      importResult = result;

      if (result.imported?.length > 0) {
        isOpen = false;
        resetForm();
      }
    } catch (error) {
      importResult = { error: error.message };
    } finally {
      importing = false;
    }
  }

  function resetForm() {
    defaultPresetHandled = false;
    selectedFiles = [];
    localFolderFiles = [];
    folderPath = '';
    folderSource = 'local';
    importResult = null;
    mode = 'seed';
    customPercent = 50;
    uploadRate = 50;
    downloadRate = 0;
    tagsInput = '';
    autoStart = false;
    staggerSecs = 5;
    selectedClient = '';
    selectedVersion = '';
    port = 6881;
    vpnPortSync = false;
    selectedPresetId = '';
    presetSettings = {};
    workflowChoice = undefined;
    editing = null;
    randomizeRates = true;
    randomRangePercent = 20;
    progressiveRatesEnabled = false;
    targetUploadRate = 500;
    targetDownloadRate = 0;
    progressiveDurationHours = 1;
    idleWhenNoLeechers = false;
    idleWhenNoSeeders = false;
    updateIntervalSeconds = 5;
    scrapeInterval = 60;
    advancedOpen = false;
  }

  const REFRESH_INTERVAL_MIN = 1;
  const REFRESH_INTERVAL_MAX = 300;
  const SCRAPE_INTERVAL_MIN = 10;
  const SCRAPE_INTERVAL_MAX = 3600;

  function handleRefreshIntervalBlur() {
    const parsed = parseInt(updateIntervalSeconds, 10);
    if (isNaN(parsed) || parsed < REFRESH_INTERVAL_MIN) {
      updateIntervalSeconds = REFRESH_INTERVAL_MIN;
    } else if (parsed > REFRESH_INTERVAL_MAX) {
      updateIntervalSeconds = REFRESH_INTERVAL_MAX;
    } else {
      updateIntervalSeconds = parsed;
    }
  }

  function handleScrapeIntervalBlur() {
    const parsed = parseInt(scrapeInterval, 10);
    if (isNaN(parsed) || parsed < SCRAPE_INTERVAL_MIN) {
      scrapeInterval = SCRAPE_INTERVAL_MIN;
    } else if (parsed > SCRAPE_INTERVAL_MAX) {
      scrapeInterval = SCRAPE_INTERVAL_MAX;
    } else {
      scrapeInterval = parsed;
    }
  }

  // Only Cancel and the X discard the form. Escape and backdrop clicks keep it for reopening.
  function close() {
    isOpen = false;
    resetForm();
  }
</script>

{#snippet segment(label, active, select, Icon)}
  <button
    type="button"
    class={cn(
      'flex h-7 flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-md px-2.5 text-xs font-medium transition-colors',
      active
        ? 'bg-selected text-foreground'
        : 'text-muted-foreground hover:bg-muted hover:text-foreground'
    )}
    aria-pressed={active}
    onclick={select}
  >
    {#if Icon}<Icon size={13} aria-hidden="true" />{/if}
    {label}
  </button>
{/snippet}

{#snippet presetIcon(option)}
  {#if option.icon}<PresetIcon icon={option.icon} size={14} class="shrink-0 text-primary" />{/if}
{/snippet}

{#if isOpen}
  <!-- Dialog -->
  <BaseModal
    bind:open={isOpen}
    titleId="grid-import-title"
    maxWidthClass="max-w-2xl"
    panelClass="max-h-[85vh] flex flex-col"
  >
    <!-- Header -->
    <div class="flex flex-shrink-0 items-center justify-between border-b border-border px-3 py-2">
      <div class="flex items-center gap-2">
        <Upload size={14} class="text-muted-foreground" aria-hidden="true" />
        <h2 id="grid-import-title" class="text-sm font-semibold text-foreground">
          Import torrents
        </h2>
      </div>
      <button
        onclick={close}
        class="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        aria-label="Close dialog"
      >
        <X size={14} />
      </button>
    </div>

    <!-- Body -->
    <div class="min-h-0 flex-1 divide-y divide-border overflow-y-auto px-3 [&>*]:py-3">
      <div class="space-y-2">
        <!-- Import Mode Tabs -->
        <div class="flex gap-1" role="group" aria-label="Import from">
          {@render segment('Files', importMode === 'files', () => (importMode = 'files'), Upload)}
          {@render segment(
            'Folder',
            importMode === 'folder',
            () => (importMode = 'folder'),
            FolderOpen
          )}
        </div>

        <!-- File Upload Area -->
        {#if importMode === 'files'}
          <div
            role="region"
            aria-label="Drop zone for torrent files"
            class="rounded-md border border-dashed border-input p-4 text-center transition-colors hover:border-primary/40"
            ondrop={handleDrop}
            ondragover={handleDragOver}
          >
            <Upload size={18} class="mx-auto mb-2 text-muted-foreground" aria-hidden="true" />
            <p class="mb-2 text-xs text-muted-foreground">
              {isTauri
                ? 'Choose the .torrent files to import'
                : 'Drop .torrent files here, or browse for them'}
            </p>
            {#if !isDesktop}
              <input
                type="file"
                accept=".torrent"
                multiple
                onchange={handleFileSelect}
                class="hidden"
                id="grid-file-input"
              />
            {/if}
            <Button
              size="sm"
              variant="secondary"
              class="cursor-pointer"
              onclick={isDesktop
                ? handleFileSelect
                : () => document.getElementById('grid-file-input')?.click()}
            >
              {#snippet children()}
                Browse files
              {/snippet}
            </Button>
          </div>

          {#if selectedFiles.length > 0}
            <div class="max-h-32 overflow-y-auto space-y-1">
              {#each selectedFiles as file, i (file.name + i)}
                <div
                  class="flex items-center justify-between px-2 py-1 bg-muted/50 rounded text-xs"
                >
                  <span class="flex items-center gap-1.5 truncate">
                    <FileText size={12} class="text-muted-foreground flex-shrink-0" />
                    {file.name}
                  </span>
                  <button
                    type="button"
                    aria-label={`Remove ${file.name}`}
                    onclick={() => removeFile(i)}
                    class="p-0.5 rounded hover:bg-destructive/20 bg-transparent border-0 cursor-pointer"
                  >
                    <X size={12} class="text-muted-foreground" />
                  </button>
                </div>
              {/each}
              <p class="text-xs text-muted-foreground">{selectedFiles.length} file(s) selected</p>
            </div>
          {/if}
        {:else}
          <!-- Folder source toggle (server mode only) -->
          {#if isServer}
            <div class="flex gap-1" role="group" aria-label="Folder location">
              {@render segment(
                'This computer',
                folderSource === 'local',
                () => (folderSource = 'local')
              )}
              {@render segment(
                'Server folder',
                folderSource === 'server',
                () => (folderSource = 'server')
              )}
            </div>
          {/if}

          {#if useLocalFolderPicker}
            <!-- Local folder: use webkitdirectory to select from the user's machine -->
            <div
              role="region"
              aria-label="Select a folder from your computer"
              class="rounded-md border border-dashed border-input p-4 text-center transition-colors hover:border-primary/40"
            >
              <FolderOpen size={18} class="mx-auto mb-2 text-muted-foreground" aria-hidden="true" />
              <p class="mb-2 text-xs text-muted-foreground">Select a folder from your computer</p>
              <input
                type="file"
                webkitdirectory
                multiple
                onchange={handleLocalFolderSelect}
                class="hidden"
                id="grid-local-folder-input"
              />
              <Button
                size="sm"
                variant="secondary"
                class="cursor-pointer"
                onclick={() => document.getElementById('grid-local-folder-input')?.click()}
              >
                {#snippet children()}
                  Browse folder
                {/snippet}
              </Button>
            </div>

            {#if localFolderFiles.length > 0}
              <div class="max-h-32 overflow-y-auto space-y-1">
                {#each localFolderFiles as file, i (file.name + i)}
                  <div class="flex items-center gap-1.5 px-2 py-1 bg-muted/50 rounded text-xs">
                    <FileText size={12} class="text-muted-foreground flex-shrink-0" />
                    <span class="truncate">{file.name}</span>
                  </div>
                {/each}
                <p class="text-xs text-muted-foreground">
                  {localFolderFiles.length} .torrent file(s) found
                </p>
              </div>
            {/if}
          {:else}
            <!-- Server folder or Tauri: path-based folder import -->
            <div>
              <Label for="import-folder-path" class={FIELD_LABEL}>Folder path</Label>
              <div class="flex gap-2">
                <Input
                  id="import-folder-path"
                  bind:value={folderPath}
                  placeholder="/path/to/torrents"
                  class="flex-1"
                />
                {#if isDesktop || isServer}
                  <Button variant="secondary" onclick={handleBrowseFolder}>
                    {#snippet children()}
                      Browse
                    {/snippet}
                  </Button>
                {/if}
              </div>
              <p class="text-xs text-muted-foreground mt-1">
                All .torrent files in this {isServer ? 'server ' : ''}directory will be imported
              </p>
            </div>
          {/if}
        {/if}
      </div>

      <!-- Preset and mode -->
      <div class="grid gap-3 sm:grid-cols-2">
        <div>
          <Label for="import-preset" class={FIELD_LABEL}>Preset</Label>
          <Select
            id="import-preset"
            label="Preset"
            bind:value={selectedPresetId}
            options={presetOptions}
            leading={presetIcon}
            onchange={handlePresetChange}
          />
          {#if selectedPreset?.description}
            <p class="mt-1 text-[0.6875rem] text-muted-foreground">{selectedPreset.description}</p>
          {/if}
        </div>
        <div>
          <Label for="import-mode" class={FIELD_LABEL}>Mode</Label>
          <Select id="import-mode" bind:value={mode} label="Mode" options={MODE_OPTIONS} />
          {#if mode === 'custom'}
            <Label for="import-completion" class="mt-2 {FIELD_LABEL}">Completion</Label>
            <div class="flex items-center gap-2">
              <Input
                id="import-completion"
                type="number"
                bind:value={customPercent}
                min="0"
                max="100"
              />
              <span class="text-[0.6875rem] text-muted-foreground">%</span>
            </div>
          {/if}
        </div>
      </div>

      <!-- Rates -->
      <div>
        <h3 class={SECTION_TITLE}><Gauge size={14} aria-hidden="true" />Transfer rates</h3>
        <GridClientConfigFields
          mode="rates"
          class="grid-cols-2"
          bind:uploadRate
          bind:downloadRate
          inputStep="1"
          showUnit
        />
      </div>

      <!-- Timing -->
      <div>
        <h3 class={SECTION_TITLE}><Timer size={14} aria-hidden="true" />Timing</h3>
        <GridClientConfigFields
          mode="timing"
          class="grid-cols-2"
          bind:updateIntervalSeconds
          bind:scrapeInterval
          showUnit
          onRefreshBlur={handleRefreshIntervalBlur}
          onScrapeBlur={handleScrapeIntervalBlur}
        />
      </div>

      <!-- Client Selection -->
      <div>
        <div class="mb-2 flex items-center justify-between gap-3">
          <h3 class="flex items-center gap-2 text-[0.6875rem] font-semibold text-muted-foreground">
            <ClientIcon clientId={selectedClient} size={14} />Client
          </h3>
          {#if vpnPortSyncVisible}
            <VpnPortSyncToggle
              id="grid-vpn-port-sync"
              checked={vpnPortSync}
              disabled={vpnFlags.disableToggle}
              onchange={handleVpnPortSyncChange}
              help="Imported instances will sync their announce port from Gluetun."
            />
          {/if}
        </div>
        <GridClientConfigFields
          class={showVersion ? 'grid-cols-2 sm:grid-cols-3' : 'grid-cols-2 md:grid-cols-2'}
          clients={clientTypes}
          versions={clientVersions}
          bind:selectedClient
          bind:selectedVersion
          bind:port
          {showVersion}
          portDisabled={vpnFlags.useSyncedPort}
        >
          {#snippet portFooter()}
            <VpnPortSyncMessages
              variant="import"
              visible={vpnPortSyncVisible}
              configured={networkStatusConfigured}
              enabled={vpnPortSyncEnabled}
              unavailable={vpnFlags.unavailable}
              synced={vpnFlags.useSyncedPort}
              checked={vpnPortSync}
              forwarded={currentForwardedPort}
              onRefresh={onRefreshNetworkStatus}
            />
          {/snippet}
        </GridClientConfigFields>
      </div>

      <!-- Tags and auto start -->
      <div class="space-y-3">
        <div>
          <Label for="import-tags" class={FIELD_LABEL}>Tags (comma-separated)</Label>
          <Input id="import-tags" bind:value={tagsInput} placeholder="tag1, tag2, tag3" />
        </div>
        <div class="flex min-h-8 flex-wrap items-center gap-3">
          <div class="flex items-center gap-2">
            <Checkbox bind:checked={autoStart} id="grid-auto-start" />
            <Label for="grid-auto-start" class="cursor-pointer">Start after import</Label>
          </div>
          {#if autoStart}
            <div class="flex items-center gap-2">
              <Label for="import-stagger" class="text-[0.6875rem] text-muted-foreground">
                Delay between starts
              </Label>
              <Input
                id="import-stagger"
                type="number"
                bind:value={staggerSecs}
                min="0"
                max="300"
                class="w-20"
              />
              <span class="text-[0.6875rem] text-muted-foreground">sec</span>
            </div>
          {/if}
        </div>
      </div>

      <!-- Advanced Settings (Collapsible) -->
      <div>
        <button
          type="button"
          class="flex h-7 w-full cursor-pointer items-center gap-2 rounded-md text-[0.6875rem] font-semibold text-muted-foreground transition-colors hover:text-foreground"
          onclick={() => (advancedOpen = !advancedOpen)}
          aria-expanded={advancedOpen}
        >
          <Settings size={14} aria-hidden="true" />
          Advanced settings
          {#if advancedActiveCount > 0}
            <span class="rounded-sm bg-selected px-1.5 py-0.5 font-medium text-foreground">
              {advancedActiveCount} active
            </span>
          {/if}
          <ChevronDown
            size={14}
            class="ml-auto transition-transform {advancedOpen ? 'rotate-180' : ''}"
            aria-hidden="true"
          />
        </button>

        {#if advancedOpen}
          <div class="space-y-3 pt-2">
            <RandomizationSettings
              bind:enabled={randomizeRates}
              bind:rangePercent={randomRangePercent}
              uploadRate={parseNumber(uploadRate, 50)}
              downloadRate={parseNumber(downloadRate, 0)}
            />

            <ProgressiveRateSettings
              bind:enabled={progressiveRatesEnabled}
              bind:durationHours={progressiveDurationHours}
              bind:targetUploadRate
              bind:targetDownloadRate
              uploadRate={parseNumber(uploadRate, 50)}
              downloadRate={parseNumber(downloadRate, 0)}
            />

            <div class="flex flex-wrap gap-3 text-xs">
              <Label for="import-idle-leechers" class="flex items-center gap-2">
                <Checkbox id="import-idle-leechers" bind:checked={idleWhenNoLeechers} />
                Idle when no leechers
              </Label>
              <Label for="import-idle-seeders" class="flex items-center gap-2">
                <Checkbox id="import-idle-seeders" bind:checked={idleWhenNoSeeders} />
                Idle when no seeders
              </Label>
            </div>
          </div>
        {/if}
      </div>

      <section aria-labelledby="import-automation">
        <h3
          id="import-automation"
          class="flex items-center gap-2 text-[0.6875rem] font-semibold text-muted-foreground"
        >
          <Workflow size={14} aria-hidden="true" />Automation
        </h3>
        {#if missingLibrary}
          <p role="alert" class="py-2 text-xs text-destructive">
            {$loadError}
            <button type="button" class="underline" onclick={loadLibrary}>Retry</button>
          </p>
        {/if}
        <div class="-mx-2">
          <Automation
            instance={automation}
            save={(_, workflow) => stage(workflow)}
            edit={instance => (editing = instance)}
          />
        </div>
        <div role="status" class="text-xs text-stat-ratio">
          {#if automation.workflow}
            {const risk = $derived(impact(automation.workflow))}
            {#if risk.instance}<p>This workflow deletes instances.</p>{/if}
            {#if risk.file}<p>This workflow deletes watch-folder .torrent files.</p>{/if}
          {/if}
        </div>
      </section>
    </div>

    <!-- Import Result -->
    {#if importResult}
      <div
        role={importResult.error ? 'alert' : 'status'}
        class={cn(
          'max-h-40 flex-shrink-0 overflow-y-auto border-t border-border px-3 py-2 text-xs',
          importResult.error
            ? 'bg-destructive/10 text-destructive'
            : 'bg-stat-upload/10 text-stat-upload'
        )}
      >
        {#if importResult.error}
          {importResult.error}
        {:else}
          {importResult.imported?.length || 0} torrent(s) imported successfully
          {#if importResult.duplicates?.length > 0}
            <div class="mt-1 text-xs text-stat-ratio">
              {importResult.duplicates.length} duplicate(s) skipped:
              {#each importResult.duplicates.slice(0, 3) as duplicate, idx (idx)}
                <div>{duplicate}</div>
              {/each}
              {#if importResult.duplicates.length > 3}
                <div>...and {importResult.duplicates.length - 3} more</div>
              {/if}
            </div>
          {/if}
          {#if importResult.errors?.length > 0}
            <div class="mt-1 text-xs text-stat-ratio">
              {importResult.errors.length} error(s):
              {#each importResult.errors.slice(0, 3) as err, idx (idx)}
                <div>{err}</div>
              {/each}
              {#if importResult.errors.length > 3}
                <div>...and {importResult.errors.length - 3} more</div>
              {/if}
            </div>
          {/if}
        {/if}
      </div>
    {/if}
    <!-- Footer -->
    <div class="flex flex-shrink-0 items-center justify-end gap-2 border-t border-border px-3 py-2">
      <Button onclick={close} size="sm" variant="secondary">
        {#snippet children()}
          Cancel
        {/snippet}
      </Button>
      <Button
        onclick={handleImport}
        size="sm"
        disabled={importing ||
          missingLibrary ||
          (importMode === 'files' && selectedFiles.length === 0) ||
          (importMode === 'folder' && useLocalFolderPicker && localFolderFiles.length === 0) ||
          (importMode === 'folder' && !useLocalFolderPicker && !folderPath.trim())}
      >
        {#snippet children()}
          {#if importing}
            Importing…
          {:else if importMode === 'files'}
            Import {selectedFiles.length} file(s)
          {:else if useLocalFolderPicker}
            Import {localFolderFiles.length} file(s)
          {:else}
            Import from folder
          {/if}
        {/snippet}
      </Button>
    </div>
  </BaseModal>

  <FolderBrowser bind:isOpen={folderBrowserOpen} onSelect={handleFolderSelected} />
  {#if editing}
    {#await import('../workflow/Workflow.svelte')}
      <p role="status" class="fixed inset-x-0 top-0 z-[90] bg-card p-4">Loading workflow editor…</p>
    {:then module}
      <module.default instance={editing} count={0} save={stage} close={() => (editing = null)} />
    {:catch error}
      <p role="alert" class="fixed inset-x-0 top-0 z-[90] bg-card p-4">
        Could not load workflow editor: {String(error)}
        <button onclick={() => (editing = null)}>Dismiss</button>
      </p>
    {/await}
  {/if}
{/if}
