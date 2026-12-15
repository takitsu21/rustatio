<script>
  import Button from '$lib/components/ui/button.svelte';
  import PresetIcon from './PresetIcon.svelte';
  import PresetSettingsPreview from './PresetSettingsPreview.svelte';
  import { Check, Trash2 } from '@lucide/svelte';

  let {
    preset,
    applied = false,
    isDefault = false,
    custom = false,
    onApply = () => {},
    onSetDefault = () => {},
    onClearDefault = () => {},
    onDelete = () => {},
  } = $props();
</script>

<div
  class="border border-border p-3 transition-colors hover:border-primary/40 {!custom &&
  preset.recommended
    ? 'ring-1 ring-primary/30'
    : ''}"
>
  <!-- Header row with title and action button -->
  <div class="flex items-start justify-between gap-3 mb-2">
    <div class="flex items-center gap-2 flex-wrap flex-1 min-w-0">
      <PresetIcon icon={preset.icon} size={20} class="flex-shrink-0 text-primary" />
      <h3 class="font-semibold text-foreground">{preset.name}</h3>
      {#if custom}
        <span
          class="border border-border bg-muted px-1.5 py-px text-[0.5625rem] uppercase tracking-wider text-muted-foreground"
        >
          Custom
        </span>
      {:else if preset.recommended}
        <span
          class="border border-primary/40 bg-primary/10 px-1.5 py-px text-[0.5625rem] font-semibold uppercase tracking-wider text-primary"
        >
          Recommended
        </span>
      {/if}
    </div>
    <!-- Action buttons in header -->
    <div class="flex items-center gap-1 flex-shrink-0">
      {#if applied}
        <span
          class="inline-flex items-center gap-1 border border-stat-upload/40 bg-stat-upload/10 px-1.5 py-0.5 text-[0.625rem] font-semibold text-stat-upload"
        >
          <Check size={14} strokeWidth={2.5} />
          Applied
        </span>
      {:else}
        <Button size="sm" onclick={onApply}>Apply</Button>
      {/if}
      {#if isDefault}
        <button
          onclick={onClearDefault}
          class="{custom
            ? ''
            : 'ml-1 '}cursor-pointer border border-primary/40 bg-primary/10 px-1.5 py-0.5 text-[0.625rem] font-medium text-primary transition-colors hover:bg-primary/20"
          title="Click to clear default"
        >
          ★ Default
        </button>
      {:else}
        <button
          onclick={onSetDefault}
          class="{custom
            ? ''
            : 'ml-1 '}cursor-pointer border border-border px-1.5 py-0.5 text-[0.625rem] font-medium transition-colors hover:bg-muted"
          title="Set as default for new instances"
        >
          Set Default
        </button>
      {/if}
      {#if custom}
        <button
          onclick={onDelete}
          class="p-2 rounded hover:bg-stat-leecher/10 text-muted-foreground hover:text-stat-leecher transition-colors"
          aria-label="Delete preset"
        >
          <Trash2 size={16} />
        </button>
      {/if}
    </div>
  </div>

  <p class="mb-2 text-[0.6875rem] text-muted-foreground">{preset.description}</p>

  <!-- Settings preview -->
  <PresetSettingsPreview settings={preset.settings} class={custom ? '' : 'mb-2'} />

  {#if !custom}
    <!-- Tips -->
    <details class="text-xs">
      <summary class="cursor-pointer text-muted-foreground hover:text-foreground transition-colors">
        Why these settings?
      </summary>
      <ul class="mt-2 space-y-1 text-muted-foreground pl-4">
        {#each preset.tips as tip, tipIndex (tipIndex)}
          <li class="list-disc">{tip}</li>
        {/each}
      </ul>
    </details>
  {/if}
</div>
