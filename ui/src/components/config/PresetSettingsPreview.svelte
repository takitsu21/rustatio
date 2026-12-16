<script>
  import { ArrowDown, ArrowUp, Dices, TrendingUp } from '@lucide/svelte';

  let { settings } = $props();
</script>

<div class="flex flex-wrap gap-1.5 text-[0.6875rem]">
  <span class="chip upload">
    <ArrowUp size={12} aria-hidden="true" />
    {settings.uploadRate} KB/s<span class="sr-only"> upload rate</span>
  </span>
  <span class="chip download">
    <ArrowDown size={12} aria-hidden="true" />
    {settings.downloadRate} KB/s<span class="sr-only"> download rate</span>
  </span>
  {#if settings.randomizeRates}
    <span class="chip neutral">
      <Dices size={12} aria-hidden="true" />±{settings.randomRangePercent}%<span class="sr-only">
        rate randomization
      </span>
    </span>
  {/if}
  {#if settings.progressiveRatesEnabled}
    <span class="chip progressive">
      <TrendingUp size={12} aria-hidden="true" />Progressive
    </span>
  {/if}
  {#if settings.selectedClient}
    <span class="chip client"><span class="capitalize">{settings.selectedClient}</span></span>
  {/if}
  {#if settings.idleWhenNoLeechers}
    <span class="chip idle">Idle: no leechers</span>
  {/if}
  {#if settings.idleWhenNoSeeders}
    <span class="chip idle">Idle: no seeders</span>
  {/if}
</div>

<style>
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: 24px;
    padding: 2px 7px;
    border: 1px solid var(--color-border);
    border-radius: 4px;
    background: var(--color-muted);
    color: var(--color-muted-foreground);
    white-space: nowrap;
  }
  .upload {
    color: var(--color-stat-upload);
  }
  .download {
    color: var(--color-stat-download);
  }
  .progressive,
  .idle {
    color: var(--color-stat-ratio);
  }
  .client {
    color: var(--color-primary);
  }
</style>
