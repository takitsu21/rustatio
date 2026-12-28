<script>
  import { onMount, tick } from 'svelte';
  import { RefreshCw, Minus, X } from '@lucide/svelte';
  import { Channel, invoke } from '@tauri-apps/api/core';
  import { check } from '@tauri-apps/plugin-updater';
  import { relaunch } from '@tauri-apps/plugin-process';
  import { open } from '@tauri-apps/plugin-shell';
  import Button from '$lib/components/ui/button.svelte';
  import { desktopUpdate, installUpdate, serverUpdate, updateAction } from '$lib/updater.js';
  import { getServerUpdate, installServerUpdate } from '$lib/api.js';
  import { formatBytes } from '$lib/core/format.js';

  let { server = false } = $props();
  const portable = $derived(!server && !!window.__RUSTATIO_PORTABLE__);
  const stages = {
    downloading: 'Downloading server update…',
    verifying: 'Verifying server update…',
    restarting: 'Saving state and restarting the server…',
  };
  let timer;
  let initialVersion;
  let deadline = 0;
  let disposed = false;

  let update = $state.raw(null);
  let visible = $state(false);
  let phase = $state('');
  let transfer = $state.raw();
  const percent = $derived(transfer?.percent);
  let error = $state('');
  let installed = $state(false);
  const action = $derived(
    updateAction({ server, installable: update?.installable, phase, installed })
  );
  let panel = $state();

  onMount(() => {
    if (server) {
      poll();
      return () => {
        disposed = true;
        clearTimeout(timer);
      };
    }
    desktopUpdate(null, check)
      .then(result => {
        if (disposed) return result?.close();
        update = result;
        visible = !!result;
      })
      .catch(reason => console.error('Update check failed:', reason));
    return () => {
      disposed = true;
      if (phase !== 'Checking') {
        update?.close().catch(reason => console.error('Failed to release update:', reason));
      }
    };
  });

  function schedule(delay) {
    clearTimeout(timer);
    if (!disposed) timer = setTimeout(poll, delay);
  }

  function failed(message) {
    error = message;
    phase = '';
    deadline = 0;
    schedule(60000);
  }

  async function poll() {
    const pending = deadline;
    const status = await getServerUpdate().catch(reason => {
      if (!deadline) console.error('Server update check failed:', reason);
      return null;
    });
    if (disposed || pending !== deadline) return;
    initialVersion ??= status?.current;
    if (status?.current && status.current !== initialVersion) {
      window.location.reload();
      return;
    }
    if (deadline && Date.now() >= deadline) {
      failed('Could not confirm the update. Check the server logs and reload this page.');
      return;
    }
    if (!status || status.phase === 'checking') {
      if (deadline) phase = 'Reconnecting to the server…';
      schedule(deadline || status ? 1000 : 60000);
      return;
    }
    if (deadline && !stages[status.phase]) {
      failed('Server update failed. Check the server logs and try again.');
      return;
    }
    const next = serverUpdate(status);
    if (next?.version !== update?.version) {
      visible = !!next;
      error = '';
    }
    update = next;
    if (update && stages[status.phase]) {
      deadline ||= Date.now() + 300000;
      phase = stages[status.phase];
    }
    schedule(deadline ? 1000 : 300000);
  }

  async function activate() {
    visible = true;
    if (action === 'install') install();
    await tick();
    panel?.focus();
  }

  function dismiss() {
    visible = false;
    document.getElementById('update-trigger')?.focus();
  }

  function report(status, progress) {
    phase = status;
    transfer = progress;
    if (status === 'Restarting') installed = true;
  }

  function install() {
    if (action !== 'install') return;
    error = '';
    panel?.focus();
    if (server) {
      clearTimeout(timer);
      deadline = Date.now() + 300000;
      phase = stages.downloading;
      installServerUpdate(update.version)
        .then(() => schedule(500))
        .catch(reason => {
          console.error('Server update request failed:', reason);
          failed('Could not start the update. Check your connection and try again.');
        });
      return;
    }
    refreshAndInstall().catch(reason => {
      console.error('Update failed:', reason);
      if (disposed && phase === 'Checking') {
        update?.close().catch(reason => console.error('Failed to release update:', reason));
        return;
      }
      visible = true;
      error = installed
        ? 'Update installed. Close and reopen Rustatio to finish.'
        : `Update failed${portable && typeof reason === 'string' ? `: ${reason}` : ''}. Try again or download the release manually.`;
      report('');
    });
  }

  async function refreshAndInstall() {
    report('Checking');
    const version = update.version;
    const next = await desktopUpdate(update, check);
    if (disposed) return next?.close();
    update = next;
    if (next?.version !== version) {
      phase = '';
      visible = !!next;
      return;
    }
    await installUpdate(next, relaunch, report, portable ? installPortable : undefined);
  }

  function installPortable(onEvent) {
    const channel = new Channel();
    channel.onmessage = onEvent;
    return invoke('install_portable_update', { rid: update.rid, onEvent: channel });
  }

  function download() {
    open(
      `https://github.com/takitsu21/rustatio/releases/tag/v${encodeURIComponent(update.version)}`
    ).catch(reason => {
      console.error('Failed to open release:', reason);
      error =
        'Could not open your browser. Visit Rustatio’s GitHub releases to download the update.';
    });
  }
