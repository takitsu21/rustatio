<script>
  import { Minus, Plus } from '@lucide/svelte';

  // `step` is the amount the buttons and arrow keys add; any value can still be typed.
  let {
    id,
    value = $bindable(),
    label,
    unit,
    min = 0,
    max = Infinity,
    step = 1,
    disabled = false,
    describedBy = undefined,
    oninput = () => {},
    onfocus = undefined,
    onblur = undefined,
  } = $props();

  // Narrow containers have no room for the buttons, so only the field stays
  const stepClass =
    'flex w-8 shrink-0 cursor-pointer @max-sm:hidden items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40';

  function change(amount) {
    const next = Number(((Number(value) || 0) + amount).toFixed(2));
    value = Math.min(max, Math.max(min, next));
    oninput();
  }

  let previous;

  function handleFocus() {
    previous = value;
    onfocus?.();
  }

  // Leaving the field empty brings the last value back, and the limits apply to typed values too
  function handleBlur() {
    const valid = Math.min(max, Math.max(min, value ?? previous ?? min));
    if (valid !== value) {
      value = valid;
      oninput();
    }
    onblur?.();
  }

  function onkeydown(event) {
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
    event.preventDefault();
    change(event.key === 'ArrowUp' ? step : -step);
  }
</script>

<div
  class="flex h-8 overflow-hidden border border-input bg-background transition-colors has-[input:focus-visible]:border-ring has-[input:focus-visible]:ring-2 has-[input:focus-visible]:ring-ring/35 {disabled
    ? 'opacity-50'
    : ''}"
>
  <!-- The arrow keys do the same in the field, so the buttons stay out of the tab order -->
  <button
    type="button"
    tabindex="-1"
    class={stepClass}
    aria-label="Decrease {label}"
    disabled={disabled || value <= min}
    onclick={() => change(-step)}
  >
    <Minus size={12} aria-hidden="true" />
  </button>
  <input
    {id}
    type="number"
    bind:value
    {disabled}
    {min}
    max={Number.isFinite(max) ? max : undefined}
    step="any"
    aria-describedby={describedBy}
    class="w-0 min-w-0 flex-1 bg-transparent text-right text-xs text-foreground tabular-nums outline-none disabled:cursor-not-allowed"
    oninput={() => oninput()}
    onfocus={handleFocus}
    onblur={handleBlur}
    {onkeydown}
  />
  <label for={id} class="flex w-10 shrink-0 items-center pl-1.5 text-xs text-muted-foreground">
    {unit}
  </label>
  <button
    type="button"
    tabindex="-1"
    class={stepClass}
    aria-label="Increase {label}"
    disabled={disabled || value >= max}
    onclick={() => change(step)}
  >
    <Plus size={12} aria-hidden="true" />
  </button>
</div>

<style>
  input {
    appearance: textfield;
  }

  input::-webkit-inner-spin-button,
  input::-webkit-outer-spin-button {
    appearance: none;
    margin: 0;
  }
</style>
