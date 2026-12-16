<script>
  import BaseModal from '../common/BaseModal.svelte';
  import Dropdown from '../common/Dropdown.svelte';
  import { library } from '$lib/core/library.js';
  import { workflowChoices } from '$lib/core/workflow.js';
  import PresetSettingsPreview from './PresetSettingsPreview.svelte';
  import { X } from '@lucide/svelte';

  let {
    open = $bindable(false),
    mode = 'save',
    name = $bindable(''),
    description = $bindable(''),
    instance,
    selection = $bindable('current'),
    error = '',
    onClose = () => {},
    onSave = () => {},
    onExport = () => {},
  } = $props();

  const isSave = $derived(mode === 'save');
  const title = $derived(isSave ? 'Save preset' : 'Export preset');
  const titleId = $derived(isSave ? 'save-dialog-title' : 'export-dialog-title');
  const nameId = $derived(isSave ? 'save-preset-name' : 'preset-name');
  const descriptionId = $derived(isSave ? 'save-preset-description' : 'preset-description');
  let choices = $derived(workflowChoices($library.items));
</script>

<BaseModal
  bind:open
  {onClose}
  {titleId}
  maxWidthClass="max-w-md"
  panelClass="max-h-[85vh] flex flex-col"
>
  <div class="flex items-center justify-between p-4 border-b border-border">
    <h3 id={titleId} class="text-xs font-semibold uppercase tracking-wider text-foreground">
      {title}
    </h3>
    <button
      onclick={onClose}
      class="p-1 flex h-6 w-6 items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
      aria-label="Close dialog"
    >
      <X size={18} />
    </button>
  </div>

  <div class="p-4 space-y-4 overflow-auto">
    <div>
      <label
        for={nameId}
        class="mb-1 block text-[0.625rem] uppercase tracking-wider text-muted-foreground"
      >
        Preset Name <span class="text-stat-leecher">*</span>
      </label>
      <input
        id={nameId}
        type="text"
        bind:value={name}
        placeholder="e.g., My Tracker Config"
        class="w-full h-8 border border-input bg-background px-2.5 text-xs text-foreground focus:border-ring focus:outline-none"
      />
    </div>

    <div>
      <label
        for={descriptionId}
        class="mb-1 block text-[0.625rem] uppercase tracking-wider text-muted-foreground"
      >
        Description <span class="text-muted-foreground text-xs">(optional)</span>
      </label>
      <textarea
        id={descriptionId}
        bind:value={description}
        placeholder="Describe what this preset is for..."
        rows="2"
        class="w-full h-8 border border-input bg-background px-2.5 text-xs text-foreground focus:border-ring focus:outline-none resize-none"
      ></textarea>
    </div>

    <PresetSettingsPreview settings={instance} />
    <div class="space-y-1 text-xs">
      Automation
      <Dropdown
        label="Preset automation"
        value={selection}
        options={[
          { value: 'current', label: 'Current workflow' },
          { value: 'none', label: 'No automation' },
          ...choices.map(flow => ({
            value: `flow:${flow.name}`,
            label: flow.name,
          })),
        ]}
        onchange={value => (selection = value)}
      />
    </div>
    {#if error}
      <p class="text-sm text-stat-leecher">{error}</p>
    {/if}
  </div>

  <div class="flex justify-end gap-3 p-4 border-t border-border">
    <button
      type="button"
      onclick={onClose}
      class="cursor-pointer border border-border px-2.5 py-1 text-[0.6875rem] font-medium transition-colors hover:bg-muted"
    >
      Cancel
    </button>
    {#if isSave}
      <button
        type="button"
        onclick={() => onSave(false)}
        class="cursor-pointer border border-border px-2.5 py-1 text-[0.6875rem] font-medium transition-colors hover:bg-muted"
      >
        Save
      </button>
      <button
        type="button"
        onclick={() => onSave(true)}
        class="cursor-pointer bg-primary px-2.5 py-1 text-[0.6875rem] font-semibold text-primary-foreground transition-colors hover:bg-primary/90"
      >
        Save and Set Default
      </button>
    {:else}
      <button
        type="button"
        onclick={onExport}
        class="cursor-pointer bg-primary px-2.5 py-1 text-[0.6875rem] font-semibold text-primary-foreground transition-colors hover:bg-primary/90"
      >
        Export
      </button>
    {/if}
  </div>
</BaseModal>
