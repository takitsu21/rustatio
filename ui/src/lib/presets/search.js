import { label } from '../core/workflow.js';

export const presetFilters = [
  { value: 'all', label: 'All presets' },
  { value: 'built', label: 'Built-in' },
  { value: 'custom', label: 'My presets' },
  { value: 'default', label: 'Default' },
];

export function matchesPreset(preset, query) {
  const term = query.trim().toLowerCase();
  if (!term) return true;
  const settings = preset.settings ?? {};
  const workflow = settings.workflow;
  const text = [
    preset.name,
    preset.description,
    settings.selectedClient,
    workflow?.name,
    ...(workflow?.blocks ?? []).map(label),
  ]
    .filter(Boolean)
    .join(' ')
    .toLowerCase();
  return term.split(/\s+/).every(part => text.includes(part));
}

export function groupPresets(
  { builtIn = [], custom = [] },
  { query = '', filter = 'all', defaultId = null } = {}
) {
  return [
    { id: 'built', title: 'Built-in presets', items: builtIn },
    { id: 'custom', title: 'My presets', items: custom },
  ]
    .filter(group => filter === 'all' || filter === 'default' || filter === group.id)
    .map(group => ({
      ...group,
      items: group.items.filter(
        preset => (filter !== 'default' || preset.id === defaultId) && matchesPreset(preset, query)
      ),
    }));
}
