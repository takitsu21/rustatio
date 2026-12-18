export function createDropdown({
  disabled = () => false,
  onSelect = () => {},
  keyboard = true,
  preventDefault = false,
} = {}) {
  const state = $state({ open: false, container: null });

  function close() {
    state.open = false;
  }

  function toggle() {
    if (disabled()) return;
    state.open = !state.open;
  }

  function select(value) {
    state.open = false;
    onSelect(value);
  }

  function onButtonKeydown(event) {
    if (!keyboard) return;
    if (event.key === 'Escape') {
      if (state.open) event.preventDefault();
      close();
      return;
    }
    if (event.key !== 'Enter' && event.key !== ' ') return;
    if (preventDefault) event.preventDefault();
    toggle();
  }

  function onOptionKeydown(event, value) {
    if (!keyboard) return;
    if (event.key === 'Escape') {
      onButtonKeydown(event);
      state.container?.querySelector('button')?.focus();
      return;
    }
    if (event.key !== 'Enter' && event.key !== ' ') return;
    if (preventDefault) event.preventDefault();
    select(value);
  }

  $effect(() => {
    if (!state.open) return;

    const handleClickOutside = event => {
      if (state.container && !state.container.contains(event.target)) {
        close();
      }
    };

    document.addEventListener('click', handleClickOutside);
    return () => document.removeEventListener('click', handleClickOutside);
  });

  return { state, close, toggle, select, onButtonKeydown, onOptionKeydown };
}
