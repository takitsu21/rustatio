<script>
  import { setContext, untrack } from 'svelte';
  import { SvelteFlow, Background, Controls } from '@xyflow/svelte';
  import '@xyflow/svelte/dist/style.css';
  import { changeBlock, graph, metrics, actions } from '$lib/core/workflow.js';
  import Dropdown from '../common/Dropdown.svelte';
  import Block from './Block.svelte';
  import Group from './Group.svelte';

  let { flow, goal, apply } = $props();
  const layout = untrack(() => graph(flow, true));
  for (const node of layout.nodes) {
    if (node.data.conditions) node.data.goal = untrack(() => goal);
    if (node.data.metric === 'target') node.data.goal = untrack(() => goal) ?? node.data.value;
  }
  let nodes = $state.raw(layout.nodes);
  let edges = $state.raw(layout.edges);
  let dialog;
  let index = $state(null);
  let block = $derived(flow.blocks[index]);
  let op = $state('>=');
  let value = $state(0);
  let group = $state.raw(null);

  setContext('selectedBlock', () => (index === null ? null : String(index)));
  setContext('editBlock', (id, data) => {
    index = Number(id);
    group = data.conditions ? { kind: data.kind, conditions: data.conditions } : null;
    op = data.op;
    value = data.goal ?? data.value;
    dialog.showModal();
  });

  function submit(event) {
    event.preventDefault();
    const next = group
      ? {
          ...flow,
          blocks: flow.blocks.map((item, i) => (i === index ? { ...item, ...group } : item)),
        }
      : block?.kind === 'delete_file'
        ? flow
        : changeBlock(flow, index, op, value);
    dialog.close();
    apply(next);
  }
</script>

<div class="absolute inset-0">
  <SvelteFlow
    bind:nodes
    bind:edges
    nodeTypes={{ block: Block }}
    fitView
    fitViewOptions={{ padding: { left: 48, right: 16, y: 16 }, maxZoom: 1.1 }}
    minZoom={0.05}
    nodesDraggable={false}
    nodesConnectable={false}
    elementsSelectable={false}
    deleteKey={null}
    zoomOnScroll={false}
    preventScrolling={false}
    defaultEdgeOptions={{ style: 'stroke:#8694ac;stroke-width:1.6' }}
  >
    <Background color="#434957" gap={20} />
    <Controls showLock={false} />
  </SvelteFlow>
</div>
<dialog
  bind:this={dialog}
  onclose={() => (index = null)}
  aria-label="Edit block"
  class="m-auto max-h-[85dvh] w-72 overflow-auto rounded-md border bg-card p-4 text-card-foreground"
>
  {#if block}
    <form class="grid gap-3" onsubmit={submit}>
      {#if group}
        <Group data={group} edit={changes => (group = { ...group, ...changes })} />
      {:else}
        <strong>
          {block.kind === 'condition'
            ? metrics[block.metric === 'target' ? 'ratio' : block.metric]
            : block.kind === 'delete_file'
              ? actions[block.kind]
              : `${actions[block.kind]} (KiB/s)`}
        </strong>
        {#if block.metric === 'target'}
          <p>Saving replaces the instance target with a fixed ratio.</p>
        {/if}
        {#if block.kind === 'condition'}
          <Dropdown
            label="Compare"
            value={op}
            options={['>=', '>', '<=', '<'].map(value => ({ value, label: value }))}
            onchange={next => (op = next)}
          />
        {/if}
        {#if block.kind === 'delete_file'}
          <p>
            Removes the .torrent file from the watch folder and the instance. Downloaded content is
            kept.
          </p>
        {:else}
          <label>
            Value
            <input
              class="mt-1 w-full border bg-background p-2"
              type="number"
              min="0"
              step="any"
              max={block.kind === 'condition' ? undefined : 1000000}
              required
              bind:value
            />
          </label>
        {/if}
      {/if}
      <div class="flex justify-end gap-2">
        <button type="button" class="rounded border px-3 py-2" onclick={() => dialog.close()}>
          Cancel
        </button>
        <button class="rounded bg-primary px-3 py-2 text-primary-foreground">Save</button>
      </div>
    </form>
  {/if}
</dialog>
