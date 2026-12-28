<script>
  import { getContext, setContext, untrack } from 'svelte';
  import {
    SvelteFlow,
    Background,
    Controls,
    MiniMap,
    useSvelteFlow,
    useSvelteFlowStore,
  } from '@xyflow/svelte';
  import { canLink, insertLink } from '$lib/core/links.js';
  import Link from './Link.svelte';
  import {
    ArrowLeft,
    Layers,
    Box,
    ArrowRight,
    Undo2,
    Redo2,
    FlaskConical,
    Save,
    Trash2,
    Copy,
    Settings2,
    CircleCheck,
  } from '@lucide/svelte';
  import { icons } from './icons.js';
  import {
    actions,
    convert,
    defaultCycle,
    graph,
    label,
    logic,
    impact,
    metrics,
    outputs,
    preview,
    serialize,
    removeBlocks,
    validate,
  } from '$lib/core/workflow.js';
  import Dropdown from '../common/Dropdown.svelte';
  import Block from './Block.svelte';
  import Cycle from './Cycle.svelte';
  import Group from './Group.svelte';

  let { instance, count, save, close, busy = $bindable() } = $props();
  const bulk = getContext('bulkAutomation');
  const { screenToFlowPosition, fitView } = useSvelteFlow();
  const initial = untrack(() => instance.workflow ?? convert(instance));
  const layout = graph(initial);
  const nodeTypes = { block: Block };
  const edgeTypes = { default: Link };
  const store = useSvelteFlowStore();
  let nodes = $state.raw(layout.nodes);
  let edges = $state.raw(layout.edges);
  let links = $derived(edges.filter(edge => edge.selected));
  let hover = $state('');
  let inserting = $state('');
  let insertion = $derived(links.find(edge => edge.id === inserting));
  let search;
  let start = $state.raw(null);
  let replacing = $state.raw(null);
  let cancelled = $state(false);
  setContext('workflowLinks', {
    hover: () => hover,
    single: () => links.length === 1 && !selection.length,
    insert(id) {
      inserting = id;
      query = '';
      search.focus();
    },
    remove: id => disconnect([id]),
    compatible(id, port) {
      if (!start || cancelled) return false;
      return start.handleType === 'source'
        ? !port && valid({ source: start.nodeId, sourceHandle: start.handleId, target: id })
        : port && valid({ source: id, sourceHandle: port, target: start.nodeId });
    },
  });
  let name = $state(initial.name);
  let selected = $state('1');
  let selection = $derived(nodes.filter(node => node.selected));
  let removable = $derived(selection.filter(node => node.data.kind !== 'update'));
  let blocks = $derived(
    nodes.map(({ id, data }, i) => ({
      value: id,
      label: `${i + 1}. ${label({ ...data, mixedTarget: bulk?.mixedTarget })}`,
      icon: icons[data.metric ?? data.kind],
    }))
  );
  const measures = Object.entries(metrics).map(([value, label]) => ({
    value,
    label,
    icon: icons[value],
  }));
  const comparisons = ['>=', '>', '<=', '<'].map(value => ({ value, label: value }));
  setContext('selectedBlock', () => (selection.length > 1 || links.length ? null : selected));
  let current = $derived(links.length ? null : nodes.find(node => node.id === selected));
  let flow = $derived(serialize(name, nodes, edges));
  let issue = $derived(validate(flow));
  let all = $state(false);
  let error = $state('');
  let query = $state('');
  let testing = $state(false);
  let ratio = $state(untrack(() => instance.stats?.ratio ?? 1.15));
  let past = $state.raw([]);
  let future = $state.raw([]);
  let sequence = layout.nodes.length;
  const palette = [
    ...Object.keys(metrics).map(metric => ({
      kind: 'condition',
      metric,
      op: '>=',
      value: metric === 'ratio' ? 1.15 : 1,
    })),
    ...Object.keys(logic).map(kind => ({
      kind,
      conditions: [
        { metric: 'ratio', op: '>=', value: 2 },
        { metric: 'uploaded', op: '>=', value: 50 },
      ],
    })),
    ...Object.keys(actions).map(kind => {
      if (kind === 'cycle') return { kind, ...defaultCycle };
      return outputs(kind).length ? { kind, value: 100 } : { kind };
    }),
  ];

  function remember() {
    inserting = '';
    past = [...past.slice(-49), flow];
    future = [];
    error = '';
  }

  function restore(undo) {
    inserting = '';
    const stack = undo ? past : future;
    const saved = stack.at(-1);
    if (!saved) return;
    past = undo ? past.slice(0, -1) : [...past, flow];
    future = undo ? [...future, flow] : future.slice(0, -1);
    name = saved.name;
    ({ nodes, edges } = graph(saved));
    sequence = nodes.length;
    selected = nodes[1]?.id ?? '0';
    error = '';
  }

  function spaceFor(link, moving) {
    const from = nodes.find(n => n.id === link.source).position;
    const to = nodes.find(n => n.id === link.target).position;
    const gap = to.x - from.x;
    if (gap > 0 && gap < 500) {
      nodes = nodes.map(n =>
        n.position.x >= to.x
          ? { ...n, position: { ...n.position, x: n.position.x + 500 - gap } }
          : n
      );
    }
    const x = gap > 0 && gap < 500 ? from.x + 250 : (from.x + to.x) / 2;
    return freePosition({ x, y: (from.y + to.y) / 2 }, moving);
  }

  function freePosition(point, moving) {
    while (
      nodes.some(
        n =>
          n.id !== moving &&
          Math.abs(n.position.x - point.x) < 205 &&
          Math.abs(n.position.y - point.y) < 100
      )
    )
      point.y += 110;
    return point;
  }

  function add(data, position, link) {
    if (link && !outputs(data.kind).length) {
      error =
        'Insert a condition, logic group or rate block. A terminal action cannot continue to the next block.';
      return;
    }
    remember();
    const id = String(sequence++);
    const parent = current ?? nodes[0];
    const port = outputs(parent.data.kind).find(p => !destination(parent.id, p));
    const point = link
      ? spaceFor(link)
      : freePosition(
          position ?? {
            x: parent.position.x + 250,
            y: parent.position.y + (port === 'otherwise' ? 130 : 0),
          }
        );
    nodes = [...nodes, { id, type: 'block', data: { ...data }, position: point }];
    if (link) edges = insertLink(edges, link, id);
    else if (!position && port) connect(parent.id, port, id);
    select(id);
    if (!position || link) fitView();
  }

  function linkAt(event) {
    const pointer = event.changedTouches?.[0] ?? event;
    return (
      document
        .elementsFromPoint(pointer.clientX, pointer.clientY)
        .find(el => el.matches('.editor .svelte-flow__edge-interaction'))
        ?.closest('[data-id]')?.dataset.id ?? ''
    );
  }

  function drop(event) {
    event.preventDefault();
    hover = '';
    const index = event.dataTransfer.getData('application/rustatio');
    const id = linkAt(event);
    if (index && palette[index])
      add(
        palette[index],
        screenToFlowPosition({ x: event.clientX, y: event.clientY }),
        edges.find(e => e.id === id)
      );
  }

  function dragBlock({ event, targetNode: node, nodes: moving }) {
    hover =
      node &&
      moving.length === 1 &&
      outputs(node.data.kind).length &&
      !edges.some(e => e.source === node.id || e.target === node.id)
        ? linkAt(event)
        : '';
  }

  function finishDrag(detail) {
    dragBlock(detail);
    const link = edges.find(e => e.id === hover);
    hover = '';
    if (!link) return;
    const position = spaceFor(link, detail.targetNode.id);
    nodes = nodes.map(n => (n.id === detail.targetNode.id ? { ...n, position } : n));
    edges = insertLink(edges, link, detail.targetNode.id);
    fitView();
  }

  function edit(changes) {
    remember();
    nodes = nodes.map(n => (n.id === selected ? { ...n, data: { ...n.data, ...changes } } : n));
  }

  function remove(targets) {
    remember();
    ({ nodes, edges } = removeBlocks(nodes, edges, targets));
    selected = '0';
  }

  function keydown(event) {
    if (event.defaultPrevented || event.repeat || busy) return;
    if (event.key === 'Escape' && (start || insertion || links.length)) {
      event.preventDefault();
      if (store.clickConnectStartHandle) {
        store.clickConnectStartHandle = null;
        end();
      } else if (start) {
        cancelled = true;
        store.cancelConnection();
      } else {
        inserting = '';
        edges = edges.map(e => ({ ...e, selected: false }));
      }
      return;
    }
    if (event.target.closest('input,textarea,select,[contenteditable],[role=combobox]')) return;
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z') {
      event.preventDefault();
      restore(!event.shiftKey);
      return;
    }
    if (event.key !== 'Delete' || (!removable.length && !links.length)) return;
    event.preventDefault();
    if (removable.length) remove(removable);
    else disconnect(links.map(e => e.id));
  }

  function select(id) {
    inserting = '';
    if (links.length) edges = edges.map(e => ({ ...e, selected: false }));
    selected = id;
    nodes = nodes.map(node => ({ ...node, selected: node.id === id }));
  }

  function destination(source, port) {
    return edges.find(e => e.source === source && e.sourceHandle === port)?.target ?? '';
  }

  function disconnect(ids) {
    remember();
    edges = edges.filter(e => !ids.includes(e.id));
  }

  function begin(_, handle) {
    store.clickConnectStartHandle = null;
    cancelled = false;
    start = handle;
    replacing = edges.find(e =>
      handle.handleType === 'target'
        ? e.target === handle.nodeId
        : e.source === handle.nodeId && e.sourceHandle === handle.handleId
    );
  }

  function end() {
    start = null;
    replacing = null;
    cancelled = false;
  }

  function valid({ source, sourceHandle, target }) {
    return !cancelled && canLink(edges, source, sourceHandle, target, replacing);
  }

  function rewire(connection) {
    const { source, sourceHandle, target } = connection;
    if (valid(connection) && destination(source, sourceHandle) !== target) {
      remember();
      edges = edges.filter(e => e.id !== replacing?.id);
      connect(source, sourceHandle, target);
    }
    // Both reconnect anchors and ordinary handles use this single history entry.
    return null;
  }

  function destinations(port) {
    const old = edges.find(e => e.source === selected && e.sourceHandle === port);
    return blocks.filter(block => canLink(edges, selected, port, block.value, old));
  }

  function connect(source, port, target) {
    edges = edges.filter(e => e.source !== source || e.sourceHandle !== port);
    if (target) edges = [...edges, { id: `${source}-${port}`, source, sourceHandle: port, target }];
  }

  function submit() {
    busy = true;
    error = '';
    save(flow, all).then(close, reason => {
      error = String(reason);
      busy = false;
    });
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="editor">
  <header>
    <button onclick={close} disabled={busy} aria-label="Cancel" title="Cancel">
      <ArrowLeft size={16} aria-hidden="true" />
    </button>
    <input
      aria-label="Workflow name"
      required
      aria-invalid={!name.trim()}
      aria-describedby="workflow-status"
      bind:value={name}
      maxlength="80"
    />
    <button aria-label="Undo" title="Undo" disabled={!past.length} onclick={() => restore(true)}>
      <Undo2 size={16} aria-hidden="true" />
    </button>
    <button aria-label="Redo" title="Redo" disabled={!future.length} onclick={() => restore(false)}>
      <Redo2 size={16} aria-hidden="true" />
    </button>
    {#if !bulk}
      <button aria-pressed={testing} onclick={() => (testing = !testing)}>
        <FlaskConical size={15} aria-hidden="true" />Test
      </button>
    {/if}
    {#if count}
      <div class="w-64 max-w-full">
        <Dropdown
          label="Apply workflow to"
          value={all}
          onchange={value => (all = value)}
          options={[
            { value: false, label: 'This instance', icon: Box },
            { value: true, label: `All current instances (${count})`, icon: Layers },
          ]}
        />
      </div>
    {/if}
    <button class="save" disabled={busy || !!issue} onclick={submit}>
      <Save size={15} aria-hidden="true" />{busy
        ? 'Saving…'
        : all
          ? 'Apply to all'
          : count
            ? 'Save'
            : 'Save workflow'}
    </button>
  </header>
  <main>
    <aside aria-label="Add blocks">
      {#if insertion}
        <p role="status">Choose a block to insert on this link.</p>
        <button onclick={() => (inserting = '')}>Cancel insertion</button>
      {/if}
      <input
        bind:this={search}
        type="search"
        aria-label="Find blocks"
        placeholder="Find blocks"
        bind:value={query}
      />
      {#each ['Conditions', 'Logic', 'Actions'] as group (group)}
        <h2>{group}</h2>
        {#each palette as data, i (i)}
          {const text = $derived(metrics[data.metric] ?? logic[data.kind] ?? actions[data.kind])}
          {const Icon = $derived(icons[data.metric ?? data.kind])}
          {#if (!insertion || outputs(data.kind).length) && group === (data.metric ? 'Conditions' : logic[data.kind] ? 'Logic' : 'Actions') && text
              .toLowerCase()
              .includes(query.toLowerCase())}
            <button
              class={{
                condition: data.metric,
                logic: logic[data.kind],
                destructive: data.kind === 'delete_file',
              }}
              draggable="true"
              ondragstart={event => event.dataTransfer.setData('application/rustatio', String(i))}
              ondragend={() => (hover = '')}
              onclick={() => add(data, null, insertion)}
            >
              <Icon size={15} class="shrink-0" aria-hidden="true" />{text}
            </button>
          {/if}
        {/each}
      {/each}
    </aside>
    <section
      aria-label="Workflow diagram"
      ondragover={event => {
        event.preventDefault();
        hover = linkAt(event);
      }}
      ondrop={drop}
    >
      <SvelteFlow
        bind:nodes
        bind:edges
        {nodeTypes}
        {edgeTypes}
        fitView
        fitViewOptions={{ padding: 0.25, maxZoom: 1.1 }}
        deleteKey={null}
        onnodeclick={({ node }) => (selected = node.id)}
        onnodedragstart={({ targetNode: node }) => {
          if (node) selected = node.id;
          remember();
        }}
        onnodedrag={dragBlock}
        onnodedragstop={finishDrag}
        isValidConnection={valid}
        onconnectstart={begin}
        onconnectend={end}
        onclickconnectstart={begin}
        onclickconnectend={end}
        onbeforeconnect={rewire}
        onbeforereconnect={rewire}
      >
        <Background color="var(--color-input)" gap={20} />
        <Controls />
        <MiniMap width={120} height={80} />
      </SvelteFlow>
    </section>
    <aside aria-label="Block settings">
      <h2 class="flex items-center gap-2"><Settings2 size={16} aria-hidden="true" />Properties</h2>
      {#if selection.length > 1}
        <p role="status">{selection.length} blocks selected</p>
        {#if removable.length !== selection.length}<p>“On each update” is locked.</p>{/if}
        <button disabled={busy} onclick={() => remove(removable)}>
          <Trash2 size={14} aria-hidden="true" />Delete {removable.length}
          {removable.length === 1 ? 'block' : 'blocks'} <kbd class="ml-auto">Del</kbd>
        </button>
      {:else if links.length}
        <p role="status">{links.length === 1 ? 'Link' : `${links.length} links`} selected.</p>
      {:else}
        <div class="field">
          Selected block<Dropdown
            label="Selected block"
            value={selected}
            options={blocks}
            onchange={select}
          />
        </div>
        {#if current}
          {const data = $derived(current.data)}
          {#if logic[data.kind]}<Group {data} {edit} />{/if}
          {#if data.kind === 'condition'}
            <div class="field">
              Measure<Dropdown
                label="Measure"
                value={data.metric}
                options={measures}
                onchange={metric => edit({ metric, op: '>=' })}
              />
            </div>
            {#if data.metric === 'target'}
              <p>
                Uses each instance’s ratio target, including randomization. Without one, uses the
                fallback below.
              </p>
            {:else}
              <div class="field">
                Compare<Dropdown
                  label="Compare"
                  value={data.op}
                  options={comparisons}
                  onchange={op => edit({ op })}
                />
              </div>
            {/if}
          {/if}
          {#if ['condition', 'upload', 'download'].includes(data.kind)}
            <label>
              {data.kind !== 'condition'
                ? 'Rate (KiB/s)'
                : data.metric === 'target'
                  ? 'Fallback ratio'
                  : 'Value'}
              <input
                type="number"
                min="0"
                step="any"
                value={data.value}
                oninput={e => edit({ value: e.currentTarget.valueAsNumber })}
              />
            </label>
          {/if}
          {#if data.kind === 'cycle'}<Cycle {data} {edit} />{/if}
          {#if data.kind === 'idle'}
            <p>
              Stops transfers for good. To pause only while a condition matches, use Set upload and
              Set download, both with a rate of 0.
            </p>
          {/if}
          {#if data.kind === 'delete_file'}
            <p>
              Deletes the .torrent file from the watch folder and the instance. Downloaded content
              is never removed.
            </p>
          {/if}
          {#each outputs(data.kind) as port (port)}
            {const title = $derived(
              outputs(data.kind).length === 2 ? (port === 'next' ? 'Yes' : 'No') : 'Next'
            )}
            <div class="field">
              {title}<Dropdown
                label={title}
                value={destination(selected, port)}
                options={[
                  { value: '', label: 'Continue normally', icon: ArrowRight },
                  ...destinations(port),
                ]}
                onchange={target => {
                  remember();
                  connect(selected, port, target);
                }}
              />
            </div>
          {/each}
          {#if selected !== '0'}
            <button onclick={() => add(data)}>
              <Copy size={14} aria-hidden="true" />Duplicate block
            </button>
            <button onclick={() => remove([current])}>
              <Trash2 size={14} aria-hidden="true" />Remove block
            </button>
          {/if}
        {/if}
      {/if}
      {#if bulk}
        <p>Test is available when editing one instance.</p>
      {:else if testing}
        <h2>Test without applying</h2>
        <label>Sample ratio<input type="number" min="0" step="any" bind:value={ratio} /></label>
        <p>Other values use this instance’s stats.</p>
        {#if !issue && ratio != null}<p role="status">{preview(flow, instance, ratio)}</p>{/if}
      {/if}
    </aside>
  </main>
  <footer role="status" id="workflow-status">
    {#if !issue && !error}<CircleCheck
        size={15}
        aria-hidden="true"
        class="shrink-0 text-stat-upload"
      />{/if}
    {error ||
      issue ||
      (all
        ? 'Replaces stop rules for all current instances.'
        : 'Drag a link end to reconnect, or drop a block on a link to insert it.')}
    <span class="ml-auto whitespace-nowrap">{nodes.length} blocks · {edges.length} links</span>
    {#if impact(flow).file}
      <strong>Deletes watch-folder .torrent files automatically.</strong>{/if}
    {#if impact(flow).instance}
      <strong>Includes automatic instance deletion.</strong>{/if}
  </footer>
</div>

<style>
  .editor {
    display: flex;
    flex-direction: column;
    height: 100%;
    font-size: 13px;
  }
  header,
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    padding: 12px;
    background: var(--color-card);
  }
  header input {
    flex: 1;
    min-width: 120px;
    font-weight: 600;
  }
  button,
  input {
    background: var(--color-background);
    border: 1px solid var(--color-input);
    padding: 7px 10px;
    border-radius: 6px;
    max-width: 100%;
  }
  button {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-height: 34px;
    cursor: pointer;
  }
  button:hover:not(:disabled),
  button[aria-pressed='true'] {
    border-color: var(--color-primary);
  }
  button:disabled {
    opacity: 0.55;
    cursor: default;
  }
  :focus-visible {
    outline: 2px solid var(--color-primary);
    outline-offset: 2px;
  }
  .save {
    background: var(--color-primary);
    color: var(--color-primary-foreground);
    font-weight: bold;
  }
  main {
    border-block: 1px solid var(--color-border);
    display: grid;
    grid-template-columns: 202px 1fr 248px;
    min-height: 0;
    flex: 1;
  }
  section {
    min-width: 0;
    min-height: 0;
  }
  aside {
    padding: 14px;
    overflow: auto;
    background: var(--color-card);
  }
  aside:last-child h2 {
    margin: 0 0 16px;
  }
  label {
    min-width: 0;
  }
  .field :global([role='combobox']) {
    margin: 4px 0;
  }
  header,
  footer {
    flex-wrap: wrap;
  }
  header input {
    min-width: 120px;
  }
  aside :is(button, input) {
    width: 100%;
    margin: 4px 0;
  }
  aside:first-child button {
    text-align: left;
    color: var(--color-stat-upload);
    cursor: grab;
  }
  aside:first-child button.condition {
    color: var(--color-stat-download);
  }
  aside:first-child button.logic {
    color: var(--color-stat-ratio);
  }
  aside:first-child button.destructive {
    color: var(--color-stat-danger);
  }
  h2 {
    margin: 16px 0 6px;
    font-weight: bold;
  }
  .field,
  label {
    display: block;
    margin-bottom: 12px;
  }
  p,
  footer {
    color: var(--color-muted-foreground);
    font-size: 12px;
  }
  p {
    margin-bottom: 10px;
  }
  strong {
    color: var(--color-stat-danger);
  }
  @media (max-width: 850px) {
    main {
      grid-template-columns: 1fr 1fr;
      grid-template-rows: 45% 55%;
    }
    section {
      grid-column: 1/-1;
      grid-row: 1;
    }
    aside {
      padding: 8px;
    }
    section :global(.svelte-flow__minimap) {
      display: none;
    }
    header {
      padding: 6px;
      gap: 4px;
    }
  }
</style>
