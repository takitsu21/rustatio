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
  import { Settings, X, Save, ZoomIn, ZoomOut } from '@lucide/svelte';
  import PresetLibrary from '../config/PresetLibrary.svelte';
  import PresetFormDialog from '../config/PresetFormDialog.svelte';
  import McpSettings from '../common/McpSettings.svelte';
  import DetectionTips from '../config/DetectionTips.svelte';

  const LOG_LEVEL_OPTIONS = [
    { value: 'error', label: 'Error', help: 'Only critical errors.' },
    { value: 'warn', label: 'Warning', help: 'Errors and warnings.' },
    { value: 'info', label: 'Info', help: 'General information (default).' },
    { value: 'debug', label: 'Debug', help: 'Detailed debugging information.' },
    { value: 'trace', label: 'Trace', help: 'Very verbose, includes all internal operations.' },
  ];
  const CLOSE_BEHAVIOR_OPTIONS = [
    { value: 'prompt', label: 'Ask every time', help: 'Show a prompt to choose what happens.' },
    { value: 'tray', label: 'Minimize to tray', help: 'Keep Rustatio running in the background.' },
    { value: 'quit', label: 'Quit application', help: 'Close Rustatio completely.' },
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
  const tabs = [
    { id: 'general', label: 'General' },
    ...(proxySupported ? [{ id: 'connection', label: 'Connection' }] : []),
    ...(mcpSupported ? [{ id: 'agents', label: 'AI Agents' }] : []),
    { id: 'presets', label: 'Presets' },
    { id: 'workflows', label: 'Workflows' },
    { id: 'tips', label: 'Detection tips' },
  ];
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

    <!-- Tabs -->
    <nav
      aria-label="Settings sections"
      class="flex flex-shrink-0 flex-wrap gap-1 border-b border-border px-2 py-1.5"
    >
      {#each tabs as tab (tab.id)}
        <button
          type="button"
          class="h-7 cursor-pointer whitespace-nowrap rounded-md px-2.5 text-xs font-medium transition-colors {activeTab ===
          tab.id
            ? 'bg-selected text-foreground'
            : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
          aria-current={activeTab === tab.id ? 'true' : undefined}
          onclick={() => (activeTab = tab.id)}
        >
          {tab.label}
        </button>
      {/each}
    </nav>

    <!-- Content -->
    <div class="flex-1 overflow-y-auto p-3">
      {#if activeTab === 'general'}
        <!-- General Settings Tab -->
        <div class="space-y-3">
          <!-- Log Level Section -->
          <div class="border border-border p-3">
            <h3 class="mb-1 text-xs font-semibold text-foreground">Log level</h3>
            <p class="mb-2.5 text-xs text-muted-foreground">
              How much detail the backend writes to the logs.
            </p>
            <div class="flex items-center gap-4">
              <label for="logLevel" class="min-w-[3.75rem] text-xs text-muted-foreground">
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
            <p class="mt-2 text-xs text-muted-foreground" aria-live="polite">
              {LOG_LEVEL_OPTIONS.find(option => option.value === logLevel)?.help}
            </p>
          </div>

          <!-- Window Behavior Section (Tauri only) -->
          {#if isTauri}
            <div class="border border-border p-3">
              <h3 class="mb-1 text-xs font-semibold text-foreground">Window behavior</h3>
              <p class="mb-2.5 text-xs text-muted-foreground">
                What happens when you close the window.
              </p>
              <div class="flex items-center gap-4">
                <label for="closeBehavior" class="min-w-[3.75rem] text-xs text-muted-foreground">
                  On close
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
              <p class="mt-2 text-xs text-muted-foreground" aria-live="polite">
                {CLOSE_BEHAVIOR_OPTIONS.find(option => option.value === closeBehavior)?.help}
              </p>
            </div>
          {/if}

          <!-- Theme Section -->
          <div class="border border-border p-3">
            <h3 class="mb-1 text-xs font-semibold text-foreground">Theme</h3>
            <p class="mb-2.5 text-xs text-muted-foreground">Choose your preferred color theme.</p>
            <div class="flex items-center gap-4">
              <label for="themeSelect" class="min-w-[3.75rem] text-xs text-muted-foreground">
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
            <p class="mt-2 text-xs text-muted-foreground">
              {THEMES[getTheme()]?.description || ''}
            </p>
            <h4 class="mt-3 border-t border-border pt-3 text-xs font-medium text-foreground">
              Automatic pair
            </h4>
            <p class="mt-1 mb-2.5 text-xs text-muted-foreground">
              Used when Theme is Automatic. Changing either one switches Theme to Automatic; picking
              a theme above updates both to match its family.
            </p>
            <div class="flex items-center gap-4">
              <label for="lightThemeSelect" class="min-w-[3.75rem] text-xs text-muted-foreground">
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
              <label for="darkThemeSelect" class="min-w-[3.75rem] text-xs text-muted-foreground">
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
            <h3 class="mb-1 text-xs font-semibold text-foreground">Interface</h3>
            <p class="mb-2.5 text-xs text-muted-foreground">
              Scale the whole interface up or down.
            </p>
            <div class="flex items-center gap-4">
              <span class="flex min-w-[3.75rem] items-center gap-1.5 text-xs text-muted-foreground">
                Zoom
              </span>
              <div class="flex items-center gap-1">
                <button
                  type="button"
                  class="flex h-7 w-7 cursor-pointer items-center justify-center border border-border text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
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
                  class="flex h-7 w-7 cursor-pointer items-center justify-center border border-border text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
                  onclick={zoomIn}
                  disabled={zoomValue >= ZOOM_MAX}
                  title="Zoom in"
                  aria-label="Zoom in"
                >
                  <ZoomIn size={12} />
                </button>
                <button
                  type="button"
                  class="ml-1 h-7 cursor-pointer border border-border px-2 text-xs text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
                  onclick={resetZoom}
                  disabled={zoomPct === 100}
                  title="Reset zoom to 100%"
                >
                  Reset
                </button>
              </div>
            </div>
            <p class="mt-2 text-[0.6875rem] leading-4 text-muted-foreground">
              Shortcuts: {modifierLabel} + / {modifierLabel} − · {modifierLabel} + wheel ·
              {modifierLabel} 0 resets.
            </p>
          </div>
        </div>
      {:else if activeTab === 'connection'}
        <!-- Connection Settings Tab -->
        <div class="space-y-3">
          <p class="text-xs text-muted-foreground">
            Route tracker traffic through a proxy instead of a full VPN. Changes apply to new and
            running instances.
          </p>

          <label class="flex cursor-pointer items-center gap-2 text-xs text-foreground">
            <input
              type="checkbox"
              bind:checked={proxyForm.enabled}
              class="h-3.5 w-3.5 cursor-pointer"
            />
            Use a proxy for tracker traffic
          </label>

          <fieldset
            class="border border-border p-3 transition-opacity disabled:opacity-60"
            aria-labelledby="proxy-server-title"
            disabled={!proxyForm.enabled}
          >
            <h3 id="proxy-server-title" class="mb-2.5 text-xs font-semibold text-foreground">
              Proxy server
            </h3>

            <div class="flex flex-wrap items-center gap-2">
              <label for="proxyType" class="text-xs text-muted-foreground">Type</label>
              <Select
                id="proxyType"
                class="w-28"
                label="Proxy type"
                value={proxyForm.type}
                options={PROXY_TYPE_OPTIONS}
                onchange={handleProxyTypeChange}
              />

              <label for="proxyHost" class="ml-1 text-xs text-muted-foreground"> Host </label>
              <input
                id="proxyHost"
                type="text"
                bind:value={proxyForm.host}
                placeholder="127.0.0.1"
                class="h-8 min-w-[8rem] flex-1 border border-input bg-background px-2.5 text-xs text-foreground"
              />

              <label for="proxyPort" class="text-xs text-muted-foreground">Port</label>
              <input
                id="proxyPort"
                type="text"
                inputmode="numeric"
                bind:value={proxyForm.port}
                class="h-8 w-20 border border-input bg-background px-2.5 text-xs text-foreground"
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
                class="h-3.5 w-3.5"
              />
              Perform hostname lookup via proxy
            </label>

            <div
              role="group"
              aria-label="Proxy authentication"
              class="mt-3 border-t border-border pt-3"
            >
              <div class="mb-2.5">
                <label class="flex cursor-pointer items-center gap-2 text-xs text-foreground">
                  <input
                    type="checkbox"
                    bind:checked={proxyForm.authentication}
                    class="h-3.5 w-3.5 cursor-pointer"
                  />
                  Authentication
                </label>
              </div>

              <div class="space-y-1.5">
                <div class="flex items-center gap-2">
                  <label for="proxyUsername" class="w-20 text-xs text-muted-foreground">
                    Username
                  </label>
                  <input
                    id="proxyUsername"
                    type="text"
                    bind:value={proxyForm.username}
                    disabled={!proxyForm.authentication}
                    class="h-8 flex-1 border border-input bg-background px-2.5 text-xs text-foreground disabled:opacity-50"
                  />
                </div>
                <div class="flex items-center gap-2">
                  <label for="proxyPassword" class="w-20 text-xs text-muted-foreground">
                    Password
                  </label>
                  <input
                    id="proxyPassword"
                    type="password"
                    bind:value={proxyForm.password}
                    disabled={!proxyForm.authentication}
                    class="h-8 flex-1 border border-input bg-background px-2.5 text-xs text-foreground disabled:opacity-50"
                  />
                </div>
              </div>

              <p class="mt-2 text-[0.6875rem] text-muted-foreground">
                Note: the password is saved unencrypted.
              </p>
            </div>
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
            <p role="alert" class="text-xs text-stat-leecher">{proxyError}</p>
          {:else if proxyMessage}
            <p role="status" class="text-xs text-stat-upload">{proxyMessage}</p>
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
