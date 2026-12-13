// Both polling and pushed events deliver complete summaries. Missing optional
// fields (notably trackerError) are cleared; only local action errors survive.
export function mergeGridSummary(previous, summary) {
  return previous?.actionError ? { ...summary, actionError: previous.actionError } : summary;
}

export function applyResult(rows, ids, result) {
  const requested = new Set(ids.map(String));
  const failures = new Map(result.failed.map(({ id, error }) => [String(id), error]));
  const updated = rows.map(row => {
    const key = String(row.id);
    if (!requested.has(key)) return row;
    return { ...row, actionError: failures.get(key) };
  });
  // Server start/stop requests are queued and return empty succeeded/failed lists.
  const successful = ids.filter(id => !failures.has(String(id)));
  return { updated, successful };
}
