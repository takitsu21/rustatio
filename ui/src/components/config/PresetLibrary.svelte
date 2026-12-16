<script>
  import { Download, Search, Star, Upload, X } from '@lucide/svelte';
  import { library, setDefault } from '$lib/core/library.js';
  import { automationOptions, automationTarget, automationValue } from '$lib/core/automation.js';
  import { workflowChoices } from '$lib/core/workflow.js';
  import { groupPresets, presetFilters } from '$lib/presets/search.js';
  import Dropdown from '../common/Dropdown.svelte';
  import Actions from '../common/Actions.svelte';
  import PresetCard from './PresetCard.svelte';

  let {
    builtIn = [],
    custom = [],
    defaultPresetId = null,
    defaultPresetName = 'Rustatio defaults',
    appliedPresetId = null,
    instance = null,
    saving = false,
    error = '',
    message = '',
    onApply = () => {},
    onSetDefault = () => {},
    onClearDefault = () => {},
    onDelete = () => {},
    onSaveCurrent = () => {},
    onExportCurrent = () => {},
    onImport = () => {},
  } = $props();

  let query = $state('');
  let filter = $state('all');
  let changing = $state(false);
  let defaultPending = $state(false);
  let defaultMessage = $state('');
  let defaultError = $state('');
  let fileInput;
  const defaultsId = $props.id();
  let allPresets = $derived([...builtIn, ...custom]);
  let groups = $derived(
    groupPresets({ builtIn, custom }, { query, filter, defaultId: defaultPresetId })
  );
  let choices = $derived(workflowChoices($library.items));
  let automationLabel = $derived(
    $library.disabled ? 'No automation' : ($library.default?.name ?? 'Use preset workflow')
  );
  let menu = $derived([
    { label: 'Import preset file', icon: Upload, run: () => fileInput?.click() },
    ...(instance ? [{ label: 'Export current config', icon: Download, run: onExportCurrent }] : []),
  ]);
  let empty = $derived(groups.every(group => !group.items.length));

  async function selectDefault(id) {
    const preset = allPresets.find(item => item.id === id);
    if (id && !preset) return;
    defaultPending = true;
    defaultError = defaultMessage = '';
    await Promise.resolve(preset ? onSetDefault(preset) : onClearDefault()).then(
      () => {
        defaultMessage = preset ? `${preset.name} is the default.` : 'Default cleared.';
      },
      reason => (defaultError = String(reason))
    );
    defaultPending = false;
  }

  async function changeAutomation(value) {
    defaultPending = true;
    defaultError = defaultMessage = '';
    const { flow, disabled } = automationTarget(value, choices);
    await setDefault(flow, disabled).then(
      () => {
        defaultMessage =
          value === 'none'
            ? 'Default automation set to none.'
            : flow
              ? `${flow.name} is the default automation.`
              : 'Default automation uses the preset workflow.';
      },
      reason => (defaultError = String(reason))
    );
    defaultPending = false;
  }

  function resetFilters() {
    query = '';
    filter = 'all';
  }

  function pickFile(event) {
    Promise.resolve()
      .then(() => onImport(event))
      .catch(() => {});
  }
</script>

