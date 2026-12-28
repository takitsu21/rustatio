<script>
  import { getContext } from 'svelte';
  import { Handle, Position } from '@xyflow/svelte';
  import { label, outputs } from '$lib/core/workflow.js';
  import { icons } from './icons.js';
  let Icon = $derived(icons[data.metric ?? data.kind]);
  let { data, id, selected: picked } = $props();
  const selected = getContext('selectedBlock');
  const edit = getContext('editBlock');
  const links = getContext('workflowLinks');
  const bulk = getContext('bulkAutomation');
  const mixedTarget = $derived(bulk?.mixedTarget);
  const text = $derived(label({ ...data, mixedTarget }));
  let condition = $derived(outputs(data.kind).length === 2);
</script>

<div
  class={[
    'blockbox',
    {
      vertical: edit,
      selected: selected() === id || (selected() === null && picked),
      condition,
      grouped: data.conditions,
      trigger: data.kind === 'update',
      destructive: data.kind === 'delete_file',
    },
  ]}
>
  {#if data.kind !== 'update'}<Handle
      type="target"
      class={links?.compatible(id) ? 'compatible' : ''}
      position={edit ? Position.Top : Position.Left}
      style="width:12px;height:12px;background:var(--color-card);border:2px solid var(--tone)"
    />{/if}
  <Icon size={16} class="shrink-0" aria-hidden="true" />
  {#if data.conditions}
    <div class="min-w-0" title={text}>
      {#if edit}
        <button class="font-bold hover:underline" onclick={() => edit(id, data)}>
          {data.kind.toUpperCase()} · {data.conditions.length}
        </button>
      {:else}
        <strong>{data.kind.toUpperCase()} · {data.kind === 'and' ? 'All' : 'Any'}</strong>
      {/if}
      {#each data.conditions.slice(0, 3) as rule, i (i)}
        <div class="truncate text-[11px]">
          {label({
            ...rule,
            kind: 'condition',
            mixedTarget,
            goal: rule.metric === 'target' ? data.goal : undefined,
          })}
        </div>
      {/each}
      {#if data.conditions.length > 3}<div>+{data.conditions.length - 3} more</div>{/if}
    </div>
  {:else if edit && (data.value != null || ['delete_file', 'cycle'].includes(data.kind))}
    <button class="text-left font-bold hover:underline" onclick={() => edit(id, data)}>
      {text}
    </button>
  {:else}
    <strong>{text}</strong>
  {/if}
  {#each outputs(data.kind) as port (port)}
    {const yes = $derived(port === 'next')}
    {#if condition}<span class={{ no: !yes }}>{yes ? 'Yes' : 'No'}</span>{/if}
    <Handle
      type="source"
      class={links?.compatible(id, port) ? 'compatible' : ''}
      id={port}
      position={edit ? Position.Bottom : Position.Right}
      style="{edit ? 'left' : 'top'}:{condition
        ? yes
          ? 25
          : 75
        : 50}%; background:var(--tone); width:12px; height:12px"
    />
  {/each}
</div>

<style>
  .blockbox :global(.compatible) {
    outline: 2px solid var(--color-stat-upload);
    outline-offset: 3px;
  }
  .blockbox {
    --tone: var(--color-stat-upload);
    width: 200px;
    min-height: 54px;
    display: flex;
    gap: 8px;
    align-items: center;
    background: color-mix(in srgb, var(--tone) 10%, var(--color-card));
    color: var(--color-foreground);
    border: 1px solid color-mix(in srgb, var(--tone) 65%, var(--color-card));
    border-radius: 8px;
    padding: 12px;
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .blockbox > :global(svg) {
    color: var(--tone);
  }
  .trigger {
    --tone: var(--color-primary);
  }
  .destructive {
    --tone: var(--color-stat-danger);
  }
  .condition {
    --tone: var(--color-stat-download);
    padding-right: 48px;
    min-height: 82px;
  }
  .selected {
    outline: 2px solid var(--tone);
    outline-offset: 3px;
  }
  .grouped {
    --tone: var(--color-stat-ratio);
  }
  span {
    position: absolute;
    right: 14px;
    top: 25%;
    transform: translateY(-50%);
    color: var(--color-muted-foreground);
    font-size: 11px;
  }
  span.no {
    top: 75%;
  }
  .vertical.condition {
    padding: 10px 12px 26px;
  }
  .vertical span {
    top: auto;
    right: auto;
    bottom: 8px;
    left: 25%;
    transform: translateX(-50%);
  }
  .vertical span.no {
    left: 75%;
  }
</style>
