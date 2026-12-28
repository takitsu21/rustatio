<script>
  import { AlertTriangle, CheckCircle2 } from '@lucide/svelte';
  import { cn } from '$lib/core/utils.js';
  import { trapFocus } from '$lib/core/focus.js';
  import Button from '$lib/components/ui/button.svelte';

  let {
    open = $bindable(false),
    title = 'Confirm action',
    message = '',
    cancelLabel = 'Cancel',
    secondaryLabel = '',
    confirmLabel = 'Confirm',
    kind = 'info',
    onCancel = () => {},
    onSecondary = () => {},
    onConfirm = () => {},
    disableCancel = false,
    disableSecondary = false,
    disableConfirm = false,
    closeOnBackdrop = true,
    closeOnEscape = true,
    closeOnCancel = true,
    closeOnSecondary = true,
    closeOnConfirm = true,
    showRememberChoice = false,
    choiceLabel = 'Remember my choice',
    rememberChoiceChecked = $bindable(false),
    titleId = 'confirm-dialog-title',
    zIndexClass = 'z-[80]',
  } = $props();

  function handleCancel() {
    if (disableCancel) return;
    if (closeOnCancel) open = false;
    onCancel();
  }

  function handleSecondary() {
    if (disableSecondary) return;
    if (closeOnSecondary) open = false;
    onSecondary();
  }

  function handleConfirm() {
    if (disableConfirm) return;
    if (closeOnConfirm) open = false;
    onConfirm();
  }

  function handleBackdropClick() {
    if (!closeOnBackdrop) return;
    handleCancel();
  }

  function handleOverlayKeydown(event) {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    event.stopPropagation();
    if (!closeOnEscape) return;
    event.preventDefault();
    handleCancel();
  }

  let isDanger = $derived(kind === 'danger' || kind === 'warning');
</script>

{#if open}
  <div
    {@attach trapFocus}
    class={cn(
      'fixed inset-0 bg-black/50 outline-none flex items-center justify-center p-4',
      zIndexClass
    )}
    onclick={handleBackdropClick}
    onkeydown={handleOverlayKeydown}
    role="dialog"
    aria-modal="true"
    aria-labelledby={titleId}
    tabindex="-1"
  >
    <div
      class="w-full max-w-md animate-pop rounded-xl shadow-lg border border-border bg-card p-4 text-card-foreground"
      onclick={event => event.stopPropagation()}
      role="presentation"
    >
      <div class="mb-2.5 flex items-start gap-2.5">
        <div
          class={cn(
            'flex h-8 w-8 shrink-0 items-center justify-center rounded-md',
            isDanger ? 'bg-stat-danger/15' : 'bg-primary/15'
          )}
        >
          {#if isDanger}
            <AlertTriangle size={15} class="text-stat-danger" aria-hidden="true" />
          {:else}
            <CheckCircle2 size={15} class="text-primary" aria-hidden="true" />
          {/if}
        </div>
        <h2 id={titleId} class="mt-1.5 text-sm font-semibold text-foreground">
          {title}
        </h2>
      </div>

      {#if message}
        <p class="text-xs leading-5 text-muted-foreground whitespace-pre-line">{message}</p>
      {/if}

      {#if showRememberChoice}
        <div class="mt-3 flex items-center gap-2">
          <label class="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              bind:checked={rememberChoiceChecked}
              class="h-3.5 w-3.5 cursor-pointer"
            />
            <span class="text-xs text-foreground">{choiceLabel}</span>
          </label>
        </div>
      {/if}

      <div class="mt-5 flex justify-end gap-2">
        <Button onclick={handleCancel} size="sm" variant="secondary" disabled={disableCancel}>
          {cancelLabel}
        </Button>
        {#if secondaryLabel}
          <Button
            onclick={handleSecondary}
            size="sm"
            variant="secondary"
            disabled={disableSecondary}
          >
            {secondaryLabel}
          </Button>
        {/if}
        <Button
          onclick={handleConfirm}
          size="sm"
          variant={isDanger ? 'destructive' : 'default'}
          disabled={disableConfirm}
        >
          {confirmLabel}
        </Button>
      </div>
    </div>
  </div>
{/if}
