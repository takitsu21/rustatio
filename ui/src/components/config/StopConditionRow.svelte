<script>
  import Checkbox from '$lib/components/ui/checkbox.svelte';
  import Label from '$lib/components/ui/label.svelte';

  let {
    id,
    checked = false,
    disabled = false,
    label,
    icon: Icon,
    iconClass = 'text-muted-foreground',
    activeClass = 'bg-primary/10',
    bordered = true,
    onchange,
    children,
  } = $props();
</script>

<div
  class="flex items-center gap-2 {bordered ? 'border-b border-border' : ''} px-2 py-1.5 {checked
    ? activeClass
    : ''}"
>
  <Checkbox {id} {checked} {disabled} {onchange} />
  <Icon size={13} class={checked ? iconClass : 'text-muted-foreground'} />
  <Label for={id} class="flex-1 cursor-pointer text-[0.6875rem] font-medium">
    {label}
  </Label>
  {#if checked}
    {@render children?.()}
  {:else}
    <span class="text-[0.625rem] text-muted-foreground">disabled</span>
  {/if}
</div>
