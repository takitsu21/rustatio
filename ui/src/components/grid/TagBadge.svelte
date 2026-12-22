<script>
  import { cn } from '$lib/core/utils.js';
  import { getHue } from '$lib/core/hue.js';
  import { X } from '@lucide/svelte';

  let {
    tag,
    removable = false,
    compact = false,
    onRemove = undefined,
    class: className = '',
  } = $props();

  let hue = $derived(getHue(tag));
</script>

<span
  style:--hue={hue}
  class={cn(
    'tint-hue inline-flex items-center gap-1 rounded-sm font-medium',
    compact ? 'px-1.5 py-0 text-[0.6875rem]' : 'px-2 py-0.5 text-xs',
    className
  )}
>
  {tag}
  {#if removable && onRemove}
    <button
      onclick={e => {
        e.stopPropagation();
        onRemove(tag);
      }}
      class="p-0 border-0 bg-transparent cursor-pointer hover:opacity-70 flex items-center"
      aria-label="Remove tag {tag}"
    >
      <X size={10} />
    </button>
  {/if}
</span>
