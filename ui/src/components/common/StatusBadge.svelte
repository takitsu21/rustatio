<script>
  import { cn } from '$lib/core/utils.js';
  import StatusIcon from './StatusIcon.svelte';
  import { getStateMeta, getStatusTypeMeta, getTone } from '$lib/core/statusMeta.js';

  let { state = null, type = null, label = null, size = 'sm', class: className = '' } = $props();

  let meta = $derived(state != null ? getStateMeta(state) : getStatusTypeMeta(type));
  let tone = $derived(getTone(meta.tone));
  let iconSize = $derived(size === 'xs' ? 9 : 10);
  let text = $derived(label ?? meta.label);
</script>

<span
  class={cn(
    'inline-flex items-center gap-1.5 rounded-sm px-1.5 font-medium whitespace-nowrap',
    size === 'xs' ? 'h-[1.125rem] text-[0.6875rem]' : 'h-5 text-xs',
    tone.bg,
    tone.text,
    className
  )}
  title={text}
>
  <StatusIcon {meta} size={iconSize} />
  <span>{text}</span>
</span>
