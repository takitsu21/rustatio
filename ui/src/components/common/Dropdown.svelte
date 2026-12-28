<script>
  import { tick } from 'svelte';
  import { Check, ChevronDown } from '@lucide/svelte';

  let { label, value, options, onchange } = $props();
  const id = $props.id();
  let trigger = $state();
  let list = $state();
  let open = $state(false);
  let active = $state(0);
  let index = $derived(options.findIndex(option => option.value === value));
  let current = $derived(options[index]);
  let Icon = $derived(current?.icon);

  function position() {
    const rect = trigger.getBoundingClientRect();
    const below = window.innerHeight - rect.bottom;
    const above = below < 240 && rect.top > below;
    const width = Math.min(Math.max(rect.width, 240), window.innerWidth - 16);
    Object.assign(list.style, {
      width: `${width}px`,
      left: `${Math.max(8, Math.min(rect.left, window.innerWidth - width - 8))}px`,
      top: above ? 'auto' : `${rect.bottom + 4}px`,
      bottom: above ? `${window.innerHeight - rect.top + 4}px` : 'auto',
      maxHeight: `${Math.min(232, (above ? rect.top : below) - 12)}px`,
    });
  }

  $effect(() => {
    if (!open || !list) return;
    position();
    const dismiss = event => {
      if (!list.contains(event.target) && !trigger.contains(event.target)) open = false;
    };
    document.addEventListener('pointerdown', dismiss, true);
    document.addEventListener('scroll', position, true);
    window.addEventListener('resize', position);
    return () => {
      document.removeEventListener('pointerdown', dismiss, true);
      document.removeEventListener('scroll', position, true);
      window.removeEventListener('resize', position);
    };
  });

  async function highlight(next) {
    active = next;
    open = true;
    await tick();
    list?.children[active]?.scrollIntoView({ block: 'nearest' });
  }

  function choose(option) {
    open = false;
    trigger.focus({ preventScroll: true });
    if (option.value !== value) onchange(option.value);
  }

  function keydown(event) {
    const { key } = event;
    if (key === 'ArrowDown' || key === 'ArrowUp') {
      highlight(
        open
          ? (active + (key === 'ArrowDown' ? 1 : -1) + options.length) % options.length
          : Math.max(index, 0)
      );
    } else if (open && key === 'Escape') open = false;
    else if (open && key === 'Home') highlight(0);
    else if (open && key === 'End') highlight(options.length - 1);
    else if (open && (key === 'Enter' || key === ' ')) choose(options[active]);
    else return;
    event.preventDefault();
    event.stopPropagation();
  }
</script>

<button
  type="button"
  bind:this={trigger}
  role="combobox"
  aria-label={label}
  aria-expanded={open}
  aria-controls={id}
  aria-activedescendant={open ? `${id}-${active}` : undefined}
  onclick={() => (open ? (open = false) : highlight(Math.max(index, 0)))}
  onblur={() => (open = false)}
  onkeydown={keydown}
  title={current?.label}
>
  {#if Icon}<Icon size={15} class="shrink-0" aria-hidden="true" />{/if}
  <span class="truncate">{current?.label ?? label}</span>
  <ChevronDown size={15} class="ml-auto shrink-0 {open ? 'rotate-180' : ''}" aria-hidden="true" />
</button>
{#if open}
  <div
    bind:this={list}
    {id}
    role="listbox"
    tabindex="-1"
    aria-label={label}
    onmousedown={event => event.preventDefault()}
  >
    {#each options as option, i (option.value)}
      {const Symbol = $derived(option.icon)}
      <button
        type="button"
        role="option"
        tabindex="-1"
        id={`${id}-${i}`}
        aria-selected={i === index}
        class={{ active: active === i }}
        onclick={() => choose(option)}
      >
        {#if Symbol}<Symbol size={15} class="shrink-0" aria-hidden="true" />{/if}
        <span>{option.label}</span>
        {#if i === index}<Check size={15} class="ml-auto shrink-0" aria-hidden="true" />{/if}
      </button>
    {/each}
  </div>
{/if}

<style>
  button {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    padding: 7px 10px;
    text-align: left;
    cursor: pointer;
    overflow-wrap: anywhere;
  }
  [role='combobox'],
  div {
    border: 1px solid var(--menu-border, var(--color-border));
    border-radius: 6px;
    background: var(--menu-bg, var(--color-background));
  }
  [role='combobox']:focus-visible,
  [aria-expanded='true'] {
    outline: 2px solid var(--menu-accent, var(--color-primary));
    outline-offset: 2px;
  }
  div {
    position: fixed;
    z-index: 100;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 3px;
  }
  [role='option'] {
    border-radius: 4px;
  }
  button.active,
  [role='option']:hover {
    background: var(--menu-hover, var(--color-muted));
  }
  [aria-selected='true'] {
    color: var(--menu-accent, var(--color-primary));
    font-weight: 600;
  }
</style>
