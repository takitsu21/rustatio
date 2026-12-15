<script>
  let {
    variant = 'config',
    visible = false,
    configured = true,
    enabled = true,
    unavailable = false,
    synced = false,
    checked = false,
    forwarded = null,
    onRefresh = null,
  } = $props();
</script>

{#if variant === 'config'}
  {#if visible && !configured}
    <p class="mt-1 text-[0.6875rem] text-amber-400">No VPN configured.</p>
  {:else if visible && synced && forwarded}
    <p class="mt-1 text-[0.6875rem] text-foreground/80">
      Current forwarded port: <span class="font-mono">{forwarded}</span>
    </p>
  {:else if visible && !enabled && checked}
    <p class="mt-1 text-[0.6875rem] text-amber-400">
      VPN sync is disabled on the server. Uncheck it for this instance or set
      <span class="font-mono">VPN_PORT_SYNC=on</span> and restart Rustatio.
    </p>
  {:else if visible && !enabled}
    <p class="mt-1 text-[0.6875rem] text-amber-400">
      VPN sync is disabled on the server. Set <span class="font-mono"> VPN_PORT_SYNC=on </span>
      and restart Rustatio to enable it.
    </p>
  {:else if visible && unavailable}
    <p class="mt-1 text-[0.6875rem] text-amber-400">
      Gluetun status is unavailable. Check that Gluetun is running with port forwarding enabled.
    </p>
  {:else if visible && synced && !forwarded}
    <p class="mt-1 text-[0.6875rem] text-amber-400">
      Waiting for a forwarded port from Gluetun. Make sure <span class="font-mono">
        VPN_PORT_FORWARDING=on
      </span>
      is enabled and the VPN provider supports it.
    </p>
  {/if}
{:else if variant === 'import'}
  {#if visible && !configured}
    <p class="mt-1 text-[0.6875rem] text-amber-400">No VPN configured.</p>
  {:else if visible && !enabled && checked}
    <p class="mt-1 text-[0.6875rem] text-amber-400">
      VPN sync is disabled on the server. Uncheck it or enable
      <span class="font-mono">VPN_PORT_SYNC=on</span> and restart Rustatio.
    </p>
  {:else if visible && !enabled}
    <p class="mt-1 text-[0.6875rem] text-amber-400">
      VPN sync is disabled on the server. Set <span class="font-mono"> VPN_PORT_SYNC=on </span>
      and restart Rustatio.
    </p>
  {:else if visible && unavailable}
    <div class="mt-1 flex items-center gap-2 text-[0.6875rem] text-amber-400">
      <span>Gluetun status is unavailable.</span>
      <button
        type="button"
        class="underline underline-offset-2 hover:text-amber-300"
        onclick={onRefresh}
      >
        Retry
      </button>
    </div>
  {:else if visible && synced && !forwarded}
    <p class="mt-1 text-[0.6875rem] text-amber-400">
      Waiting for a forwarded port from Gluetun. Make sure <span class="font-mono">
        VPN_PORT_FORWARDING=on
      </span>
      is enabled and the VPN provider supports it.
    </p>
  {:else if visible && synced && forwarded}
    <p class="mt-1 text-[0.6875rem] text-foreground/80">
      Current forwarded port: <span class="font-mono">{forwarded}</span>
    </p>
  {/if}
{:else if variant === 'bulk'}
  {#if visible && !configured}
    <p class="mt-1 text-[0.6875rem] text-amber-400">No VPN configured.</p>
  {:else if visible && !enabled}
    <p class="mt-1 text-[0.6875rem] text-amber-400">VPN sync is disabled on the server.</p>
  {:else if visible && unavailable}
    <p class="mt-1 text-[0.6875rem] text-amber-400">Gluetun status is unavailable.</p>
  {/if}
{/if}
