<div align="center">
  <img src="crates/rustatio-desktop/icons/icon.png" alt="Rustatio Logo" width="128" height="128">
</div>

# 🚀 Rustatio

A modern, cross-platform BitTorrent ratio management tool that emulates popular torrent clients. Built with Rust and Tauri for a fast, native desktop experience.

Accurately simulate seeding behavior by emulating **uTorrent**, **qBittorrent**, **Transmission**, **Deluge**, **BitTorrent**, or **rTorrent** with customizable upload/download rates and tracker interactions.

> [!IMPORTANT]
> This tool is for **educational purposes only**. Manipulating upload/download statistics on BitTorrent trackers may violate the terms of service of private trackers and could result in account suspension or ban. Use at your own risk.

## 🎥 Demo

A quick walkthrough of the instance grid, torrent import, live performance charts, visual workflows, Watch folder, and theme switching.

[https://github.com/user-attachments/assets/2780589e-c9cc-4e8a-83fd-2d221be30a1b](https://github.com/user-attachments/assets/2780589e-c9cc-4e8a-83fd-2d221be30a1b)

## 📸 Screenshots

<table>
  <tr>
    <td width="50%">
      <img src="screenshots/light-theme.png" alt="Rustatio Light Theme">
      <p align="center"><em>Light Theme - Main Interface</em></p>
    </td>
    <td width="50%">
      <img src="screenshots/dark-theme.png" alt="Rustatio Dark Theme">
      <p align="center"><em>Dark Theme - Main Interface</em></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="screenshots/dark-metrics.png" alt="Torrent in Progress">
      <p align="center"><em>Active Torrent with Performance Charts</em></p>
    </td>
    <td width="50%">
      <img src="screenshots/dark-authentication.png" alt="Authentication">
      <p align="center"><em>Authentication for Self-Hosted version</em></p>
    </td>
  </tr>
</table>

<p align="center"><sub>Main screenshot set captured with the optional WireGuard VPN integration enabled.</sub></p>

### 📥 Watch Folder

Rustatio can monitor a directory and automatically load new `.torrent` files as they appear. The Watch tab shows loaded, pending, and invalid files with per-file reload and delete controls.

<p align="center">
  <img src="screenshots/watch.png" alt="Rustatio Watch Folder">
  <br>
  <em>Watch Folder - Automatic Torrent Imports</em>
</p>

### 🔀 Workflows

Build custom automation visually with branching conditions, AND/OR logic groups, rate controls, and actions. Alternate between seeding and pausing for random durations. Built-in workflows show basic rules alongside a nested **Ratio safety net** example that combines ratio, uploaded amount, and seed-time conditions.

<p align="center">
  <img src="screenshots/workflow-safety-net.png" alt="Rustatio visual workflow editor showing the Ratio safety net workflow">
  <br>
  <em>Visual Workflow Editor - Ratio Safety Net</em>
</p>

### 🎨 Themes

Rustatio includes 15 built-in themes across five families. Choose one from **Settings → Theme**.

<p align="center">
  <img src="screenshots/themes.png" alt="Rustatio built-in themes">
  <br>
  <em>Catppuccin Latte, Tokyo Night, Dracula, and Gruvbox Dark</em>
</p>

## Features

- **Modern GUI**: Built with Tauri and Svelte 5
- **15 built-in themes**: Default, Catppuccin, Tokyo Night, Dracula, and Gruvbox palettes
- **Cross-platform**: Linux, Windows, and macOS
- **Client emulation**: uTorrent, qBittorrent, Transmission, Deluge, BitTorrent, and rTorrent
- **Multi-instance support**: Run and manage multiple torrents at the same time
- **Realistic statistics**: Randomize rates and ratio, or ramp them up progressively
- **Stop conditions**: Stop automatically at a target ratio, upload/download amount, or seed time
- **Visual workflows**: Build branching automation with AND/OR condition groups and actions
- **Idle handling**: Pause announces when there are no leechers or seeders
- **Performance analytics**: Live upload/download stats and interactive charts
- **Watch folder**: Automatically load new `.torrent` files from a directory
- **VPN port sync** (Docker): Follow Gluetun's forwarded port automatically
- **TOML configuration** and detailed console logging

## Getting Started

Rustatio runs as a native desktop app or as a self-hosted Docker server with a web UI.

### Desktop

Download the latest release for your platform from [Releases](https://github.com/takitsu21/rustatio/releases).

**Windows**

Choose `x64` for Intel or AMD PCs, or `arm64` for Windows on Arm.

- **Installer:** Run `Rustatio_<version>_<arch>-setup.exe`, then launch Rustatio from the Start Menu.
- **Portable:** Extract `Rustatio_<version>_<arch>-portable.zip` into a writable folder and run `Rustatio.exe`. Keep `portable.flag` beside it. The portable edition uses the system [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) and stores settings, sessions, presets, MCP token/discovery files, cache and the WebView2 profile in `data/` beside the executable.

The portable edition offers updates in the app like the installer: it replaces `Rustatio.exe` and keeps `data/`. If your version does not offer updates, update it manually once: quit Rustatio from the tray, then extract the new ZIP over the old files, keeping `data/`. To move the app, copy the entire folder. Protect it like your user profile: saved settings may contain credentials. On Windows, MCP uses owner-only file permissions, so enable MCP from a portable folder on NTFS. Recheck external paths such as watched folders after moving. Copying the folder can reset the MCP token, so reconfigure MCP clients if they stop connecting.

**macOS**

1. Open the `.dmg` file and drag Rustatio to your Applications folder
2. Launch it from Applications (you may need to allow it in System Settings → Privacy & Security)

**Linux**

Debian/Ubuntu (amd64 and arm64, APT 2.4+): Add the Rustatio repository once. Future updates are included in `sudo apt upgrade`.

```bash
sudo curl -fsSLo /etc/apt/sources.list.d/rustatio.sources https://takitsu21.github.io/rustatio/apt/rustatio.sources
sudo apt update
sudo apt install rustatio
```

For a one-time install from a downloaded `.deb`:

```bash
sudo apt install ./Rustatio_*.deb
```

Fedora (x86_64 and ARM64/aarch64): Enable the [Rustatio COPR repository](https://copr.fedorainfracloud.org/coprs/takitsu21/rustatio/) once, then install the desktop app. Future updates are included in `sudo dnf upgrade`.

```bash
sudo dnf copr enable takitsu21/rustatio
sudo dnf install rustatio
```

<a id="rpm-signing-key"></a>

<details>
<summary>RPM signing key for GitHub Releases (not needed for COPR)</summary>

If RPM reports `NOKEY`, verify and import the Rustatio public key into the system RPM keyring, then retry the in-app update. Releases through 2.18.1 are unsigned; the key only verifies newer, signed RPMs.

```bash
curl -fsSLo rustatio-rpm.asc https://raw.githubusercontent.com/takitsu21/rustatio/main/docs/rustatio-rpm.asc
gpg --show-keys --fingerprint rustatio-rpm.asc
```

Check that the fingerprint is `49C9 06DC 2C10 2D08 3F7E  2FB6 A527 1126 AC59 2EA9`, then run:

```bash
sudo rpm --import rustatio-rpm.asc
```

</details>

Arch Linux ([AUR](https://aur.archlinux.org/packages/rustatio-bin)):

```bash
yay -S rustatio-bin
# or
paru -S rustatio-bin
```

AppImage (universal):

```bash
chmod +x Rustatio_*.AppImage && ./Rustatio_*.AppImage
```

#### Manage remote servers

The desktop app can control Rustatio servers as well as its own instances. Click **This computer** in the top bar, choose **Add server**, then enter the server's address (for example `http://192.168.1.10:8080`) and its `AUTH_TOKEN` if it has one. Use the same menu to switch between servers or go back to this computer. Changes made in the app or in the web UI show up in both.

The app controls one server at a time. Instances on the others, and on this computer while the app is open, keep running. Tokens are saved unencrypted on your computer. Use HTTPS or a VPN to reach a server over the internet.

### Standalone Binary (Self-Hosted)

Linux releases include statically linked server builds for AMD64 (`x86_64`) and ARM64 (`aarch64`). Both embed the web UI and run without a glibc version requirement. The server needs a writable data directory; `DATA_DIR` defaults to `/data`.

```bash
archive="rustatio-server-$(uname -m)-unknown-linux-musl.tar.gz"
curl -fL -O "https://github.com/takitsu21/rustatio/releases/latest/download/$archive"
curl -fL -O https://github.com/takitsu21/rustatio/releases/latest/download/SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing
tar -xzf "$archive"
mkdir -p data
PORT=8080 DATA_DIR=./data ./rustatio-server
# http://localhost:8080 (or http://<server-ip>:8080)
```

Check the installed build with `./rustatio-server --version`. Set `AUTH_TOKEN` to protect the web UI and API. For VPN routing, use the Docker setup below.

### Docker (Self-Hosted)

Run Rustatio on a server, NAS, or any Docker-enabled system and access the web UI from any device on your network.

The recommended setup routes all tracker requests through a VPN using [gluetun](https://github.com/qdm12/gluetun). The VPN is optional, but running Rustatio without one is at your own risk.

Create a `docker-compose.yml`:

```yaml
services:
  gluetun:
    image: qmcgaw/gluetun
    cap_add:
      - NET_ADMIN
    devices:
      - /dev/net/tun:/dev/net/tun
    environment:
      # Configure your VPN provider - see https://github.com/qdm12/gluetun-wiki
      - VPN_SERVICE_PROVIDER=protonvpn # or: mullvad, nordvpn, expressvpn, etc.
      - VPN_TYPE=wireguard # or: openvpn
      - VPN_PORT_FORWARDING=on # if you want to enable port forwarding
      # Provider-specific settings (example for ProtonVPN WireGuard)
      - WIREGUARD_PRIVATE_KEY=${WIREGUARD_PRIVATE_KEY}
      - SERVER_COUNTRIES=${SERVER_COUNTRIES:-Switzerland}
      # Gluetun control server auth (v3.39.1+ defaults to private routes)
      # Generate a key with: docker run --rm qmcgaw/gluetun genkey
      - HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE={"auth":"apikey","apikey":"${GLUETUN_API_KEY:-CHANGE_ME}"}
    ports:
      - "${WEBUI_PORT:-8080}:8080" # Rustatio Web UI
    restart: unless-stopped

  rustatio:
    image: ghcr.io/takitsu21/rustatio:latest
    container_name: rustatio
    environment:
      - PORT=8080
      - RUST_LOG=${RUST_LOG:-info}
      - VPN_PORT_SYNC=${VPN_PORT_SYNC:-on} # follow gluetun's forwarded port
      - GLUETUN_CONTROL_SERVER_API_KEY=${GLUETUN_API_KEY:-CHANGE_ME}
      - PUID=${PUID:-1000}
      - PGID=${PGID:-1000}
      # Optional: set AUTH_TOKEN in .env to protect the web UI and API.
      # Required for MCP. Leave empty to disable authentication.
      - AUTH_TOKEN=${AUTH_TOKEN:-}
      # Optional: enable the MCP server for AI agents (requires AUTH_TOKEN)
      - MCP_ENABLED=${MCP_ENABLED:-false}
      - MCP_READ_ONLY=${MCP_READ_ONLY:-false}
    volumes:
      - rustatio_data:/data
      # Optional: mount a folder to auto-load torrents from
      # - ${TORRENTS_DIR:-/path/to/your/torrents}:/torrents
    restart: unless-stopped
    network_mode: service:gluetun
    depends_on:
      gluetun:
        condition: service_healthy

volumes:
  rustatio_data:
```

Set your VPN provider credentials, then start it and open the web UI:

```bash
docker compose up -d
# http://localhost:8080 (or your server's IP)
```

To enable authentication or the MCP server, create a `.env` file next to
`docker-compose.yml`:

```dotenv
AUTH_TOKEN=<output of: openssl rand -hex 32>
MCP_ENABLED=true
# MCP_READ_ONLY=true
```

Compose reads `.env` automatically for these substitutions. Do not commit it.

| Variable | Description | Default |
|----------|-------------|---------|
| `PUID` / `PGID` | User and group ID used for file permissions on mounted volumes | `1000` |
| `AUTH_TOKEN` | Secret token required to access the web UI and API (generate with `openssl rand -hex 32`) | disabled |
| `PORT` | Internal server port | `8080` |
| `RUST_LOG` | Log level (`error`, `warn`, `info`, `debug`, `trace`) | `info` |
| `VPN_PORT_SYNC` | Follow Gluetun's forwarded port automatically (requires `VPN_PORT_FORWARDING=on`) | `on` in the example above |
| `MCP_ENABLED` | Enable the [MCP server](docs/MCP.md) for AI agents (requires `AUTH_TOKEN`) | `false` |
| `MCP_READ_ONLY` | Disable mutating MCP tools | `false` |

**Watch folder**: create the host directory before starting the container (otherwise Docker creates it as root and the container can't read it), then uncomment the volume mount. New `.torrent` files are picked up automatically.

**Changing ports**: ports are published on the `gluetun` service. Change the host port there (for example `"3000:8080"`), and update the target port too if you change `PORT`.

**No VPN?** Remove the `gluetun` service and the `network_mode` line, then publish the port on `rustatio` directly. This is optional and done at your own risk.

**Sub-path behind a reverse proxy**: the web UI uses relative URLs, so it can be served under a path such as `https://example.com/rustatio/`. The proxy must strip the prefix and redirect `/rustatio` to `/rustatio/`. With Caddy:

```caddy
redir /rustatio /rustatio/
handle_path /rustatio/* {
    reverse_proxy rustatio:8080
}
```

### AI Agents (MCP)

Rustatio can expose its instances to AI agents through a
[Model Context Protocol](https://modelcontextprotocol.io/) server. Enable it
with `MCP_ENABLED=true` and an `AUTH_TOKEN`, then point Claude Code, Cursor,
VS Code, Codex, OpenCode, or another MCP client at your public Rustatio URL plus
`/mcp` (for example `https://rustatio.example.com/mcp`). Claude Desktop connects
through the `npx mcp-remote` bridge described in
[docs/MCP.md](docs/MCP.md).

Add `AUTH_TOKEN` and `MCP_ENABLED=true` to the `.env` file next to
`docker-compose.yml`, then restart the container. In the desktop app, enable
**Settings → AI Agents** instead; Rustatio shows ready-to-paste client
configurations. In the Docker web UI, **Settings → AI Agents** shows the server
endpoint, setup snippets, and active and known clients (active means a request
within the last five minutes).
See
[docs/MCP.md](docs/MCP.md) for client configuration, available tools, torrent
upload options, and security notes.

## Usage

1. **Select Torrent**: choose your `.torrent` file
2. **Configure**: pick the client to emulate, set upload/download rates, port, and other options
3. **Start**: click Start to begin announcing
4. **Monitor**: watch live statistics and performance charts
5. **Stop**: click Stop when done

## Supported Clients

| Client | Bundled latest version |
|--------|------------------------|
| uTorrent | 3.6.0 |
| qBittorrent | 5.3.1 |
| Transmission | 4.1.4 |
| Deluge | 2.2.0 |
| BitTorrent | 7.11.0 |
| rTorrent | 0.16.28 |

Each client is emulated with its proper peer ID format, User-Agent header, HTTP protocol version, and query parameter ordering; older versions remain selectable in the UI.

Rustatio refreshes the client catalog from the `client-versions` branch when it starts and keeps the result cached for 24 hours. The refresh runs in the background, keeps the last known-good catalog when offline, and can be triggered manually from the client section. Existing instances keep their selected version until you choose the latest one.

## How It Works

1. **Torrent parsing**: reads the `.torrent` file and extracts the info hash and tracker URL
2. **Client spoofing**: generates authentic-looking peer IDs, keys, and headers for the selected client
3. **Stats simulation**: announces to the tracker with fake upload/download stats and re-announces at the tracker's interval

## Contributing

Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for project setup and workflow.

## License

MIT License - see [LICENSE](LICENSE) for details.

## Credits

- Inspired by [RatioMaster.NET](https://github.com/NikolayIT/RatioMaster.NET), reimagined in Rust with a simpler cross-platform UI
- Built with [Tauri](https://tauri.app/), [Svelte 5](https://svelte.dev/), [Tailwind CSS](https://tailwindcss.com/), and [shadcn-svelte](https://www.shadcn-svelte.com/)
