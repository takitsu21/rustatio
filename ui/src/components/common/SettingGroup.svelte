<script>
  let { title, description = '', children } = $props();

  const id = $props.id();
</script>

<section aria-labelledby={id} class="border border-border">
  <div class="px-4 pt-3 pb-1">
    <h3 {id} class="text-sm font-semibold text-foreground">{title}</h3>
    {#if description}
      <p class="mt-0.5 text-xs leading-4 text-muted-foreground">{description}</p>
    {/if}
  </div>
  <div class="divide-y divide-border px-4">
    {@render children?.()}
  </div>
</section>
