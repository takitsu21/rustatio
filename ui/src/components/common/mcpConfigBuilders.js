import { copyText } from '$lib/clipboard.js';

export function prettyJson(value) {
  return JSON.stringify(value ?? null, null, 2);
}

export function openCodeConfig({ name = 'rustatio', url, authorization }) {
  return prettyJson({
    $schema: 'https://opencode.ai/config.json',
    mcp: {
      servers: {
        [name]: {
          type: 'remote',
          url,
          oauth: false,
          headers: {
            Authorization: authorization,
          },
        },
      },
    },
  });
}

export function claudeDesktopConfig({ url, authorization, existing = null }) {
  if (existing) return prettyJson(existing);

  return prettyJson({
    mcpServers: {
      rustatio: {
        command: 'npx',
        args: ['-y', 'mcp-remote', url, '--header', `Authorization: ${authorization}`],
      },
    },
  });
}

export function cursorConfig({ url, authorization }) {
  return prettyJson({
    mcpServers: {
      rustatio: {
        url,
        headers: {
          Authorization: authorization,
        },
      },
    },
  });
}

export function vscodeConfig({ url, authorization }) {
  return prettyJson({
    servers: {
      rustatio: {
        type: 'http',
        url,
        headers: {
          Authorization: authorization,
        },
      },
    },
  });
}

export function codexConfig({ url, authorization }) {
  return `[mcp_servers.rustatio]
url = "${url}"
http_headers = { "Authorization" = "${authorization}" }`;
}

export function claudeCodeCommand({ url, authorization }) {
  return `claude mcp add --transport http rustatio ${url} \\
  --header "Authorization: ${authorization}"`;
}

export function dockerConfig() {
  return `services:
  rustatio:
    environment:
      - AUTH_TOKEN=\${AUTH_TOKEN}
      - MCP_ENABLED=true
      # Optional: disable add/update/start/delete tools
      # - MCP_READ_ONLY=true`;
}

export function copyMcpText(text, label, { onSuccess, onError }) {
  copyText(text)
    .then(() => onSuccess(`Copied ${label}`))
    .catch(e => onError(`Failed to copy: ${e?.message || String(e)}`));
}
