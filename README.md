<div align="center">
  <img src="assets/logo.svg" alt="TunnelDeck logo" width="144" height="144">
  <h1>TunnelDeck</h1>
  <p><strong>Connect your own MCP servers to cloud AI web apps</strong></p>
  <p>Local and trusted-LAN MCP connections, guided tunnel setup, economical diagnostics and manual web-client confirmation in one portable Windows app.</p>
  <p>
    <a href="https://github.com/lgg/mcp-tunnel-deck/releases/latest"><img src="assets/download.svg" alt="Download Windows x64 Portable" width="228" height="42"></a>
  </p>
  <p><a href="https://github.com/lgg/mcp-tunnel-deck/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/lgg/mcp-tunnel-deck?style=flat-square"></a> <img alt="Windows x64 portable" src="https://img.shields.io/badge/Windows-x64%20Portable-555?style=flat-square"></p>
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

### Desktop interface

TunnelDeck uses a frameless Tauri/WebView2 window with integrated window controls, a responsive sidebar, a compact transparent mini widget and a tray popup. The glass material uses Windows compositor blur where supported and in-document optical highlights; reduced transparency or an unavailable compositor keeps a clean solid surface. Click-through lets mouse clicks reach windows underneath the mini widget; restore interaction from the tray. See [desktop behavior and acceptance](docs/windows-shell.md).

## First launch on a clean Windows PC

Open **Welcome**, choose or skip each of the five MCP adapters, follow its official download links, refresh detection after installing prerequisites and check its actual endpoint. Only then configure the selected MCPs' linked tunnels using the OpenAI tunnel ID and runtime API key. The wizard keeps non-secret progress on disk; credentials stay in the local DPAPI vault. The dashboard groups local MCPs and linked tunnels; stopping a tunnel preserves the MCP, and the optional stop-pair policy is unchecked by default. BrowserOS can be monitored without closing its windows. See [the complete first-run procedure](docs/FIRST_RUN_0.6.3.md).

## Windows MCP (guided desktop access)

On the Windows PC or guest VM you intend to control, open **Welcome → Windows MCP**, or find Windows MCP under Recommended. Leave the executable blank to detect uvx or install the verified portable runtime; choose a working directory, approve dependency preparation, inspect real MCP tools, grant only the needed tools, save and start. Connect a separate authenticated tunnel or add the source to Router. See [Windows MCP setup and recovery](docs/windows-mcp.md).

## Hybrid Router (optional)

In **Welcome** or **Router**, add a native executable, verified local ZIP, pinned npm/uv package, Docker MCP Gateway profile, or authorized remote source. Review actual MCP tools before saving. Existing direct tunnels stay independent. The Router page installs the pinned native proxy, accepts an explicit source allowlist and connects through one authenticated tunnel; Docker is not required for native-only routing. See [hybrid setup, security and migration](docs/HYBRID_ROUTER.md) and [the reviewed source catalog](docs/hybrid-router-48-catalog.md).

## Overview

TunnelDeck brings local Model Context Protocol (MCP) services and their tunnel connections into a single control center. See what is running, distinguish local service health from tunnel readiness, start or stop managed processes, and investigate failures without juggling terminal windows.

The Black Liquid Glass theme uses pointer-driven fading highlights, custom metallic SVG icons and bounded optical filters on supported WebView2 dialogs. Windows compositor blur is requested for translucent auxiliary windows where available; it is not external-window optical displacement. Reduced-motion/transparency preferences and unsupported effects fall back without blocking controls.

The main dashboard, a compact always-on-top Mini View and a system tray panel give you three ways to manage the same infrastructure. Mini View and tray panel use separate Tauri webview windows. The mini is shown before the dashboard is hidden, and the power button requests normal controller shutdown. TunnelDeck is a bridge and diagnostic application, not an AI model or universal cloud connector.

## Features

| Area | What you can do |
| --- | --- |
| **Dashboard & tray** | Inspect status, start/stop/restart profiles, switch between the main window and native Mini View; use light or dark monochrome themes. |
| **MCP discovery** | Inspect loopback HTTP/SSE endpoints, metadata and capabilities; select a private LAN interface and check explicitly authorized URLs; add explicitly selected profiles. Optional authenticated probes and allowlisted STDIO-to-HTTP bridge. |
| **Tunnel providers** | Use OpenAI tunnel-client, Cloudflare, ngrok or a custom adapter. Keep externally managed services separate from processes owned by TunnelDeck. |
| **Recommended MCP** | Browse curated integrations, architecture-specific release assets, setup guides, prerequisites and local Docker MCP inventory. |
| **Process management** | Configure executable/arguments, shell commands, working directories, environment, dependencies and bounded recovery. |
| **Network guard** | Optionally permit managed starts only when observed public IP matches an approved address. |
| **Sessions & Relay** | Save checkpoints, export handoffs, explicitly configure bounded local runners and optional reviewed summaries; opt-in one-shot task scheduling. |
| **Local vault & updates** | Protect local secret references with Windows DPAPI and private data ACLs; check public stable releases, verify downloads, stage replacements and recover from failed startup. |

## Connect your MCP to a web AI client

