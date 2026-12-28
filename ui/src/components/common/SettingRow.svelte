<script>
  import { cn } from '$lib/core/utils.js';

  // The control receives the id of the text that describes it, for aria-describedby.
  // `inline` keeps small controls such as switches beside the label on narrow screens.
  let { id, label, description = '', error = '', inline = false, children } = $props();

  const helpId = $derived(`${id}-help`);
</script>

<div class={cn('flex items-center gap-x-6 gap-y-1.5 py-2', !inline && 'flex-wrap')}>
  <!-- The label takes the free space; the control only grows once it wraps below -->
  <div class="min-w-0 grow-[999] basis-40">
    <label for={id} class="block text-xs leading-5 font-medium text-foreground">{label}</label>
    <div id={helpId} class="text-xs leading-4">
      {#if description}
        <p class="text-muted-foreground" aria-live="polite">{description}</p>
      {/if}
      {#if error}
        <p role="alert" class="text-stat-danger">{error}</p>
      {/if}
    </div>
  </div>
  <div class={inline ? 'shrink-0' : 'min-w-0 grow basis-52'}>
    {@render children(helpId)}
  </div>
</div>
