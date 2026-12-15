import { normalizePresetSettings } from '../presets/customPreset.js';

export function isMixed(values) {
  if (values.length <= 1) return false;
  const first = JSON.stringify(values[0]);
  return values.slice(1).some(value => JSON.stringify(value) !== first);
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

function cloneBulkEditState(state) {
  return {
    ...state,
    sections: Object.fromEntries(
      Object.entries(state.sections || {}).map(([key, section]) => [
        key,
        {
          ...section,
          value: { ...(section?.value || {}) },
        },
      ])
    ),
  };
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
  const stopConditions = getCommonSection(instances, inst => ({
    stopAtRatioEnabled: inst.stopAtRatioEnabled,
    stopAtRatio: inst.stopAtRatio,
    randomizeRatio: inst.randomizeRatio,
    randomRatioRangePercent: inst.randomRatioRangePercent,
    effectiveStopAtRatio: inst.effectiveStopAtRatio ?? null,
    stopAtUploadedEnabled: inst.stopAtUploadedEnabled,
    stopAtUploadedGB: inst.stopAtUploadedGB,
    stopAtDownloadedEnabled: inst.stopAtDownloadedEnabled,
    stopAtDownloadedGB: inst.stopAtDownloadedGB,
    stopAtSeedTimeEnabled: inst.stopAtSeedTimeEnabled,
    stopAtSeedTimeHours: inst.stopAtSeedTimeHours,
    idleWhenNoLeechers: inst.idleWhenNoLeechers,
    idleWhenNoSeeders: inst.idleWhenNoSeeders,
    postStopAction: inst.postStopAction,
  }));

  const sections = {
    client: { apply: false, ...client },
    rates: { apply: false, ...rates },
    initial: { apply: false, ...initial },
    timing: { apply: false, ...timing },
    randomization: { apply: false, ...randomization },
    progressive: { apply: false, ...progressive },
    stopConditions: { apply: false, ...stopConditions },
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
  stopConditions: [
    'stopAtRatioEnabled',
    'stopAtRatio',
    'randomizeRatio',
    'randomRatioRangePercent',
    'stopAtUploadedEnabled',
    'stopAtUploadedGB',
    'stopAtDownloadedEnabled',
    'stopAtDownloadedGB',
    'stopAtSeedTimeEnabled',
    'stopAtSeedTimeHours',
    'idleWhenNoLeechers',
    'idleWhenNoSeeders',
    'postStopAction',
  ],
};

const RATIO_KEYS = [
  'stopAtRatioEnabled',
  'stopAtRatio',
  'randomizeRatio',
  'randomRatioRangePercent',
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

export function applyPresetToBulkState(state, preset) {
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
    if (sectionName === 'stopConditions' && RATIO_KEYS.some(key => picked[key] !== undefined)) {
      picked.effectiveStopAtRatio = null;
    }

    const section = next.sections[sectionName];
    section.apply = true;
    section.value = {
      ...section.value,
      ...picked,
    };
  }

  return next;
}

export function mergeBulkSectionsIntoInstance(instance, sections) {
  const merged = { ...instance };

  for (const sectionName of [
    'client',
    'rates',
    'initial',
    'timing',
    'randomization',
    'progressive',
  ]) {
    if (sections[sectionName]?.apply) {
      Object.assign(merged, sections[sectionName].value);
    }
  }
  if (sections.stopConditions.apply) {
    const { effectiveStopAtRatio, ...stopConditionValues } = sections.stopConditions.value;
    const ratioChanged =
      instance.stopAtRatioEnabled !== stopConditionValues.stopAtRatioEnabled ||
      instance.stopAtRatio !== stopConditionValues.stopAtRatio ||
      instance.randomizeRatio !== stopConditionValues.randomizeRatio ||
      instance.randomRatioRangePercent !== stopConditionValues.randomRatioRangePercent;

    Object.assign(merged, stopConditionValues);

    if (ratioChanged) {
      merged.effectiveStopAtRatio = effectiveStopAtRatio ?? null;
    }
  }

  return merged;
}

export function buildBulkUpdateEntries(instances, sections, buildConfig) {
  return instances.map(instance => {
    const merged = mergeBulkSectionsIntoInstance(instance, sections);
    return {
      id: instance.id,
      config: buildConfig(merged),
    };
  });
}
