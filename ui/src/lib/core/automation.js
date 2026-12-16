export const AUTOMATION_PRESET = 'preset';
export const AUTOMATION_NONE = 'none';

export function automationValue(library) {
  if (library?.disabled) return AUTOMATION_NONE;
  return library?.default ? `flow:${library.default.name}` : AUTOMATION_PRESET;
}

export function automationOptions(choices = [], library) {
  const options = [
    { value: AUTOMATION_PRESET, label: 'Use preset workflow' },
    { value: AUTOMATION_NONE, label: 'No automation' },
    ...choices.map(flow => ({ value: `flow:${flow.name}`, label: flow.name })),
  ];
  if (library?.default && !choices.some(flow => flow.name === library.default.name)) {
    options.push({
      value: `flow:${library.default.name}`,
      label: library.default.name,
    });
  }
  return options;
}

export function automationTarget(value, choices = []) {
  if (value === AUTOMATION_NONE) return { flow: null, disabled: true };
  if (value === AUTOMATION_PRESET) return { flow: null, disabled: false };
  return {
    flow: choices.find(flow => `flow:${flow.name}` === value) ?? null,
    disabled: false,
  };
}
