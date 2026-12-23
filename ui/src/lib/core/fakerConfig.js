export async function registerTorrent(api, instance, file, clientVersions, isServerMode = false) {
  const { id } = instance;
  const torrent = file ? await api.loadInstanceTorrent(id, file) : instance.torrent;
  const config = buildFakerConfig({ ...instance, torrent }, clientVersions, {
    isServerMode,
    useCalculatedInitialDownloaded: true,
  });
  config.workflow = instance.workflow ?? null;
  if (!file) return api.restoreInstance(id, torrent, config);
  await api.updateInstanceConfig(id, config);
  return torrent;
}

function sameValue(a, b) {
  if (a === b || (a == null && b == null)) return true;
  if (a == null || b == null || typeof a !== 'object' || typeof b !== 'object') return false;
  return [...new Set([...Object.keys(a), ...Object.keys(b)])].every(key =>
    sameValue(a[key], b[key])
  );
}

/**
 * Whether an instance already has the settings of a server config. Comparing the
 * config it would send keeps the form as typed when our own edits come back.
 */
export function matchesConfig(instance, config) {
  const local = buildFakerConfig(instance, {}, { isServerMode: true });
  // Set by the running session or derived from the completion, not by the user
  const ignored = new Set(['initial_downloaded', 'effective_stop_at_ratio']);
  if (instance.isRunning) ignored.add('completion_percent');
  return [...new Set([...Object.keys(local), 'workflow'])].every(
    key => ignored.has(key) || sameValue(local[key], config[key])
  );
}

export function getCalculatedInitialDownloaded(instance) {
  const torrentSize = instance?.torrent?.total_size || 0;
  const completionPercent = parseFloat(instance?.completionPercent ?? 0);
  return Math.floor((completionPercent / 100) * torrentSize);
}

export function buildFakerConfig(instance, clientVersions = {}, opts = {}) {
  const completionPercent = parseFloat(instance.completionPercent ?? 0);
  const initialDownloaded = opts.useCalculatedInitialDownloaded
    ? getCalculatedInitialDownloaded(instance)
    : parseInt(instance.initialDownloaded ?? 0) * 1024 * 1024;

  return {
    upload_rate: parseFloat(instance.uploadRate ?? 50),
    download_rate: parseFloat(instance.downloadRate ?? 100),
    port: parseInt(instance.port ?? 6881),
    vpn_port_sync: opts.isServerMode ? (instance.vpnPortSync ?? false) : false,
    client_type: instance.selectedClient || 'qbittorrent',
    client_version:
      instance.selectedClientVersion ||
      clientVersions[instance.selectedClient || 'qbittorrent']?.[0] ||
      '',
    initial_uploaded: parseInt(instance.initialUploaded ?? 0) * 1024 * 1024,
    initial_downloaded: initialDownloaded,
    completion_percent: completionPercent,
    num_want: instance.numWant ?? 50,
    randomize_rates: instance.randomizeRates ?? true,
    random_range_percent: parseFloat(instance.randomRangePercent ?? 20),
    randomize_ratio: instance.randomizeRatio ?? false,
    random_ratio_range_percent: parseFloat(instance.randomRatioRangePercent ?? 10),
    stop_at_ratio: instance.stopAtRatioEnabled ? parseFloat(instance.stopAtRatio ?? 2.0) : null,
    effective_stop_at_ratio: instance.stopAtRatioEnabled
      ? (instance.effectiveStopAtRatio ?? null)
      : null,
    stop_at_uploaded: instance.stopAtUploadedEnabled
      ? Math.round(parseFloat(instance.stopAtUploadedGB ?? 10) * 1024 ** 3)
      : null,
    stop_at_downloaded: instance.stopAtDownloadedEnabled
      ? Math.round(parseFloat(instance.stopAtDownloadedGB ?? 10) * 1024 ** 3)
      : null,
    stop_at_seed_time: instance.stopAtSeedTimeEnabled
      ? Math.round(parseFloat(instance.stopAtSeedTimeHours ?? 24) * 3600)
      : null,
    idle_when_no_leechers: instance.idleWhenNoLeechers ?? false,
    idle_when_no_seeders: instance.idleWhenNoSeeders ?? false,
    post_stop_action: instance.postStopAction || 'idle',
    ...(instance.workflow && { workflow: instance.workflow }),
    progressive_rates: instance.progressiveRatesEnabled ?? false,
    target_upload_rate: instance.progressiveRatesEnabled
      ? parseFloat(instance.targetUploadRate ?? 100)
      : null,
    target_download_rate: instance.progressiveRatesEnabled
      ? parseFloat(instance.targetDownloadRate ?? 200)
      : null,
    progressive_duration: Math.round(parseFloat(instance.progressiveDurationHours ?? 1) * 3600),
    scrape_interval: parseInt(instance.scrapeInterval ?? 60),
    update_interval_seconds: parseInt(instance.updateIntervalSeconds ?? 5),
  };
}