1. In Profiles add an MCP, give it a name, choose this computer or another computer on your trusted LAN, and enter its HTTP/SSE URL with the correct port and path. LAN requires explicit authorization and a literal private IP. Configure the optional bearer secret in the local vault.
2. Commit the address or save; the lightweight inline protocol check runs once if automatic checks are enabled. Test MCP works manually even when they are off.
3. Add a tunnel for the MCP, select its provider and follow the setup guide. Start only the local agent; never expose an unauthenticated public MCP. OpenAI private tunnels are specific to ChatGPT. Generic HTTPS routes require independent authentication and product-specific support.
4. Test origin and, where available, the remote HTTPS MCP separately. After actually verifying the connection in the supported web app, mark the corresponding client checkbox. A changed connection or restart retains the mark but asks for reconfirmation.

Automatic MCP checks default to every 12 hours. Select Events only, 15 minutes, 1/6/12/24 hours or a custom interval (15 minutes to 365 days), choose event triggers or switch off automatic protocol checks entirely. Process, provider readiness and IP guard remain independent. LAN forwarding supports Streamable HTTP; legacy SSE inspection is supported, but a legacy LAN SSE tunnel needs a separately compatible secure route. See [provider and web setup](docs/tunnel-providers.md#cloud-ai-web-setup).

## Getting started

1. Download the latest **TunnelDeck-vX.Y.Z-windows-x64.zip** from [Releases](https://github.com/lgg/mcp-tunnel-deck/releases/latest).
2. Extract into a writable local NTFS directory and run **TunnelDeck.exe**. No installer or elevation is required.
3. Open **Welcome** and configure or skip the five built-in MCPs. Existing installations are detected again after prerequisite setup; enter a custom adb.exe path if platform-tools is outside PATH. No fake default profiles are created on a clean installation.
4. Save your profile configuration. Existing services start in observe-only mode; managed launch, tunnels, Relay and Windows autostart require explicit configuration.
5. Use the tray icon or Mini View to monitor your services without keeping the main dashboard open.

Windows requires the Microsoft Edge WebView2 Runtime (normally already present on Windows 10/11). If startup fails, the dialog reports the exact failed stage and the safe `startup-error.txt` location when available. Private folders keep data beside the executable. If the parent is writable by other users, TunnelDeck uses `%LOCALAPPDATA%\\TunnelDeck-Data\\<installation-key>` instead, shows the active data folder, and requires manual executable replacement at the same path. Existing adjacent data is never silently imported or deleted. Redirected and non-local paths remain unsupported. Before a manual update, close TunnelDeck and verify the release checksum. See [Windows acceptance & migration](docs/windows-acceptance.md) for existing tunnel profiles and troubleshooting.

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

Use **Updates** to check stable releases. This public repository supports automatic stable-release checks and verified downloads without a GitHub token. Manual downloads remain available. Existing settings are preserved during binary replacement; see [update and rollback](docs/update-and-migration.md).

## Development

Built with Rust, Tokio, Tauri 2, SQLite and the official MCP Rust SDK. The desktop interface uses Tauri 2 and bundled HTML/CSS/JavaScript with the system WebView2 runtime; no egui, WGPU or application-level DirectX 12 dependency.

```sh
cargo test --locked --target x86_64-pc-windows-msvc --release --all-targets --features test-fixtures
cargo build --locked --release --bin mcp-tunnel-deck # standalone development build only
```

Release automation runs on GitHub-hosted Windows x64 (`windows-2022`). One release-profile Cargo test invocation builds the integration-test executable and application; the exact resulting application is packaged once and subjected to native GUI and updater smoke tests. The verified ZIP is retained before GUI/updater tests. Independent jobs reuse compatible content and prior successful gates; the publication job consumes the same ZIP and checksum. No ordinary push, merge, documentation-only change, or tag requires another build. See [CI release policy](docs/ci-release-policy.md). Linux/macOS jobs are deferred.

## Support & contributions

Report reproducible bugs in [GitHub Issues](https://github.com/lgg/mcp-tunnel-deck/issues), including your Windows version, TunnelDeck version and the precise startup stage if relevant. Do not attach credentials, private URLs or vault files. For suspected security issues, contact the maintainer privately rather than publishing secrets. Contributions should include regression tests and keep platform-specific changes scoped. No license file is currently published; public visibility alone does not grant an open-source license.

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

### Guided setup and compact desktop

On first launch, follow Getting started to select/add a local MCP, verify the protocol, optionally configure an authorized tunnel and manually confirm each web client. You may skip or reopen it from the sidebar. The dashboard adapts to a compact window; Settings → Window & startup includes a compact-size action. Settings, Sessions, Relay and Diagnostics use separate tabs. Storage paths are collapsed, with copy/open actions. The mini and tray use separate translucent Tauri surfaces.

[Screen-by-screen UI/UX implementation and acceptance roadmap](docs/UX_REDESIGN_0.6.2.md).

On a fresh Windows installation without WebView2, install the [Microsoft Edge WebView2 Evergreen Runtime](https://developer.microsoft.com/microsoft-edge/webview2/#download-section); the native startup error dialog can open this page. In Mini View, drag anywhere except controls; triple-click or the shield button enables click-through. Use the tray panel to restore interaction. Click-through resets when leaving Mini View.
