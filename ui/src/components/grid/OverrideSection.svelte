<script>
  import Checkbox from '$lib/components/ui/checkbox.svelte';

  let {
    apply = false,
    mixed = false,
    label,
    ariaLabel,
    icon: Icon = null,
    sectionClass = 'rounded-lg border border-border overflow-hidden',
    headerClass = '',
    onApplyChange = () => {},
    children,
  } = $props();
</script>

<section class={sectionClass}>
  <div
    class="flex items-center justify-between gap-3 border-b border-border bg-muted/30 px-4 py-3 {headerClass}"
  >
    <div class="flex items-center gap-2">
      <Checkbox checked={apply} aria-label={ariaLabel} onchange={onApplyChange} />
      <div>
        <div class="flex items-center gap-2 text-sm font-medium">
          <span>Override</span>
          {#if Icon}
            <Icon size={16} class="text-muted-foreground" />
          {/if}
          {label}
        </div>
        <div class="text-xs text-muted-foreground">
          {mixed ? 'Mixed current values across selection' : 'Same current value across selection'}
        </div>
      </div>
    </div>
    <span class="text-[0.6875rem] text-muted-foreground">
      {apply ? 'Will apply' : 'Skipped'}
    </span>
  </div>
  {@render children?.()}
</section>
