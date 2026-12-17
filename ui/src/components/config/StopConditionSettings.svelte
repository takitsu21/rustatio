<script>
  import Checkbox from '$lib/components/ui/checkbox.svelte';
  import Input from '$lib/components/ui/input.svelte';
  import Label from '$lib/components/ui/label.svelte';
  import Select from '$lib/components/ui/select.svelte';
  import StopConditionRow from './StopConditionRow.svelte';
  import {
    Percent,
    Upload,
    Download,
    Clock,
    Users,
    Pause,
    Settings,
    Shuffle,
  } from '@lucide/svelte';

  let {
    stopAtRatioEnabled = $bindable(false),
    stopAtRatio = $bindable(2.0),
    randomizeRatio = $bindable(false),
    randomRatioRangePercent = $bindable(10),
    effectiveStopAtRatio = null,
    stopAtUploadedEnabled = $bindable(false),
    stopAtUploadedGB = $bindable(10),
    stopAtDownloadedEnabled = $bindable(false),
    stopAtDownloadedGB = $bindable(10),
    stopAtSeedTimeEnabled = $bindable(false),
    stopAtSeedTimeHours = $bindable(24),
    idleWhenNoLeechers = $bindable(false),
    idleWhenNoSeeders = $bindable(false),
    postStopAction = $bindable('idle'),
    completionPercent = 100,
    disabled = false,
    idleOnly = false,
    onchange,
  } = $props();

  let isLeecherMode = $derived(completionPercent < 100);
  let hasThresholdCondition = $derived(
    stopAtRatioEnabled || stopAtUploadedEnabled || stopAtDownloadedEnabled || stopAtSeedTimeEnabled
  );

  const POST_STOP_ACTIONS = [
    { value: 'idle', label: 'Continue (idle)' },
    { value: 'stop_seeding', label: 'Stop' },
    { value: 'delete_instance', label: 'Delete instance' },
  ];
</script>

