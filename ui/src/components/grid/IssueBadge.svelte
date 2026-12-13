<script>
  import { AlertTriangle, CircleX } from '@lucide/svelte';

  let { issue } = $props();
  let error = $derived(issue.statusType === 'error');
  let Icon = $derived(error ? CircleX : AlertTriangle);
  let tip;
  let open = $state(false);

  $effect(() => {
    if (!open) return;
    const controller = new AbortController();
    const { signal } = controller;
    window.addEventListener('scroll', hide, { capture: true, signal });
    window.addEventListener('resize', hide, { signal });
    window.addEventListener('keydown', e => e.key === 'Escape' && hide(), { signal });
    return () => controller.abort();
  });

  function show(event) {
    const rect = event.currentTarget.getBoundingClientRect();
    tip.showPopover();
    open = true;
    tip.style.left = `${Math.max(4, Math.min(rect.left, innerWidth - tip.offsetWidth - 4))}px`;
    tip.style.top = `${rect.bottom + tip.offsetHeight + 4 < innerHeight ? rect.bottom + 4 : Math.max(4, rect.top - tip.offsetHeight - 4)}px`;
  }

  function hide() {
    open = false;
    tip.hidePopover();
  }
</script>

<button
  type="button"
  class="inline-flex h-4 max-w-[65%] shrink-0 cursor-help items-center gap-1 border px-1.5 text-[0.625rem] font-semibold focus-visible:outline-2 {error
    ? 'border-red-500/60 bg-red-500/10 text-[light-dark(#991b1b,#fca5a5)]'
    : 'border-amber-500/60 bg-amber-500/10 text-[light-dark(#854d0e,#fcd34d)]'}"
  aria-label="{error ? 'Error' : 'Warning'}: {issue.statusMessage}"
  onmouseenter={show}
  onmouseleave={hide}
  onfocus={show}
  onblur={hide}
  onclick={e => {
    e.stopPropagation();
    show(e);
  }}
  ondblclick={e => e.stopPropagation()}
>
  <Icon size={11} class="shrink-0" aria-hidden="true" />
  <span class="truncate">{issue.label}</span>
</button>
<span
  bind:this={tip}
  popover="manual"
  aria-hidden="true"
  class="pointer-events-none fixed inset-auto m-0 max-w-[min(24rem,95vw)] border border-border bg-popover px-2 py-1 text-xs whitespace-normal text-popover-foreground [overflow-wrap:anywhere]"
>
  {issue.statusMessage}
</span>
