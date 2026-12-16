<script>
  import { instances, activeInstanceId } from '$lib/core/instanceStore.js';
  import { library } from '$lib/core/library.js';
  import { activeFlow, describe, workflowChoices } from '$lib/core/workflow.js';
  import { sameId } from '$lib/core/utils.js';
  import { get } from 'svelte/store';
  import { api, getRunMode } from '$lib/api.js';
  import {
    PROXY_TYPES,
    defaultPortFor,
    emptyProxyForm,
    errorText,
    formFromSettings,
    settingsFromForm,
    validateProxyForm,
  } from '$lib/proxy.js';
  import Button from '$lib/components/ui/button.svelte';
  import Select from '$lib/components/ui/select.svelte';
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
    THEMES,
    getTheme,
    getLightTheme,
    getDarkTheme,
    selectTheme,
    selectLightTheme,
    selectDarkTheme,
  } from '$lib/themes/themeStore.svelte.js';
  import ThemeSelect from '../common/ThemeSelect.svelte';
  import { ZOOM_MAX, ZOOM_MIN, zoomPercent } from '$lib/core/zoom.js';
  import { getZoom, resetZoom, zoomIn, zoomOut } from '$lib/core/zoomStore.svelte.js';
  import { Settings, X, Save, Monitor, ZoomIn, ZoomOut } from '@lucide/svelte';
  import PresetLibrary from '../config/PresetLibrary.svelte';
  import PresetFormDialog from '../config/PresetFormDialog.svelte';
  import McpSettings from '../common/McpSettings.svelte';
  import DetectionTips from '../config/DetectionTips.svelte';

  const LOG_LEVEL_OPTIONS = [
    { value: 'error', label: 'Error' },
    { value: 'warn', label: 'Warning' },
    { value: 'info', label: 'Info' },
    { value: 'debug', label: 'Debug' },
    { value: 'trace', label: 'Trace' },
  ];
  const CLOSE_BEHAVIOR_OPTIONS = [
    { value: 'prompt', label: 'Ask every time' },
    { value: 'tray', label: 'Minimize to tray' },
    { value: 'quit', label: 'Quit application' },
  ];
  const PROXY_TYPE_OPTIONS = PROXY_TYPES.map(type => ({ value: type.id, label: type.label }));

  // Theme picker options, split by tone for the automatic light/dark pair
  const allThemeIds = Object.keys(THEMES);
  const lightThemeIds = Object.values(THEMES)
    .filter(info => info.isDark === false)
    .map(info => info.id);
  const darkThemeIds = Object.values(THEMES)
    .filter(info => info.isDark === true)
    .map(info => info.id);

  import Library from '../workflow/Library.svelte';
  import { Workflow } from '@lucide/svelte';
  let {
    isOpen = $bindable(false),
    activeTab = $bindable('general'),
    instance,
    count,
    applyWorkflow,
  } = $props();

  // Check if running in Tauri
  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

  // Interface zoom (global app preference)
  const isMac =
    typeof navigator !== 'undefined' && /mac/i.test(navigator.platform || navigator.userAgent);
  const modifierLabel = isMac ? '⌘' : 'Ctrl';
  let zoomValue = $derived(getZoom());
  let zoomPct = $derived(zoomPercent(zoomValue));

  // Subscribe to stores for reactivity
  let currentInstances = $state([]);
  let currentActiveId = $state(null);

  instances.subscribe(value => (currentInstances = value));
  activeInstanceId.subscribe(value => (currentActiveId = value));

  // Tab state

  // Log level state (stored in localStorage)
  const LOG_LEVEL_KEY = 'rustatio-log-level';
  let logLevel = $state(localStorage.getItem(LOG_LEVEL_KEY) || 'info');

  function saveLogLevel(level) {
    logLevel = level;
    localStorage.setItem(LOG_LEVEL_KEY, level);
    api.setLogLevel(level);
  }

  // Window Close Behavior state
  const CLOSE_BEHAVIOR_KEY = 'rustatio-close-behavior';
  function getCloseBehavior() {
    return localStorage.getItem(CLOSE_BEHAVIOR_KEY) || 'prompt';
  }

  let closeBehavior = $state(getCloseBehavior());

  function saveCloseBehavior(behavior) {
    closeBehavior = behavior;
    localStorage.setItem(CLOSE_BEHAVIOR_KEY, behavior);
  }

  $effect(() => {
    if (isOpen) {
      closeBehavior = getCloseBehavior();
    }
  });

  // Proxy settings (server and desktop only)
  const proxySupported = getRunMode() !== 'wasm';
  const mcpSupported = getRunMode() !== 'wasm';
  let proxyForm = $state(emptyProxyForm());
  let proxySaving = $state(false);
  let proxyTesting = $state(false);
  let proxyMessage = $state('');
  let proxyError = $state('');

  const socksLookupAvailable = $derived(proxyForm.type === 'socks4' || proxyForm.type === 'socks5');

  function handleProxyTypeChange(type) {
    proxyForm.type = type;
    if (!proxyForm.port) {
      proxyForm.port = String(defaultPortFor(type));
    }
  }

  async function loadProxySettings() {
    if (!proxySupported) return;
    try {
      proxyForm = formFromSettings(await api.getProxySettings());
      proxyError = '';
    } catch (e) {
      proxyError = `Failed to load proxy settings: ${errorText(e)}`;
    }
  }

  async function saveProxySettings() {
    proxyMessage = '';
    proxyError = validateProxyForm(proxyForm) || '';
    if (proxyError) return;

    proxySaving = true;
    try {
      const payload = settingsFromForm(proxyForm);
      await api.setProxySettings(payload);
      proxyForm = formFromSettings(payload);
      proxyMessage = 'Proxy settings saved and applied to instances';
      window.dispatchEvent(new Event('rustatio:refresh-network-status'));
    } catch (e) {
      proxyError = `Failed to save proxy settings: ${errorText(e)}`;
    } finally {
      proxySaving = false;
    }
  }

  async function testProxySettings() {
    proxyMessage = '';
    proxyError = validateProxyForm(proxyForm) || '';
    if (proxyError) return;

    proxyTesting = true;
    try {
      const result = await api.testProxy(settingsFromForm(proxyForm));
      proxyMessage = result?.ip
        ? `Proxy connected - egress IP: ${result.ip}`
        : 'Proxy connection succeeded';
    } catch (e) {
      proxyError = `Proxy test failed: ${errorText(e)}`;
    } finally {
      proxyTesting = false;
    }
  }

  $effect(() => {
    if (isOpen) {
      loadProxySettings();
    }
  });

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
    maxWidthClass="max-w-2xl"
    panelClass="max-h-[85vh] flex flex-col"
  >
    <!-- Header -->
    <div class="flex flex-shrink-0 items-center justify-between border-b border-border px-3 py-2">
      <div class="flex items-center gap-2">
        <span class="flex h-6 w-6 items-center justify-center border border-border bg-muted">
          <Settings size={12} class="text-muted-foreground" />
        </span>
        <div>
          <h2
            id="settings-title"
            class="text-xs font-semibold uppercase tracking-wider text-foreground"
          >
            Settings
          </h2>
          <p class="text-[0.625rem] text-muted-foreground">Presets and configuration</p>
        </div>
      </div>
      <button
        onclick={close}
        class="flex h-6 w-6 cursor-pointer items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        aria-label="Close dialog"
      >
        <X size={14} />
      </button>
    </div>

    <!-- Tabs -->
    <div class="flex flex-wrap flex-shrink-0 border-b border-border">
      <button
        class="flex-1 cursor-pointer px-3 py-1.5 text-[0.6875rem] font-medium transition-colors {activeTab ===
        'general'
          ? 'border-b-2 border-primary bg-primary/5 text-primary'
          : 'text-muted-foreground hover:text-foreground'}"
        onclick={() => (activeTab = 'general')}
      >
        General
      </button>
      {#if proxySupported}
        <button
          class="flex-1 cursor-pointer px-3 py-1.5 text-[0.6875rem] font-medium transition-colors {activeTab ===
          'connection'
            ? 'border-b-2 border-primary bg-primary/5 text-primary'
            : 'text-muted-foreground hover:text-foreground'}"
          onclick={() => (activeTab = 'connection')}
        >
          Connection
        </button>
      {/if}
      {#if mcpSupported}
        <button
          class="flex-1 cursor-pointer px-3 py-1.5 text-[0.6875rem] font-medium transition-colors {activeTab ===
          'agents'
            ? 'border-b-2 border-primary bg-primary/5 text-primary'
            : 'text-muted-foreground hover:text-foreground'}"
          onclick={() => (activeTab = 'agents')}
        >
          AI Agents
        </button>
      {/if}
      <button
        class="flex-1 cursor-pointer px-3 py-1.5 text-[0.6875rem] font-medium transition-colors {activeTab ===
        'presets'
          ? 'border-b-2 border-primary bg-primary/5 text-primary'
          : 'text-muted-foreground hover:text-foreground'}"
        onclick={() => (activeTab = 'presets')}
      >
        Presets
      </button>
      <button
        class="flex flex-1 items-center justify-center gap-1 cursor-pointer px-3 py-1.5 text-[0.6875rem] font-medium transition-colors {activeTab ===
        'workflows'
          ? 'border-b-2 border-primary text-primary'
          : 'text-muted-foreground hover:text-foreground'}"
        aria-pressed={activeTab === 'workflows'}
        onclick={() => (activeTab = 'workflows')}
      >
        <Workflow size={13} aria-hidden="true" />Workflows
      </button>
      <button
        class="flex-1 cursor-pointer px-3 py-1.5 text-[0.6875rem] font-medium transition-colors {activeTab ===
        'tips'
          ? 'border-b-2 border-primary bg-primary/5 text-primary'
          : 'text-muted-foreground hover:text-foreground'}"
        onclick={() => (activeTab = 'tips')}
      >
        Detection tips
      </button>
    </div>

    <!-- Content -->
    <div class="flex-1 overflow-y-auto p-3">
      {#if activeTab === 'general'}
        <!-- General Settings Tab -->
        <div class="space-y-3">
          <p class="text-[0.6875rem] text-muted-foreground">
            Configure general application settings.
          </p>

          <!-- Log Level Section -->
          <div class="border border-border p-3">
            <h3
              class="mb-1.5 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
            >
              Log level
            </h3>
            <p class="mb-2.5 text-[0.6875rem] text-muted-foreground">
              Set the verbosity of logs displayed in the console. Higher levels show more detailed
              information for debugging.
            </p>
            <div class="flex items-center gap-4">
              <label for="logLevel" class="min-w-[3.75rem] text-[0.6875rem] text-muted-foreground">
                Level
              </label>
              <Select
                id="logLevel"
                class="w-40"
                label="Log level"
                value={logLevel}
                options={LOG_LEVEL_OPTIONS}
                onchange={saveLogLevel}
              />
            </div>
            <div class="mt-3 text-xs text-muted-foreground space-y-1">
              <p><strong>Error:</strong> Only critical errors</p>
              <p><strong>Warning:</strong> Errors and warnings</p>
              <p><strong>Info:</strong> General information (default)</p>
              <p><strong>Debug:</strong> Detailed debugging information</p>
              <p><strong>Trace:</strong> Very verbose, includes all internal operations</p>
            </div>
            <p class="mt-3 text-xs text-muted-foreground italic">
              Note: Log level changes apply to the backend.
            </p>
          </div>

          <!-- Window Behavior Section (Tauri only) -->
          {#if isTauri}
            <div class="border border-border p-3">
              <h3
                class="mb-1.5 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
              >
                Window Behavior
              </h3>
              <p class="mb-2.5 text-[0.6875rem] text-muted-foreground">
                Choose the action that occurs when you click the window close button.
              </p>
              <div class="flex items-center gap-4">
                <label
                  for="closeBehavior"
                  class="min-w-[3.75rem] text-[0.6875rem] text-muted-foreground"
                >
                  On Close
                </label>
                <Select
                  id="closeBehavior"
                  class="w-56"
                  label="Window close behavior"
                  value={closeBehavior}
                  options={CLOSE_BEHAVIOR_OPTIONS}
                  onchange={saveCloseBehavior}
                />
              </div>
              <div class="mt-3 text-xs text-muted-foreground space-y-1">
                <p><strong>Ask every time:</strong> Show a prompt to choose action</p>
                <p><strong>Minimize to tray:</strong> Keep app running in background</p>
                <p><strong>Quit application:</strong> Completely close the application</p>
              </div>
            </div>
          {/if}

          <!-- Theme Section -->
          <div class="border border-border p-3">
            <h3
              class="mb-1.5 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
            >
              Theme
            </h3>
            <p class="mb-2.5 text-[0.6875rem] text-muted-foreground">
              Choose your preferred color theme.
            </p>
            <div class="flex items-center gap-4">
              <label
                for="themeSelect"
                class="min-w-[3.75rem] text-[0.6875rem] text-muted-foreground"
              >
                Theme
              </label>
              <ThemeSelect
                id="themeSelect"
                class="w-56"
                value={getTheme()}
                themes={allThemeIds}
                onchange={selectTheme}
              />
            </div>
            <p class="mt-3 text-xs text-muted-foreground">
              {THEMES[getTheme()]?.description || ''}
            </p>
            <p class="mt-3 mb-2 text-[0.6875rem] text-muted-foreground">
              Automatic light and dark pair, applied when Theme is Automatic (follows your OS
              preference). Changing either one switches Theme to Automatic; picking a theme above
              updates both to its family counterparts.
            </p>
            <div class="flex items-center gap-4">
              <label
                for="lightThemeSelect"
                class="min-w-[3.75rem] text-[0.6875rem] text-muted-foreground"
              >
                Light
              </label>
              <ThemeSelect
                id="lightThemeSelect"
                class="w-56"
                label="Light theme"
                value={getLightTheme()}
                themes={lightThemeIds}
                onchange={selectLightTheme}
              />
            </div>
            <div class="mt-2 flex items-center gap-4">
              <label
                for="darkThemeSelect"
                class="min-w-[3.75rem] text-[0.6875rem] text-muted-foreground"
              >
                Dark
              </label>
              <ThemeSelect
                id="darkThemeSelect"
                class="w-56"
                label="Dark theme"
                value={getDarkTheme()}
                themes={darkThemeIds}
                onchange={selectDarkTheme}
              />
            </div>
          </div>

          <!-- Interface Section -->
          <div class="border border-border p-3">
            <h3
              class="mb-1.5 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
            >
              Interface
            </h3>
            <p class="mb-2.5 text-[0.6875rem] text-muted-foreground">
              Scale the whole interface up or down.
            </p>
            <div class="flex items-center gap-4">
              <span
                class="flex min-w-[3.75rem] items-center gap-1.5 text-[0.6875rem] text-muted-foreground"
              >
                <Monitor size={12} />
                Zoom
              </span>
              <div class="flex items-center gap-1">
                <button
                  type="button"
                  class="flex h-6 w-6 cursor-pointer items-center justify-center border border-border text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
                  onclick={zoomOut}
                  disabled={zoomValue <= ZOOM_MIN}
                  title="Zoom out"
                  aria-label="Zoom out"
                >
                  <ZoomOut size={12} />
                </button>
                <span
                  class="w-10 text-center text-xs font-semibold tabular-nums text-foreground"
                  title="Interface zoom"
                >
                  {zoomPct}%
                </span>
                <button
                  type="button"
                  class="flex h-6 w-6 cursor-pointer items-center justify-center border border-border text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
                  onclick={zoomIn}
                  disabled={zoomValue >= ZOOM_MAX}
                  title="Zoom in"
                  aria-label="Zoom in"
                >
                  <ZoomIn size={12} />
                </button>
                <button
                  type="button"
                  class="ml-1 h-6 cursor-pointer border border-border px-2 text-[0.625rem] text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
                  onclick={resetZoom}
                  disabled={zoomPct === 100}
                  title="Reset zoom to 100%"
                >
                  Reset
                </button>
              </div>
            </div>
            <p class="mt-2 text-[0.625rem] leading-4 text-muted-foreground">
              Shortcuts: {modifierLabel} + / {modifierLabel} − · {modifierLabel} + wheel ·
              {modifierLabel} 0 resets.
            </p>
          </div>
        </div>
      {:else if activeTab === 'connection'}
        <!-- Connection Settings Tab -->
        <div class="space-y-3">
          <p class="text-[0.6875rem] text-muted-foreground">
            Route tracker traffic through a proxy instead of a full VPN. Changes apply to new and
            running instances.
          </p>

          <label class="flex cursor-pointer items-center gap-2 text-xs text-foreground">
            <input
              type="checkbox"
              bind:checked={proxyForm.enabled}
              class="h-3.5 w-3.5 cursor-pointer accent-foreground"
            />
            Use a proxy for tracker traffic
          </label>

          <fieldset class="border border-border p-3" disabled={!proxyForm.enabled}>
            <legend
              class="px-1 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
            >
              Proxy Server
            </legend>

            <div class="flex flex-wrap items-center gap-2">
              <label for="proxyType" class="text-[0.6875rem] text-muted-foreground">Type</label>
              <Select
                id="proxyType"
                class="w-28"
                label="Proxy type"
                value={proxyForm.type}
                options={PROXY_TYPE_OPTIONS}
                onchange={handleProxyTypeChange}
              />

              <label for="proxyHost" class="ml-1 text-[0.6875rem] text-muted-foreground">
                Host
              </label>
              <input
                id="proxyHost"
                type="text"
                bind:value={proxyForm.host}
                placeholder="127.0.0.1"
                class="h-8 min-w-[8rem] flex-1 border border-input bg-background px-2.5 text-xs text-foreground focus:border-ring focus:outline-none"
              />

              <label for="proxyPort" class="text-[0.6875rem] text-muted-foreground">Port</label>
              <input
                id="proxyPort"
                type="text"
                inputmode="numeric"
                bind:value={proxyForm.port}
                class="h-8 w-20 border border-input bg-background px-2.5 text-xs text-foreground focus:border-ring focus:outline-none"
              />
            </div>

            <label
              class="mt-3 flex items-center gap-2 text-xs {socksLookupAvailable
                ? 'cursor-pointer text-foreground'
                : 'text-muted-foreground'}"
            >
              <input
                type="checkbox"
                bind:checked={proxyForm.resolveHostnameViaProxy}
                disabled={!socksLookupAvailable}
                class="h-3.5 w-3.5 accent-foreground"
              />
              Perform hostname lookup via proxy
            </label>

            <fieldset class="mt-3 border border-border p-3">
              <legend class="px-1">
                <label
                  class="flex cursor-pointer items-center gap-2 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
                >
                  <input
                    type="checkbox"
                    bind:checked={proxyForm.authentication}
                    class="h-3.5 w-3.5 cursor-pointer accent-foreground"
                  />
                  Authentication
                </label>
              </legend>

              <div class="space-y-1.5">
                <div class="flex items-center gap-2">
                  <label for="proxyUsername" class="w-20 text-[0.6875rem] text-muted-foreground">
                    Username
                  </label>
                  <input
                    id="proxyUsername"
                    type="text"
                    bind:value={proxyForm.username}
                    disabled={!proxyForm.authentication}
                    class="h-8 flex-1 border border-input bg-background px-2.5 text-xs text-foreground focus:border-ring focus:outline-none disabled:opacity-50"
                  />
                </div>
                <div class="flex items-center gap-2">
                  <label for="proxyPassword" class="w-20 text-[0.6875rem] text-muted-foreground">
                    Password
                  </label>
                  <input
                    id="proxyPassword"
                    type="password"
                    bind:value={proxyForm.password}
                    disabled={!proxyForm.authentication}
                    class="h-8 flex-1 border border-input bg-background px-2.5 text-xs text-foreground focus:border-ring focus:outline-none disabled:opacity-50"
                  />
                </div>
              </div>

              <p class="mt-2 text-[0.625rem] text-muted-foreground">
                Note: the password is saved unencrypted.
              </p>
            </fieldset>
          </fieldset>

          <div class="flex items-center gap-2">
            <Button size="sm" onclick={saveProxySettings} disabled={proxySaving}>
              <Save size={12} />
              {proxySaving ? 'Saving...' : 'Save'}
            </Button>
            <Button
              size="sm"
              variant="outline"
              onclick={testProxySettings}
              disabled={proxyTesting || !proxyForm.enabled || !proxyForm.host}
            >
              {proxyTesting ? 'Testing...' : 'Test connection'}
            </Button>
          </div>

          {#if proxyError}
            <p class="text-xs text-stat-leecher">{proxyError}</p>
          {:else if proxyMessage}
            <p class="text-xs text-stat-upload">{proxyMessage}</p>
          {/if}

          <p class="text-xs text-muted-foreground">
            SOCKS5/SOCKS4 with hostname lookup resolve DNS through the proxy (recommended). In
            Docker, use the host address (e.g. host.docker.internal) instead of localhost.
          </p>
        </div>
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
  </BaseModal>
{/if}

{#if pendingPreset && instance}
  <BaseModal
    open={true}
    titleId="apply-preset"
    onClose={() => (pendingPreset = null)}
    closeOnEscape={!saving}
    closeOnBackdrop={!saving}
  >
    <div class="space-y-4 p-4 text-xs" inert={saving}>
      <h3 id="apply-preset" class="font-semibold">Apply {pendingPreset.name}</h3>
      <p>This instance already has a workflow.</p>
      {#each [['preset', 'Use preset workflow', pendingPreset.settings.workflow], ['keep', 'Keep current workflow', activeFlow(instance)], ['none', 'Disable automation', null]] as option (option[0])}
        <label class="block cursor-pointer">
          <input type="radio" name="automation" bind:group={choice} value={option[0]} />
          {option[1]}
          {#if option[2]}<span class="ml-5 block text-muted-foreground">{describe(option[2])}</span>
          {:else if option[0] === 'preset'}<span class="ml-5 block text-muted-foreground">
              No automation
            </span>{/if}
        </label>
      {/each}
      {#if presetError}<p role="alert">{presetError}</p>{/if}
      <div class="flex justify-end gap-2">
        <Button size="sm" variant="outline" onclick={() => (pendingPreset = null)}>Cancel</Button>
        <Button size="sm" onclick={() => commitPreset(pendingPreset)}>Apply</Button>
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
