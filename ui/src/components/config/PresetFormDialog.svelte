<script>
  import BaseModal from '../common/BaseModal.svelte';
  import Button from '$lib/components/ui/button.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Label from '$lib/components/ui/label.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import { library } from '$lib/core/library.js';
  import { workflowChoices } from '$lib/core/workflow.js';
  import PresetSettingsPreview from './PresetSettingsPreview.svelte';
  import { Download, Save, X } from '@lucide/svelte';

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
  const Icon = $derived(isSave ? Save : Download);
  const labelClass = 'mb-1 flex h-4 items-center text-[0.6875rem] text-muted-foreground';
  let choices = $derived(workflowChoices($library.items));
</script>

<BaseModal
  bind:open
  {onClose}
  {titleId}
  maxWidthClass="max-w-md"
  panelClass="max-h-[85vh] flex flex-col"
>
  <div class="flex flex-shrink-0 items-center justify-between border-b border-border px-3 py-2">
    <div class="flex items-center gap-2">
      <Icon size={14} class="text-muted-foreground" aria-hidden="true" />
      <h2 id={titleId} class="text-sm font-semibold text-foreground">{title}</h2>
    </div>
    <button
      type="button"
      onclick={onClose}
      class="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
      aria-label="Close dialog"
    >
      <X size={14} aria-hidden="true" />
    </button>
  </div>

  <div class="min-h-0 flex-1 space-y-3 overflow-y-auto p-3">
    <div>
      <Label for={nameId} class={labelClass}>Name</Label>
      <Input
        id={nameId}
        bind:value={name}
        placeholder="e.g. My tracker config"
        required
        aria-invalid={error ? 'true' : undefined}
        aria-describedby={error ? `${nameId}-error` : undefined}
      />
    </div>

    <div>
      <Label for={descriptionId} class={labelClass}>Description (optional)</Label>
      <textarea
        id={descriptionId}
        bind:value={description}
        placeholder="What this preset is for"
        rows="2"
        class="block w-full resize-none rounded-md border border-input bg-background px-2.5 py-1.5 text-xs text-foreground transition-colors placeholder:text-muted-foreground focus-visible:border-ring focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
      ></textarea>
    </div>

    <div>
      <Label for="preset-automation" class={labelClass}>Automation</Label>
      <Select
        id="preset-automation"
        label="Preset automation"
        bind:value={selection}
        options={[
          { value: 'current', label: 'Current workflow' },
          { value: 'none', label: 'No automation' },
          ...choices.map(flow => ({ value: `flow:${flow.name}`, label: flow.name })),
        ]}
      />
    </div>

    <div>
      <div class={labelClass}>Included settings</div>
      <PresetSettingsPreview settings={instance} />
    </div>

    {#if error}
      <p id="{nameId}-error" role="alert" class="text-xs text-destructive">{error}</p>
    {/if}
  </div>

  <div class="flex flex-shrink-0 items-center justify-end gap-2 border-t border-border px-3 py-2">
    <Button size="sm" variant="secondary" onclick={onClose}>Cancel</Button>
    {#if isSave}
      <Button size="sm" variant="secondary" onclick={() => onSave(true)}>Save as default</Button>
      <Button size="sm" onclick={() => onSave(false)}>Save</Button>
    {:else}
      <Button size="sm" onclick={onExport}>Export</Button>
    {/if}
  </div>
</BaseModal>
