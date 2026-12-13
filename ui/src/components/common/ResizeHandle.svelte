<script>
  import { tick } from 'svelte';
  import { resize, saveWidth } from '$lib/core/width.js';

  let { id, label, width, min, max, rem, onchange } = $props();
  let drag = null;

  function start(event) {
    if (event.button !== 0 || drag) return;
    // Cancel native text selection without losing keyboard focus on the divider.
    event.preventDefault();
    event.currentTarget.focus({ preventScroll: true });
    event.currentTarget.setPointerCapture(event.pointerId);
    drag = { pointer: event.pointerId, x: event.clientX, width };
  }

  function move(event) {
    if (event.pointerId !== drag?.pointer) return;
    const value = resize(drag.width, event.clientX - drag.x, rem, min, max);
    if (value !== width) onchange(value);
  }

  function finish(event) {
    if (event.pointerId !== drag?.pointer) return;
    if (width !== drag.width) saveWidth(id, width);
    drag = null;
  }

  function commit(value) {
    onchange(value);
    saveWidth(id, value);
  }

  async function keydown(event) {
    const handle = event.currentTarget;
    if (event.key === 'Enter') commit(null);
    else if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      const next = resize(width, event.key === 'ArrowLeft' ? -8 : 8, rem, min, max);
      if (next !== width) commit(next);
    } else return;
    event.preventDefault();
    event.stopPropagation();
    await tick();
    handle.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
</script>

<!-- A focusable ARIA separator is a keyboard-operated range widget. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  role="separator"
  tabindex="0"
  aria-orientation="vertical"
  aria-label={label}
  aria-valuemin={Math.round(min * rem)}
  aria-valuemax={Math.round(max * rem)}
  aria-valuenow={Math.round(width * rem)}
  aria-valuetext="{Math.round(width * rem)} pixels"
  title="Drag or use Left/Right to resize. Double-click or press Enter to reset."
  class="group/resize absolute inset-y-0 -right-px z-10 w-[3px] cursor-col-resize touch-none select-none focus-visible:outline-none pointer-coarse:w-2"
  onpointerdown={start}
  onpointermove={move}
  onlostpointercapture={finish}
  ondblclick={() => commit(null)}
  onkeydown={keydown}
>
  <span
    class="pointer-events-none absolute inset-y-0 right-px w-px bg-border group-hover/resize:bg-primary group-active/resize:bg-primary group-focus-visible/resize:w-0.5 group-focus-visible/resize:bg-primary"
  ></span>
</div>