</script>

{#if update}
  <Button
    id="update-trigger"
    size="sm"
    variant="outline"
    class="mr-1 border-stat-upload/40 bg-stat-upload/10 text-stat-upload hover:bg-stat-upload/20"
    aria-expanded={action === 'install' ? undefined : visible}
    aria-controls={visible ? 'desktop-update' : undefined}
    aria-label={action === 'progress'
      ? 'Updating Rustatio — show progress'
      : action === 'install'
        ? `Update Rustatio to ${update.version} and restart`
        : `Update Rustatio: show details for ${update.version}`}
    onclick={activate}
  >
    <RefreshCw size={13} aria-hidden="true" />
    <span class="hidden sm:inline">{phase ? 'Updating…' : `Update ${update.version}`}</span>
  </Button>

  {#if visible}
    <section
      bind:this={panel}
      id="desktop-update"
      tabindex="-1"
      aria-labelledby="update-heading"
      class="fixed bottom-10 right-3 z-50 flex w-[min(24rem,calc(100vw-1.5rem))] flex-col gap-3 animate-pop rounded-xl border border-border bg-popover p-4 shadow-lg"
    >
      <div class={['flex justify-between', phase && 'items-center']}>
        <div>
          <h2 id="update-heading" class="font-semibold text-foreground">
            {phase
              ? `Rustatio${server ? ' Server' : ''} ${update.version}`
              : installed
                ? 'Update installed'
                : server
                  ? 'Server update available'
                  : 'Update available'}
          </h2>
          {#if !phase && !installed}
            <p class="mt-1 text-sm text-muted-foreground" role="status">
              Rustatio{server ? ' Server' : ''}
              {update.version} is available.
            </p>
            <p class="text-xs text-muted-foreground">Current version: {update.currentVersion}</p>
          {/if}
        </div>
        {#if phase && !server}
          <Button size="icon" variant="ghost" onclick={dismiss} aria-label="Minimize update">
            <Minus size={18} aria-hidden="true" />
          </Button>
        {:else if !phase}
          <Button size="icon" variant="ghost" onclick={dismiss} aria-label="Dismiss update">
            <X size={18} aria-hidden="true" />
          </Button>
        {/if}
      </div>

      {#if error}
        <p role="alert" class="text-sm break-words text-destructive">{error}</p>
      {/if}
      {#if phase}
        <div class="flex flex-col gap-2 text-sm tabular-nums">
          <div class="flex items-baseline justify-between gap-2">
            <span role="status" aria-atomic="true">
              {phase}
              {#if percent !== undefined}
                <span class="sr-only">{Math.floor(percent / 10) * 10}% downloaded</span>
              {/if}
            </span>
            {#if percent !== undefined}
              <span aria-hidden="true" class="progress-color font-semibold">
                {percent}%
              </span>
            {/if}
          </div>
          {#if percent !== undefined}
            <div
              class="progress-color h-1.5 overflow-hidden rounded-full bg-border"
              role="progressbar"
              aria-label="Download progress"
              aria-valuenow={percent}
            >
              <div
                class="h-full rounded-full bg-current motion-safe:transition-[width] motion-safe:duration-150"
                style:width={`${percent}%`}
              ></div>
            </div>
          {/if}
          {#if transfer}
            <span class="text-xs text-muted-foreground">
              {formatBytes(transfer.received)}
              {transfer.total ? `of ${formatBytes(transfer.total)}` : 'downloaded'}
            </span>
          {/if}
        </div>
      {:else if !installed}
        {#if server}
          <p class="text-sm text-muted-foreground">
            {#if update.docker}
              Update your container to the latest version of Rustatio Server.
            {:else if update.installable}
              Your instances and settings will be saved. The server will restart automatically.
            {:else}
              Update your server binary manually to use the latest version.
            {/if}
          </p>
        {/if}
        {#if !server || update.installable}
          <div class="flex gap-2">
            <Button onclick={install} class="flex-1">
              {error ? 'Retry' : 'Update and restart'}
            </Button>
            <Button onclick={dismiss} variant="outline">Later</Button>
          </div>
        {/if}
        {#if !server && error}
          <Button variant="link" onclick={download}>Download manually</Button>
        {:else if !server && !portable}
          <p class="text-xs text-muted-foreground">Administrator permission may be needed.</p>
        {/if}
      {/if}
    </section>
  {/if}
{/if}

<style>
  .progress-color {
    color: var(--color-stat-upload);
  }
</style>
