<script>
  import { getContext } from 'svelte';
  import { Ban, Maximize, Plus, Settings2, Workflow } from '@lucide/svelte';
  import { library } from '$lib/core/library.js';
  import { activeFlow, convert, impact, validate, workflowChoices } from '$lib/core/workflow.js';
  import Card from '$lib/components/ui/card.svelte';
  import Dropdown from '../common/Dropdown.svelte';

  let { instance, save, edit, manage } = $props();
  const bulk = getContext('bulkAutomation');
  let flow = $derived(bulk ? instance.workflow : activeFlow(instance));
  let pending = $derived(bulk && flow === undefined);
  let choices = $derived(workflowChoices($library.items));
  let busy = $state(false);
  let error = $state('');

  async function apply(next) {
    if (busy) return;
    error = next ? validate(next) : '';
    if (error) return;
    busy = true;
    await save(instance.id, next).catch(reason => (error = String(reason)));
    busy = false;
  }
</script>

{#snippet editButton()}
  {#if flow}
    <button title="Edit workflow" aria-label="Edit workflow" onclick={() => edit(instance)}>
      <Maximize size={15} aria-hidden="true" />
    </button>
  {/if}
{/snippet}

<Card class="flex flex-1 flex-col text-xs {bulk ? 'border-0 shadow-none' : ''}">
  {#if !bulk}
    <div class="flex h-8 items-center gap-2 border-b border-border px-2.5 text-muted-foreground">
      <Workflow size={13} aria-hidden="true" />
      <h2 class="flex-1 text-xs font-semibold text-foreground">Automation</h2>
      <button title="Manage workflows" aria-label="Manage workflows" onclick={manage}>
        <Settings2 size={15} />
      </button>
      {@render editButton()}
    </div>
  {/if}
  <div class="flex items-center gap-2 p-2" inert={busy}>
    <div class="min-w-0 flex-1">
      <Dropdown
        label={pending ? 'Choose a workflow…' : 'Automation'}
        value={pending ? undefined : flow ? 'current' : 'off'}
        options={[
          { value: 'off', label: 'No automation', icon: Ban },
          ...(flow
            ? [
                {
                  value: 'current',
                  label: bulk ? flow.name : `${flow.name} (current)`,
                  icon: Workflow,
                },
              ]
            : []),
          ...choices.map((item, value) => ({
            value,
            label:
              item.name +
              (impact(item).file ? ' (deletes .torrent file)' : '') +
              (impact(item).instance ? ' (deletes instance)' : ''),
            icon: Workflow,
          })),
        ]}
        onchange={value => apply(value === 'off' ? null : choices[value])}
      />
    </div>
    {#if bulk}{@render editButton()}{/if}
    <button
      aria-label="Create workflow"
      title="Create workflow"
      onclick={() => edit({ ...instance, workflow: convert({}) })}
    >
      <Plus size={16} />
    </button>
  </div>
  {#if error}<p class="px-2 pb-2 text-destructive" role="alert">{error}</p>{/if}
  {#if flow}
    {const goal = $derived(
      instance.stopAtRatioEnabled ? (instance.effectiveStopAtRatio ?? instance.stopAtRatio) : null
    )}
    <div
      class="relative h-[clamp(16rem,45svh,32rem)] border-t border-border bg-background"
      inert={busy}
    >
      {#await import('./Diagram.svelte') then module}
        {#key JSON.stringify([flow, goal])}
          <module.default {flow} {goal} {apply} />
        {/key}
      {:catch reason}
        <p role="alert">Could not load workflow: {String(reason)}</p>
      {/await}
    </div>
  {:else}
    <p class="m-auto p-4 text-center text-muted-foreground">
      Choose a workflow or create one with +.
    </p>
  {/if}
</Card>

<style>
  button {
    padding: 5px;
    border-radius: 4px;
  }
  button:hover {
    background: var(--color-muted);
    color: var(--color-foreground);
  }
</style>
