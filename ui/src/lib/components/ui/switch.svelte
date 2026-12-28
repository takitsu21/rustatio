<script>
  let { id = undefined, checked = $bindable(false), ...props } = $props();
</script>

<input
  {id}
  type="checkbox"
  role="switch"
  bind:checked
  class="shrink-0 cursor-pointer disabled:cursor-not-allowed disabled:opacity-50"
  {...props}
/>

<style>
  /* Forced colors fall back to the native checkbox drawn by app.css */
  @media (forced-colors: none) {
    input {
      place-content: center start;
      width: 2.25rem;
      height: 1.25rem;
      padding-inline: 0.1875rem;
      border-radius: 999px;
    }

    input::before {
      width: 0.75rem;
      height: 0.75rem;
      border-radius: 50%;
      background: var(--color-muted-foreground);
      clip-path: none;
      opacity: 1;
      transition: transform 120ms;
    }

    input:checked::before {
      background: var(--color-primary-foreground);
      transform: translateX(1rem);
    }
  }
</style>
