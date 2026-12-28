<script>
  import { cn } from '$lib/core/utils.js';
  import { fromNestedDialog, trapFocus } from '$lib/core/focus.js';

  let {
    open = $bindable(false),
    onClose = () => {},
    closeOnBackdrop = true,
    closeOnEscape = true,
    zIndexClass = 'z-[80]',
    maxWidthClass = 'max-w-md',
    panelClass = '',
    overlayClass = '',
    titleId = '',
    children,
  } = $props();

  function requestClose() {
    open = false;
    onClose();
  }

  function handleBackdropClick() {
    if (!closeOnBackdrop) return;
    requestClose();
  }

  function handleOverlayKeydown(event) {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    // The workflow editor is a native dialog inside this one and handles its own Escape
    if (fromNestedDialog(event)) return;
    event.stopPropagation();
    if (!closeOnEscape) return;
    event.preventDefault();
    requestClose();
  }
</script>

{#if open}
  <div
    {@attach trapFocus}
    class={cn(
      'fixed inset-0 bg-black/50 outline-none flex items-center justify-center p-4',
      zIndexClass,
      overlayClass
    )}
    onclick={handleBackdropClick}
    onkeydown={handleOverlayKeydown}
    role="dialog"
    aria-modal="true"
    aria-labelledby={titleId || undefined}
    tabindex="-1"
  >
    <div
      class={cn(
        'w-full animate-pop rounded-xl border border-border bg-card shadow-lg text-card-foreground',
        maxWidthClass,
        panelClass
      )}
      onclick={event => event.stopPropagation()}
      role="presentation"
    >
      {@render children?.()}
    </div>
  </div>
{/if}
