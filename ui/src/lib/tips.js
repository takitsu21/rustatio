const groups = [
  { id: 'critical', title: 'Critical' },
  { id: 'high', title: 'Important' },
  { id: 'medium', title: 'Recommended' },
];

export function groupTips(tips) {
  return groups
    .map(group => ({
      ...group,
      items: tips.filter(tip => tip.importance === group.id),
    }))
    .filter(group => group.items.length);
}
