export const metrics = {
  ratio: 'Ratio',
  uploaded: 'Uploaded (GiB)',
  downloaded: 'Downloaded (GiB)',
  hours: 'Session hours',
  seed_hours: 'Total seed hours',
  seeders: 'Seeders',
  leechers: 'Leechers',
  completion: 'Completion (%)',
  target: 'Instance ratio target',
};

export const actions = {
  upload: 'Set upload',
  download: 'Set download',
  cycle: 'Seed/pause cycle',
  idle: 'Idle',
  stop: 'Stop seeding',
  delete: 'Delete instance',
  delete_file: 'Delete .torrent file',
};

export const logic = { and: 'AND — All match', or: 'OR — Any match' };

export const defaultCycle = { seed_min: 3, seed_max: 6, pause_min: 1, pause_max: 3 };

function span(min, max) {
  const [from, to] = [min, max].map(hours => (Number.isFinite(hours) ? hours : '?'));
  return `${from === to ? from : `${from}–${to}`} h`;
}

export function label(data) {
  if (logic[data.kind])
    return data.conditions
      .map(rule =>
        label({ ...rule, kind: 'condition', goal: data.goal, mixedTarget: data.mixedTarget })
      )
      .join(` ${data.kind.toUpperCase()} `);
  if (data.kind === 'update') return 'On each update';
  if (data.kind === 'cycle')
    return `Seed ${span(data.seed_min, data.seed_max)}, pause ${span(data.pause_min, data.pause_max)}`;
  if (data.kind === 'condition') {
    if (data.metric === 'target') {
      const target = data.mixedTarget
        ? 'per-instance target'
        : (data.goal ?? `target (${data.value})`);
      return `Ratio ${data.op === '>=' ? 'reaches' : data.op} ${target}`;
    }
    return `${metrics[data.metric]} ${data.op} ${data.value ?? '?'}`;
  }
  return actions[data.kind] + (data.value != null ? `: ${data.value} KiB/s` : '');
}

export function impact(flow) {
  const blocks = flow?.blocks ?? [];
  return {
    file: blocks.some(block => block.kind === 'delete_file'),
    instance: blocks.some(block => block.kind === 'delete' || block.kind === 'delete_file'),
  };
}

export function outputs(kind) {
  if (kind === 'condition' || logic[kind]) return ['next', 'otherwise'];
  return ['update', 'upload', 'download'].includes(kind) ? ['next'] : [];
}

