<script>
  import { cn } from '$lib/core/utils.js';
  import { Pause, Square, Moon, LoaderCircle, AlertTriangle, Rocket, Check } from '@lucide/svelte';
  import { getTone } from '$lib/core/statusMeta.js';

  // `meta` comes from getStateMeta or getStatusTypeMeta
  // `solid` fills the icon, which reads better at small sizes without a badge around it
  let { meta, size = 10, solid = false } = $props();

  const ICONS = {
    pause: Pause,
    square: Square,
    moon: Moon,
    loader: LoaderCircle,
    alert: AlertTriangle,
    rocket: Rocket,
    check: Check,
  };

  let tone = $derived(getTone(meta.tone));
  let Icon = $derived(ICONS[meta.icon]);
</script>

{#if Icon}
  <Icon
    {size}
    fill={solid && !meta.spin ? 'currentColor' : 'none'}
    class={cn('flex-shrink-0', tone.text, meta.spin && 'animate-spin')}
  />
{:else}
  <span class={cn('h-1.5 w-1.5 flex-shrink-0 rounded-full', tone.dot)}></span>
{/if}
