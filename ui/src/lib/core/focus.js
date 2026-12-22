const FOCUSABLE =
  'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

/**
 * Index Tab should wrap to, or null when the browser's own order is correct.
 * `index` is -1 when focus sits on the dialog container itself.
 */
export function wrapFocus(index, count, backwards) {
  if (count === 0) return null;
  if (backwards) return index <= 0 ? count - 1 : null;
  return index === count - 1 ? 0 : null;
}

/** Browsers treat a radio group as one tab stop: the checked radio, when there is one. */
export function dropUncheckedRadios(items) {
  const sameGroup = (a, b) => a.type === 'radio' && a.name === b.name && a.form === b.form;
  return items.filter(
    item =>
      item.type !== 'radio' ||
      item.checked ||
      !item.name ||
      !items.some(other => other.checked && sameGroup(other, item))
  );
}

/** True when the event comes from a native dialog opened inside the current one. */
export function fromNestedDialog(event) {
  const dialog = event.target.closest('dialog');
  return Boolean(dialog) && dialog !== event.currentTarget && event.currentTarget.contains(dialog);
}

/** Svelte action: keep focus inside a dialog, then return it to the opener. */
export function trapFocus(node) {
  const opener = document.activeElement;
  if (!node.contains(opener)) node.focus({ preventScroll: true });

  function keydown(event) {
    if (event.key !== 'Tab' || event.defaultPrevented || fromNestedDialog(event)) return;
    const items = dropUncheckedRadios(
      [...node.querySelectorAll(FOCUSABLE)].filter(item => item.checkVisibility())
    );
    const target = wrapFocus(items.indexOf(document.activeElement), items.length, event.shiftKey);
    if (items.length === 0) event.preventDefault();
    if (target === null) return;
    event.preventDefault();
    items[target].focus();
  }

  node.addEventListener('keydown', keydown);
  return {
    destroy() {
      node.removeEventListener('keydown', keydown);
      if (opener?.isConnected) opener.focus({ preventScroll: true });
    },
  };
}
