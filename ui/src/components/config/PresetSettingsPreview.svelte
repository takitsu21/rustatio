<script>
  let { settings, class: className = '' } = $props();
</script>

<div class="flex flex-wrap gap-2 text-xs {className}">
  <span class="px-2 py-1 bg-muted rounded">↑ {settings.uploadRate} KB/s</span>
  <span class="px-2 py-1 bg-muted rounded">↓ {settings.downloadRate} KB/s</span>
  {#if settings.randomizeRates}
    <span class="px-2 py-1 bg-muted rounded">±{settings.randomRangePercent}%</span>
  {/if}
  {#if settings.progressiveRatesEnabled}
    <span class="px-2 py-1 bg-stat-upload/20 text-stat-upload rounded">Progressive</span>
  {/if}
  {#if settings.selectedClient}
    <span class="px-2 py-1 bg-purple-500/20 text-purple-500 rounded capitalize">
      {settings.selectedClient}
    </span>
  {/if}
  <!-- Stop conditions -->
  {#if settings.stopAtRatioEnabled}
    <span class="px-2 py-1 bg-orange-500/20 text-orange-500 rounded">
      Stop @ {settings.stopAtRatio}x
    </span>
  {/if}
  {#if settings.stopAtUploadedEnabled}
    <span class="px-2 py-1 bg-orange-500/20 text-orange-500 rounded">
      Stop @ {settings.stopAtUploadedGB} GB ↑
    </span>
  {/if}
  {#if settings.stopAtDownloadedEnabled}
    <span class="px-2 py-1 bg-orange-500/20 text-orange-500 rounded">
      Stop @ {settings.stopAtDownloadedGB} GB ↓
    </span>
  {/if}
  {#if settings.stopAtSeedTimeEnabled}
    <span class="px-2 py-1 bg-orange-500/20 text-orange-500 rounded">
      Stop @ {settings.stopAtSeedTimeHours}h
    </span>
  {/if}
  {#if settings.idleWhenNoLeechers}
    <span class="px-2 py-1 bg-purple-500/20 text-purple-500 rounded">Idle: No Leechers</span>
  {/if}
  {#if settings.idleWhenNoSeeders}
    <span class="px-2 py-1 bg-orange-500/20 text-orange-500 rounded">Idle: No Seeders</span>
  {/if}
</div>
