// Store rem values so preferences scale with interface zoom.
export function resize(width, delta, rem, min, max) {
  return Math.min(max, Math.max(min, width + delta / rem));
}

export function loadWidth(id, storage) {
  try {
    const width = Number((storage ?? localStorage).getItem(`rustatio-width-${id}`));
    return Number.isFinite(width) && width > 0 ? width : null;
  } catch (error) {
    console.warn('Could not read layout width', error);
    return null;
  }
}

export function saveWidth(id, width, storage) {
  try {
    const key = `rustatio-width-${id}`;
    const target = storage ?? localStorage;
    if (width === null) target.removeItem(key);
    else target.setItem(key, String(width));
  } catch (error) {
    console.warn('Could not save layout width', error);
  }
}
