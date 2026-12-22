const HUES = [255, 160, 295, 75, 15, 215, 350, 185];

/** Stable oklch hue for a label, so the same tag or tracker always gets the same color. */
export function getHue(label) {
  let hash = 0;
  for (const char of String(label ?? '')) {
    hash = ((hash << 5) - hash + char.charCodeAt(0)) | 0;
  }
  return HUES[Math.abs(hash) % HUES.length];
}
