<script>
  import {
    Workflow,
    Plus,
    Star,
    Eye,
    Search,
    Play,
    Layers,
    X,
    FilePenLine,
    Pencil,
    Copy,
    Download,
    Trash2,
    Check,
  } from '@lucide/svelte';
  import { library, loadError, loadLibrary, setDefault, storeWorkflow } from '$lib/core/library.js';
  import { automationOptions, automationTarget, automationValue } from '$lib/core/automation.js';
  import {
    activeFlow,
    templates,
    convert,
    impact,
    matchesWorkflow,
    workflowChoices,
  } from '$lib/core/workflow.js';
  import Dropdown from '../common/Dropdown.svelte';
  import Outline from './Outline.svelte';
  import Actions from '../common/Actions.svelte';
  import { icons } from './icons.js';

  let { instance, count, apply } = $props();
  let draft = $state(null);
  let original = $state(null);
  let query = $state('');
  let filter = $state('all');
  let changing = $state(false);
  const filters = [
    { value: 'all', label: 'All workflows' },
    { value: 'built', label: 'Built-in' },
    { value: 'custom', label: 'My workflows' },
    { value: 'default', label: 'Default', icon: Star },
  ];
  let groups = $derived(
    [
      { id: 'built', title: 'Built-in workflows', items: templates },
      { id: 'custom', title: 'My workflows', items: $library.items },
    ]
      .filter(group => filter === 'all' || filter === 'default' || filter === group.id)
      .map(group => ({
        ...group,
        items: group.items.filter(
          flow =>
            (filter !== 'default' || flow.name === $library.default?.name) &&
            matchesWorkflow(flow, query)
        ),
      }))
  );
  let choices = $derived(workflowChoices($library.items));
  let pending = $state(false);
  let message = $state('');
  let error = $state('');
  let confirm = $state('');

  function open(flow, edit = false) {
    original = edit ? flow.name : null;
    draft = flow;
    message = error = confirm = '';
  }

  async function run(task, success) {
    pending = true;
    error = message = confirm = '';
    await task().then(
      () => {
        message = success;
        changing = false;
      },
      reason => (error = String(reason))
    );
    pending = false;
  }

  function download(flow) {
    const link = document.createElement('a');
    link.href = URL.createObjectURL(
      new Blob([JSON.stringify(flow, null, 2)], { type: 'application/json' })
    );
    link.download = `${flow.name}.json`;
    link.click();
    URL.revokeObjectURL(link.href);
  }

  function more(flow, custom) {
    return [
      {
        label: 'Duplicate',
        icon: Copy,
        run: () => open({ ...flow, name: `${flow.name.slice(0, 75)} copy` }),
      },
      ...(custom ? [{ label: 'Rename', icon: FilePenLine, run: () => open(flow, true) }] : []),
      { label: 'Export JSON', icon: Download, run: () => download(flow) },
      ...(custom
        ? [
            {
              label: 'Delete',
              icon: Trash2,
              danger: true,
              run: () => (confirm = `delete:${flow.name}`),
            },
          ]
        : []),
    ];
  }

  function targets(flow) {
    return [
      {
        label: 'Current instance',
        icon: Play,
        run: () => run(() => apply(instance.id, flow), `Applied ${flow.name} to this instance.`),
      },
      ...(count > 1
        ? [
            {
              label: `All instances (${count})`,
              icon: Layers,
              run: () => (confirm = `apply:${flow.name}`),
            },
          ]
        : []),
    ];
  }

  function changeDefault(value) {
    const { flow, disabled } = automationTarget(value, choices);
    run(() => setDefault(flow, disabled), 'Default automation updated.');
  }
</script>

