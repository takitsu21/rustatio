<script>
  import { untrack } from 'svelte';
  import { useSvelteFlow, useSvelteFlowStore } from '@xyflow/svelte';

  // Keeps the diagram centered when its card is resized.
  let { options } = $props();

  const { fitView } = useSvelteFlow();
  const store = useSvelteFlowStore();

  $effect(() => {
    // fitView replaces the nodes it reads, so only the size may trigger it
    if (store.width && store.height) untrack(() => fitView(options));
  });
</script>
