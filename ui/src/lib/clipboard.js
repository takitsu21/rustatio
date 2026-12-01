export async function copyText(text) {
  if (!navigator.clipboard) {
    throw new Error('Clipboard is unavailable');
  }
  await navigator.clipboard.writeText(text);
}