<div class="library space-y-3 text-xs">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <h3 class="flex items-center gap-2 font-semibold">
      <Workflow size={16} aria-hidden="true" />Workflows
    </h3>
    <button class="primary" onclick={() => open({ ...convert({}), name: 'New workflow' })}>
      <Plus size={14} aria-hidden="true" />New workflow
    </button>
  </div>
  {#if $loadError}
    <p role="alert">{$loadError} <button onclick={loadLibrary}>Retry</button></p>
  {:else}
    <div class="grid gap-2 sm:grid-cols-[1fr_11rem]">
      <label
        class="flex items-center gap-2 rounded-md border border-border bg-background px-2.5 focus-within:ring-2 focus-within:ring-ring"
      >
        <Search size={15} class="text-muted-foreground" aria-hidden="true" />
        <input
          type="search"
          class="min-w-0 flex-1 py-2 outline-none"
          placeholder="Search workflows or blocks"
          aria-label="Search workflows or blocks"
          bind:value={query}
        />
      </label>
      <Dropdown
        label="Filter workflows"
        value={filter}
        options={filters}
        onchange={value => (filter = value)}
      />
    </div>
    <div class="flex flex-wrap items-center gap-2 rounded-md border border-border bg-muted p-2.5">
      <Star class="gold" size={16} aria-hidden="true" />
      <div class="min-w-0 flex-1">
        <p class="text-xs text-muted-foreground">New instances and imports</p>
        <strong class="break-words">
          {$library.disabled ? 'No automation' : ($library.default?.name ?? 'Use preset workflow')}
        </strong>
      </div>
      <button disabled={pending} aria-expanded={changing} onclick={() => (changing = !changing)}>
        {changing ? 'Cancel' : 'Change default'}
      </button>
      {#if changing}
        <div class="w-full" inert={pending}>
          <Dropdown
            label="Default automation"
            value={automationValue($library)}
            options={automationOptions(choices, $library)}
            onchange={changeDefault}
          />
        </div>
      {/if}
    </div>
    {#if message}<p role="status">{message}</p>{/if}
    {#if error}<p role="alert">{error}</p>{/if}
    {#if !groups.some(group => group.items.length) && (query.trim() || filter === 'default')}
      <p role="status">
        {filter === 'default' && !$library.default
          ? 'No workflow override is set.'
          : 'No matching workflows.'}
        <button
          onclick={() => {
            query = '';
            filter = 'all';
          }}
        >
          <X size={13} aria-hidden="true" />Clear filters
        </button>
      </p>
    {/if}
    {#each groups as group (group.id)}
      {const custom = $derived(group.id === 'custom')}
      {#if group.items.length || (!query.trim() && filter !== 'default')}
        <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
          <h4 class="font-semibold">
            {group.title} <span class="ml-1 text-muted-foreground">{group.items.length}</span>
          </h4>
          {#if custom && instance && activeFlow(instance)}
            <button onclick={() => open(activeFlow(instance))}>
              <Plus size={14} aria-hidden="true" />Save current
            </button>
          {/if}
        </div>
        {#each group.items as flow (flow.name)}
          {const chosen = $derived(flow.name === $library.default?.name)}
          {const first = $derived(flow.blocks[flow.blocks[0].next])}
          {const Icon = $derived(icons[first?.metric ?? first?.kind] ?? Workflow)}
          <article
            class={[
              'rounded-md border border-border bg-background px-3 py-2.5 space-y-2.5',
              { chosen },
            ]}
            aria-label={flow.name}
          >
            <div class="flex items-center gap-2">
              <Icon size={16} class="shrink-0 text-stat-download" aria-hidden="true" />
              <strong class="min-w-0 break-words">{flow.name}</strong>
              {#if chosen}<span class="gold flex items-center gap-1">
                  <Star size={13} aria-hidden="true" />Default
                </span>{/if}
              <span class="ml-auto shrink-0 text-xs text-muted-foreground">
                {flow.blocks.length} blocks
              </span>
              <Actions
                label={`More actions for ${flow.name}`}
                options={more(flow, custom)}
                disabled={pending}
              />
            </div>
            <Outline {flow} />
            {#if impact(flow).file}<p class="text-destructive">
                Deletes watch-folder .torrent files automatically.
              </p>{/if}
            {#if impact(flow).instance}<p class="text-destructive">
                Includes automatic instance deletion.
              </p>{/if}
            <div class="controls flex flex-wrap items-center justify-end gap-1.5">
              <button
                class="mr-auto"
                onclick={() =>
                  custom ? open(flow, true) : open({ ...flow, name: `${flow.name} copy` })}
              >
                {#if custom}<Pencil size={14} aria-hidden="true" />Edit{:else}<Eye
                    size={14}
                    aria-hidden="true"
                  />Preview{/if}
              </button>
              <button
                disabled={pending}
                onclick={() =>
                  run(
                    () => setDefault(chosen ? null : flow),
                    chosen ? 'Default cleared.' : `${flow.name} is the default.`
                  )}
              >
                <Star
                  size={13}
                  aria-hidden="true"
                  class="gold"
                  fill={chosen ? 'currentColor' : 'none'}
                />{chosen ? 'Clear default' : 'Set default'}
              </button>
              <Actions
                apply
                label={`Apply ${flow.name}`}
                options={targets(flow)}
                disabled={pending || !instance}
              />
            </div>
            {#if confirm === `delete:${flow.name}` || confirm === `apply:${flow.name}`}
              {const deleting = $derived(confirm.startsWith('delete:'))}
              <p role="alert">
                {deleting
                  ? `Delete this workflow${chosen ? ' and clear the default' : ''}? Existing copies will stay active.`
                  : `Replace automation on all ${count} instances?`}
              </p>
              <button onclick={() => (confirm = '')}>Cancel</button>
              <button
                disabled={pending}
                onclick={() =>
                  deleting
                    ? run(() => storeWorkflow(flow.name, null), 'Workflow deleted.')
                    : run(
                        () => apply(instance?.id, flow, true),
                        `Applied ${flow.name} to all instances.`
                      )}
              >
                <Check size={12} aria-hidden="true" />Confirm
              </button>
            {/if}
          </article>
        {:else}
          <p class="text-muted-foreground">
            Create a workflow or customize a built-in one to save it here.
          </p>
        {/each}
      {/if}
    {/each}
  {/if}
</div>
{#if draft}
  {#await import('./Workflow.svelte') then module}
    <module.default
      instance={{ ...instance, workflow: draft }}
      count={0}
      save={async flow => {
        await storeWorkflow(original, flow);
        message = `Saved ${flow.name}.`;
      }}
      close={() => (draft = null)}
    />
  {:catch reason}
    <p role="alert">Could not load workflow editor: {String(reason)}</p>
  {/await}
{/if}

<style>
  article {
    container-type: inline-size;
  }
  @container (max-width: 340px) {
    .controls {
      font-size: 0.6875rem;
      gap: 4px;
      --action-padding: 5px;
    }
    .controls button {
      padding-inline: var(--action-padding);
      gap: 3px;
    }
  }
  button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    cursor: pointer;
    border: 1px solid var(--color-border);
    padding: 5px 8px;
    border-radius: 4px;
  }
  button:hover,
  button:focus-visible {
    background: var(--color-muted);
  }
  button:disabled {
    opacity: 0.55;
    cursor: default;
  }
  button:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }
  .library :global(.gold) {
    color: light-dark(#805409, #e9bb68);
  }
  button.primary {
    background: var(--color-primary);
    color: var(--color-primary-foreground);
  }
  article.chosen {
    border-color: light-dark(#946a1a, #b49455);
  }
</style>