<div class="preset-library space-y-3 text-xs">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <h3 class="font-semibold">Presets</h3>
    <div class="flex items-center gap-1.5">
      <button
        type="button"
        class="primary"
        disabled={!instance || saving}
        title={instance ? 'Save current instance as a preset' : 'Select an instance first'}
        onclick={onSaveCurrent}
      >
        Save current
      </button>
      <Actions label="More preset actions" options={menu} disabled={saving} />
    </div>
  </div>
  <input
    bind:this={fileInput}
    type="file"
    accept=".json"
    class="hidden"
    aria-label="Import preset file"
    onchange={pickFile}
  />

  <div class="grid gap-2 sm:grid-cols-[1fr_10.5rem]">
    <label
      class="flex items-center gap-2 rounded-md border border-border bg-background px-2.5 focus-within:ring-2 focus-within:ring-ring"
    >
      <Search size={15} class="text-muted-foreground" aria-hidden="true" />
      <input
        type="search"
        class="min-w-0 flex-1 py-2 outline-none"
        placeholder="Search presets"
        aria-label="Search presets"
        bind:value={query}
      />
    </label>
    <Dropdown
      label="Filter presets"
      value={filter}
      options={presetFilters}
      onchange={value => (filter = value)}
    />
  </div>

  <div class="rounded-md border border-border bg-muted p-2.5">
    <div class="flex flex-wrap items-center gap-2">
      <Star class="gold" size={16} aria-hidden="true" />
      <div class="min-w-0 flex-1">
        <p class="text-[0.6875rem] text-muted-foreground">Defaults for new instances and imports</p>
        <strong class="break-words">{defaultPresetName} · {automationLabel}</strong>
      </div>
      <button
        type="button"
        disabled={saving || defaultPending}
        aria-expanded={changing}
        aria-controls={defaultsId}
        onclick={() => (changing = !changing)}
      >
        {changing ? 'Done' : 'Change'}
      </button>
    </div>
    {#if changing}
      <div id={defaultsId} class="mt-3 grid gap-2 sm:grid-cols-2" inert={saving || defaultPending}>
        <div>
          <span class="mb-1 block text-[0.6875rem] text-muted-foreground">Preset</span>
          <Dropdown
            label="Default preset"
            value={defaultPresetId ?? ''}
            options={[
              { value: '', label: 'Rustatio defaults' },
              ...allPresets.map(item => ({ value: item.id, label: item.name })),
              ...(defaultPresetId && !allPresets.some(item => item.id === defaultPresetId)
                ? [{ value: defaultPresetId, label: defaultPresetName }]
                : []),
            ]}
            onchange={selectDefault}
          />
        </div>
        <div>
          <span class="mb-1 block text-[0.6875rem] text-muted-foreground">Automation</span>
          <Dropdown
            label="Default automation"
            value={automationValue($library)}
            options={automationOptions(choices, $library)}
            onchange={changeAutomation}
          />
        </div>
      </div>
    {/if}
    {#if defaultMessage}<p role="status" class="mt-2 text-[0.6875rem]">{defaultMessage}</p>{/if}
    {#if defaultError}<p role="alert" class="mt-2 text-[0.6875rem] text-destructive">
        {defaultError}
      </p>{/if}
  </div>

  {#if error}<p role="alert" class="text-destructive">{error}</p>{/if}
  {#if message}<p role="status">{message}</p>{/if}

  {#if empty && (query.trim() || filter === 'default')}
    <p role="status" class="flex flex-wrap items-center gap-2">
      {filter === 'default' && !defaultPresetId
        ? 'No default preset is set.'
        : 'No matching presets.'}
      <button type="button" onclick={resetFilters}>
        <X size={13} aria-hidden="true" />Clear filters
      </button>
    </p>
  {/if}

  {#each groups as group (group.id)}
    {@const customGroup = group.id === 'custom'}
    {#if group.items.length || (!query.trim() && filter !== 'default')}
      <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
        <h4 class="font-semibold">
          {group.title} <span class="ml-1 text-muted-foreground">{group.items.length}</span>
        </h4>
      </div>
      {#each group.items as preset (preset.id)}
        <PresetCard
          {preset}
          custom={customGroup}
          applied={appliedPresetId === preset.id}
          isDefault={defaultPresetId === preset.id}
          pending={saving}
          onApply={() => onApply(preset)}
          onSetDefault={() => onSetDefault(preset)}
          {onClearDefault}
          onDelete={() => onDelete(preset.id)}
        />
      {:else}
        <p class="text-muted-foreground">
          {customGroup
            ? 'No custom presets yet. Save the current instance as a preset or import a preset file.'
            : 'No matching built-in presets.'}
        </p>
      {/each}
    {/if}
  {/each}
</div>

<style>
  button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-height: 30px;
    padding: 5px 9px;
    border: 1px solid var(--color-border);
    border-radius: 4px;
    background: transparent;
    color: var(--color-foreground);
    font-size: 0.6875rem;
    font-weight: 500;
    cursor: pointer;
    transition: background-color 120ms ease;
  }
  button:hover,
  button:focus-visible {
    background: var(--color-muted);
  }
  button:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }
  button:disabled {
    opacity: 0.55;
    cursor: default;
  }
  button.primary {
    background: var(--color-primary);
    color: var(--color-primary-foreground);
    border-color: transparent;
    padding-inline: 11px;
  }
  button.primary:hover,
  button.primary:focus-visible {
    background: color-mix(in srgb, var(--color-primary), var(--color-foreground) 12%);
  }
  .preset-library :global(.gold) {
    color: light-dark(#805409, #e9bb68);
  }
</style>
