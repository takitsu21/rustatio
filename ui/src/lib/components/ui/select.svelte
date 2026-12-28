<script>
  import { tick } from 'svelte';
  import { Check, ChevronDown } from '@lucide/svelte';
  import { cn } from '$lib/core/utils.js';
  import { groupOptions } from './selectOptions.js';

  let {
    id = undefined,
    value = $bindable(),
    options = [],
    onchange = () => {},
    label = 'Options',
    placeholder = '',
    disabled = false,
    class: className = '',
    leading = null,
    describedBy = undefined,
  } = $props();

  let open = $state(false);
  let menuStyle = $state('');
  let containerEl = $state(null);
  let buttonEl = $state(null);
  let menuEl = $state(null);

  let groups = $derived(groupOptions(options));
  let selected = $derived(options.find(option => option.value === value));

  function menuOptions() {
    return [...(menuEl?.querySelectorAll('[role="option"]') ?? [])];
  }

  function close() {
    open = false;
  }

  function positionMenu() {
    if (!buttonEl) return;

    // Fixed positioning keeps the menu visible inside scrolling containers
    // such as the settings dialog; it is re-anchored to the button on scroll.
    const rect = buttonEl.getBoundingClientRect();
    const headers = groups.filter(group => group.name).length;
    const estimated = Math.min(288, headers * 26 + options.length * 28 + 8);
    const below = window.innerHeight - rect.bottom - 8;
    const up = below < estimated && rect.top > below;

    menuStyle = up
      ? `left: ${rect.left}px; width: ${rect.width}px; bottom: ${window.innerHeight - rect.top + 4}px;`
      : `left: ${rect.left}px; width: ${rect.width}px; top: ${rect.bottom + 4}px;`;
  }

  function isButtonVisible() {
    if (!buttonEl) return false;
    const rect = buttonEl.getBoundingClientRect();
    return rect.bottom > 0 && rect.top < window.innerHeight;
  }

  function openMenu() {
    if (!buttonEl || disabled) return;
    positionMenu();
    open = true;
  }

  function toggle() {
    if (disabled) return;
    if (open) {
      close();
    } else {
      openMenu();
    }
  }

  function choose(nextValue) {
    value = nextValue;
    onchange?.(nextValue);
    close();
    buttonEl?.focus();
  }

  function focusCurrent(step) {
    const items = menuOptions();
    if (!items.length) return;

    const current = items.find(item => item.getAttribute('aria-selected') === 'true');
    const target = current ?? items[step > 0 ? 0 : items.length - 1];
    target?.focus();
  }

  function moveFocus(step) {
    const items = menuOptions();
    if (!items.length) return;

    const index = items.indexOf(document.activeElement);
    if (index < 0) {
      focusCurrent(step);
      return;
    }

    const nextIndex = (index + step + items.length) % items.length;
    items[nextIndex]?.focus();
  }

  async function openAndFocus(step) {
    openMenu();
    await tick();
    focusCurrent(step);
  }

  async function onButtonKeydown(event) {
    if (event.key === 'Escape') {
      if (!open) return;
      event.preventDefault();
      close();
      buttonEl?.focus();
      event.stopPropagation();
      return;
    }

    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    event.preventDefault();

    const step = event.key === 'ArrowDown' ? 1 : -1;

    if (!open) {
      await openAndFocus(step);
      return;
    }

    moveFocus(step);
  }

  function onMenuKeydown(event) {
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
      buttonEl?.focus();
      event.stopPropagation();
      return;
    }

    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      moveFocus(event.key === 'ArrowDown' ? 1 : -1);
      return;
    }

    if (event.key === 'Home' || event.key === 'End') {
      event.preventDefault();
      const items = menuOptions();
      const target = event.key === 'Home' ? items[0] : items[items.length - 1];
      target?.focus();
    }
  }

  function onFocusOut(event) {
    if (!open) return;

    // Ignore focus moving to nothing (clicking the menu padding); only close
    // when focus lands on another control outside.
    const next = event.relatedTarget;
    if (!next || containerEl?.contains(next)) return;

    close();
  }

  $effect(() => {
    if (!open) return;

    const onPointerDown = event => {
      if (containerEl && !containerEl.contains(event.target)) close();
    };
    const onScroll = event => {
      // The menu itself must stay scrollable; follow the button for ancestor
      // scrolls and close once the button leaves the viewport.
      if (menuEl?.contains(event.target)) return;
      positionMenu();
      if (!isButtonVisible()) close();
    };
    const onResize = () => close();

    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', onResize);

    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', onResize);
    };
  });
</script>

<div class={cn('relative', className)} bind:this={containerEl} onfocusout={onFocusOut}>
  <button
    {id}
    type="button"
    bind:this={buttonEl}
    {disabled}
    onclick={toggle}
    onkeydown={onButtonKeydown}
    aria-haspopup="listbox"
    aria-expanded={open}
    aria-describedby={describedBy}
    class="flex h-8 w-full cursor-pointer items-center gap-2 border border-input bg-background px-2.5 text-xs text-foreground transition-colors focus-visible:border-ring disabled:cursor-not-allowed disabled:opacity-50"
  >
    {#if leading && selected}
      {@render leading(selected)}
    {/if}
    <span class="flex-1 truncate text-left">{selected?.label ?? placeholder}</span>
    <ChevronDown size={14} class="text-muted-foreground" />
  </button>

  {#if open}
    <div
      bind:this={menuEl}
      style={menuStyle}
      role="listbox"
      aria-label={label}
      tabindex="-1"
      onkeydown={onMenuKeydown}
      class="fixed z-[90] max-h-72 overflow-y-auto rounded-lg border border-border bg-popover shadow-lg animate-pop p-1 text-popover-foreground"
    >
      {#each groups as group, groupIndex (groupIndex)}
        {#if group.name}
          <div
            class="px-2 py-1 text-[0.6875rem] font-semibold text-muted-foreground {groupIndex > 0
              ? 'mt-1 border-t border-border pt-1.5'
              : ''}"
          >
            {group.name}
          </div>
        {/if}
        {#each group.options as option (option.value)}
          <button
            type="button"
            role="option"
            aria-selected={option.value === value}
            class="flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs transition-colors {option.value ===
            value
              ? 'bg-selected text-foreground'
              : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
            onclick={() => choose(option.value)}
          >
            {#if leading}
              {@render leading(option)}
            {/if}
            <span class="flex-1 truncate">{option.label}</span>
            {#if option.value === value}
              <Check size={12} strokeWidth={2.5} />
            {/if}
          </button>
        {/each}
      {/each}
    </div>
  {/if}
</div>
