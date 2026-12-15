<script>
  import Card from '$lib/components/ui/card.svelte';
  import { Target } from '@lucide/svelte';
  import StopConditionSettings from './StopConditionSettings.svelte';

  let {
    stopAtRatioEnabled = $bindable(),
    stopAtRatio = $bindable(),
    randomizeRatio = $bindable(),
    randomRatioRangePercent = $bindable(),
    effectiveStopAtRatio = null,
    stopAtUploadedEnabled = $bindable(),
    stopAtUploadedGB = $bindable(),
    stopAtDownloadedEnabled = $bindable(),
    stopAtDownloadedGB = $bindable(),
    stopAtSeedTimeEnabled = $bindable(),
    stopAtSeedTimeHours = $bindable(),
    idleWhenNoLeechers = $bindable(),
    idleWhenNoSeeders = $bindable(),
    postStopAction = $bindable(),
    completionPercent = 100,
    isRunning,
    onUpdate,
  } = $props();

  function handleChange(updates) {
    if (!onUpdate) return;

    for (const [key, value] of Object.entries(updates)) {
      onUpdate({ [key]: value });
    }
  }

  // Count active conditions
  let activeCount = $derived(
    [
      stopAtRatioEnabled,
      stopAtUploadedEnabled,
      stopAtDownloadedEnabled,
      stopAtSeedTimeEnabled,
      idleWhenNoLeechers,
      idleWhenNoSeeders,
    ].filter(Boolean).length
  );
</script>

<Card>
  <div class="flex h-8 items-center gap-2 border-b border-border px-2.5">
    <Target size={13} class="text-muted-foreground" />
    <span
      class="flex-1 text-[0.625rem] font-semibold uppercase tracking-[0.16em] text-muted-foreground"
    >
      Stop conditions
    </span>
    {#if activeCount > 0}
      <span
        class="border border-primary/40 bg-primary/10 px-1.5 py-px text-[0.625rem] font-semibold text-primary"
      >
        {activeCount} active
      </span>
    {/if}
  </div>

  <div class="p-2.5">
    <StopConditionSettings
      bind:stopAtRatioEnabled
      bind:stopAtRatio
      bind:randomizeRatio
      bind:randomRatioRangePercent
      {effectiveStopAtRatio}
      bind:stopAtUploadedEnabled
      bind:stopAtUploadedGB
      bind:stopAtDownloadedEnabled
      bind:stopAtDownloadedGB
      bind:stopAtSeedTimeEnabled
      bind:stopAtSeedTimeHours
      bind:idleWhenNoLeechers
      bind:idleWhenNoSeeders
      bind:postStopAction
      {completionPercent}
      disabled={isRunning}
      onchange={handleChange}
    />
  </div>
</Card>
