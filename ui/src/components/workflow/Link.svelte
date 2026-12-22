<script>
  import { getContext } from 'svelte';
  import { BaseEdge, EdgeReconnectAnchor, EdgeToolbar, getBezierPath } from '@xyflow/svelte';
  import { Plus, Trash2 } from '@lucide/svelte';

  let props = $props();
  const links = getContext('workflowLinks');
  let path = $derived(getBezierPath(props));
  let active = $derived(props.selected || links.hover() === props.id);
</script>

<BaseEdge
  path={path[0]}
  interactionWidth={26}
  style={active
    ? 'stroke:var(--color-primary);stroke-width:3'
    : 'stroke:var(--color-muted-foreground);stroke-width:1.6'}
/>
{#if props.selected && links.single()}
  {#each ['source', 'target'] as type (type)}
    <EdgeReconnectAnchor
      {type}
      position={{ x: props[`${type}X`], y: props[`${type}Y`] }}
      size={22}
      title={`Drag to change ${type}`}
    >
      <span class="anchor"></span>
    </EdgeReconnectAnchor>
  {/each}
  <EdgeToolbar x={path[1]} y={path[2]} isVisible style="pointer-events:none">
    <div class="tools nodrag nopan">
      <button onclick={() => links.insert(props.id)}><Plus size={14} />Insert</button>
      <button
        aria-label="Delete link"
        title="Delete link (Del)"
        onclick={() => links.remove(props.id)}
      >
        <Trash2 size={15} />
      </button>
    </div>
  </EdgeToolbar>
{/if}

<style>
  .anchor {
    display: block;
    width: 22px;
    height: 22px;
    border: 2px solid var(--color-primary);
    border-radius: 50%;
    cursor: grab;
  }
  .tools {
    pointer-events: auto;
    display: flex;
    transform: translateY(-30px);
    background: var(--color-popover);
    border: 1px solid var(--color-primary);
    border-radius: 7px;
    overflow: hidden;
    color: var(--color-popover-foreground);
  }
  button {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 7px;
    cursor: pointer;
  }
  button:last-child {
    color: var(--color-stat-danger);
  }
  button:hover,
  button:focus-visible {
    background: var(--color-muted);
  }
</style>
