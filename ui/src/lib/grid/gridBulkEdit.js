import { activeFlow, comparable, validate } from '../core/workflow.js';
import { disabledAutomation, normalizePresetSettings } from '../presets/customPreset.js';

export function isMixed(values, serialize = JSON.stringify) {
  if (values.length <= 1) return false;
  const first = serialize(values[0]);
  return values.slice(1).some(value => serialize(value) !== first);
}

function firstValue(values, fallback = null) {
  return values.length > 0 ? values[0] : fallback;
}

function getCommonSection(instances, projector, fallback = null) {
  const values = instances.map(projector);
  return {
    mixed: isMixed(values),
    value: firstValue(values, fallback),
  };
}

function cloneSection(section) {
  return { ...section, value: { ...section.value } };
}

export function undoSection(sections, original, key) {
  return { ...sections, [key]: cloneSection(original[key]) };
}

function cloneBulkEditState(state) {
  return {
    ...state,
    sections: Object.fromEntries(
      Object.entries(state.sections || {}).map(([key, section]) => [key, cloneSection(section)])
    ),
  };
}

function idleSection(instances, key) {
  const { mixed, value } = getCommonSection(instances, instance => instance[key] ?? false);
  return { apply: false, mixed, value: { [key]: mixed ? undefined : value } };
}

export function createBulkEditState(instances = []) {
  const client = getCommonSection(instances, inst => ({
    selectedClient: inst.selectedClient,
    selectedClientVersion: inst.selectedClientVersion,
    port: inst.port,
    vpnPortSync: inst.vpnPortSync ?? false,
  }));
  const rates = getCommonSection(instances, inst => ({
    uploadRate: inst.uploadRate,
    downloadRate: inst.downloadRate,
  }));
  const initial = getCommonSection(instances, inst => ({
    completionPercent: inst.completionPercent,
    initialUploaded: inst.initialUploaded,
  }));
  const timing = getCommonSection(instances, inst => ({
    updateIntervalSeconds: inst.updateIntervalSeconds,
    scrapeInterval: inst.scrapeInterval,
  }));
  const randomization = getCommonSection(instances, inst => ({
    randomizeRates: inst.randomizeRates,
    randomRangePercent: inst.randomRangePercent,
  }));
  const progressive = getCommonSection(instances, inst => ({
    progressiveRatesEnabled: inst.progressiveRatesEnabled,
    targetUploadRate: inst.targetUploadRate,
    targetDownloadRate: inst.targetDownloadRate,
    progressiveDurationHours: inst.progressiveDurationHours,
  }));
  const workflows = instances.map(activeFlow);
  const mixed = isMixed(workflows, comparable);

  const sections = {
    client: { apply: false, ...client },
    rates: { apply: false, ...rates },
    initial: { apply: false, ...initial },
    timing: { apply: false, ...timing },
    randomization: { apply: false, ...randomization },
    progressive: { apply: false, ...progressive },
    idleWhenNoLeechers: idleSection(instances, 'idleWhenNoLeechers'),
    idleWhenNoSeeders: idleSection(instances, 'idleWhenNoSeeders'),
    automation: {
      apply: false,
      mixed,
      // Undefined means no choice yet; null explicitly clears automation.
      value: { workflow: mixed ? undefined : firstValue(workflows) },
    },
  };

  return {
    selectedPresetId: '',
    selectedCount: instances.length,
    sections,
  };
}

const SECTION_KEYS = {
  client: ['selectedClient', 'selectedClientVersion', 'port', 'vpnPortSync'],
  rates: ['uploadRate', 'downloadRate'],
  initial: ['completionPercent'],
  timing: ['updateIntervalSeconds', 'scrapeInterval'],
  randomization: ['randomizeRates', 'randomRangePercent'],
  progressive: [
    'progressiveRatesEnabled',
    'targetUploadRate',
    'targetDownloadRate',
    'progressiveDurationHours',
  ],
  idleWhenNoLeechers: ['idleWhenNoLeechers'],
  idleWhenNoSeeders: ['idleWhenNoSeeders'],
};

const RATIO_KEYS = [
  'stopAtRatioEnabled',
  'stopAtRatio',
  'randomizeRatio',
  'randomRatioRangePercent',
];

const LEGACY_KEYS = [
  ...RATIO_KEYS,
  'stopAtUploadedEnabled',
  'stopAtUploadedGB',
  'stopAtDownloadedEnabled',
  'stopAtDownloadedGB',
  'stopAtSeedTimeEnabled',
  'stopAtSeedTimeHours',
  'postStopAction',
];

function pickDefined(settings, keys) {
  const picked = {};
  for (const key of keys) {
    if (settings[key] != null) {
      picked[key] = settings[key];
    }
  }
  return picked;
}

export function applyPresetToBulkState(state, preset, clientVersions = {}) {
  if (!preset?.settings) {
    return state;
  }

  const settings = normalizePresetSettings(preset.settings);
  const next = cloneBulkEditState(state);
  next.selectedPresetId = preset.id || '';

  for (const [sectionName, keys] of Object.entries(SECTION_KEYS)) {
    const picked = pickDefined(settings, keys);
    if (Object.keys(picked).length === 0) {
      continue;
    }
    const section = next.sections[sectionName];
    section.apply = true;
    section.value = {
      ...section.value,
      ...picked,
    };
  }

  if (next.sections.client.apply) {
    const client = next.sections.client.value;
    const versions = clientVersions[client.selectedClient];
    if (versions?.length && !versions.includes(client.selectedClientVersion)) {
      client.selectedClientVersion = versions[0];
    }
  }

  next.sections.automation = {
    apply: true,
    mixed: state.sections.automation.mixed,
    value: { ...pickDefined(settings, LEGACY_KEYS), workflow: settings.workflow ?? null },
  };

  return next;
}

