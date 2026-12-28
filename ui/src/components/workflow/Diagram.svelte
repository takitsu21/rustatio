<script>
  import { setContext, untrack } from 'svelte';
  import { SvelteFlow, Background, Controls } from '@xyflow/svelte';
  import '@xyflow/svelte/dist/style.css';
  import { changeBlock, graph, metrics, actions } from '$lib/core/workflow.js';
  import { X } from '@lucide/svelte';
  import Button from '$lib/components/ui/button.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Label from '$lib/components/ui/label.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import Block from './Block.svelte';
  import Cycle from './Cycle.svelte';
  import Group from './Group.svelte';
  import Refit from './Refit.svelte';

  const fitViewOptions = { padding: { left: 48, right: 16, y: 16 }, maxZoom: 1.1 };

  let { flow, goal, apply } = $props();
  const layout = untrack(() => graph(flow, true));
  for (const node of layout.nodes) {
    if (node.data.conditions) node.data.goal = untrack(() => goal);
    if (node.data.metric === 'target') node.data.goal = untrack(() => goal) ?? node.data.value;
  }
  let nodes = $state.raw(layout.nodes);
  let edges = $state.raw(layout.edges);
  const id = $props.id();
  let dialog;
  let index = $state(null);
  let block = $derived(flow.blocks[index]);
  let op = $state('>=');
  let value = $state(0);
  let draft = $state.raw(null);

  setContext('selectedBlock', () => (index === null ? null : String(index)));
  setContext('editBlock', (id, data) => {
    index = Number(id);
    if (data.conditions) draft = { kind: data.kind, conditions: data.conditions };
    else draft = data.kind === 'cycle' ? { ...flow.blocks[index] } : null;
    op = data.op;
    value = data.goal ?? data.value;
    dialog.showModal();
  });

  function submit(event) {
    event.preventDefault();
    const next = draft
      ? {
          ...flow,
          blocks: flow.blocks.map((item, i) => (i === index ? { ...item, ...draft } : item)),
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
    {fitViewOptions}
    minZoom={0.05}
    nodesDraggable={false}
    nodesConnectable={false}
    elementsSelectable={false}
    deleteKey={null}
    zoomOnScroll={false}
    preventScrolling={false}
    defaultEdgeOptions={{ style: 'stroke:var(--color-muted-foreground);stroke-width:1.6' }}
  >
    <Background color="var(--color-input)" gap={20} />
    <Controls showLock={false} />
    <Refit options={fitViewOptions} />
  </SvelteFlow>
</div>
<dialog
  bind:this={dialog}
  onclose={() => (index = null)}
  aria-labelledby="{id}-title"
  class="m-auto max-h-[85dvh] w-[calc(100%-2rem)] max-w-sm overflow-hidden rounded-xl border border-border bg-card p-0 text-card-foreground shadow-lg backdrop:bg-black/50"
>
  {#if block}
    <form class="flex max-h-[85dvh] flex-col text-xs" onsubmit={submit}>
      <div class="flex flex-shrink-0 items-center justify-between border-b border-border px-3 py-2">
        <h2 id="{id}-title" class="text-sm font-semibold text-foreground">
          {#if draft}
            {draft.conditions ? 'Edit conditions' : actions.cycle}
          {:else if block.kind === 'condition'}
            {metrics[block.metric === 'target' ? 'ratio' : block.metric]}
          {:else}
            {actions[block.kind]}
          {/if}
        </h2>
        <button
          type="button"
          onclick={() => dialog.close()}
          class="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
          aria-label="Close dialog"
        >
          <X size={14} aria-hidden="true" />
        </button>
      </div>
      <div class="grid min-h-0 flex-1 gap-3 overflow-y-auto p-3">
        {#if draft?.kind === 'cycle'}
          <Cycle data={draft} edit={changes => (draft = { ...draft, ...changes })} />
        {:else if draft}
          <Group data={draft} edit={changes => (draft = { ...draft, ...changes })} />
        {:else if block.kind === 'delete_file'}
          <p class="text-muted-foreground">
            Removes the .torrent file from the watch folder and the instance. Downloaded content is
            kept.
          </p>
        {:else}
          {#if block.metric === 'target'}
            <p class="text-muted-foreground">
              Saving replaces the instance target with a fixed ratio.
            </p>
          {/if}
          {#if block.kind === 'condition'}
            <div>
              <Label
                for="{id}-compare"
                class="mb-1 flex h-4 items-center text-[0.6875rem] text-muted-foreground"
              >
                Compare
              </Label>
              <Select
                id="{id}-compare"
                label="Compare"
                bind:value={op}
                options={['>=', '>', '<=', '<'].map(value => ({ value, label: value }))}
              />
            </div>
          {/if}
          <div>
            <Label
              for="{id}-value"
              class="mb-1 flex h-4 items-center text-[0.6875rem] text-muted-foreground"
            >
              {block.kind === 'condition' ? 'Value' : 'Rate (KiB/s)'}
            </Label>
            <Input
              id="{id}-value"
              type="number"
              min="0"
              step="any"
              max={block.kind === 'condition' ? undefined : 1000000}
              required
              bind:value
            />
          </div>
        {/if}
      </div>
      <div
        class="flex flex-shrink-0 items-center justify-end gap-2 border-t border-border px-3 py-2"
      >
        <Button size="sm" variant="secondary" onclick={() => dialog.close()}>Cancel</Button>
        <Button size="sm" type="submit">Save</Button>
      </div>
    </form>
  {/if}
</dialog>
