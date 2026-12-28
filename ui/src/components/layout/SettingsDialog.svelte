<script>
  import { instances, activeInstanceId } from '$lib/core/instanceStore.js';
  import { library } from '$lib/core/library.js';
  import { activeFlow, describe, workflowChoices } from '$lib/core/workflow.js';
  import { sameId } from '$lib/core/utils.js';
  import { get } from 'svelte/store';
  import { api, getRunMode } from '$lib/api.js';
  import Button from '$lib/components/ui/button.svelte';
  import BaseModal from '../common/BaseModal.svelte';
  import { builtInPresets } from '$lib/presets/index.js';
  import {
    getDefaultPreset,
    getDefaultPresetId,
    setDefaultPreset,
    clearDefaultPreset,
    refreshDefaultPreset,
  } from '$lib/presets/defaultPreset.js';
  import {
    buildCustomPreset,
    buildPresetExportData,
    normalizePreset,
    normalizePresets,
    presetChanges,
  } from '$lib/presets/customPreset.js';
  import {
    Bookmark,
    Bot,
    Network,
    Settings,
    ShieldCheck,
    SlidersHorizontal,
    Workflow,
    X,
  } from '@lucide/svelte';
  import GeneralSettings from './GeneralSettings.svelte';
  import ConnectionSettings from './ConnectionSettings.svelte';
  import PresetLibrary from '../config/PresetLibrary.svelte';
  import PresetFormDialog from '../config/PresetFormDialog.svelte';
  import McpSettings from '../common/McpSettings.svelte';
  import DetectionTips from '../config/DetectionTips.svelte';

  import Library from '../workflow/Library.svelte';
  let {
    isOpen = $bindable(false),
    activeTab = $bindable('general'),
    instance,
    count,
    applyWorkflow,
  } = $props();

  // Check if running in Tauri
  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

  // Subscribe to stores for reactivity
  let currentInstances = $state([]);
  let currentActiveId = $state(null);

  instances.subscribe(value => (currentInstances = value));
  activeInstanceId.subscribe(value => (currentActiveId = value));

  // Proxy and MCP need a backend, so the browser-only build leaves them out
  const hasBackend = getRunMode() !== 'wasm';
  const tabs = [
    { id: 'general', label: 'General', icon: SlidersHorizontal },
    ...(hasBackend
      ? [
          { id: 'connection', label: 'Connection', icon: Network },
          { id: 'agents', label: 'AI Agents', icon: Bot },
        ]
      : []),
    { id: 'presets', label: 'Presets', icon: Bookmark },
    { id: 'workflows', label: 'Workflows', icon: Workflow },
    { id: 'tips', label: 'Detection tips', icon: ShieldCheck },
  ];
  let connectionDirty = $state(false);

  let customPresets = $state([]);

  // Default preset state
  let defaultPresetId = $state(getDefaultPresetId());
  let defaultPresetName = $state(getDefaultPreset()?.name || 'Rustatio defaults');

  async function loadPresetState() {
    try {
      customPresets = normalizePresets((await api.listCustomPresets()) || []);
      const preset = await refreshDefaultPreset();
      defaultPresetId = preset?.id || null;
      defaultPresetName = preset?.name || 'Rustatio defaults';
    } catch (e) {
      console.warn('Failed to load preset state:', e);
    }
  }

  async function setAsDefault(preset) {
    await setDefaultPreset(preset);
    defaultPresetId = preset.id;
    defaultPresetName = preset.name || 'Unnamed preset';
  }

  async function clearDefault() {
    await clearDefaultPreset();
    defaultPresetId = null;
    defaultPresetName = 'Rustatio defaults';
  }

  $effect(() => {
    if (isOpen) {
      loadPresetState();
    }
  });

  function close() {
    isOpen = false;
  }

  let pendingPreset = $state(null);
  let choice = $state('preset');
  let selection = $state('current');
  let saving = $state(false);
  let presetError = $state('');
  let choices = $derived(workflowChoices($library.items));

  function selectedWorkflow() {
    if (selection === 'current') return undefined;
    if (selection === 'none') return null;
    const flow = choices.find(flow => `flow:${flow.name}` === selection);
    if (!flow) throw new Error('Choose an available workflow.');
    return flow;
  }

  function applyPreset(preset) {
    presetError = '';
    if (!instance) {
      presetError = 'Select an instance first.';
      return;
    }
    choice = 'preset';
    if (activeFlow(instance)) pendingPreset = preset;
    else commitPreset(preset);
  }

  async function commitPreset(preset) {
    if (saving) return;
    presetError = '';
    const changes = presetChanges(preset.settings, instance, choice);
    saving = true;
    await applyWorkflow(instance.id, changes.workflow, false, changes).then(
      () => {
        pendingPreset = null;
        close();
      },
      reason => (presetError = String(reason))
    );
    saving = false;
  }

  // Check if a preset matches the current instance settings
  function isPresetApplied(preset, instance) {
    if (!instance) return false;

    // Compare all settings in the preset with the instance
    for (const [key, value] of Object.entries(preset.settings)) {
      if (key === 'workflow') {
        if (JSON.stringify(value) !== JSON.stringify(activeFlow(instance))) return false;
        continue;
      }
      // Handle numeric comparisons with tolerance for floating point
      if (typeof value === 'number' && typeof instance[key] === 'number') {
        if (Math.abs(instance[key] - value) > 0.001) return false;
      } else if (instance[key] !== value) {
        return false;
      }
    }
    return true;
  }

  // Reactive check for applied presets - updates when instances or customPresets change
  let appliedPresetId = $derived.by(() => {
    // Access all reactive dependencies explicitly
    const instances = currentInstances;
    const activeId = currentActiveId;
    const custom = customPresets; // Must access to make reactive

    if (!instances || activeId === null) return null;

    const instance = instances.find(i => sameId(i.id, activeId));
    if (!instance) return null;

    // Check built-in presets
    for (const preset of builtInPresets) {
      if (isPresetApplied(preset, instance)) return preset.id;
    }
    // Check custom presets
    for (const preset of custom) {
      if (isPresetApplied(preset, instance)) return preset.id;
    }
    return null;
  });

  // Export current config as a custom preset
  let exportError = $state('');
  let exportSuccess = $state('');
  let showExportDialog = $state(false);
  let showSaveDialog = $state(false);
  let exportPresetName = $state('');
  let exportPresetDescription = $state('');

  function getActiveInstanceOrThrow() {
    const active = get(activeInstanceId);
    if (active === null) {
      throw new Error('No active instance. Select an instance first.');
    }

    const currentItems = get(instances);
    const instance = currentItems.find(i => sameId(i.id, active));
    if (!instance) {
      throw new Error('Instance not found.');
    }

    return instance;
  }

  function resetPresetDialog() {
    selection = 'current';
    exportError = '';
    exportSuccess = '';
    importError = '';
    importSuccess = '';
    exportPresetName = '';
    exportPresetDescription = '';
  }

  function openSaveDialog() {
    resetPresetDialog();

    try {
      getActiveInstanceOrThrow();
      showSaveDialog = true;
    } catch (err) {
      exportError = err.message;
    }
  }

  function openExportDialog() {
    resetPresetDialog();

    try {
      getActiveInstanceOrThrow();
      showExportDialog = true;
    } catch (err) {
      exportError = err.message;
    }
  }

  async function savePreset(setDefault = false) {
    exportError = '';
    exportSuccess = '';

    try {
      const instance = getActiveInstanceOrThrow();
      const preset = buildCustomPreset(instance, {
        workflow: selectedWorkflow(),
        name: exportPresetName,
        description: exportPresetDescription,
      });

      await api.upsertCustomPreset(preset);
      customPresets = [...customPresets.filter(p => p.id !== preset.id), preset];

      if (setDefault) {
        await setAsDefault(preset);
      }

      exportSuccess = setDefault
        ? `Preset "${preset.name}" saved and set as default`
        : `Preset "${preset.name}" saved successfully`;
      showSaveDialog = false;
    } catch (err) {
      exportError = err.message;
    }
  }

  async function exportPreset() {
    exportError = '';
    exportSuccess = '';
    let presetData;

    try {
      const instance = getActiveInstanceOrThrow();
      presetData = buildPresetExportData(instance, {
        workflow: selectedWorkflow(),
        name: exportPresetName,
        description: exportPresetDescription,
      });
    } catch (err) {
      exportError = err.message;
      return;
    }

    // Create a safe filename from the preset name
    const safeFilename = presetData.name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '');
    const defaultFilename = `rustatio-preset-${safeFilename || 'custom'}.json`;
    const jsonString = JSON.stringify(presetData, null, 2);

    if (isTauri) {
      // Use Tauri save dialog + write_file command
      try {
        const { save } = await import('@tauri-apps/plugin-dialog');
        const filePath = await save({
          defaultPath: defaultFilename,
          filters: [{ name: 'JSON', extensions: ['json'] }],
        });

        if (filePath) {
          const { invoke } = await import('@tauri-apps/api/core');
          await invoke('write_file', { path: filePath, contents: jsonString });
          exportSuccess = 'Config exported successfully';
          showExportDialog = false;
        }
      } catch (err) {
        console.error('Export failed:', err);
        exportError = `Export failed: ${err.message}`;
      }
    } else {
      // Browser: use download with suggested filename
      try {
        const blob = new Blob([jsonString], { type: 'application/json' });
        const url = URL.createObjectURL(blob);

        const a = document.createElement('a');
        a.href = url;
        a.download = defaultFilename;
        document.body.appendChild(a);
        a.click();
        document.body.removeChild(a);
        URL.revokeObjectURL(url);

        exportSuccess = 'Config exported successfully';
        showExportDialog = false;
      } catch (err) {
        console.error('Export failed:', err);
        exportError = `Export failed: ${err.message}`;
      }
    }
  }

  // Import preset from file
  let importError = $state('');
  let importSuccess = $state('');

  async function handleFileImport(event) {
    const input = event.target;
    const file = input?.files?.[0];
    if (!file) return;

    importError = '';
    importSuccess = '';
    exportSuccess = '';

    try {
      const text = await file.text();
      const data = JSON.parse(text);

      // Validate preset structure
      if (data.type !== 'rustatio-preset' || !data.settings) {
        throw new Error('Invalid preset file format');
      }

      // Create custom preset object
      const newPreset = normalizePreset({
        id: `custom-${Date.now()}`,
        name: data.name || 'Imported Preset',
        description: data.description || 'Imported custom preset',
        icon: data.icon || 'folder',
        custom: true,
        created_at: data.created_at || data.createdAt || new Date().toISOString(),
        settings: data.settings,
      });

      // Add to custom presets
      await api.upsertCustomPreset(newPreset);
      customPresets = [...customPresets.filter(p => p.id !== newPreset.id), newPreset];

      importSuccess = `Preset "${newPreset.name}" imported successfully`;
    } catch (err) {
      importError = `Failed to import: ${err.message}`;
    }

    if (input) input.value = '';
  }

  async function deleteCustomPreset(presetId) {
    await api.deleteCustomPreset(presetId);
    customPresets = customPresets.filter(p => p.id !== presetId);
    if (defaultPresetId === presetId) {
      await clearDefault();
    }
  }
