const VALID_VIEW_MODES = new Set(['standard', 'grid', 'watch']);

function normalizeViewMode(value, fallback = 'grid') {
  if (!value) return fallback;
  const mode = String(value).toLowerCase();
  return VALID_VIEW_MODES.has(mode) ? mode : fallback;
}

function statsMode(instance) {
  if (instance?.isRunning && !instance.isPaused) return 'live';
  return instance?.stats ? 'snapshot' : 'none';
}

// WebView2 can report a visible document even while the native window is in the tray.
function createVisibilityCheck(win, onChange) {
  let active = true;
  let latest = 0;

  return async () => {
    const request = ++latest;
    const [visible, minimized] = await Promise.all([win.isVisible(), win.isMinimized()]);
    const next = visible && !minimized;
    if (request !== latest || next === active) return;

    active = next;
    onChange(active);
  };
}

export { createVisibilityCheck, normalizeViewMode, statsMode };
