/**
 * Hide a secret in a configuration preview while leaving the copied value intact.
 * @param {string} value
 * @param {string|null|undefined} secret
 */
export function maskSecret(value, secret) {
  if (typeof value !== 'string' || !secret) return value;
  return value.split(secret).join('******');
}

/**
 * Show a token only when explicitly revealed.
 * @param {string} token
 * @param {boolean} visible
 */
export function tokenPreview(token, visible) {
  if (!token) return 'Not available';
  return visible ? token : '******';
}
