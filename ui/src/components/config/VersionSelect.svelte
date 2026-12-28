<script>
  import { ChevronDown } from '@lucide/svelte';
  import { createDropdown } from '../common/dropdown.svelte.js';

  let {
    id,
    versions = [],
    value = $bindable(),
    disabled = false,
    onchange,
    class: className = '',
    label = undefined,
    describedBy = undefined,
  } = $props();

  // Ensure a version is always selected when versions are available
  $effect(() => {
    if (versions.length > 0 && (!value || !versions.includes(value))) {
      value = versions[0];
    }
  });

  const { state, toggle, select, onButtonKeydown, onOptionKeydown } = createDropdown({
    disabled: () => disabled,
    preventDefault: true,
    onSelect: version => {
      value = version;
      onchange?.();
    },
  });
</script>

<div class="relative {className}" bind:this={state.container}>
  <!-- Selected value button -->
  <button
    {id}
    aria-expanded={state.open}
    aria-label={label && `${label}: ${value || 'none'}`}
    aria-describedby={describedBy}
    type="button"
    {disabled}
    onclick={toggle}
    onkeydown={onButtonKeydown}
    class="flex h-8 w-full items-center justify-between rounded-md border border-input bg-background px-2.5 py-1 text-xs ring-offset-background focus:outline-none focus:ring-2 focus:ring-ring focus:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50"
  >
    <span class="truncate">
      {#if value}
        {value}
      {:else}
        <span class="text-muted-foreground">Select version...</span>
      {/if}
    </span>
    <ChevronDown
      size={14}
      class="ml-2 flex-shrink-0 text-muted-foreground transition-transform {state.open
        ? 'rotate-180'
        : ''}"
    />
  </button>

  <!-- Dropdown menu -->
  {#if state.open}
    <div
      class="absolute z-50 mt-1 max-h-48 w-full overflow-y-auto rounded-lg border border-border bg-popover shadow-lg animate-pop"
    >
      {#each versions as version (version)}
        <button
          type="button"
          onclick={() => select(version)}
          onkeydown={e => onOptionKeydown(e, version)}
          class="flex w-full items-center px-2.5 py-1.5 text-xs hover:bg-muted transition-colors first:rounded-t-md last:rounded-b-md {version ===
          value
            ? 'bg-muted'
            : ''}"
        >
          {version}
        </button>
      {/each}
    </div>
  {/if}
</div>
