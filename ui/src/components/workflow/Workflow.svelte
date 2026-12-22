<script>
  import { onMount } from 'svelte';
  import { SvelteFlowProvider } from '@xyflow/svelte';
  import '@xyflow/svelte/dist/style.css';
  import Editor from './Editor.svelte';
  let { instance, count, save, close } = $props();
  let dialog;
  let busy = $state(false);
  onMount(() => {
    const previous = document.activeElement;
    dialog.showModal();
    return () => {
      dialog.close();
      previous?.focus();
    };
  });
</script>

<dialog
  bind:this={dialog}
  aria-label="Workflow editor"
  oncancel={event => {
    event.preventDefault();
    if (!busy) close();
  }}
>
  <SvelteFlowProvider>
    <Editor {instance} {count} {save} {close} bind:busy />
  </SvelteFlowProvider>
</dialog>

<style>
  dialog {
    margin: auto;
    width: 100vw;
    height: 100dvh;
    max-width: none;
    max-height: none;
    background: var(--color-background);
    color: var(--color-foreground);
    padding: 0;
  }
</style>
