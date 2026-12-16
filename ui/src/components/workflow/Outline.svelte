<script>
  import { ArrowRight } from '@lucide/svelte';
  import { label, logic, outline } from '$lib/core/workflow.js';
  import { icons } from './icons.js';
  let { flow } = $props();
  let diagram = $derived(outline(flow));
</script>

{#snippet chip(block)}
  {@const Icon = icons[block.metric ?? block.kind]}
  {@const group = logic[block.kind]}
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

<div class="flex flex-wrap items-center gap-y-1.5 text-[0.6875rem]">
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
    color: light-dark(#11634c, #67d6a3);
    background: color-mix(in srgb, currentColor 10%, var(--color-background));
    overflow-wrap: anywhere;
  }
  .update {
    color: light-dark(#6941ac, #b59cf6);
  }
  .condition {
    color: light-dark(#145595, #79b8ff);
  }
  .and,
  .or {
    color: light-dark(#805409, #e9bb68);
  }
  .stop,
  .delete,
  .delete_file {
    color: light-dark(#9e3232, #ff9393);
  }
</style>
