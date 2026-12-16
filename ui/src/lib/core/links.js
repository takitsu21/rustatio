export function canLink(edges, source, port, target, replacing) {
  if (!source || !port || !target || target === '0') return false;
  const parents = new Map();
  for (const edge of edges) {
    if (edge.id === replacing?.id) continue;
    if (edge.target === target || (edge.source === source && edge.sourceHandle === port))
      return false;
    parents.set(edge.target, edge.source);
  }
  // Every block has at most one parent. Walking upstream catches detached cycles too.
  for (let id = source; id; id = parents.get(id)) {
    if (id === target) return false;
  }
  return true;
}

export function insertLink(edges, link, id) {
  return [
    ...edges.map(edge => (edge.id === link.id ? { ...edge, target: id, selected: false } : edge)),
    { id: `${id}-next`, source: id, sourceHandle: 'next', target: link.target },
  ];
}