</script>

{#if isOpen}
  <BaseModal
    bind:open={isOpen}
    onClose={close}
    titleId="settings-title"
    maxWidthClass="max-w-4xl"
    panelClass="h-[min(46rem,88vh)] flex flex-col overflow-hidden"
  >
    <!-- Header -->
    <div class="flex flex-shrink-0 items-center justify-between border-b border-border px-3 py-2">
      <div class="flex items-center gap-2">
        <Settings size={14} class="text-muted-foreground" aria-hidden="true" />
        <h2 id="settings-title" class="text-sm font-semibold text-foreground">Settings</h2>
      </div>
      <button
        onclick={close}
        class="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        aria-label="Close dialog"
      >
        <X size={14} />
      </button>
    </div>

    <div class="flex min-h-0 flex-1 flex-col sm:flex-row">
      <nav
        aria-label="Settings sections"
        class="flex shrink-0 flex-wrap gap-1 border-b border-border p-2 sm:w-44 sm:flex-col sm:flex-nowrap sm:border-r sm:border-b-0"
      >
        {#each tabs as tab (tab.id)}
          {const Icon = $derived(tab.icon)}
          <button
            type="button"
            class="flex h-8 cursor-pointer items-center gap-2 whitespace-nowrap rounded-md px-2.5 text-xs font-medium transition-colors {activeTab ===
            tab.id
              ? 'bg-selected text-foreground'
              : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
            aria-current={activeTab === tab.id ? 'true' : undefined}
            onclick={() => (activeTab = tab.id)}
          >
            <Icon size={14} class="shrink-0" aria-hidden="true" />
            {tab.label}
            {#if tab.id === 'connection' && connectionDirty}
              <span class="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-stat-ratio"></span>
              <span class="sr-only">(unsaved changes)</span>
            {/if}
          </button>
        {/each}
      </nav>

      <!-- Stays mounted, so unsaved edits survive a look at another section -->
      {#if hasBackend}
        <ConnectionSettings hidden={activeTab !== 'connection'} bind:dirty={connectionDirty} />
      {/if}

      {#if activeTab !== 'connection'}
        {#key activeTab}
          <!-- Focusable, so sections without controls can be scrolled from the keyboard -->
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <div
            class="min-h-0 min-w-0 flex-1 overflow-y-auto p-4 focus-visible:-outline-offset-2"
            role="region"
            aria-label={tabs.find(tab => tab.id === activeTab)?.label}
            tabindex="0"
          >
            {#if activeTab === 'general'}
              <GeneralSettings />
            {:else if activeTab === 'workflows'}
              <Library {instance} {count} apply={applyWorkflow} />
            {:else if activeTab === 'presets'}
              <PresetLibrary
                builtIn={builtInPresets}
                custom={customPresets}
                {defaultPresetId}
                {defaultPresetName}
                {appliedPresetId}
                {instance}
                {saving}
                error={presetError || importError}
                message={exportSuccess || importSuccess}
                onApply={applyPreset}
                onSetDefault={setAsDefault}
                onClearDefault={clearDefault}
                onDelete={deleteCustomPreset}
                onSaveCurrent={openSaveDialog}
                onExportCurrent={openExportDialog}
                onImport={handleFileImport}
              />
            {:else if activeTab === 'agents'}
              <McpSettings />
            {:else if activeTab === 'tips'}
              <DetectionTips />
            {/if}
          </div>
        {/key}
      {/if}
    </div>
  </BaseModal>
{/if}

{#if pendingPreset && instance}
  <BaseModal
    open={true}
    titleId="apply-preset"
    panelClass="max-h-[85vh] flex flex-col"
    onClose={() => (pendingPreset = null)}
    closeOnEscape={!saving}
    closeOnBackdrop={!saving}
  >
    <div class="flex min-h-0 flex-1 flex-col" inert={saving}>
      <div class="flex flex-shrink-0 items-center justify-between border-b border-border px-3 py-2">
        <h2 id="apply-preset" class="min-w-0 truncate text-sm font-semibold text-foreground">
          Apply {pendingPreset.name}
        </h2>
        <button
          type="button"
          onclick={() => (pendingPreset = null)}
          class="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
          aria-label="Close dialog"
        >
          <X size={14} aria-hidden="true" />
        </button>
      </div>
      <fieldset class="min-h-0 flex-1 overflow-y-auto p-3 text-xs">
        <legend class="sr-only">Automation</legend>
        <p class="mb-2 text-muted-foreground">
          This instance already has a workflow. Choose which automation to use.
        </p>
        {#each [['preset', 'Use preset workflow', pendingPreset.settings.workflow], ['keep', 'Keep current workflow', activeFlow(instance)], ['none', 'Disable automation', null]] as option (option[0])}
          <label
            class="flex cursor-pointer items-start gap-2 rounded-md px-2 py-1.5 transition-colors {choice ===
            option[0]
              ? 'bg-selected'
              : 'hover:bg-muted'}"
          >
            <input
              type="radio"
              name="automation"
              class="mt-0.5 shrink-0 accent-primary"
              bind:group={choice}
              value={option[0]}
            />
            <span class="min-w-0">
              <span class="block font-medium text-foreground">{option[1]}</span>
              {#if option[2]}
                <span class="block text-muted-foreground">{describe(option[2])}</span>
              {:else if option[0] === 'preset'}
                <span class="block text-muted-foreground">No automation</span>
              {/if}
            </span>
          </label>
        {/each}
        {#if presetError}<p role="alert" class="mt-2 text-destructive">{presetError}</p>{/if}
      </fieldset>
      <div
        class="flex flex-shrink-0 items-center justify-end gap-2 border-t border-border px-3 py-2"
      >
        <Button size="sm" variant="secondary" onclick={() => (pendingPreset = null)}>Cancel</Button>
        <Button size="sm" onclick={() => commitPreset(pendingPreset)}>
          {saving ? 'Applying…' : 'Apply'}
        </Button>
      </div>
    </div>
  </BaseModal>
{/if}

<!-- Save Preset Dialog -->
{#if showSaveDialog}
  <PresetFormDialog
    bind:open={showSaveDialog}
    mode="save"
    {instance}
    bind:selection
    bind:name={exportPresetName}
    bind:description={exportPresetDescription}
    error={exportError}
    onClose={() => (showSaveDialog = false)}
    onSave={savePreset}
  />
{/if}

<!-- Export Preset Dialog -->
{#if showExportDialog}
  <PresetFormDialog
    bind:open={showExportDialog}
    mode="export"
    {instance}
    bind:selection
    bind:name={exportPresetName}
    bind:description={exportPresetDescription}
    error={exportError}
    onClose={() => (showExportDialog = false)}
    onExport={exportPreset}
  />
{/if}
