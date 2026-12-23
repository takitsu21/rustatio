# MCP Server

Rustatio exposes a [Model Context Protocol](https://modelcontextprotocol.io/)
server so AI agents can list, add, start, stop, update, and delete instances
without scraping the web UI.

The MCP endpoint is served by `rustatio-server` at `/mcp` using Streamable
HTTP. It is disabled by default.

## Requirements

MCP access requires an authentication token. Set both variables before starting
the server:

```bash
AUTH_TOKEN="$(openssl rand -hex 32)"
MCP_ENABLED=true
```

`AUTH_TOKEN` protects the API and web UI too. If `MCP_ENABLED=true` is set
without `AUTH_TOKEN`, Rustatio logs an error and leaves MCP disabled instead of
starting an unauthenticated endpoint.

| Variable | Description | Default |
|----------|-------------|---------|
| `MCP_ENABLED` | Enable the `/mcp` endpoint | `false` |
| `MCP_READ_ONLY` | Disable tools that add, update, start, or delete instances | `false` |

The endpoint is your public Rustatio URL with `/mcp` appended. For a local
server that is `http://localhost:8080/mcp`; behind a TLS reverse proxy it might
be `https://rustatio.example.com/mcp`. In Docker, publish the port the same way
as the web UI. The web UI's **Settings → AI Agents** tab shows the server
endpoint, ready-to-copy client configuration, and the active and known MCP
clients. A client is active when it made a request within the last five minutes;
known clients stay listed until the server restarts.

When the browser has an `AUTH_TOKEN` stored, the panel fills the real token into
the client snippets and masks it as `******` in the preview. Use **Show** on the
Token row to reveal the token; **Copy** always inserts the real token. If no
token is stored, replace `YOUR_AUTH_TOKEN` in the snippet yourself. Treat the
clipboard as a secret after copying.

## Reverse proxy

Rustatio does not know its public URL. Use the URL you open in the browser and
append `/mcp`; that is the URL to give to MCP clients.

Serve Rustatio at the root of a hostname, not a subpath. The web UI uses
root-relative assets and the AI Agents panel derives the endpoint from the
browser origin. A deployment such as `https://example.com/rustatio/` would
advertise `https://example.com/mcp` and fail. Use a dedicated hostname such as
`rustatio.example.com`, or proxy Rustatio at the root path.

The proxy must forward the `Authorization` header, support streaming responses,
and not buffer or cache `/mcp`. MCP can keep an SSE stream open, so use a long
read timeout. Terminate TLS at the proxy and keep `/mcp` on a trusted network
where possible.

Nginx:

```nginx
location /mcp {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header Authorization $http_authorization;
    proxy_set_header Connection "";
    proxy_buffering off;
    proxy_cache off;
    proxy_read_timeout 3600s;
}
```

Caddy:

```caddyfile
rustatio.example.com {
    reverse_proxy 127.0.0.1:8080
}
```

If the proxy runs as another Docker service, use the container or service name
instead of `127.0.0.1` (for example `rustatio:8080`). If an outer proxy already
authenticates users, make sure it still forwards the `Authorization` header;
`AUTH_TOKEN` remains the MCP token.

## Desktop app

The desktop app can also run an MCP server. Open **Settings → AI Agents**, enable
it, and approve each client when Rustatio asks. The server listens only on
`127.0.0.1` (preferring port `43123`) and the app must stay running, including
in the tray, while agents are connected.

When MCP is enabled, the header shows a plug indicator with the number of
active clients. A client is active when it made a request within the last five
minutes; hover the indicator to see active and known client names. Rustatio
keeps a client in the known list after its session closes, until the app or
server restarts. The server web UI shows the same indicator and lists active
and known clients in **Settings → AI Agents**.

The settings panel generates ready-to-paste configuration for Claude Code,
Cursor, VS Code, Codex, OpenCode, and Claude Desktop (`npx mcp-remote`). The
token is stored in the app data directory; use **Rotate token** if it leaks.

Desktop MCP exposes the same tool names and semantics as the server, including
custom preset management. Presets created through the desktop UI are stored by
the app and returned by `list_presets`.

## Docker example

Create a `.env` file next to the Compose file:

```dotenv
AUTH_TOKEN=<output of: openssl rand -hex 32>
MCP_ENABLED=true
# MCP_READ_ONLY=true
```

```yaml
services:
  rustatio:
    image: ghcr.io/takitsu21/rustatio:latest
    environment:
      - AUTH_TOKEN=${AUTH_TOKEN:?AUTH_TOKEN is required for MCP}
      - MCP_ENABLED=${MCP_ENABLED:-false}
      - MCP_READ_ONLY=${MCP_READ_ONLY:-false}
    volumes:
      - rustatio_data:/data
    ports:
      - "8080:8080"

volumes:
  rustatio_data:
```

Compose reads `.env` automatically. Do not commit it.

Keep the endpoint on a trusted network or put it behind a TLS reverse proxy.
The bearer token is the security boundary; do not expose `/mcp` publicly
without TLS.

## Client configuration

Replace `http://localhost:8080` with your public Rustatio origin (for example
`https://rustatio.example.com`) and `YOUR_AUTH_TOKEN` with the token from
`AUTH_TOKEN`. Behind a reverse proxy, the MCP URL is the public Rustatio URL,
sub-path included, plus `/mcp`.

### OpenCode

OpenCode's `mcp add` command creates an OAuth-enabled remote server by default.
Rustatio uses a bearer token, so configure it manually with `"oauth": false`, or
edit the entry generated by the CLI.

For the server:

```bash
export RUSTATIO_AUTH_TOKEN="YOUR_AUTH_TOKEN"
```

```jsonc title="opencode.jsonc"
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "servers": {
      "rustatio": {
        "type": "remote",
        "url": "http://localhost:8080/mcp",
        "oauth": false,
        "headers": {
          "Authorization": "Bearer {env:RUSTATIO_AUTH_TOKEN}"
        }
      }
    }
  }
}
```

For the desktop app, copy the URL and token from **Settings → AI Agents**. The
default URL is `http://127.0.0.1:43123/mcp`, but use the actual URL shown in the
app if the port differs:

```bash
export RUSTATIO_MCP_TOKEN="TOKEN_FROM_RUSTATIO"
```

```jsonc title="opencode.jsonc"
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "servers": {
      "rustatio-desktop": {
        "type": "remote",
        "url": "http://127.0.0.1:43123/mcp",
        "oauth": false,
        "headers": {
          "Authorization": "Bearer {env:RUSTATIO_MCP_TOKEN}"
        }
      }
    }
  }
}
```

The environment variable must be available to the process that starts OpenCode.
Use `/mcps` inside OpenCode to check the connection. If you used
`opencode mcp add`, edit the generated server entry and add
`"oauth": false` before connecting.

### Claude Code

```bash
claude mcp add --transport http rustatio http://localhost:8080/mcp \
  --header "Authorization: Bearer YOUR_AUTH_TOKEN"
```

### Cursor

Add this to `.cursor/mcp.json` in the project, or `~/.cursor/mcp.json` for all
projects:

```json
{
  "mcpServers": {
    "rustatio": {
      "url": "http://localhost:8080/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_AUTH_TOKEN"
      }
    }
  }
}
```

### VS Code

Add this to `.vscode/mcp.json` in the project:

```json
{
  "servers": {
    "rustatio": {
      "type": "http",
      "url": "http://localhost:8080/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_AUTH_TOKEN"
      }
    }
  }
}
```

### Codex CLI

Add this to `~/.codex/config.toml`:

```toml
[mcp_servers.rustatio]
url = "http://localhost:8080/mcp"
http_headers = { "Authorization" = "Bearer YOUR_AUTH_TOKEN" }
```

As an alternative to storing the token in the file, Codex also supports
`bearer_token_env_var = "RUSTATIO_AUTH_TOKEN"`; export that variable before
starting Codex.

### Claude Desktop

Claude Desktop does not connect to remote MCP servers directly. Use the
[`mcp-remote`](https://www.npmjs.com/package/mcp-remote) bridge:

```json
{
  "mcpServers": {
    "rustatio": {
      "command": "npx",
      "args": [
        "-y",
        "mcp-remote",
        "http://localhost:8080/mcp",
        "--header",
        "Authorization: Bearer YOUR_AUTH_TOKEN"
      ]
    }
  }
}
```

This requires Node.js and `npx` on the machine running Claude Desktop.

## Returning torrents

`add_torrent` accepts exactly one of:

- `path`: a `.torrent` file on the **Rustatio server's** filesystem. This is the
  best option for Docker deployments where the torrents are already mounted or
  placed in a watch folder.
- `base64`: the contents of a `.torrent` file from the agent's machine,
  base64-encoded. This works remotely but increases token usage; files are
  limited to 10 MiB.

There is no URL download support in this version.

## Tools

| Tool | Purpose |
|------|---------|
| `list_instances` | List compact instance summaries, with state/name/tag filters and pagination |
| `get_instance` | Get one instance's summary, configuration, and current stats |
| `add_torrent` | Add a torrent from a server path or base64, with optional settings, tags, and auto-start |
| `start_instances` | Start one or more instances |
| `stop_instances` | Stop one or more instances |
| `pause_instances` | Pause one or more instances |
| `resume_instances` | Resume one or more instances |
| `recover_tracker` | Retry tracker recovery for one or more instances |
| `update_instances` | Partially update configuration and tags |
| `delete_instances` | Delete instances; requires `confirm: true` |
| `get_server_status` | Get version, uptime, instance counts, watch status, and auth state |
| `get_logs` | Read recent in-memory logs, with optional level/message filters and pagination |
| `get_watch_status` | Get watch-folder status |
| `get_watch_config` | Get watch-folder configuration, including max depth and auto-start |
| `update_watch_config` | Partially update max depth or auto-start |
| `list_watch_files` | List torrent files in the watch folder with their load status |
| `reload_watch_file` | Reload one torrent file from the watch folder |
| `delete_watch_file` | Delete one watch-folder torrent; requires `confirm: true` |
| `reload_watch` | Reload all torrents in the watch folder |
| `list_clients` | List supported torrent clients |
| `list_workflows` | Read saved workflows, the default snapshot, and library revision |
| `save_workflows` | Replace the saved workflows and default using the current revision |
| `list_presets` | List custom presets |
| `save_preset` | Create or update a custom preset |
| `delete_preset` | Delete a preset; requires `confirm: true` |
| `get_default_preset` | Get the current default preset |
| `set_default_preset` | Set a saved preset as the default |
| `clear_default_preset` | Clear the default preset |
| `get_preset_guidelines` | Get safe rates and stop-condition guidance |
| `get_default_config` | Get the effective default configuration for new instances |
| `update_default_config` | Partially update the default configuration |
| `browse_server_paths` | Browse host directories and `.torrent` files |

`update_watch_config` changes only the fields you provide. Set `max_depth` to
`0` to scan without a depth limit; higher values scan nested folders up to that
depth.

Batch tools return per-instance results, so a failure on one id does not hide
successes on the others. Statistics histories are omitted from MCP responses.

## Workflows

Read `get_instance` → `config.workflow` to inspect an applied graph. To apply
a copy, pass a saved workflow or a new graph to `update_instances`:

```json
{
  "ids": ["1"],
  "settings": {
    "workflow": {
      "name": "Stop at 1.15",
      "blocks": [
        { "kind": "update", "next": 1 },
        { "kind": "condition", "metric": "ratio", "op": ">=", "value": 1.15, "next": 2 },
        { "kind": "stop" }
      ]
    }
  }
}
```

Two metrics measure time. `hours` counts the current session and restarts with
it. `seed_hours` adds up every session, counting only time with the full
torrent, which suits trackers that require a minimum seed time.

`next` and `otherwise` are zero-based block indices for the Yes and No paths.
Use `and` (all match) or `or` (any match) with 2–32 conditions evaluated
against the same statistics. Chain groups via their Yes or No outputs. For
example, replace block 1 above with this block to stop at either threshold:

```json
{
  "kind": "or",
  "conditions": [
    { "metric": "ratio", "op": ">=", "value": 3 },
    { "metric": "uploaded", "op": ">=", "value": 50 }
  ],
  "next": 2
}
```

Uploaded and downloaded amounts are in GiB. A preset can store a workflow
snapshot in `settings.workflow`. Editing the library does not edit the preset.

Action blocks are `cycle`, `stop`, `idle`, `delete`, and `delete_file`. `stop`
and `idle` are final. To pause only while a condition matches, lead it to an
`upload` block followed by a `download` block, both with a value of 0. `cycle`
alternates between seeding and pausing, with a random length for each phase:

```json
{ "kind": "cycle", "seed_min": 3, "seed_max": 6, "pause_min": 1, "pause_max": 3 }
```

Values are hours from 0.1 to 8760. Paused instances keep announcing and
scraping, and session time keeps counting. The schedule starts with seeding when
the session starts, even if the block is reached later, so a cycle behind a
condition can begin partway through a pause. Starting an instance again restarts
the schedule, and so does automatic recovery after a tracker failure. Stopping
the server normally stops every instance, so its schedules restart too. They
continue only after a crash or a one-click server update. The desktop app always
restarts them. Each torrent has its own schedule.

`delete` removes the instance and keeps any watch-folder file, which can be
imported again if it changes or the watch folder is rescanned. `delete_file` removes
the associated `.torrent` file from the watch folder and always removes the
instance as well; downloaded content is never touched. File deletion applies
only to watch-folder instances and runs automatically without a confirmation
prompt.

An unconnected branch ends evaluation until the next update. Omit `workflow`
to keep it unchanged. Set it to `null` to restore legacy thresholds. To disable
both, also set `stop_at_ratio`, `stop_at_uploaded`, `stop_at_downloaded`, and
`stop_at_seed_time` to `null`.

To edit the library, call `list_workflows`, edit the returned `items`, and send
the complete `items`, `default` (a workflow or `null`), `disabled`, and `revision` to
`save_workflows`. On a revision conflict, fetch and merge again. The default
applies to new instances, including `add_torrent` unless overridden in
`settings.workflow`. Existing copies are independent.
With `default: null`, `disabled: false` uses the preset's automation;
`disabled: true` suppresses both preset workflows and legacy stop rules.

## Preset safety

Call `get_preset_guidelines` before creating a preset with an agent. Prefer
realistic traffic profiles. The canonical guidance lives next to the MCP
preset code in
[`crates/rustatio-mcp/src/presets.md`](../crates/rustatio-mcp/src/presets.md) and is included
verbatim in the tool response.

- Upload rate: start around 50 KB/s; stay below 1,000 KB/s unless the connection
  is known to support more.
- Download rate: use `0` for ratio building. Downloads lower the ratio; only use
  a non-zero rate when intentionally downloading an incomplete torrent, and keep
  it below the upload rate.
- `stopAtRatio`: 0.5–2.0 is a normal range; values above 10 are usually
  unrealistic.
- `completionPercent`: use 100 unless intentionally testing partial torrents.
- `stopAtSeedTimeHours`: keep short-lived presets at 24 hours or less.
- Prefer `idle` or `stop_seeding` over `delete_instance` for the post-stop
  action.
- Do not use presets to evade tracker limits or abuse other peers.

`save_preset` rejects invalid or extreme values and returns a validation error.

`get_logs` reads the most recent 500 in-memory records, newest first. Logs are
not persisted across restarts. Bearer tokens and `token=` query values are
redacted before records are stored, but logs may still contain tracker URLs,
paths, and other operational details.

## Security notes

- MCP is disabled unless both `MCP_ENABLED=true` and `AUTH_TOKEN` are set.
- Treat `AUTH_TOKEN` as a secret and generate it with `openssl rand -hex 32`.
  Do not use a placeholder such as `CHANGE_ME`; the server only checks that the
  token is non-empty.
- `MCP_READ_ONLY=true` disables mutating tools. This is a convenience guard, not
  a replacement for authentication.
- `delete_instances` requires an explicit `confirm: true`.
- `delete_watch_file` also requires `confirm: true`.
- `browse_server_paths` is read-only but can reveal the host directory layout.
- The MCP endpoint accepts the token only through the
  `Authorization: Bearer <token>` header. Query-string tokens are not accepted.
- Do not commit tokens to client configuration files. Use environment-variable
  expansion where your client supports it.
