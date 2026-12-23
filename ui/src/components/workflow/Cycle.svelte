<script>
  let { data, edit } = $props();
  const id = $props.id();
  const phases = [
    { title: 'Seed for (hours)', min: 'seed_min', max: 'seed_max' },
    { title: 'Then pause for (hours)', min: 'pause_min', max: 'pause_max' },
  ];
</script>

{#snippet field(name, text, lowest)}
  <label class="min-w-0">
    {text}
    <input
      class="mt-1 w-full min-w-0 rounded border border-input bg-background px-2 py-1.5"
      type="number"
      min={lowest}
      max="8760"
      step="any"
      required
      aria-describedby="{id}-help"
      aria-invalid={!(data[name] >= lowest && data[name] <= 8760)}
      value={data[name]}
      oninput={event => edit({ [name]: event.currentTarget.valueAsNumber })}
    />
  </label>
{/snippet}

{#each phases as phase (phase.min)}
  <fieldset class="mb-3 grid min-w-0 grid-cols-2 gap-2">
    <legend class="mb-1">{phase.title}</legend>
    {@render field(phase.min, 'From', 0.1)}
    {@render field(phase.max, 'To', Math.max(0.1, data[phase.min] || 0))}
  </fieldset>
{/each}
<p id="{id}-help" class="mb-3 text-xs text-muted-foreground">
  Each phase lasts a random time in its range. Use the same value twice for a fixed time. The
  schedule starts with seeding when the session starts, even if this block is reached later.
</p>
