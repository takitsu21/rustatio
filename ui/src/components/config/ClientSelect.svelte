<script>
  import { ChevronDown } from '@lucide/svelte';
  import ClientIcon from './ClientIcon.svelte';
  import { createDropdown } from '../common/dropdown.svelte.js';

  let {
    id,
    clients,
    value = $bindable(),
    disabled = false,
    onchange,
    class: className = '',
    label = undefined,
    describedBy = undefined,
  } = $props();

  const selectedClient = $derived(clients.find(c => c.id === value));
  const { state, toggle, select, onButtonKeydown, onOptionKeydown } = createDropdown({
    preventDefault: true,
    disabled: () => disabled,
    onSelect: clientId => {
      value = clientId;
      onchange?.();
    },
  });
</script>

<div class="relative {className}" bind:this={state.container}>
  <!-- Selected value button -->
  <button
    {id}
    aria-expanded={state.open}
    aria-label={label && `${label}: ${selectedClient?.name ?? 'none'}`}
    aria-describedby={describedBy}
    type="button"
    {disabled}
    onclick={toggle}
    onkeydown={onButtonKeydown}
    class="flex h-8 w-full items-center justify-between rounded-md border border-input bg-background px-2.5 py-1 text-xs ring-offset-background focus:outline-none focus:ring-2 focus:ring-ring focus:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50"
  >
    <span class="flex items-center gap-2">
      {#if selectedClient}
        <ClientIcon clientId={selectedClient.id} size={14} />
        <span>{selectedClient.name}</span>
      {:else}
        <span class="text-muted-foreground">Select client...</span>
      {/if}
    </span>
    <ChevronDown
      size={14}
      class="text-muted-foreground transition-transform {state.open ? 'rotate-180' : ''}"
    />
  </button>

  <!-- Dropdown menu -->
  {#if state.open}
    <div
      class="absolute z-50 mt-1 w-full rounded-lg border border-border bg-popover shadow-lg animate-pop"
    >
      {#each clients as client (client.id)}
        <button
          type="button"
          onclick={() => select(client.id)}
          onkeydown={e => onOptionKeydown(e, client.id)}
          class="flex w-full items-center gap-2 px-2.5 py-1.5 text-xs hover:bg-muted transition-colors first:rounded-t-md last:rounded-b-md {client.id ===
          value
            ? 'bg-muted'
            : ''}"
        >
          <ClientIcon clientId={client.id} size={14} />
          <span>{client.name}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>
