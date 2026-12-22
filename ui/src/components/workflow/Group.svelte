<script>
  import { Plus, X } from '@lucide/svelte';
  import Dropdown from '../common/Dropdown.svelte';
  import { logic, metrics } from '$lib/core/workflow.js';

  let { data, edit } = $props();
  const choices = Object.entries(metrics).map(([value, label]) => ({ value, label }));
  const operators = ['>=', '>', '<=', '<'].map(value => ({ value, label: value }));
  function update(index, changes) {
    edit({
      conditions: data.conditions.map((rule, i) => (i === index ? { ...rule, ...changes } : rule)),
    });
  }
</script>

<fieldset class="mb-3 grid min-w-0 gap-2">
  <legend class="mb-1">Match</legend>
  <Dropdown
    label="Match"
    value={data.kind}
    options={Object.entries(logic).map(([value, label]) => ({ value, label }))}
    onchange={kind => edit({ kind })}
  />
  {#each data.conditions as rule, i (i)}
    {#if i}<div class="text-center text-stat-ratio">{data.kind.toUpperCase()}</div>{/if}
    <div class="grid min-w-0 grid-cols-[1fr_auto] items-center gap-1">
      <Dropdown
        label={`Measure ${i + 1}`}
        value={rule.metric}
        options={choices}
        onchange={metric => update(i, { metric })}
      />
      <button
        type="button"
        class="p-1 disabled:opacity-40"
        aria-label={`Remove condition ${i + 1}`}
        disabled={data.conditions.length <= 2}
        onclick={() => edit({ conditions: data.conditions.filter((_, n) => n !== i) })}
      >
        <X size={15} />
      </button>
      <div class="col-span-2 grid grid-cols-[5rem_1fr] gap-1">
        <Dropdown
          label={`Compare ${i + 1}`}
          value={rule.op}
          options={operators}
          onchange={op => update(i, { op })}
        />
        <input
          class="min-w-0 rounded border bg-background px-2"
          aria-label={`Condition ${i + 1} value`}
          type="number"
          min="0"
          step="any"
          required
          value={rule.value}
          oninput={event => update(i, { value: event.currentTarget.valueAsNumber })}
        />
      </div>
      {#if rule.metric === 'target'}<small class="col-span-2">
          Fallback ratio when no instance target is set.
        </small>{/if}
    </div>
  {/each}
  <button
    type="button"
    class="flex items-center justify-center gap-1 rounded border p-2 disabled:opacity-40"
    disabled={data.conditions.length >= 32}
    onclick={() =>
      edit({ conditions: [...data.conditions, { metric: 'ratio', op: '>=', value: 1.15 }] })}
  >
    <Plus size={14} /> Add condition
  </button>
</fieldset>