// Rust round trips can reorder fields and add null links to terminal blocks.
export function comparable(flow) {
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

export function activeFlow(instance) {
  if (instance.workflow) return instance.workflow;
  return instance.stopAtRatioEnabled ||
    instance.stopAtUploadedEnabled ||
    instance.stopAtDownloadedEnabled ||
    instance.stopAtSeedTimeEnabled
    ? convert(instance)
    : null;
}

export function changeBlock(flow, index, op, value) {
  const blocks = flow.blocks.slice();
  const block = { ...blocks[index], value };
  if (block.kind === 'condition') {
    block.op = op;
    // A literal comparison must not be overridden by an inherited ratio target.
    if (block.metric === 'target') block.metric = 'ratio';
  }
  blocks[index] = block;
  return { ...flow, blocks };
}

export function convert(instance, grouped = false) {
  const blocks = [{ kind: 'update', next: 1, x: 0, y: 0 }];
  const action =
    { stop_seeding: 'stop', delete_instance: 'delete' }[instance.postStopAction] ?? 'idle';
  const rules = [
    [instance.stopAtRatioEnabled, 'target', instance.stopAtRatio],
    [instance.stopAtUploadedEnabled, 'uploaded', instance.stopAtUploadedGB],
    [instance.stopAtDownloadedEnabled, 'downloaded', instance.stopAtDownloadedGB],
    [instance.stopAtSeedTimeEnabled, 'hours', instance.stopAtSeedTimeHours],
  ].filter(([enabled]) => enabled);
  if (!rules.length) rules.push([true, 'ratio', 1.15]);
  if (grouped && rules.length > 1) {
    const conditions = rules.map(([, metric, value]) => ({
      metric,
      op: '>=',
      value: Number(value),
    }));
    blocks.push({ kind: 'or', conditions, x: 250, y: 0, next: 2 }, { kind: action, x: 530, y: 0 });
    return { name: 'My stop rules', blocks };
  }
  rules.forEach(([, metric, value], i) => {
    const y = i * 145;
    blocks.push({
      kind: 'condition',
      metric,
      op: '>=',
      value: Number(value),
      x: 250,
      y,
      next: blocks.length + 1,
      otherwise: i + 1 < rules.length ? blocks.length + 2 : null,
    });
    blocks.push({ kind: rules[0][1] === 'ratio' ? 'stop' : action, x: 530, y });
  });
  return { name: rules[0][1] === 'ratio' ? 'Stop at ratio' : 'My stop rules', blocks };
}

export function workflowChoices(items = []) {
  return [...templates, ...items];
}

function basicTemplate(name, metric, value) {
  const flow = convert({});
  flow.name = name;
  flow.blocks[1] = { ...flow.blocks[1], metric, value };
  return flow;
}

export const templates = [
  basicTemplate('Ratio target 2', 'ratio', 2),
  basicTemplate('Stop at uploaded amount', 'uploaded', 10),
  {
    ...convert({
      stopAtSeedTimeEnabled: true,
      stopAtSeedTimeHours: 24,
      postStopAction: 'stop_seeding',
    }),
    name: 'One day of seeding',
  },
  {
    name: 'Ratio safety net',
    blocks: [
      { kind: 'update', x: 0, y: 0, next: 1 },
      {
        kind: 'or',
        conditions: [
          { metric: 'ratio', op: '>=', value: 2.5 },
          { metric: 'uploaded', op: '>=', value: 30 },
          { metric: 'hours', op: '>=', value: 48 },
        ],
        x: 270,
        y: 0,
        next: 2,
        otherwise: 3,
      },
      { kind: 'stop', x: 560, y: -70 },
      {
        kind: 'and',
        conditions: [
          { metric: 'ratio', op: '>=', value: 1.5 },
          { metric: 'hours', op: '>=', value: 24 },
        ],
        x: 560,
        y: 80,
        next: 4,
      },
      { kind: 'stop', x: 840, y: 80 },
    ],
  },
];

export function revise(library, original, flow) {
  const items = library.items.filter(item => item.name !== original);
  if (flow) {
    const error = validate(flow);
    if (error) throw new Error(error);
    if (workflowChoices(items).some(item => item.name.toLowerCase() === flow.name.toLowerCase()))
      throw new Error('Choose a unique workflow name.');
    items.push(flow);
  }
  return {
    ...library,
    items,
    default: original && original === library.default?.name ? flow : library.default,
  };
}

export function matchesWorkflow(flow, query) {
  const term = query.trim().toLowerCase();
  return (
    flow.name.toLowerCase().includes(term) ||
    flow.blocks.some(block => label(block).toLowerCase().includes(term))
  );
}

// Show the first fork and its immediate destinations, never a false linear path.
export function outline({ blocks }) {
  const path = [];
  const branches = [];
  let block = blocks[0];
  while (block && path.length < 5) {
    path.push(block);
    if (block.otherwise != null) {
      if (block.next != null) branches.push({ label: 'Yes', block: blocks[block.next] });
      branches.push({ label: 'No', block: blocks[block.otherwise] });
      break;
    }
    block = blocks[block.next];
  }
  return { path, branches, remaining: blocks.length - path.length - branches.length };
}

export function describe({ blocks }) {
  const first = blocks[blocks[0].next];
  if (
    outputs(first?.kind).length === 2 &&
    !first.otherwise &&
    blocks.length === 3 &&
    first.next != null
  )
    return `${label(first)} → ${label(blocks[first.next])}`;
  const conditions = blocks.filter(b => outputs(b.kind).length === 2).length;
  return `${conditions} conditions · ${blocks.length - conditions - 1} actions`;
}

export function graph(flow, vertical = false) {
  const edges = [];
  const nodes = flow.blocks.map(({ x, y, next, otherwise, ...data }, i) => {
    const id = String(i);
    for (const [port, target] of Object.entries({ next, otherwise })) {
      if (target != null)
        edges.push({ id: `${id}-${port}`, source: id, sourceHandle: port, target: String(target) });
    }
    return { id, type: 'block', position: { x, y }, data, deletable: i !== 0 };
  });
  // Fit the embedded view to the tree. MCP graphs may also omit editor coordinates.
  if ((vertical || nodes.every(node => !node.position.x && !node.position.y)) && !validate(flow)) {
    let lane = 0;
    function place(index, depth) {
      const { next, otherwise } = flow.blocks[index];
      const children = [next, otherwise].filter(child => child != null);
      const extra = vertical && logic[flow.blocks[index].kind] ? 0.65 : 0;
      const offsets = children.map(child => place(child, depth + 1 + extra));
      const center = offsets.length ? (offsets[0] + offsets.at(-1)) / 2 : lane++;
      nodes[index].position = vertical
        ? { x: center * 230, y: depth * 122 }
        : { x: depth * 260, y: center * 125 };
      return center;
    }
    place(0, 0);
  }
  return { nodes, edges };
}

export function removeBlocks(nodes, edges, selection) {
  const removed = new Set(
    selection.filter(node => node.data.kind !== 'update').map(node => node.id)
  );
  return {
    nodes: nodes.filter(node => !removed.has(node.id)),
    edges: edges.filter(edge => !removed.has(edge.source) && !removed.has(edge.target)),
  };
}

export function serialize(name, nodes, edges) {
  const indexes = new Map(nodes.map((node, i) => [node.id, i]));
  const blocks = nodes.map(({ position, data }) => ({ ...position, ...data }));
  for (const edge of edges) {
    blocks[indexes.get(edge.source)][edge.sourceHandle] = indexes.get(edge.target);
  }
  return { name: name.trim(), blocks };
}

function validRule(rule) {
  return (
    rule &&
    Object.hasOwn(metrics, rule.metric) &&
    ['>=', '<=', '>', '<'].includes(rule.op) &&
    Number.isFinite(rule.value) &&
    rule.value >= 0
  );
}

function validCycle(block) {
  return [
    [block.seed_min, block.seed_max],
    [block.pause_min, block.pause_max],
  ].every(
    ([min, max]) =>
      Number.isFinite(min) && Number.isFinite(max) && min >= 0.1 && min <= max && max <= 8760
  );
}

export function validate({ name, blocks }) {
  if (typeof name !== 'string' || !name.trim()) return 'Name your workflow.';
  if (!Array.isArray(blocks) || blocks[0]?.kind !== 'update') return 'Start with On each update.';
  if (blocks.length > 256) return 'Use at most 256 blocks.';
  const seen = new Set();
  const pending = [0];
  while (pending.length) {
    const index = pending.pop();
    if (seen.has(index)) return 'Remove loops or duplicate inputs.';
    seen.add(index);
    const block = blocks[index];
    if (!block) return 'Missing block.';
    if (logic[block.kind]) {
      if (
        !Array.isArray(block.conditions) ||
        block.conditions.length < 2 ||
        block.conditions.length > 32 ||
        !block.conditions.every(validRule)
      )
        return `Enter 2–32 valid conditions for block ${index + 1}.`;
    } else if (block.kind === 'condition') {
      if (!validRule(block)) return `Enter a valid condition for block ${index + 1}.`;
    } else if (block.kind === 'cycle') {
      if (!validCycle(block))
        return `Enter 0.1–8760 hours for block ${index + 1}, with From no higher than To.`;
    } else if (['upload', 'download'].includes(block.kind)) {
      if (!Number.isFinite(block.value) || block.value < 0)
        return `Enter a valid value for block ${index + 1}.`;
      if (block.value > 1000000) return 'Maximum rate is 1000000 KiB/s.';
    } else if (index && !Object.hasOwn(actions, block.kind)) return 'Invalid block type.';
    for (const port of ['next', 'otherwise']) {
      if (
        block[port] != null &&
        (!outputs(block.kind).includes(port) || !Number.isInteger(block[port]))
      )
        return 'Invalid connection.';
    }
    if (
      (block.kind === 'update' || outputs(block.kind).length === 2) &&
      block.next == null &&
      block.otherwise == null
    )
      return `Connect ${label(block)} to another block.`;
    for (const port of outputs(block.kind)) {
      if (block[port] != null) pending.push(block[port]);
    }
  }
  return seen.size === blocks.length ? '' : 'Connect or remove unused blocks.';
}

export function preview({ blocks }, instance, ratio) {
  const stats = instance.stats ?? {};
  const values = {
    ratio,
    target: ratio,
    uploaded: (stats.uploaded ?? 0) / 2 ** 30,
    downloaded: (stats.downloaded ?? 0) / 2 ** 30,
    hours: ((stats.elapsed_time?.secs ?? 0) + (stats.elapsed_time?.nanos ?? 0) / 1e9) / 3600,
    seed_hours: (stats.total_seed_time?.secs ?? 0) / 3600,
    seeders: stats.seeders ?? 0,
    leechers: stats.leechers ?? 0,
    completion: stats.torrent_completion ?? instance.completionPercent ?? 0,
  };
  function matches(block) {
    const current = values[block.metric];
    const goal = instance.stopAtRatioEnabled
      ? (instance.effectiveStopAtRatio ?? instance.stopAtRatio)
      : block.value;
    const threshold =
      block.metric === 'target' ? (block.op === '>=' ? goal - 0.001 : goal) : block.value;
    return {
      '>=': current >= threshold,
      '<=': current <= threshold,
      '>': current > threshold,
      '<': current < threshold,
    }[block.op];
  }
  const path = [];
  let index = 0;
  while (index != null && path.length < blocks.length) {
    const block = blocks[index];
    index = block.next;
    if (outputs(block.kind).length !== 2) {
      path.push(label(block));
      continue;
    }
    const yes =
      block.kind === 'and'
        ? block.conditions.every(matches)
        : block.kind === 'or'
          ? block.conditions.some(matches)
          : matches(block);
    if (!yes) index = block.otherwise;
    path.push(`${label(block)}: ${yes ? 'Yes' : 'No'}`);
    if (index == null) path.push('Continue');
  }
  return path.join(' → ');
}
