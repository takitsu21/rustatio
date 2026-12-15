<script>
  import { onMount } from 'svelte';
  import { api, getAuthToken } from '$lib/api.js';
  import { copyText } from '$lib/clipboard.js';
  import { formatLastSeen, isClientActive } from '$lib/mcp.js';
  import McpConfigBlock from './McpConfigBlock.svelte';
  import McpTokenRow from './McpTokenRow.svelte';

  const endpoint =
    typeof window !== 'undefined' ? `${window.location.origin}/mcp` : 'http://localhost:8080/mcp';
  const token = getAuthToken() ?? '';
  const bearer = token ? `Bearer ${token}` : 'Bearer YOUR_AUTH_TOKEN';

  let message = $state('');
  let error = $state('');
  let status = $state(null);
  let statusError = $state('');
  let now = $state(Date.now());
  const clients = $derived(status?.clients ?? []);
  const activeClients = $derived(clients.filter(client => isClientActive(client.lastSeen, now)));

  async function loadStatus() {
    try {
      status = await api.getMcpStatus();
      statusError = '';
    } catch (e) {
      statusError = e?.message || String(e);
    } finally {
      now = Date.now();
    }
  }

  onMount(() => {
    loadStatus();
    const timer = setInterval(loadStatus, 5000);
    return () => clearInterval(timer);
  });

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

  function dockerConfig() {
    return `services:
  rustatio:
    environment:
      - AUTH_TOKEN=\${AUTH_TOKEN}
      - MCP_ENABLED=true
      # Optional: disable add/update/start/delete tools
      # - MCP_READ_ONLY=true`;
  }

  function pretty(value) {
    return JSON.stringify(value, null, 2);
  }

  function openCodeConfig() {
    return pretty({
      $schema: 'https://opencode.ai/config.json',
      mcp: {
        servers: {
          rustatio: {
            type: 'remote',
            url: endpoint,
            oauth: false,
            headers: {
              Authorization: bearer,
            },
          },
        },
      },
    });
  }

  function claudeCodeCommand() {
    return `claude mcp add --transport http rustatio ${endpoint} \\
  --header "Authorization: ${bearer}"`;
  }

  function cursorConfig() {
    return pretty({
      mcpServers: {
        rustatio: {
          url: endpoint,
          headers: {
            Authorization: bearer,
          },
        },
      },
    });
  }

  function vscodeConfig() {
    return pretty({
      servers: {
        rustatio: {
          type: 'http',
          url: endpoint,
          headers: {
            Authorization: bearer,
          },
        },
      },
    });
  }

  function codexConfig() {
    return `[mcp_servers.rustatio]
url = "${endpoint}"
http_headers = { "Authorization" = "${bearer}" }`;
  }

  function claudeDesktopConfig() {
    return pretty({
      mcpServers: {
        rustatio: {
          command: 'npx',
          args: ['-y', 'mcp-remote', endpoint, '--header', `Authorization: ${bearer}`],
        },
      },
    });
  }
</script>

