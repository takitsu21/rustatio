<script>
  import { tokenPreview } from '$lib/mcpConfig.js';

  let { token, copy, label = 'token', class: className = '' } = $props();
  let visible = $state(false);

  $effect(() => {
    token;
    visible = false;
  });
</script>

<div class="flex flex-wrap items-center gap-2 text-xs {className}">
  <span class="font-medium text-foreground">Token</span>
  <code class="max-w-full overflow-x-auto bg-muted px-1.5 py-0.5 text-[0.625rem]"
    >{tokenPreview(token, visible)}</code
  >
  <button
    type="button"
    class="cursor-pointer border border-border px-2 py-0.5 text-[0.625rem] transition-colors hover:bg-muted disabled:cursor-default disabled:opacity-50"
    aria-pressed={visible}
    disabled={!token}
    onclick={() => (visible = !visible)}
  >
    {visible ? 'Hide' : 'Show'}
  </button>
  <button
    type="button"
    class="cursor-pointer border border-border px-2 py-0.5 text-[0.625rem] transition-colors hover:bg-muted disabled:cursor-default disabled:opacity-50"
    disabled={!token}
    onclick={() => copy(token, label)}
  >
    Copy
  </button>
</div>
