<script>
  import PresetIcon from './PresetIcon.svelte';
  import PresetSettingsPreview from './PresetSettingsPreview.svelte';
  import { Check, CircleAlert, Eye, Star, Trash2, Workflow } from '@lucide/svelte';
  import { impact } from '$lib/core/workflow.js';
  import { storeWorkflow } from '$lib/core/library.js';
  import Outline from '../workflow/Outline.svelte';
  import Actions from '../common/Actions.svelte';

  let preview = $state(false);
  let confirmDelete = $state(false);
  let error = $state('');
  let flow = $derived(preset.settings.workflow);
  let more = $derived([
    ...(flow ? [{ label: 'View workflow', icon: Eye, run: () => (preview = true) }] : []),
    ...(custom
      ? [{ label: 'Delete preset', icon: Trash2, danger: true, run: () => (confirmDelete = true) }]
      : []),
  ]);

  let {
    preset,
    applied = false,
    isDefault = false,
    custom = false,
    pending = false,
    onApply = () => {},
    onSetDefault = () => {},
    onClearDefault = () => {},
    onDelete = () => {},
  } = $props();

  async function remove() {
    confirmDelete = false;
    error = '';
    await Promise.resolve(onDelete()).catch(reason => (error = String(reason)));
  }
</script>

<article class="preset-card" class:chosen={isDefault} aria-label={preset.name}>
  <header class="flex flex-wrap items-start gap-2.5">
    <span class="icon-tile">
      <PresetIcon icon={preset.icon} size={18} class="text-primary" />
    </span>
    <div class="min-w-0 flex-1">
      <div class="flex flex-wrap items-center gap-1.5">
        <h3 class="font-semibold text-foreground">{preset.name}</h3>
        {#if custom}
          <span class="tag">Custom</span>
        {:else if preset.recommended}
          <span class="tag primary">Recommended</span>
        {/if}
        {#if applied}
          <span class="tag upload">
            <Check size={12} strokeWidth={2.5} aria-hidden="true" />Applied
          </span>
        {/if}
        {#if isDefault}
          <span class="gold flex items-center gap-1 text-[0.6875rem]">
            <Star size={13} fill="currentColor" aria-hidden="true" />Default
          </span>
        {/if}
      </div>
      <p class="mt-1 text-[0.6875rem] text-muted-foreground">{preset.description}</p>
    </div>
    {#if more.length}
      <Actions label={`More actions for ${preset.name}`} options={more} disabled={pending} />
    {/if}
  </header>

  <PresetSettingsPreview settings={preset.settings} />

  {#if flow}
    <div class="automation border-t border-border pt-2.5">
      <div class="mb-1.5 flex flex-wrap items-center justify-between gap-2">
        <span class="flex items-center gap-1.5 text-muted-foreground">
          <Workflow size={14} aria-hidden="true" />Automation
        </span>
        <button type="button" class="link" onclick={() => (preview = true)}>
          <Eye size={13} aria-hidden="true" />View workflow
        </button>
      </div>
      <Outline {flow} />
    </div>
  {:else}
    <p class="automation border-t border-border pt-2.5 text-muted-foreground">
      <Workflow size={14} aria-hidden="true" />No automation
    </p>
  {/if}

  {#if flow && impact(flow).file}
    <p class="warning">
      <CircleAlert size={14} aria-hidden="true" />Deletes watch-folder .torrent files automatically.
    </p>
  {/if}
  {#if flow && impact(flow).instance}
    <p class="warning">
      <CircleAlert size={14} aria-hidden="true" />Includes automatic instance deletion.
    </p>
  {/if}
  {#if error}<p role="alert" class="warning">{error}</p>{/if}

  {#if confirmDelete}
    <div role="alert" class="confirm">
      <p>Delete this preset? Existing instances keep their settings.</p>
      <div class="flex justify-end gap-1.5">
        <button type="button" onclick={() => (confirmDelete = false)}>Cancel</button>
        <button type="button" class="danger" disabled={pending} onclick={remove}>
          Delete preset
        </button>
      </div>
    </div>
  {/if}

  {#if !custom && preset.tips?.length}
    <details class="text-[0.6875rem]">
      <summary class="cursor-pointer text-muted-foreground transition-colors hover:text-foreground">
        Why these settings?
      </summary>
      <ul class="mt-2 space-y-1 pl-4 text-muted-foreground">
        {#each preset.tips as tip, tipIndex (tipIndex)}
          <li class="list-disc">{tip}</li>
        {/each}
      </ul>
    </details>
  {/if}

  <div class="controls flex flex-wrap items-center gap-1.5">
    <button
      type="button"
      class="set-default"
      disabled={pending}
      aria-label={isDefault ? `Clear default for ${preset.name}` : `Set ${preset.name} as default`}
      onclick={isDefault ? onClearDefault : onSetDefault}
    >
      <Star
        size={13}
        class="gold"
        fill={isDefault ? 'currentColor' : 'none'}
        aria-hidden="true"
      />{isDefault ? 'Clear default' : 'Set default'}
    </button>
    <button type="button" class="primary ml-auto" disabled={pending} onclick={onApply}>
      {#if applied}<Check size={13} aria-hidden="true" />{/if}Apply
    </button>
  </div>

  {#if preview}
    {#await import('../workflow/Workflow.svelte') then module}
      <module.default
        instance={{ ...preset.settings, workflow: { ...flow, name: `${preset.name} copy` } }}
        count={0}
        save={copy => storeWorkflow(null, copy)}
        close={() => (preview = false)}
      />
    {:catch reason}
      <p role="alert" class="warning">{String(reason)}</p>
    {/await}
  {/if}
</article>

<style>
  article {
    container-type: inline-size;
  }
  .preset-card {
    display: grid;
    gap: 10px;
    padding: 12px;
    border: 1px solid var(--color-border);
    border-radius: 6px;
    background: var(--color-background);
    transition: border-color 120ms ease;
  }
  .preset-card:hover {
    border-color: color-mix(in srgb, var(--color-primary) 40%, var(--color-border));
  }
  .preset-card.chosen {
    border-color: light-dark(#946a1a, #b49455);
  }
  .icon-tile {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    border: 1px solid var(--color-border);
    border-radius: 5px;
    background: var(--color-muted);
  }
  .tag {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 1px 5px;
    border: 1px solid var(--color-border);
    border-radius: 3px;
    background: var(--color-muted);
    color: var(--color-muted-foreground);
    font-size: 0.5625rem;
    font-weight: 600;
  }
  .tag.primary {
    border-color: color-mix(in srgb, var(--color-primary) 40%, transparent);
    background: color-mix(in srgb, var(--color-primary) 10%, transparent);
    color: var(--color-primary);
  }
  .tag.upload {
    border-color: color-mix(in srgb, var(--color-stat-upload) 40%, transparent);
    background: color-mix(in srgb, var(--color-stat-upload) 10%, transparent);
    color: var(--color-stat-upload);
  }
  .automation {
    display: grid;
    gap: 2px;
  }
  .warning {
    display: flex;
    align-items: flex-start;
    gap: 5px;
    color: var(--color-destructive);
    font-size: 0.6875rem;
  }
  .warning :global(svg) {
    flex-shrink: 0;
    margin-top: 1px;
  }
  .confirm {
    display: grid;
    gap: 8px;
    padding: 8px;
    border: 1px solid color-mix(in srgb, var(--color-destructive) 40%, var(--color-border));
    border-radius: 4px;
    background: color-mix(in srgb, var(--color-destructive) 8%, var(--color-background));
    font-size: 0.6875rem;
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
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
  button:focus-visible,
  summary:focus-visible {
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
    padding-inline: 12px;
  }
  button.primary:hover,
  button.primary:focus-visible {
    background: color-mix(in srgb, var(--color-primary), var(--color-foreground) 12%);
  }
  button.danger {
    border-color: color-mix(in srgb, var(--color-destructive) 50%, var(--color-border));
    color: var(--color-destructive);
  }
  button.link {
    min-height: 26px;
    padding: 2px 4px;
    border-color: transparent;
    color: var(--color-primary);
  }
  .preset-card :global(.gold) {
    color: light-dark(#805409, #e9bb68);
  }
  @container (max-width: 360px) {
    .controls button {
      flex: 1;
    }
    .controls .primary {
      margin-left: 0;
    }
  }
</style>
