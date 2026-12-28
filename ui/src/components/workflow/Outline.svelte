<script>
  import { ArrowRight } from '@lucide/svelte';
  import { label, logic, outline } from '$lib/core/workflow.js';
  import { icons } from './icons.js';
  let { flow } = $props();
  let diagram = $derived(outline(flow));
</script>

{#snippet chip(block)}
  {const Icon = $derived(icons[block.metric ?? block.kind])}
  {const group = $derived(logic[block.kind])}
  <span class="chip {block.kind}" title={label(block)}>
    <Icon size={14} class="shrink-0" aria-hidden="true" />
    {#if group}
      {block.kind.toUpperCase()} · {block.conditions.length} conditions
      <span class="sr-only">{label(block)}</span>
    {:else}
      {block.kind === 'update' ? 'Update' : label(block).replace('>=', '≥').replace('<=', '≤')}
    {/if}
  </span>
{/snippet}

<div class="flex flex-wrap items-center gap-y-1.5 text-xs">
  {#each diagram.path as block, i (i)}
    <span class="flex min-w-0 items-center">
      {#if i}<ArrowRight
          size={13}
          class="mx-1.5 shrink-0 text-muted-foreground"
          aria-hidden="true"
        />{/if}
      {@render chip(block)}
    </span>
  {/each}
  {#if diagram.branches.length}
    <div class="ml-2 grid gap-1 border-l border-border pl-2">
      {#each diagram.branches as branch (branch.label)}
        <div class="flex items-center gap-1">
          <span class="w-6 text-muted-foreground">{branch.label}</span>
          {@render chip(branch.block)}
        </div>
      {/each}
    </div>
  {/if}
  {#if diagram.remaining}<span class="ml-2 text-muted-foreground">
      +{diagram.remaining} more
    </span>{/if}
</div>

<style>
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 7px;
    border-radius: 4px;
    --tone: var(--color-stat-upload);
    background: color-mix(in srgb, var(--tone) 14%, var(--color-background));
    overflow-wrap: anywhere;
  }
  .chip > :global(svg) {
    color: var(--tone);
  }
  .update {
    --tone: var(--color-primary);
  }
  .condition {
    --tone: var(--color-stat-download);
  }
  .and,
  .or {
    --tone: var(--color-stat-ratio);
  }
  .stop,
  .delete,
  .delete_file {
    --tone: var(--color-stat-danger);
  }
</style>
