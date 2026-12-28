<script>
  import { ChevronDown, ChevronRight } from '@lucide/svelte';

  const id = $props.id();
  let { section, label, summary, useValues, undo, children, notice, error = '' } = $props();
  let header;
  let expanded = $state(false);
  const Chevron = $derived(expanded ? ChevronDown : ChevronRight);
</script>

<section class={section.apply ? 'bg-background' : ''}>
  <div class="flex">
    <button
      bind:this={header}
      type="button"
      class={[
        'group grid min-w-0 flex-1 cursor-pointer grid-cols-[auto_1fr] items-center gap-x-2 px-3 py-2.5 text-left hover:bg-muted focus-visible:bg-muted focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-foreground sm:grid-cols-[auto_12rem_1fr]',
        expanded && 'bg-background',
      ]}
      aria-expanded={expanded}
      aria-controls={id}
      aria-describedby={error ? `${id}-error` : undefined}
      onclick={() => (expanded = !expanded)}
    >
      <Chevron size={14} aria-hidden="true" />
      <span class="text-xs font-medium">{label}</span>
      <span
        class="col-start-2 min-w-0 wrap-anywhere text-xs tabular-nums sm:col-start-3 group-hover:text-foreground group-focus-visible:text-foreground {section.apply
          ? 'text-primary'
          : 'text-muted-foreground'}"
      >
        {summary}
      </span>
    </button>
    {#if section.apply}
      <button
        type="button"
        aria-label="Undo {label}"
        class="cursor-pointer px-5 text-xs text-primary hover:bg-muted hover:underline focus-visible:outline-ring"
        onclick={() => {
          header.focus();
          undo();
        }}
      >
        Undo
      </button>
    {/if}
  </div>
  {#if error}
    <p id="{id}-error" role="alert" class="px-3 py-2 text-xs text-destructive sm:pl-8">{error}</p>
  {/if}
  {@render notice?.()}
  <div {id} hidden={!expanded} class="sm:pl-5">
    {#if expanded}
      {#if section.mixed}
        <p class="px-3 pt-3 text-xs text-muted-foreground">
          Current values vary across the selection.
        </p>
      {/if}
      {@render children()}
      {#if section.mixed && useValues && !section.apply}
        <button
          type="button"
          class="mx-3 mb-3 cursor-pointer border border-border px-2 py-1 text-xs text-foreground hover:bg-muted focus-visible:outline-ring"
          onclick={() => {
            header.focus();
            useValues();
          }}
        >
          Use these values
        </button>
      {/if}
    {/if}
  </div>
</section>