export function sectionSummary(key, section, first, clients = []) {
  if (!section.apply && section.mixed) return 'Mixed';
  const value = section.apply ? section.value : first;
  switch (key) {
    case 'client': {
      const name = clients.find(client => client.id === value.selectedClient)?.name;
      const port = value.vpnPortSync ? 'VPN sync' : `Port ${value.port}`;
      return `${name ?? value.selectedClient} ${value.selectedClientVersion ?? ''} · ${port}`;
    }
    case 'rates':
      return `${value.uploadRate} up · ${value.downloadRate} down KB/s`;
    case 'initial':
      return `${value.completionPercent}% complete · ${value.initialUploaded} MB uploaded`;
    case 'timing':
      return `Refresh ${value.updateIntervalSeconds}s · Scrape ${value.scrapeInterval}s`;
    case 'randomization':
      return value.randomizeRates ? `±${value.randomRangePercent}%` : 'Off';
    case 'progressive':
      return value.progressiveRatesEnabled
        ? `${value.targetUploadRate} up · ${value.targetDownloadRate} down KB/s in ${value.progressiveDurationHours} h`
        : 'Off';
    case 'automation': {
      const flow = section.apply ? value.workflow : activeFlow(first);
      return flow === undefined ? 'Choose a workflow' : flow?.name || 'No automation';
    }
  }
}

export function automationError(section) {
  if (!section?.apply) return '';
  const { workflow } = section.value;
  if (workflow === undefined) return 'Choose a workflow or select No automation.';
  return workflow ? validate(workflow) : '';
}

function ratioChanged(instance, settings) {
  return RATIO_KEYS.some(key => key in settings && instance[key] !== settings[key]);
}

export function automationPreview(instances, settings) {
  const goal = getCommonSection(instances, instance => {
    if (!(settings.stopAtRatioEnabled ?? instance.stopAtRatioEnabled)) return null;
    const effective = ratioChanged(instance, settings) ? null : instance.effectiveStopAtRatio;
    return effective ?? settings.stopAtRatio ?? instance.stopAtRatio;
  });
  return {
    workflow: settings.workflow,
    mixedTarget: goal.mixed,
    stopAtRatioEnabled: !goal.mixed && goal.value != null,
    stopAtRatio: goal.mixed ? null : goal.value,
  };
}

export function mergeBulkSectionsIntoInstance(instance, sections) {
  const merged = { ...instance };

  if (sections.automation?.apply) {
    const { workflow } = sections.automation.value;
    if (workflow === undefined) throw new Error(automationError(sections.automation));
    Object.assign(merged, workflow ? sections.automation.value : disabledAutomation);
    if (ratioChanged(instance, merged)) merged.effectiveStopAtRatio = null;
  }

  for (const sectionName of Object.keys(SECTION_KEYS)) {
    if (sections[sectionName]?.apply) {
      Object.assign(merged, sections[sectionName].value);
    }
  }

  return merged;
}

export function buildBulkUpdateEntries(instances, sections, buildConfig) {
  const mergedInstances = instances.map(instance =>
    mergeBulkSectionsIntoInstance(instance, sections)
  );
  const entries = mergedInstances.map(instance => ({
    id: instance.id,
    config: buildConfig(instance),
  }));
  return { entries, mergedInstances };
}

export function mapServerInstance(serverInst) {
  const config = serverInst.config || serverInst;
  return {
    id: String(serverInst.id),
    torrent: serverInst.torrent || null,
    selectedClient: config.client_type,
    selectedClientVersion: config.client_version,
    uploadRate: config.upload_rate,
    downloadRate: config.download_rate,
    port: config.port,
    vpnPortSync: config.vpn_port_sync || false,
    completionPercent: config.completion_percent,
    initialUploaded: Math.round((config.initial_uploaded || 0) / (1024 * 1024)),
    initialDownloaded: Math.round((config.initial_downloaded || 0) / (1024 * 1024)),
    effectiveStopAtRatio: config.effective_stop_at_ratio ?? null,
    randomizeRates: config.randomize_rates,
    randomRangePercent: config.random_range_percent,
    updateIntervalSeconds: config.update_interval_seconds ?? 5,
    scrapeInterval: config.scrape_interval ?? 60,
    stopAtRatioEnabled: config.stop_at_ratio != null,
    stopAtRatio: config.stop_at_ratio || 2.0,
    randomizeRatio: config.randomize_ratio || false,
    randomRatioRangePercent: config.random_ratio_range_percent ?? 10,
    stopAtUploadedEnabled: config.stop_at_uploaded != null,
    stopAtUploadedGB: (config.stop_at_uploaded || 0) / (1024 * 1024 * 1024),
    stopAtDownloadedEnabled: config.stop_at_downloaded != null,
    stopAtDownloadedGB: (config.stop_at_downloaded || 0) / (1024 * 1024 * 1024),
    stopAtSeedTimeEnabled: config.stop_at_seed_time != null,
    stopAtSeedTimeHours: (config.stop_at_seed_time || 0) / 3600,
    idleWhenNoLeechers: config.idle_when_no_leechers || false,
    idleWhenNoSeeders: config.idle_when_no_seeders || false,
    postStopAction: config.post_stop_action || 'idle',
    workflow: config.workflow ?? null,
    progressiveRatesEnabled: config.progressive_rates || false,
    targetUploadRate: config.target_upload_rate || 100,
    targetDownloadRate: config.target_download_rate || 200,
    progressiveDurationHours: (config.progressive_duration || 3600) / 3600,
  };
}
