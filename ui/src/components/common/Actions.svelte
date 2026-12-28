<script>
  import { tick } from 'svelte';
  import { ChevronDown, Ellipsis, Play } from '@lucide/svelte';
  let { label, options, disabled, apply = false } = $props();
  const id = $props.id();
  let trigger;
  let menu = $state();
  let open = $state(false);
  let above = $state(false);

  async function show(last = false) {
    const rect = trigger.getBoundingClientRect();
    above =
      window.innerHeight - rect.bottom < options.length * 38 + 12 &&
      rect.top > window.innerHeight / 2;
    open = true;
    await tick();
    menu?.scrollIntoView({ block: 'nearest' });
    menu?.children[last ? options.length - 1 : 0]?.focus({ preventScroll: true });
  }

  function close() {
    open = false;
    trigger.focus({ preventScroll: true });
  }

  function navigate(event) {
    const index = Array.from(menu.children).indexOf(event.target);
    const size = options.length;
    const keys = {
      ArrowDown: (index + 1) % size,
      ArrowUp: (index + size - 1) % size,
      Home: 0,
      End: size - 1,
    };
    if (event.key === 'Escape') close();
    else if (Object.hasOwn(keys, event.key)) menu.children[keys[event.key]].focus();
    else return;
    event.stopPropagation();
    event.preventDefault();
  }
</script>

<div
  class="relative"
  onfocusout={event => {
    if (!event.currentTarget.contains(event.relatedTarget)) open = false;
  }}
>
  <button
    type="button"
    bind:this={trigger}
    {disabled}
    aria-label={label}
    title={label}
    aria-haspopup="menu"
    aria-expanded={open}
    aria-controls={open ? id : undefined}
    class={{ apply }}
    onkeydown={event => {
      if (['ArrowDown', 'ArrowUp'].includes(event.key)) {
        event.preventDefault();
        show(event.key === 'ArrowUp');
      }
    }}
    onclick={() => (open ? close() : show())}
  >
    {#if apply}
      <Play size={13} aria-hidden="true" />Apply<ChevronDown size={14} aria-hidden="true" />
    {:else}
      <Ellipsis size={17} aria-hidden="true" />
    {/if}
  </button>
  {#if open}
    <div
      bind:this={menu}
      {id}
      role="menu"
      aria-label={label}
      tabindex="-1"
      class="absolute right-0 z-10 w-max rounded-lg border border-border bg-popover shadow-lg animate-pop p-1 text-popover-foreground {above
        ? 'bottom-full mb-1'
        : 'top-full mt-1'}"
      onkeydown={navigate}
    >
      {#each options as option (option.label)}
        {const Icon = $derived(option.icon)}
        <button
          type="button"
          role="menuitem"
          tabindex="-1"
          class={{ danger: option.danger }}
          onclick={() => {
            close();
            option.run();
          }}
        >
          <Icon size={14} aria-hidden="true" />{option.label}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  button {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 30px;
    padding: 5px 8px;
    border-radius: 4px;
    cursor: pointer;
  }
  button:hover,
  button:focus-visible {
    background: var(--color-muted);
  }
  button:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 1px;
  }
  button:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .apply {
    padding-inline: var(--action-padding, 8px);
    background: var(--color-primary);
    color: var(--color-primary-foreground);
  }
  .apply:hover,
  .apply:focus-visible {
    background: color-mix(in srgb, var(--color-primary), var(--color-foreground) 12%);
  }
  [role='menuitem'] {
    width: 100%;
    padding: 8px 10px;
  }
  .danger {
    color: var(--color-destructive);
    border-top: 1px solid var(--color-border);
  }
</style>
