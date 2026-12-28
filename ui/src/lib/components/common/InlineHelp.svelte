<script>
  import { CircleHelp } from '@lucide/svelte';

  let { id = undefined, text, class: className = '' } = $props();
  let open = $state(false);

  // Centered under the icon, then moved sideways when the visible area would cut it off
  function keepVisible(node) {
    let area = node.parentElement;
    while (area.parentElement && getComputedStyle(area).overflowX === 'visible') {
      area = area.parentElement;
    }
    const bounds = area.getBoundingClientRect();
    const box = node.getBoundingClientRect();
    const left = Math.max(bounds.left, 0) + 8;
    const right = Math.min(bounds.right, window.innerWidth) - 8;
    const shift = box.left < left ? left - box.left : Math.min(0, right - box.right);
    node.style.marginLeft = `${shift}px`;
  }
</script>

<span class={`relative inline-flex ${className}`}>
  <button
    {id}
    type="button"
    class="inline-flex items-center text-muted-foreground/70 transition-colors hover:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 rounded-sm"
    aria-label={text}
    aria-expanded={open}
    onmouseenter={() => (open = true)}
    onmouseleave={() => (open = false)}
    onfocus={() => (open = true)}
    onblur={() => (open = false)}
  >
    <CircleHelp size={12} />
  </button>

  {#if open}
    <span
      {@attach keepVisible}
      role="tooltip"
      class="pointer-events-none absolute left-1/2 top-[calc(100%+0.4rem)] z-50 w-max max-w-[13.75rem] -translate-x-1/2 rounded-lg border border-border bg-popover shadow-lg animate-pop px-2 py-1.5 text-xs leading-4 text-popover-foreground"
    >
      {text}
    </span>
  {/if}
</span>
