import { convert, validate } from '../core/workflow.js';

export const disabledAutomation = {
  workflow: null,
  stopAtRatioEnabled: false,
  effectiveStopAtRatio: null,
  stopAtUploadedEnabled: false,
  stopAtDownloadedEnabled: false,
  stopAtSeedTimeEnabled: false,
};

function snapshot(settings) {
  if (settings.workflow) {
    const error = validate(settings.workflow);
    if (error) throw new Error(error);
    return JSON.parse(JSON.stringify(settings.workflow));
  }
  if (
    settings.stopAtRatioEnabled ||
    settings.stopAtUploadedEnabled ||
    settings.stopAtDownloadedEnabled ||
    settings.stopAtSeedTimeEnabled
  )
    return convert(settings, true);
  return null;
}

// Rust round trips can reorder fields and add null links to terminal blocks.
function comparable(flow) {
  return JSON.stringify(flow, (_, value) => {
    if (value === null) return undefined;
    if (typeof value !== 'object' || Array.isArray(value)) return value;
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map(key => [key, value[key]])
    );
  });
}

export function importWorkflow(settings = {}) {
  if (!settings.workflow) return null;
  const converted = snapshot({ ...settings, workflow: null });
  return converted && comparable(converted) === comparable(settings.workflow)
    ? null
    : settings.workflow;
}

export function automation(settings, library) {
  if (library?.disabled) return disabledAutomation;
  return { workflow: library?.default ?? settings.workflow ?? null };
}

export function presetChanges(settings, current, choice) {
  const changes = { ...settings, effectiveStopAtRatio: null };
  if (choice === 'keep') {
    for (const key of Object.keys(changes)) {
      if (
        key.startsWith('stopAt') ||
        [
          'effectiveStopAtRatio',
          'postStopAction',
          'workflow',
          'randomizeRatio',
          'randomRatioRangePercent',
        ].includes(key)
      )
        delete changes[key];
    }
    return { ...changes, workflow: snapshot(current) };
  }
  if (choice === 'none' || !settings.workflow) return { ...changes, ...disabledAutomation };
  return { ...changes, workflow: snapshot(settings) };
}

export function normalizePresetSettings({
  stopAtDownloadedGb,
  stopAtUploadedGb,
  ...settings
} = {}) {
  if (stopAtDownloadedGb != null) settings.stopAtDownloadedGB ??= stopAtDownloadedGb;
  if (stopAtUploadedGb != null) settings.stopAtUploadedGB ??= stopAtUploadedGb;
  return {
    ...settings,
    workflow: snapshot(settings),
    ...(settings.idleWhenNoLeechers == null && settings.stopWhenNoLeechers != null
      ? { idleWhenNoLeechers: settings.stopWhenNoLeechers }
      : {}),
    ...(settings.idleWhenNoSeeders == null && settings.stopWhenNoSeeders != null
      ? { idleWhenNoSeeders: settings.stopWhenNoSeeders }
      : {}),
  };
}

export function normalizePreset(preset) {
  if (!preset?.settings) {
    return preset;
  }

  return {
    ...preset,
    settings: normalizePresetSettings(preset.settings),
  };
}

export function normalizePresets(presets = []) {
  return presets.map(normalizePreset);
}

export function buildCustomPreset(
  instance,
  { name, description = '', id, now = new Date(), workflow } = {}
) {
  if (!instance) {
    throw new Error('Instance not found.');
  }

  const trimmedName = name?.trim();
  if (!trimmedName) {
    throw new Error('Please enter a preset name.');
  }

  const createdAt =
    typeof now?.toISOString === 'function' ? now.toISOString() : new Date().toISOString();

  return {
    id: id || `custom-${Date.now()}`,
    name: trimmedName,
    description:
      description.trim() || `Custom preset created on ${new Date(createdAt).toLocaleDateString()}`,
    icon: 'star',
    custom: true,
    created_at: createdAt,
    settings: {
      selectedClient: instance.selectedClient,
      selectedClientVersion: instance.selectedClientVersion,
      uploadRate: instance.uploadRate,
      downloadRate: instance.downloadRate,
      port: instance.port,
      vpnPortSync: instance.vpnPortSync ?? false,
      completionPercent: instance.completionPercent,
      randomizeRates: instance.randomizeRates,
      randomRangePercent: instance.randomRangePercent,
      updateIntervalSeconds: instance.updateIntervalSeconds,
      scrapeInterval: instance.scrapeInterval,
      progressiveRatesEnabled: instance.progressiveRatesEnabled,
      targetUploadRate: instance.targetUploadRate,
      targetDownloadRate: instance.targetDownloadRate,
      progressiveDurationHours: instance.progressiveDurationHours,
      stopAtRatioEnabled: instance.stopAtRatioEnabled,
      stopAtRatio: instance.stopAtRatio,
      randomizeRatio: instance.randomizeRatio,
      randomRatioRangePercent: instance.randomRatioRangePercent,
      stopAtUploadedEnabled: instance.stopAtUploadedEnabled,
      stopAtUploadedGB: instance.stopAtUploadedGB,
      stopAtDownloadedEnabled: instance.stopAtDownloadedEnabled,
      stopAtDownloadedGB: instance.stopAtDownloadedGB,
      stopAtSeedTimeEnabled: instance.stopAtSeedTimeEnabled,
      stopAtSeedTimeHours: instance.stopAtSeedTimeHours,
      idleWhenNoLeechers: instance.idleWhenNoLeechers,
      idleWhenNoSeeders: instance.idleWhenNoSeeders,
      postStopAction: instance.postStopAction,
      ...(workflow === null
        ? disabledAutomation
        : { workflow: snapshot(workflow ? { workflow } : instance) }),
    },
  };
}

export function buildPresetExportData(instance, options) {
  const preset = buildCustomPreset(instance, options);

  return {
    version: 1,
    type: 'rustatio-preset',
    name: preset.name,
    description: preset.description,
    icon: preset.icon,
    createdAt: preset.created_at,
    settings: preset.settings,
  };
}
