<script>
  import { maskSecret } from '$lib/mcpConfig.js';

  let {
    title,
    value,
    label = 'Copy config',
    note = '',
    copy,
    secret = '',
    open = false,
    class: className = '',
  } = $props();

  const display = $derived(maskSecret(value, secret));
</script>

<details class="border border-border {className}" {open}>
  <summary class="cursor-pointer px-2 py-1.5 text-xs font-medium">{title}</summary>
  <div class="space-y-1.5 border-t border-border p-2">
    {#if note}
      <p class="text-[0.6875rem] text-muted-foreground">{note}</p>
    {/if}
    <pre class="rounded-sm overflow-x-auto bg-muted p-2 text-[0.6875rem]">{display}</pre>
    <button
      type="button"
      class="h-7 shrink-0 cursor-pointer whitespace-nowrap border border-border px-2 text-xs font-medium transition-colors hover:bg-muted"
      onclick={() => copy(value, label)}
    >
      {label}
    </button>
  </div>
</details>
