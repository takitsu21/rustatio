<script>
  import Checkbox from '$lib/components/ui/checkbox.svelte';
  import Label from '$lib/components/ui/label.svelte';
  import InlineHelp from '$lib/components/common/InlineHelp.svelte';
  import { Lock } from '@lucide/svelte';

  let { id, checked = false, disabled = false, onchange, withLock = false, help = '' } = $props();
</script>

<div class="flex items-center gap-1.5 text-xs text-muted-foreground">
  <Checkbox {id} {checked} {disabled} {onchange} />
  <Label
    for={id}
    class="cursor-pointer whitespace-nowrap{withLock ? ' flex items-center gap-1' : ''}"
  >
    {#if withLock}
      <Lock size={11} />
    {/if}
    VPN sync
  </Label>
  {#if help}
    <InlineHelp text={help} />
  {/if}
</div>