<div class="overflow-hidden border border-border bg-background">
  {#if !idleOnly}
    <!-- Ratio -->
    <StopConditionRow
      id="stop-ratio"
      checked={stopAtRatioEnabled}
      {disabled}
      label="Target ratio"
      icon={Percent}
      iconClass="text-primary"
      onchange={checked => {
        stopAtRatioEnabled = checked;
        onchange?.({ stopAtRatioEnabled: checked });
      }}
    >
      <div class="flex items-center gap-1">
        <Input
          type="number"
          bind:value={stopAtRatio}
          {disabled}
          min="0.1"
          max="100"
          step="0.1"
          class="h-7 w-16 text-center tabular-nums"
          placeholder="2.0"
          oninput={() => onchange?.({ stopAtRatio })}
        />
      </div>
    </StopConditionRow>

    <!-- Randomize Ratio -->
    {#if stopAtRatioEnabled}
      <div class="border-b border-border bg-muted/30">
        <div class="flex items-center gap-2 py-1.5 pl-8 pr-2">
          <Checkbox
            id="randomize-ratio"
            checked={randomizeRatio}
            {disabled}
            onchange={checked => {
              randomizeRatio = checked;
              onchange?.({ randomizeRatio: checked });
            }}
          />
          <Shuffle size={12} class={randomizeRatio ? 'text-primary' : 'text-muted-foreground'} />
          <Label for="randomize-ratio" class="flex-1 cursor-pointer text-[0.6875rem] font-medium">
            Randomize ratio for realistic behavior
          </Label>
        </div>
        {#if randomizeRatio}
          <div class="flex items-center gap-3 px-2 pb-1.5 pl-8">
            <span
              class="whitespace-nowrap text-[0.625rem] uppercase tracking-wider text-muted-foreground"
            >
              Variance
            </span>
            <input
              type="range"
              bind:value={randomRatioRangePercent}
              {disabled}
              min="1"
              max="30"
              step="1"
              class="h-1.5 flex-1 cursor-pointer appearance-none accent-primary"
              style="background: linear-gradient(to right, var(--color-primary) {((randomRatioRangePercent -
                1) /
                29) *
                100}%, var(--color-border) {((randomRatioRangePercent - 1) / 29) * 100}%);"
              oninput={() => onchange?.({ randomRatioRangePercent })}
            />
            <span
              class="min-w-[4ch] text-right text-[0.6875rem] font-semibold tabular-nums text-foreground"
            >
              ±{randomRatioRangePercent}%
            </span>
          </div>
          <div class="px-2 pb-1.5 pl-8">
            <div class="text-[0.625rem] text-muted-foreground">
              Range
              <span class="font-medium tabular-nums text-stat-ratio">
                {(stopAtRatio * (1 - randomRatioRangePercent / 100)).toFixed(2)}
              </span>
              –
              <span class="font-medium tabular-nums text-stat-ratio">
                {(stopAtRatio * (1 + randomRatioRangePercent / 100)).toFixed(2)}
              </span>
              {#if effectiveStopAtRatio != null}
                · Effective: <span class="font-semibold tabular-nums text-stat-ratio">
                  {effectiveStopAtRatio.toFixed(4)}
                </span>
              {/if}
            </div>
          </div>
        {/if}
      </div>
    {/if}

    <!-- Uploaded -->
    <StopConditionRow
      id="stop-uploaded"
      checked={stopAtUploadedEnabled}
      {disabled}
      label="Max Upload"
      icon={Upload}
      iconClass="text-stat-upload"
      onchange={checked => {
        stopAtUploadedEnabled = checked;
        onchange?.({ stopAtUploadedEnabled: checked });
      }}
    >
      <div class="flex items-center gap-1">
        <Input
          type="number"
          bind:value={stopAtUploadedGB}
          {disabled}
          min="0.1"
          step="0.1"
          class="h-7 w-16 text-center tabular-nums"
          placeholder="10"
          oninput={() => onchange?.({ stopAtUploadedGB })}
        />
        <span class="w-6 text-[0.625rem] text-muted-foreground">GB</span>
      </div>
    </StopConditionRow>

    <!-- Downloaded -->
    <StopConditionRow
      id="stop-downloaded"
      checked={stopAtDownloadedEnabled}
      {disabled}
      label="Max Download"
      icon={Download}
      iconClass="text-stat-download"
      onchange={checked => {
        stopAtDownloadedEnabled = checked;
        onchange?.({ stopAtDownloadedEnabled: checked });
      }}
    >
      <div class="flex items-center gap-1">
        <Input
          type="number"
          bind:value={stopAtDownloadedGB}
          {disabled}
          min="0.1"
          step="0.1"
          class="h-7 w-16 text-center tabular-nums"
          placeholder="10"
          oninput={() => onchange?.({ stopAtDownloadedGB })}
        />
        <span class="w-6 text-[0.625rem] text-muted-foreground">GB</span>
      </div>
    </StopConditionRow>

    <!-- Seed Time -->
    <StopConditionRow
      id="stop-seedtime"
      checked={stopAtSeedTimeEnabled}
      {disabled}
      label="Seed Time"
      icon={Clock}
      iconClass="text-stat-ratio"
      onchange={checked => {
        stopAtSeedTimeEnabled = checked;
        onchange?.({ stopAtSeedTimeEnabled: checked });
      }}
    >
      <div class="flex items-center gap-1">
        <Input
          type="number"
          bind:value={stopAtSeedTimeHours}
          {disabled}
          min="0.1"
          step="0.1"
          class="h-7 w-16 text-center tabular-nums"
          placeholder="24"
          oninput={() => onchange?.({ stopAtSeedTimeHours })}
        />
        <span class="w-6 text-[0.625rem] text-muted-foreground">hrs</span>
      </div>
    </StopConditionRow>
  {/if}
  <!-- Idle when No Leechers -->
  <StopConditionRow
    id="idle-no-leechers"
    checked={idleWhenNoLeechers}
    {disabled}
    label="Idle when no leechers"
    icon={Pause}
    iconClass="text-violet-400"
    onchange={checked => {
      idleWhenNoLeechers = checked;
      onchange?.({ idleWhenNoLeechers: checked });
    }}
  >
    <span class="text-xs text-violet-400 font-medium">0 KB/s</span>
  </StopConditionRow>

  <!-- Idle when No Seeders -->
  <StopConditionRow
    id="idle-no-seeders"
    checked={idleWhenNoSeeders}
    {disabled}
    label="Idle when no seeders"
    icon={Users}
    iconClass="text-stat-ratio"
    bordered={false}
    onchange={checked => {
      idleWhenNoSeeders = checked;
      onchange?.({ idleWhenNoSeeders: checked });
    }}
  >
    {#if !isLeecherMode}
      <span class="text-xs text-stat-ratio font-medium" title="Only works when completion < 100%">
        0 KB/s
      </span>
    {:else}
      <span class="text-xs text-stat-ratio font-medium">0 KB/s</span>
    {/if}
  </StopConditionRow>

  <!-- Post-Stop Action -->
  {#if !idleOnly && hasThresholdCondition}
    <div class="flex items-center gap-2 border-t border-border bg-muted/30 px-2 py-1.5">
      <Settings size={13} class="text-muted-foreground" />
      <Label for="post-stop-action" class="flex-1 text-[0.6875rem] font-medium">
        When conditions are met
      </Label>
      <Select
        id="post-stop-action"
        class="w-40"
        label="When conditions are met"
        value={postStopAction}
        options={POST_STOP_ACTIONS}
        {disabled}
        onchange={action => {
          postStopAction = action;
          onchange?.({ postStopAction: action });
        }}
      />
    </div>
  {/if}
</div>
