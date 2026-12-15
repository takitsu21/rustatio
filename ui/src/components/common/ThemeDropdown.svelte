<script>
  import { ChevronDown, Check } from '@lucide/svelte';
  import ThemeIcon from './ThemeIcon.svelte';
  import {
    THEMES,
    THEME_CATEGORIES,
    getTheme,
    getShowThemeDropdown,
    toggleThemeDropdown,
    selectTheme,
    getThemeName,
  } from '$lib/themes/themeStore.svelte.js';

  let {
    buttonClass = 'inline-flex h-6 items-center gap-1 px-1 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground cursor-pointer',
  } = $props();
</script>

<div class="relative theme-selector">
  <button
    onclick={toggleThemeDropdown}
    class={buttonClass}
    title="Theme: {getThemeName(getTheme())}"
    aria-label="Toggle theme menu"
  >
    <ThemeIcon theme={getTheme()} />
    <ChevronDown
      size={11}
      class="transition-transform {getShowThemeDropdown() ? 'rotate-180' : ''}"
    />
  </button>
  {#if getShowThemeDropdown()}
    <div
      class="absolute right-0 top-[calc(100%+0.25rem)] z-50 max-h-[26.25rem] min-w-[13.125rem] overflow-y-auto border border-border bg-popover p-1 text-popover-foreground"
    >
      {#each Object.entries(THEME_CATEGORIES) as [categoryId, category] (categoryId)}
        <!-- Category Header -->
        <div
          class="px-2 py-1 text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground {categoryId !==
          'default'
            ? 'mt-1 border-t border-border pt-1.5'
            : ''}"
        >
          {category.name}
        </div>

        {#each category.themes as themeId (themeId)}
          {@const themeOption = THEMES[themeId]}
          <button
            class="flex w-full items-center gap-2 px-2 py-1.5 text-left transition-colors cursor-pointer {getTheme() ===
            themeOption.id
              ? 'bg-primary/15 text-foreground'
              : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
            onclick={() => selectTheme(themeOption.id)}
          >
            <ThemeIcon theme={themeOption.id} />
            <span class="flex-1 text-xs">{themeOption.name}</span>
            {#if getTheme() === themeOption.id}
              <Check size={12} strokeWidth={2.5} />
            {/if}
          </button>
        {/each}
      {/each}
    </div>
  {/if}
</div>
