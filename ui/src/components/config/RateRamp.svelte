<script>
  // Shows how a progressive rate behaves: a straight line to the target, then a plateau.
  let { name, start, target, hours, color } = $props();

  // Share of the width used by the ramp, the rest is the plateau.
  const RAMP = 70;
  const TOP = 4;
  const BOTTOM = 36;

  let from = $derived(Number(start) || 0);
  let to = $derived(Number(target) || 0);
  let duration = $derived(`${hours} ${hours === 1 ? 'hour' : 'hours'}`);

  function height(rate) {
    return BOTTOM - (rate / Math.max(from, to, 1)) * (BOTTOM - TOP);
  }

  let line = $derived(`0,${height(from)} ${RAMP},${height(to)} 100,${height(to)}`);
  let summary = $derived(
    from === to
      ? `${name} stays at ${to} KB/s.`
      : `${name} ${to > from ? 'rises' : 'drops'} from ${from} to ${to} KB/s over ${duration}, then stays there.`
  );
</script>

<div role="img" aria-label={summary} class="mt-2 text-xs tabular-nums">
  <div class="flex justify-between gap-2">
    <span class="text-muted-foreground">{from}</span>
    <span class="truncate font-medium {color}">{to} KB/s</span>
  </div>
  <svg viewBox="0 0 100 40" preserveAspectRatio="none" class="my-1 block h-10 w-full {color}">
    <polygon points="0,40 {line} 100,40" fill="currentColor" opacity="0.15" />
    <line
      x1={RAMP}
      x2={RAMP}
      y1={height(to)}
      y2="40"
      stroke="currentColor"
      stroke-dasharray="3 3"
      opacity="0.6"
      vector-effect="non-scaling-stroke"
    />
    <polyline
      points={line}
      fill="none"
      stroke="currentColor"
      stroke-width="2"
      stroke-linejoin="round"
      vector-effect="non-scaling-stroke"
    />
  </svg>
  <div class="relative h-4 text-muted-foreground">
    <span>Start</span>
    <span class="absolute -translate-x-1/2 whitespace-nowrap" style:left="{RAMP}%">{duration}</span>
  </div>
</div>
