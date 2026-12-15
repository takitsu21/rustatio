/**
 * Group flat select options by their optional group label while preserving
 * option order. Consecutive options sharing a group end up in one group.
 */
export function groupOptions(options = []) {
  const groups = [];

  for (const option of options) {
    const name = option.group ?? '';
    const last = groups[groups.length - 1];

    if (last && last.name === name) {
      last.options.push(option);
    } else {
      groups.push({ name, options: [option] });
    }
  }

  return groups;
}
