<script>
  import { onMount } from 'svelte';
  import { api, getRunMode } from '$lib/api.js';
  import { copyText } from '$lib/clipboard.js';
  import { formatLastSeen, isClientActive } from '$lib/mcp.js';
  import McpConfigBlock from './McpConfigBlock.svelte';
  import McpServerInfo from './McpServerInfo.svelte';
  import McpTokenRow from './McpTokenRow.svelte';

  const isDesktop = getRunMode() === 'desktop';
  const isServer = getRunMode() === 'server';

  let state = $state(null);
  let configs = $state(null);
  let loading = $state(true);
  let busy = $state(false);
  let error = $state('');
  let message = $state('');
  let now = $state(Date.now());

  const status = $derived(state?.status ?? null);
  const running = $derived(Boolean(status?.running));
  const clients = $derived(status?.clients ?? []);
  const activeClients = $derived(clients.filter(client => isClientActive(client.lastSeen, now)));

  async function load() {
    if (!isDesktop) return;
    loading = true;
    error = '';

    try {
      state = await api.getMcpStatus();
      configs =
        state?.enabled && state?.status?.running ? await api.getMcpConnectionConfigs() : null;
    } catch (e) {
      error = e?.message || String(e);
    } finally {
      loading = false;
    }
  }

  async function refreshStatus() {
    if (!isDesktop) return;
    try {
      state = await api.getMcpStatus();
    } catch {
      // Keep the last known status; the header indicator reports connection state.
    } finally {
      now = Date.now();
    }
  }

  async function setEnabled(enabled) {
    busy = true;
    error = '';
    message = '';

    try {
      state = await api.setMcpEnabled(enabled);
      configs = state?.status?.running ? await api.getMcpConnectionConfigs() : null;
      message = enabled ? 'MCP server started' : 'MCP server stopped';
    } catch (e) {
      error = e?.message || String(e);
      await load();
    } finally {
      busy = false;
    }
  }

  async function setReadOnly(readOnly) {
    busy = true;
    error = '';
    message = '';

    try {
      state = await api.setMcpReadOnly(readOnly);
      message = readOnly ? 'Mutating tools disabled' : 'Mutating tools enabled';
    } catch (e) {
      error = e?.message || String(e);
    } finally {
      busy = false;
    }
  }

  async function rotateToken() {
    busy = true;
    error = '';
    message = '';

    try {
      await api.rotateMcpToken();
      configs = await api.getMcpConnectionConfigs();
      message = 'Token rotated. Reconfigure connected clients.';
    } catch (e) {
      error = e?.message || String(e);
    } finally {
      busy = false;
    }
  }

  function copy(text, label) {
    copyText(text)
      .then(() => {
        message = `Copied ${label}`;
        error = '';
      })
      .catch(e => {
        error = `Failed to copy: ${e?.message || String(e)}`;
      });
  }

  function pretty(value) {
    return JSON.stringify(value ?? null, null, 2);
  }

  function claudeDesktopConfig() {
    if (!configs) return '';
    if (configs.claudeDesktop) return pretty(configs.claudeDesktop);

    return pretty({
      mcpServers: {
        rustatio: {
          command: 'npx',
          args: [
            '-y',
            'mcp-remote',
            configs.url,
            '--header',
            `Authorization: Bearer ${configs.token}`,
          ],
        },
      },
    });
  }

  function openCodeConfig() {
    if (!configs) return '';

    return pretty({
      $schema: 'https://opencode.ai/config.json',
      mcp: {
        servers: {
          'rustatio-desktop': {
            type: 'remote',
            url: configs.url,
            oauth: false,
            headers: {
              Authorization: `Bearer ${configs.token}`,
            },
          },
        },
      },
    });
  }

  onMount(() => {
    load();
    const timer = setInterval(() => {
      now = Date.now();
      refreshStatus();
    }, 5000);
    return () => clearInterval(timer);
  });
</script>

