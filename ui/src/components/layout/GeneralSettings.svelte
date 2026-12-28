<script>
  import { api } from '$lib/api.js';
  import Button from '$lib/components/ui/button.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import { ZOOM_MAX, ZOOM_MIN, zoomPercent } from '$lib/core/zoom.js';
  import { getZoom, resetZoom, zoomIn, zoomOut } from '$lib/core/zoomStore.svelte.js';
  import {
    THEMES,
    getTheme,
    getLightTheme,
    getDarkTheme,
    selectTheme,
    selectLightTheme,
    selectDarkTheme,
  } from '$lib/themes/themeStore.svelte.js';
  import { Minus, Plus } from '@lucide/svelte';
  import SettingGroup from '../common/SettingGroup.svelte';
  import SettingRow from '../common/SettingRow.svelte';
  import ThemeSelect from '../common/ThemeSelect.svelte';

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
  const LOG_LEVEL_KEY = 'rustatio-log-level';
  const CLOSE_BEHAVIOR_KEY = 'rustatio-close-behavior';

  // Theme picker options, split by tone for the automatic light/dark pair
  const allThemeIds = Object.keys(THEMES);
  const lightThemeIds = allThemeIds.filter(id => THEMES[id].isDark === false);
  const darkThemeIds = allThemeIds.filter(id => THEMES[id].isDark === true);

  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  const isMac =
    typeof navigator !== 'undefined' && /mac/i.test(navigator.platform || navigator.userAgent);
  const modifierLabel = isMac ? '⌘' : 'Ctrl';
  const stepClass =
    'flex w-8 cursor-pointer items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40';

  let zoomValue = $derived(getZoom());
  let zoomPct = $derived(zoomPercent(zoomValue));
  let logLevel = $state(localStorage.getItem(LOG_LEVEL_KEY) || 'info');
  let closeBehavior = $state(localStorage.getItem(CLOSE_BEHAVIOR_KEY) || 'prompt');

  function helpFor(options, value) {
    return options.find(option => option.value === value)?.help ?? '';
  }

  function saveLogLevel(level) {
    logLevel = level;
    localStorage.setItem(LOG_LEVEL_KEY, level);
    api.setLogLevel(level);
  }

  function saveCloseBehavior(behavior) {
    closeBehavior = behavior;
    localStorage.setItem(CLOSE_BEHAVIOR_KEY, behavior);
  }
</script>

<div class="space-y-4">
  <SettingGroup title="Appearance">
    <SettingRow id="themeSelect" label="Theme" description={THEMES[getTheme()]?.description}>
      {#snippet children(helpId)}
        <ThemeSelect
          id="themeSelect"
          describedBy={helpId}
          value={getTheme()}
          themes={allThemeIds}
          onchange={selectTheme}
        />
      {/snippet}
    </SettingRow>
    <SettingRow
      id="lightThemeSelect"
      label="Automatic light theme"
      description="Used in light mode when Theme is Automatic. Changing it switches Theme to Automatic."
    >
      {#snippet children(helpId)}
        <ThemeSelect
          id="lightThemeSelect"
          describedBy={helpId}
          label="Automatic light theme"
          value={getLightTheme()}
          themes={lightThemeIds}
          onchange={selectLightTheme}
        />
      {/snippet}
    </SettingRow>
    <SettingRow
      id="darkThemeSelect"
      label="Automatic dark theme"
      description="Used in dark mode when Theme is Automatic. Changing it switches Theme to Automatic."
    >
      {#snippet children(helpId)}
        <ThemeSelect
          id="darkThemeSelect"
          describedBy={helpId}
          label="Automatic dark theme"
          value={getDarkTheme()}
          themes={darkThemeIds}
          onchange={selectDarkTheme}
        />
      {/snippet}
    </SettingRow>
    <SettingRow
      id="zoomLevel"
      label="Zoom"
      description={`Scale the whole interface. Shortcuts: ${modifierLabel} and +, −, 0 or the mouse wheel.`}
    >
      {#snippet children(helpId)}
        <div class="flex gap-2">
          <div
            role="group"
            aria-label="Zoom"
            aria-describedby={helpId}
            class="flex h-8 flex-1 overflow-hidden border border-input bg-background"
          >
            <button
              type="button"
              class={stepClass}
              onclick={zoomOut}
              disabled={zoomValue <= ZOOM_MIN}
              aria-label="Zoom out"
            >
              <Minus size={12} aria-hidden="true" />
            </button>
            <output
              id="zoomLevel"
              class="flex flex-1 items-center justify-center text-xs tabular-nums text-foreground"
            >
              {zoomPct}%
            </output>
            <button
              type="button"
              class={stepClass}
              onclick={zoomIn}
              disabled={zoomValue >= ZOOM_MAX}
              aria-label="Zoom in"
            >
              <Plus size={12} aria-hidden="true" />
            </button>
          </div>
          <Button
            variant="outline"
            onclick={resetZoom}
            disabled={zoomPct === 100}
            aria-label="Reset zoom to 100%"
          >
            Reset
          </Button>
        </div>
      {/snippet}
    </SettingRow>
  </SettingGroup>

  <SettingGroup title="Application">
    {#if isTauri}
      <SettingRow
        id="closeBehavior"
        label="When closing the window"
        description={helpFor(CLOSE_BEHAVIOR_OPTIONS, closeBehavior)}
      >
        {#snippet children(helpId)}
          <Select
            id="closeBehavior"
            describedBy={helpId}
            label="When closing the window"
            value={closeBehavior}
            options={CLOSE_BEHAVIOR_OPTIONS}
            onchange={saveCloseBehavior}
          />
        {/snippet}
      </SettingRow>
    {/if}
    <SettingRow
      id="logLevel"
      label="Log level"
      description={`How much detail the backend writes to the logs. ${helpFor(LOG_LEVEL_OPTIONS, logLevel)}`}
    >
      {#snippet children(helpId)}
        <Select
          id="logLevel"
          describedBy={helpId}
          label="Log level"
          value={logLevel}
          options={LOG_LEVEL_OPTIONS}
          onchange={saveLogLevel}
        />
      {/snippet}
    </SettingRow>
  </SettingGroup>
</div>
