<script>
  import { onMount, onDestroy, untrack } from 'svelte';
  import * as echarts from 'echarts';
  import Card from '$lib/components/ui/card.svelte';
  import { getZoom } from '$lib/core/zoomStore.svelte.js';
  import { getEffectiveTheme, THEMES } from '$lib/themes/themeStore.svelte.js';
  import { Activity, Users, Upload, Download, Percent, Clock, RotateCcw } from '@lucide/svelte';

  let { stats, formatDuration, visible = true } = $props();

  let chartContainer = $state();
  let chart = $state();
  let currentZoom = $state({ start: 0, end: 100 });
  let userHasZoomed = $state(false);
  let chartLastDataLength = $state(0);

  // Fallback timestamps for when backend doesn't provide them
  // We track values to detect when data shifts
  let fallbackTimestamps = $state([]);
  let lastFirstValue = $state(null);
  let lastLastValue = $state(null);

  // Calculate statistics for a data array
  function calcStats(data) {
    if (!data || data.length === 0) return { min: 0, max: 0, avg: 0 };
    const min = Math.min(...data);
    const max = Math.max(...data);
    const avg = data.reduce((a, b) => a + b, 0) / data.length;
    return { min, max, avg };
  }

  // Get theme-aware colors
  function getThemeColors() {
    // `system` is already resolved to a concrete theme in the store
    const isDark = THEMES[getEffectiveTheme()]?.isDark === true;

    const css = getComputedStyle(document.documentElement);
    const color = name => css.getPropertyValue(`--color-${name}`).trim();

    return {
      isDark,
      font: css.fontFamily,
      upload: color('stat-upload'),
      download: color('stat-download'),
      ratio: color('stat-ratio'),
      primary: color('primary'),
      text: color('muted-foreground'),
      textStrong: color('popover-foreground'),
      grid: isDark ? 'rgba(255, 255, 255, 0.06)' : 'rgba(0, 0, 0, 0.06)',
      axisLine: color('border'),
      tooltipBg: color('popover'),
      tooltipBorder: color('border'),
    };
  }

  const fade = (color, alpha) => echarts.color.modifyAlpha(color, alpha);

  // Build tooltip configuration
  function buildTooltipConfig(theme) {
    return {
      trigger: 'axis',
      backgroundColor: theme.tooltipBg,
      borderColor: theme.tooltipBorder,
      borderWidth: 1,
      borderRadius: 8,
      padding: [12, 16],
      textStyle: {
        color: theme.textStrong,
        fontSize: 12,
      },
      axisPointer: {
        type: 'line',
        lineStyle: {
          color: theme.primary,
          width: 1,
          type: 'dashed',
        },
        crossStyle: {
          color: theme.primary,
        },
      },
      formatter: function (params) {
        const timeLabel = params[0].axisValue;
        let result = `<div style="font-size: 11px; color: ${theme.text}; margin-bottom: 8px; font-weight: 500;">${timeLabel}</div>`;
        result += '<div style="display: flex; flex-direction: column; gap: 6px;">';
        params.forEach(param => {
          const value = param.value.toFixed(2);
          const unit = param.seriesName === 'Ratio' ? '' : ' KB/s';
          const color = param.color;
          result += `<div style="display: flex; align-items: center; justify-content: space-between; gap: 16px;">
            <div style="display: flex; align-items: center; gap: 8px;">
              <span style="width: 8px; height: 8px; border-radius: 2px; background: ${color};"></span>
              <span style="font-size: 12px; color: ${theme.text};">${param.seriesName}</span>
            </div>
            <span style="font-size: 12px; font-weight: 600; font-variant-numeric: tabular-nums;">${value}${unit}</span>
          </div>`;
        });
        result += '</div>';
        return result;
      },
    };
  }

  // Build X axis configuration
  function buildXAxisConfig(timeLabels, theme) {
    return [
      {
        type: 'category',
        data: timeLabels,
        boundaryGap: false,
        axisLine: {
          show: true,
          lineStyle: { color: theme.axisLine },
        },
        axisTick: { show: false },
        axisLabel: {
          color: theme.text,
          fontSize: 10,
          margin: 8,
          interval: Math.max(0, Math.floor(timeLabels.length / 6) - 1),
        },
        splitLine: {
          show: true,
          lineStyle: { color: theme.grid, type: 'dashed' },
        },
      },
    ];
  }

  // Build Y axes configuration
  function buildYAxesConfig(theme) {
    return [
      {
        type: 'value',
        position: 'left',
        axisLine: { show: false },
        axisTick: { show: false },
        axisLabel: {
          color: theme.text,
          fontSize: 10,
          margin: 8,
          formatter: value => (value >= 1000 ? (value / 1000).toFixed(1) + 'k' : value.toFixed(0)),
        },
        splitLine: {
          lineStyle: { color: theme.grid, type: 'dashed' },
        },
        splitNumber: 4,
      },
      {
        type: 'value',
        position: 'right',
        axisLine: { show: false },
        axisTick: { show: false },
        axisLabel: {
          color: theme.text,
          fontSize: 10,
          margin: 8,
          formatter: value => value.toFixed(1),
        },
        splitLine: { show: false },
        splitNumber: 4,
      },
    ];
  }

  // Build series configuration
  function buildSeriesConfig(uploadData, downloadData, ratioData, theme) {
    return [
      {
        name: 'Upload',
        type: 'line',
        smooth: 0.3,
        symbol: 'none',
        showSymbol: false,
        lineStyle: { color: theme.upload, width: 2 },
        areaStyle: {
          color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
            { offset: 0, color: fade(theme.upload, 0.15) },
            { offset: 1, color: fade(theme.upload, 0) },
          ]),
        },
        emphasis: { focus: 'series', lineStyle: { width: 2.5 } },
        data: uploadData,
        yAxisIndex: 0,
      },
      {
        name: 'Download',
        type: 'line',
        smooth: 0.3,
        symbol: 'none',
        showSymbol: false,
        lineStyle: { color: theme.download, width: 2 },
        areaStyle: {
          color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
            { offset: 0, color: fade(theme.download, 0.15) },
            { offset: 1, color: fade(theme.download, 0) },
          ]),
        },
        emphasis: { focus: 'series', lineStyle: { width: 2.5 } },
        data: downloadData,
        yAxisIndex: 0,
      },
      {
        name: 'Ratio',
        type: 'line',
        smooth: 0.3,
        symbol: 'none',
        showSymbol: false,
        lineStyle: { color: theme.ratio, width: 1.5, type: [4, 4] },
        emphasis: { focus: 'series', lineStyle: { width: 2 } },
        data: ratioData,
        yAxisIndex: 1,
      },
    ];
  }

  // Build dataZoom configuration
  function buildDataZoomConfig(theme) {
    return [
      {
        type: 'inside',
        start: currentZoom.start,
        end: currentZoom.end,
        filterMode: 'none',
        zoomLock: false,
        moveOnMouseMove: true,
        moveOnMouseWheel: true,
        preventDefaultMouseMove: true,
      },
      {
        type: 'slider',
        show: true,
        start: currentZoom.start,
        end: currentZoom.end,
        height: 20,
        bottom: 8,
        borderColor: 'transparent',
        backgroundColor: theme.isDark ? 'rgba(255, 255, 255, 0.03)' : 'rgba(0, 0, 0, 0.03)',
        fillerColor: fade(theme.primary, 0.2),
        handleIcon:
          'path://M-9.35,34.56V42m0-40V9.5m-2,0h4a2,2,0,0,1,2,2v21a2,2,0,0,1-2,2h-4a2,2,0,0,1-2-2v-21A2,2,0,0,1-11.35,9.5Z',
        handleSize: '80%',
        handleStyle: { color: theme.primary, borderColor: theme.primary },
        moveHandleStyle: { color: theme.primary },
        textStyle: { color: theme.text, fontSize: 10 },
        brushSelect: false,
        emphasis: {
          handleStyle: { color: theme.primary, borderColor: theme.primary },
        },
        dataBackground: {
          lineStyle: { color: theme.isDark ? 'rgba(255, 255, 255, 0.1)' : 'rgba(0, 0, 0, 0.1)' },
          areaStyle: { color: theme.isDark ? 'rgba(255, 255, 255, 0.05)' : 'rgba(0, 0, 0, 0.05)' },
        },
        selectedDataBackground: {
          lineStyle: { color: theme.primary },
          areaStyle: {
            color: fade(theme.primary, 0.2),
          },
        },
      },
    ];
  }

  // Format timestamp to time label
  function formatTimeLabel(ts) {
    return new Date(ts).toLocaleTimeString('en-US', {
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hour12: false,
    });
  }

  // Derived statistics
  const uploadStats = $derived(calcStats(stats?.upload_rate_history));
  const downloadStats = $derived(calcStats(stats?.download_rate_history));

  // Update fallback timestamps when data changes
  // Track both first and last values to detect rolling window shifts
  $effect(() => {
    if (!stats?.upload_rate_history) return;

    const currentLength = stats.upload_rate_history.length;
    const hasBackendTimestamps =
      stats.history_timestamps &&
      stats.history_timestamps.length === currentLength &&
      currentLength > 0;

    // If backend provides timestamps, we don't need fallback
    if (hasBackendTimestamps) {
      fallbackTimestamps = [];
      lastFirstValue = null;
      lastLastValue = null;
      return;
    }

    const now = Date.now();
    const updateInterval = 5000; // ~5 seconds between updates
    const currentFirstValue = currentLength > 0 ? stats.upload_rate_history[0] : null;
    const currentLastValue =
      currentLength > 0 ? stats.upload_rate_history[currentLength - 1] : null;

    if (currentLength === 0) {
      // No data
      fallbackTimestamps = [];
      lastFirstValue = null;
      lastLastValue = null;
    } else if (fallbackTimestamps.length === 0) {
      // First time seeing data - initialize with evenly spaced timestamps
      fallbackTimestamps = Array.from({ length: currentLength }, (_, i) => {
        return now - (currentLength - 1 - i) * updateInterval;
      });
      lastFirstValue = currentFirstValue;
      lastLastValue = currentLastValue;
    } else if (currentLength > fallbackTimestamps.length) {
      // Data grew - add new timestamp(s) at the end
      const newPoints = currentLength - fallbackTimestamps.length;
      const newTimestamps = Array.from({ length: newPoints }, (_, i) => {
        return now - (newPoints - 1 - i) * updateInterval;
      });
      fallbackTimestamps = [...fallbackTimestamps, ...newTimestamps];
      lastFirstValue = currentFirstValue;
      lastLastValue = currentLastValue;
    } else if (currentLength < fallbackTimestamps.length) {
      // Data shrunk (reset) - reinitialize
      fallbackTimestamps = Array.from({ length: currentLength }, (_, i) => {
        return now - (currentLength - 1 - i) * updateInterval;
      });
      lastFirstValue = currentFirstValue;
      lastLastValue = currentLastValue;
    } else {
      // Same length - check if rolling window shifted
      // Detect by checking if first value changed OR last value changed
      const firstChanged = lastFirstValue !== null && currentFirstValue !== lastFirstValue;
      const lastChanged = lastLastValue !== null && currentLastValue !== lastLastValue;

      if (firstChanged || lastChanged) {
        // Shift timestamps: remove oldest, add new one at end
        fallbackTimestamps = [...fallbackTimestamps.slice(1), now];
        lastFirstValue = currentFirstValue;
        lastLastValue = currentLastValue;
      }
    }
  });

  function createChart() {
    if (!chartContainer) return;

    chart = echarts.init(chartContainer, null, {
      devicePixelRatio: Math.min(window.devicePixelRatio || 1, 2),
    });

    chart.on('dataZoom', params => {
      const option = chart.getOption();
      if (option.dataZoom && option.dataZoom[0]) {
        currentZoom = {
          start: option.dataZoom[0].start,
          end: option.dataZoom[0].end,
        };
        if (params.batch && params.batch.length > 0) {
          userHasZoomed = true;
        }
      }
    });
  }

  onMount(() => {
    const timer = setTimeout(() => {
      createChart();
      window.addEventListener('resize', handleResize);
    }, 100);
    return () => clearTimeout(timer);
  });

  // The card stretches to fill its column, so its size changes without a window resize
  $effect(() => {
    if (!chart) return;
    const observer = new ResizeObserver(handleResize);
    observer.observe(chartContainer);
    return () => observer.disconnect();
  });

  // The chart container is sized in rem, so the canvas re-renders when zoom changes
  $effect(() => {
    getZoom(); // tracked

    if (visible) untrack(handleResize);
  });

  onDestroy(() => {
    if (chart) {
      chart.dispose();
    }
    window.removeEventListener('resize', handleResize);
  });

  function handleResize() {
    if (visible && chart) {
      chart.resize();
    }
  }

  function resetZoom() {
    userHasZoomed = false;
    currentZoom = { start: 0, end: 100 };
    if (chart) {
      updateChart();
    }
  }

  $effect(() => {
    // Scheduler summaries can still change stats while live polling is stopped.
    if (visible && chart && stats) {
      updateChart();
    }
  });

  function updateChart() {
    if (!chart || !stats || !stats.upload_rate_history || stats.upload_rate_history.length === 0) {
      return;
    }

    const dataLength = stats.upload_rate_history.length;

    // Reset zoom on first data
    if (!userHasZoomed && chartLastDataLength === 0 && dataLength > 0) {
      currentZoom = { start: 0, end: 100 };
    }
    chartLastDataLength = dataLength;

    // Get timestamps (backend or fallback)
    const backendTimestamps = stats.history_timestamps || [];
    const hasValidTimestamps =
      backendTimestamps.length === dataLength && backendTimestamps.length > 0;
    const timestamps = hasValidTimestamps ? backendTimestamps : fallbackTimestamps;

    // Safety check - wait for timestamps to be ready
    if (timestamps.length < dataLength) {
      return;
    }

    // Prepare data
    const timeLabels = timestamps.map(formatTimeLabel);
    const uploadData = stats.upload_rate_history;
    const downloadData = stats.download_rate_history;
    const ratioData = stats.ratio_history || [];

    // Build chart configuration using helpers
    const theme = getThemeColors();

    const option = {
      backgroundColor: 'transparent',
      textStyle: { fontFamily: theme.font },
      animation: false,
      tooltip: buildTooltipConfig(theme),
      legend: { show: false },
      grid: {
        left: 12,
        right: 12,
        bottom: 48,
        top: 12,
        containLabel: true,
      },
      xAxis: buildXAxisConfig(timeLabels, theme),
      yAxis: buildYAxesConfig(theme),
      series: buildSeriesConfig(uploadData, downloadData, ratioData, theme),
      dataZoom: buildDataZoomConfig(theme),
    };

    chart.setOption(option, false, false);
  }