{#if isDesktop}
  <div class="space-y-3">
    <p class="text-[0.6875rem] text-muted-foreground">
      Let AI agents control this Rustatio app through the Model Context Protocol. The server only
      listens on this computer and requires approval for each new client.
    </p>

    {#if loading}
      <p class="text-xs text-muted-foreground">Loading MCP status...</p>
    {:else}
      <div class="border border-border p-3">
        <div class="flex items-start justify-between gap-3">
          <div>
            <h3
              class="text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
            >
              MCP server
            </h3>
            <p class="mt-1 text-[0.6875rem] text-muted-foreground">
              Keep Rustatio open while agents are connected.
            </p>
          </div>
          <label class="flex cursor-pointer items-center gap-2 text-xs text-foreground">
            <input
              type="checkbox"
              checked={state?.enabled ?? false}
              disabled={busy}
              onchange={event => setEnabled(event.target.checked)}
            />
            {state?.enabled ? 'Enabled' : 'Disabled'}
          </label>
        </div>

        {#if state?.enabled && !running}
          <p class="mt-3 border-t border-border pt-3 text-xs text-stat-leecher">
            MCP is enabled but the server is not running. Toggle it off and on to retry.
          </p>
        {/if}

        {#if running}
          <div class="mt-3 space-y-2 border-t border-border pt-3">
            <div class="flex flex-wrap items-center gap-2 text-xs">
              <span class="font-medium text-foreground">Endpoint</span>
              <code class="bg-muted px-1.5 py-0.5 text-[0.6875rem]">{status.url}</code>
              <button
                type="button"
                class="cursor-pointer border border-border px-2 py-0.5 text-[0.625rem] transition-colors hover:bg-muted"
                onclick={() => copy(status.url, 'endpoint')}
              >
                Copy
              </button>
            </div>
            <p class="text-[0.6875rem] text-muted-foreground">
              {status.tools?.length ?? 0} tools available · {activeClients.length} active · {clients.length}
              known
            </p>

            <label class="flex cursor-pointer items-center gap-2 text-xs text-foreground">
              <input
                type="checkbox"
                checked={state?.readOnly ?? false}
                disabled={busy}
                onchange={event => setReadOnly(event.target.checked)}
              />
              Read-only mode
            </label>
            <p class="text-[0.625rem] text-muted-foreground">
              Read-only mode rejects tools that add, update, start, stop, or delete instances.
            </p>
          </div>
        {/if}
      </div>

      {#if running && configs}
        <div class="border border-border p-3">
          <div class="flex items-start justify-between gap-3">
            <div>
              <h3
                class="text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
              >
                Client configuration
              </h3>
              <p class="mt-1 text-[0.6875rem] text-muted-foreground">
                These snippets contain the bearer token. It is masked by default; use Show to reveal
                it. Copy inserts the real token, so treat the clipboard as a secret.
              </p>
            </div>
            <button
              type="button"
              class="cursor-pointer border border-border px-2 py-1 text-[0.625rem] transition-colors hover:bg-muted"
              disabled={busy}
              onclick={rotateToken}
            >
              Rotate token
            </button>
          </div>

          <div class="mt-3 space-y-2">
            <McpTokenRow token={configs.token} {copy} />

            <McpConfigBlock
              title="Claude Code"
              value={configs.claudeCode}
              label="Copy command"
              {copy}
              secret={configs.token}
            />

            <McpConfigBlock
              title="Cursor"
              value={pretty(configs.cursor)}
              label="Copy config"
              {copy}
              secret={configs.token}
            />

            <McpConfigBlock
              title="VS Code"
              value={pretty(configs.vscode)}
              label="Copy config"
              {copy}
              secret={configs.token}
            />

            <McpConfigBlock
              title="Codex CLI"
              value={configs.codex}
              label="Copy config"
              {copy}
              secret={configs.token}
            />

            <McpConfigBlock
              title="OpenCode"
              value={openCodeConfig()}
              label="Copy config"
              note="Merge this into your OpenCode config and keep oauth disabled so OpenCode uses the bearer token."
              {copy}
              secret={configs.token}
            />

            <McpConfigBlock
              title="Claude Desktop"
              value={claudeDesktopConfig()}
              label="Copy config"
              note="Requires Node.js. Claude Desktop connects through the mcp-remote bridge."
              {copy}
              secret={configs.token}
            />
          </div>
        </div>
      {/if}

      {#if running}
        <div class="border border-border p-3">
          <div class="flex items-baseline justify-between gap-3">
            <h3
              class="text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground"
            >
              Clients
            </h3>
            <p class="text-[0.625rem] text-muted-foreground">
              {activeClients.length} active · {clients.length} known
            </p>
          </div>
          {#if clients.length}
            <div class="mt-2 space-y-2">
              {#each clients as client (client.key)}
                {@const active = isClientActive(client.lastSeen, now)}
                <div class="flex items-start gap-2 text-xs">
                  <span
                    class="mt-1 h-1.5 w-1.5 shrink-0 rounded-full {active
                      ? 'bg-stat-upload'
                      : 'bg-muted-foreground'}"
                  ></span>
                  <div>
                    <p class="text-foreground">
                      {client.name || client.userAgent || 'Unknown client'}
                      {#if client.version}<span class="text-muted-foreground"
                          >v{client.version}</span
                        >{/if}
                    </p>
                    <p class="text-[0.625rem] text-muted-foreground">
                      {active
                        ? 'Active now'
                        : `Last active ${formatLastSeen(client.lastSeen, now)}`}
                    </p>
                  </div>
                </div>
              {/each}
            </div>
          {:else}
            <p class="mt-2 text-[0.6875rem] text-muted-foreground">
              No clients have connected yet.
            </p>
          {/if}
        </div>
      {/if}
    {/if}

    {#if error}
      <p class="text-xs text-stat-leecher">{error}</p>
    {:else if message}
      <p class="text-xs text-stat-upload">{message}</p>
    {/if}
  </div>
{:else if isServer}
  <McpServerInfo />
{/if}
