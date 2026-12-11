<div align="center">
  <img src="assets/logo.svg" alt="TunnelDeck logo" width="144" height="144">
  <h1>TunnelDeck</h1>
  <p><strong>One desktop for your local MCP infrastructure</strong></p>
  <p>Manage MCP servers, tunnels, health checks and development sessions from a portable Windows application.</p>
  <p>
    <a href="https://github.com/lgg/mcp-tunnel-deck/releases/latest"><img src="assets/download.svg" alt="Download Windows x64 Portable" width="228" height="42"></a>
  </p>
  <p>
    <a href="#getting-started">Getting started</a> ·
    <a href="CHANGELOG.md">Changelog</a> ·
    <a href="README.ru.md">Русский</a>
  </p>
  <table>
    <tr><th>Windows 10 / 11</th><th>macOS</th><th>Ubuntu</th></tr>
    <tr><td>✅ x64 Portable</td><td>🕒 Planned</td><td>🕒 Planned</td></tr>
  </table>
</div>

---

## Overview

TunnelDeck brings local Model Context Protocol (MCP) services and their tunnel connections into a single control center. See what is running, distinguish local service health from tunnel readiness, start or stop managed processes, and investigate failures without juggling terminal windows.

The main dashboard, a compact always-on-top Mini View and a system tray panel give you three ways to manage the same infrastructure.

## Features

| Area | What you can do |
| --- | --- |
| **Dashboard & tray** | Inspect status, start/stop/restart profiles, switch between the main window and native Mini View; use light or dark monochrome themes. |
| **MCP discovery** | Inspect loopback HTTP/SSE endpoints, metadata and capabilities; add explicitly selected profiles. Optional authenticated probes and allowlisted STDIO-to-HTTP bridge. |
| **Tunnel providers** | Use OpenAI tunnel-client, Cloudflare, ngrok or a custom adapter. Keep externally managed services separate from processes owned by TunnelDeck. |
| **Recommended MCP** | Browse curated integrations, architecture-specific release assets, setup guides, prerequisites and local Docker MCP inventory. |
| **Process management** | Configure executable/arguments, shell commands, working directories, environment, dependencies and bounded recovery. |
| **Network guard** | Optionally permit managed starts only when observed public IP matches an approved address. |
| **Sessions & Relay** | Save checkpoints, export handoffs, explicitly configure bounded local runners and optional reviewed summaries; opt-in one-shot task scheduling. |
| **Local vault & updates** | Protect local secret references with Windows DPAPI and private data ACLs; check private releases, verify downloads, stage replacements and recover from failed startup. |

## Getting started

1. Download the latest **TunnelDeck-vX.Y.Z-windows-x64.zip** from [Releases](https://github.com/lgg/mcp-tunnel-deck/releases/latest).
2. Extract into a private, user-owned writable local NTFS directory and run **TunnelDeck.exe**. No installer or elevation is required.
3. Review the default BrowserOS Neo and Mobile MCP profiles in **Profiles**, or use **Discovery** to inspect your existing services.
4. Save your profile configuration. Existing services start in observe-only mode; managed launch, tunnels, Relay and Windows autostart require explicit configuration.
5. Use the tray icon or Mini View to monitor your services without keeping the main dashboard open.

If DirectX initialization fails, start with `TunnelDeck.exe --renderer glow`. See [Windows acceptance & migration](docs/windows-acceptance.md) for existing tunnel profiles and troubleshooting.

### Tunnel providers

| Provider | Integration |
| --- | --- |
| OpenAI | Existing profile import, external or app-managed official tunnel-client |
| Cloudflare | Explicitly configured external client / tunnel |
| ngrok | Explicitly configured agent and profile |
| Custom | User-configured executable and local readiness endpoint |

See [provider setup](docs/tunnel-providers.md), [STDIO bridge](docs/stdio-bridge.md) and [session continuity](docs/continuity-and-docker.md).

## Privacy and control

- Local data stays beside the executable in `data/`; the application does not require telemetry or admin rights.
- Credentials are entered locally, not committed to Git. Windows DPAPI is tied to the current Windows user.
- Discovery is loopback-only and does not execute discovered tools, install software, or create tunnels automatically.
- The optional IP guard checks observed egress addresses; it is not proof that a VPN is off.
- Session recovery respects usage limits and uncertain external side effects. External AI summaries require an explicitly configured provider and reviewed input.

## Updating

Use **Updates** to check stable releases. Because this repository is private, automatic release checks require a locally stored, repository-scoped GitHub token with Contents: read. Manual downloads remain available. Existing settings are preserved during binary replacement; see [update and rollback](docs/update-and-migration.md).

## Development

Built with Rust, Tokio, egui/eframe, SQLite and the official MCP Rust SDK. Windows native auxiliary windows are independent of the main renderer.

```sh
cargo test --locked --target x86_64-pc-windows-msvc --release --all-targets --features test-fixtures
cargo build --locked --release --bin mcp-tunnel-deck # standalone development build only
```

Release automation runs only on the dedicated Windows x64 self-hosted runner (`mcp-tunnel-deck-runner-ci`). One release-profile Cargo test invocation builds the integration-test executable and application; the exact resulting application is packaged once and subjected to native GUI and updater smoke tests. The publication job consumes the verified ZIP and checksum without recompiling or retesting. No ordinary push, merge, or tag triggers another build. Linux/macOS jobs are deferred.

## Documentation

- [Windows migration and acceptance](docs/windows-acceptance.md)
- [Native Mini View and tray](docs/windows-shell.md)
- [Tunnel providers](docs/tunnel-providers.md)
- [Session continuity and Docker](docs/continuity-and-docker.md)
- [Update and recovery](docs/update-and-migration.md)
- [Roadmap and open acceptance](docs/roadmap.md)
- [Development history](docs/implementation-status.md)

The supported distribution is Windows x64 Portable. Physical multi-monitor, live provider handover and actual cross-version upgrade are separate acceptance checks; macOS/Linux distribution and encrypted cross-machine migration remain roadmap work. See [Issues](https://github.com/lgg/mcp-tunnel-deck/issues).

<div align="center"><sub>Local infrastructure. Clear status. Explicit control.</sub></div>
