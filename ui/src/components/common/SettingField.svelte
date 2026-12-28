<script>
  import InlineHelp from '$lib/components/common/InlineHelp.svelte';

  // Compact field: label above the control. The control receives the ids that describe it.
  let { id, label, help = '', note = '', children } = $props();

  const describedBy = $derived(
    [help && `${id}-help`, note && `${id}-note`].filter(Boolean).join(' ') || undefined
  );
</script>

<div class="min-w-0">
  <div class="mb-1 flex h-5 items-center gap-1.5">
    <label for={id} class="truncate text-xs text-muted-foreground">{label}</label>
    {#if help}
      <InlineHelp id="{id}-help" text={help} />
    {/if}
  </div>
  {@render children(describedBy)}
  {#if note}
    <p id="{id}-note" class="mt-1 text-xs text-muted-foreground tabular-nums">{note}</p>
  {/if}
</div>