</script>

<!-- Next to the other cards (xl), the chart fills the column and the peers are left to the Total card -->
<Card class="flex flex-col xl:flex-1">
  <div class="flex h-8 items-center gap-2 border-b border-border px-2.5">
    <Activity size={13} class="text-muted-foreground" />
    <span class="flex-1 text-xs font-semibold text-foreground"> Performance </span>
    {#if userHasZoomed}
      <button
        onclick={resetZoom}
        class="flex cursor-pointer items-center gap-1 border border-border px-1.5 py-0.5 text-[0.6875rem] text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        title="Reset zoom to show all data"
      >
        <RotateCcw size={11} />
        Reset
      </button>
    {/if}
  </div>

  <div class="flex flex-1 flex-col gap-2.5 p-2.5">
    <!-- Live Stats Bar -->
    {#if stats}
      <div class="grid grid-cols-2 border border-border bg-background sm:grid-cols-4">
        <div class="border-b border-r border-border p-2 sm:border-b-0">
          <div class="mb-0.5 flex items-center gap-1.5 text-[0.6875rem] text-muted-foreground">
            <Upload size={10} class="text-stat-upload" />
            Upload
          </div>
          <div class="text-sm font-semibold tabular-nums text-stat-upload">
            {stats.current_upload_rate.toFixed(1)}
            <span class="text-[0.6875rem] font-normal text-muted-foreground">KB/s</span>
          </div>
        </div>
        <div class="border-b border-border p-2 sm:border-b-0 sm:border-r">
          <div class="mb-0.5 flex items-center gap-1.5 text-[0.6875rem] text-muted-foreground">
            <Download size={10} class="text-stat-download" />
            Download
          </div>
          <div class="text-sm font-semibold tabular-nums text-stat-download">
            {stats.current_download_rate.toFixed(1)}
            <span class="text-[0.6875rem] font-normal text-muted-foreground">KB/s</span>
          </div>
        </div>
        <div class="border-r border-border p-2">
          <div class="mb-0.5 flex items-center gap-1.5 text-[0.6875rem] text-muted-foreground">
            <Percent size={10} class="text-stat-ratio" />
            Ratio
          </div>
          <div class="text-sm font-semibold tabular-nums text-stat-ratio">
            {stats.ratio.toFixed(2)}
          </div>
        </div>
        <div class="p-2">
          <div class="mb-0.5 flex items-center gap-1.5 text-[0.6875rem] text-muted-foreground">
            <Clock size={10} />
            Elapsed
          </div>
          <div class="text-sm font-semibold tabular-nums text-foreground">
            {formatDuration(stats.elapsed_time?.secs || 0)}
          </div>
        </div>
      </div>
    {/if}

    <div class="grid flex-1 grid-cols-1 gap-2.5 lg:grid-cols-4 xl:grid-cols-1">
      <!-- Performance Chart -->
      <div
        class="flex h-[13.75rem] flex-col border border-border bg-background p-2 lg:col-span-3 xl:col-span-1 xl:h-auto xl:min-h-48"
      >
        <!-- Custom Legend -->
        {#if stats && stats.upload_rate_history && stats.upload_rate_history.length > 0}
          <div class="mb-1.5 flex items-center gap-4 px-1">
            <div class="flex items-center gap-1.5">
              <span class="h-0.5 w-3 bg-stat-upload"></span>
              <span class="text-[0.6875rem] text-muted-foreground">Upload</span>
              <span class="tabular-nums text-[0.6875rem] font-medium text-stat-upload">
                avg {uploadStats.avg.toFixed(1)} KB/s
              </span>
            </div>
            <div class="flex items-center gap-1.5">
              <span class="h-0.5 w-3 bg-stat-download"></span>
              <span class="text-[0.6875rem] text-muted-foreground">Download</span>
              <span class="tabular-nums text-[0.6875rem] font-medium text-stat-download">
                avg {downloadStats.avg.toFixed(1)} KB/s
              </span>
            </div>
            <div class="flex items-center gap-1.5">
              <span class="h-0.5 w-3 bg-stat-ratio"></span>
              <span class="text-[0.6875rem] text-muted-foreground">Ratio</span>
            </div>
          </div>
        {:else}
          <!-- Placeholder to maintain consistent height when no data -->
          <div class="mb-1.5 h-[1.25rem]"></div>
        {/if}

        <div class="relative min-h-0 flex-1">
          <!-- Absolute, so the canvas size never holds the card open -->
          <div bind:this={chartContainer} class="absolute inset-0"></div>
          {#if !stats || !stats.upload_rate_history || stats.upload_rate_history.length === 0}
            <div class="absolute inset-0 flex items-center justify-center">
              <div class="text-center">
                <Activity size={24} class="mx-auto mb-1.5 text-muted-foreground opacity-50" />
                <p class="text-xs text-muted-foreground">The graph appears once the torrent runs</p>
              </div>
            </div>
          {/if}
        </div>
      </div>

      <!-- Peer Distribution -->
      <div class="lg:col-span-1 xl:hidden">
        {#if stats}
          {const total = $derived(stats.seeders + stats.leechers)}
          {const seederPercent = $derived(total > 0 ? (stats.seeders / total) * 100 : 50)}
          {const leecherPercent = $derived(total > 0 ? (stats.leechers / total) * 100 : 50)}

          <div class="flex h-[13.75rem] flex-col border border-border bg-background p-2">
            <div class="mb-2 flex items-center gap-1.5 text-[0.6875rem] text-muted-foreground">
              <Users size={10} />
              Peers
            </div>

            <!-- Total count -->
            <div class="mb-2 text-center">
              <div class="text-2xl font-bold tabular-nums text-foreground">{total}</div>
              <div class="text-[0.6875rem] text-muted-foreground">connected</div>
            </div>

            <!-- Peer bars -->
            <div class="flex flex-1 flex-col justify-center gap-2.5">
              <!-- Seeders -->
              <div>
                <div class="mb-1 flex items-center justify-between">
                  <span class="text-xs text-muted-foreground">Seeders</span>
                  <span class="tabular-nums text-xs font-semibold text-stat-upload">
                    {stats.seeders}
                  </span>
                </div>
                <div class="h-1 w-full bg-muted">
                  <div
                    class="h-full bg-stat-upload transition-[width] duration-300"
                    style="width: {seederPercent}%"
                  ></div>
                </div>
              </div>

              <!-- Leechers -->
              <div>
                <div class="mb-1 flex items-center justify-between">
                  <span class="text-xs text-muted-foreground">Leechers</span>
                  <span class="tabular-nums text-xs font-semibold text-stat-leecher">
                    {stats.leechers}
                  </span>
                </div>
                <div class="h-1 w-full bg-muted">
                  <div
                    class="h-full bg-stat-leecher transition-[width] duration-300"
                    style="width: {leecherPercent}%"
                  ></div>
                </div>
              </div>
            </div>

            <!-- Ratio indicator -->
            <div class="mt-1.5 border-t border-border pt-1.5 text-center">
              <span class="text-[0.6875rem] text-muted-foreground">S/L ratio: </span>
              <span
                class="tabular-nums text-[0.6875rem] font-semibold {stats.leechers > 0
                  ? 'text-foreground'
                  : 'text-muted-foreground'}"
              >
                {stats.leechers > 0 ? (stats.seeders / stats.leechers).toFixed(1) : '∞'}
              </span>
            </div>
          </div>
        {:else}
          <div
            class="flex h-[13.75rem] items-center justify-center border border-border bg-background p-2"
          >
            <div class="text-center">
              <Users size={20} class="mx-auto mb-1.5 text-muted-foreground opacity-50" />
              <p class="text-xs text-muted-foreground">No peer data</p>
            </div>
          </div>
        {/if}
      </div>
    </div>
  </div>
</Card>