<div class="space-y-3">
  <p class="text-[0.6875rem] text-muted-foreground">
    MCP is configured by the Docker server, not by this browser. Set the environment variables below
    and restart the container to enable it.
  </p>

  <div class="border border-border p-3">
    <div class="flex items-start justify-between gap-3">
      <div>
        <h3 class="text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground">
          MCP server
        </h3>
        <p class="mt-1 text-[0.6875rem] text-muted-foreground">
          Clients connect to the endpoint below with the server's AUTH_TOKEN.
        </p>
      </div>
      <span
        class="text-[0.625rem] font-medium {status?.running
          ? 'text-stat-upload'
          : 'text-muted-foreground'}"
      >
        {status?.running ? 'Running' : status?.enabled ? 'Enabled' : 'Disabled'}
      </span>
    </div>

    {#if statusError}
      <p class="mt-3 border-t border-border pt-3 text-xs text-stat-leecher">
        Could not load MCP status: {statusError}
      </p>
    {:else if status}
      <p class="mt-3 border-t border-border pt-3 text-xs text-foreground">
        {activeClients.length} active · {clients.length} known
      </p>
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
                  {#if client.version}<span class="text-muted-foreground">
                      v{client.version}
                    </span>{/if}
                </p>
                <p class="text-[0.625rem] text-muted-foreground">
                  {active ? 'Active now' : `Last active ${formatLastSeen(client.lastSeen, now)}`}
                </p>
              </div>
            </div>
          {/each}
        </div>
      {:else}
        <p class="mt-1 text-[0.6875rem] text-muted-foreground">
          No MCP clients have connected since the server started.
        </p>
      {/if}
    {:else}
      <p class="mt-3 border-t border-border pt-3 text-xs text-muted-foreground">
        Loading MCP status...
      </p>
    {/if}
  </div>

  <div class="border border-border p-3">
    <h3 class="text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground">
      Server configuration
    </h3>
    <p class="mt-1 text-[0.6875rem] text-muted-foreground">
      The endpoint is <code class="bg-muted px-1 py-0.5">{endpoint}</code>.
      <code class="bg-muted px-1 py-0.5">AUTH_TOKEN</code> is required; MCP stays disabled without it.
    </p>
    <pre class="mt-2 overflow-x-auto bg-muted p-2 text-[0.625rem]">{dockerConfig()}</pre>
    <button
      type="button"
      class="mt-2 cursor-pointer border border-border px-2 py-0.5 text-[0.625rem] transition-colors hover:bg-muted"
      onclick={() => copy(dockerConfig(), 'Docker configuration')}
    >
      Copy configuration
    </button>
  </div>

  <div class="border border-border p-3">
    <h3 class="text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted-foreground">
      Client configuration
    </h3>
    <p class="mt-1 text-[0.6875rem] text-muted-foreground">
      Use the same <code class="bg-muted px-1 py-0.5">AUTH_TOKEN</code> you configured on the
      server.
      {#if token}
        The token from this browser session is filled in and masked by default. Use Show to reveal
        it; copying a snippet copies the real token.
      {:else}
        No token is stored in this browser, so replace
        <code class="bg-muted px-1 py-0.5">YOUR_AUTH_TOKEN</code> after copying.
      {/if}
    </p>

    <div class="mt-2 flex flex-wrap items-center gap-2 text-xs">
      <span class="font-medium text-foreground">Endpoint</span>
      <code class="max-w-full overflow-x-auto bg-muted px-1.5 py-0.5 text-[0.625rem]">
        {endpoint}
      </code>
      <button
        type="button"
        class="cursor-pointer border border-border px-2 py-0.5 text-[0.625rem] transition-colors hover:bg-muted"
        onclick={() => copy(endpoint, 'endpoint')}
      >
        Copy
      </button>
    </div>

    <McpTokenRow class="mt-2" {token} {copy} />

    <McpConfigBlock
      class="mt-2"
      title="Claude Code"
      value={claudeCodeCommand()}
      label="Copy command"
      {copy}
      secret={token}
    />

    <McpConfigBlock
      class="mt-2"
      title="Cursor"
      value={cursorConfig()}
      label="Copy config"
      note="Add this to .cursor/mcp.json in the project or ~/.cursor/mcp.json for all projects."
      {copy}
      secret={token}
    />

    <McpConfigBlock
      class="mt-2"
      title="VS Code"
      value={vscodeConfig()}
      label="Copy config"
      note="Add this to .vscode/mcp.json in the project."
      {copy}
      secret={token}
    />

    <McpConfigBlock
      class="mt-2"
      title="Codex CLI"
      value={codexConfig()}
      label="Copy config"
      note="Add this to ~/.codex/config.toml."
      {copy}
      secret={token}
    />

    <McpConfigBlock
      class="mt-2"
      title="OpenCode"
      value={openCodeConfig()}
      label="Copy config"
      note="Keep oauth disabled; Rustatio uses bearer-token authentication, not OAuth."
      {copy}
      secret={token}
    />

    <McpConfigBlock
      class="mt-2"
      title="Claude Desktop"
      value={claudeDesktopConfig()}
      label="Copy config"
      note="Requires Node.js. Claude Desktop connects through the mcp-remote bridge."
      {copy}
      secret={token}
    />

    <a
      class="mt-2 inline-block text-[0.625rem] text-primary underline underline-offset-2"
      href="https://github.com/takitsu21/rustatio/blob/main/docs/MCP.md"
      target="_blank"
      rel="noopener noreferrer"
    >
      Full client setup and tool reference
    </a>
  </div>

  {#if error}
    <p class="text-xs text-stat-leecher">{error}</p>
  {:else if message}
    <p class="text-xs text-stat-upload">{message}</p>
  {/if}
</div>
