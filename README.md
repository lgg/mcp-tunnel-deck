# MCP TunnelDeck

Private, personal Windows-first portable MCP infrastructure dashboard and task relay. First release candidate: v0.1.0. Windows x64 only. See [migration and acceptance](docs/windows-acceptance.md) and [implementation status](docs/implementation-status.md).

## Product decisions

- Rust core, Tokio, egui/eframe, official MCP Rust SDK where suitable, SQLite, platform abstractions. Windows x64 only for first release; no installer, mandatory service, admin rights, telemetry or startup registration by default.
- One application: dashboard, compact always-on-top optional widget, system tray; close to tray; explicit exit and stop policy. Monochrome light/dark ChatGPT-like styling, soft off-white text on dark backgrounds, grayscale status indicators with icons/text, aligned typography, consistent spacing, DPI/multi-monitor support.
- Extensibility: versioned typed interfaces for MCP launch/discovery, tunnel providers, health checks, diagnostics/log parsers, IP providers, vault and platform operations. Declarative JSON/TOML adapters for common commands/probes without recompilation; compiled Rust modules for advanced logic. No arbitrary downloaded plugin code. Locale JSON catalogs (en/ru initially), stable keys, system locale/fallback, validation and layout for longer text.
- Manage existing MCP endpoints or explicitly configured process commands, not install MCP packages. Support EXE, CMD, PowerShell, npx/Node, Python, Docker CLI, working directory, arguments, env, dependencies, health checks. Inspect prerequisites and show actionable errors. External observation never terminates processes not owned by the app. BrowserOS Neo and Mobile MCP first-class profiles.
- Optional Windows startup plus optional public-IP allowlist guard; fail closed and wait before any managed workload starts when enabled. Use explicit approved exact IPv4/IPv6 addresses, trusted HTTPS IP check, bounded retries and visible waiting status. No silent bypass, no secrets sent to IP service. Recheck on network change and before restarts; document limitations (observed egress IP is not proof VPN is off). On mismatch while already running, block new managed starts by default; optionally stop owned tunnel connections/workloads safely if the user enables that stricter policy. Never kill external processes. Provide explicit policy and clear UI. 
- Official tunnel-client: external/observe-only vs app-managed mode, explicit binary path or verified official acquisition, version/health/doctor, update with rollback, profile import with review. Existing profiles must not be overwritten or duplicated; distinguish local endpoint health from remote tunnel status.
- Task Relay is integrated, off by default. Preserve all seven v0.1.0 MCP tools and durable queue semantics; local UI to configure allowed chat targets, fixed messages, dry-run, budgets, pause/cancel/history/manual uncertain resolution. Only explicit one-shot scheduling, no self-rescheduling, no arbitrary prompts or bypass of platform limits. Reference: https://github.com/lgg/mcp-task-relay-for-browser-neo/tree/v0.1.0 . Validate real BrowserOS protocol independently; no claims of live verification without it.
- Secret provider abstraction: Windows DPAPI current-user scope, no Windows Hello requirement; secret values masked, excluded from logging/export/config/Git. Do not access Chrome's private password store; no supported integration assumed. Future macOS Keychain and encrypted cross-machine export/import are roadmap, not first-release scope. Official client may maintain its own config; document and minimize plaintext exposure.
- App self-update from private GitHub Releases: check, review, manual confirmation, authenticated access using supported mechanism (no embedded PAT, no collection of browser cookies), download/checksum/rollback; offline use supported. Private repo authentication failure is explicit; manual download fallback.
- CI: code first, no CI on ordinary pushes, one final release workflow after implementation/review; fix any actual failures and rerun as needed. Publish Windows x64 portable ZIP plus SHA-256 to private Releases only after tests pass. No secrets or real machine settings in repository or artifacts.

## Release gate

Implement and review all first-release issues, unit and integration tests (fake MCP, fake tunnel, IP mismatch, sleep/recovery, queue persistence), Windows build and smoke checks, clean portable launch, usable UI. Document migration of existing BrowserOS Neo (9010/8080), Mobile MCP (9020/8081), optional Relay (9030/8082) with local endpoints configurable. Provide rollback steps and distinguish automated mock verification from real-machine acceptance. Actual existing tunnel credentials and live acceptance remain user-local; do not request credentials in chat.

## Implementation backlog

First-release issues [#1–#11](https://github.com/lgg/mcp-tunnel-deck/issues) are the implementation contract; [#12](https://github.com/lgg/mcp-tunnel-deck/issues/12) is deferred. Work through dependencies: architecture → vault/lifecycle/supervisor → tunnel/discovery/relay → UI/diagnostics/updater → release gate. Keep a single development branch/PR; do not trigger intermediate CI. Mark issues complete only with evidence, not merely stubs. Preserve existing tunnel configuration until explicit migration confirmation; do not alter the old relay repository.

## Getting started

Download the Windows x64 portable ZIP from [private Releases](https://github.com/lgg/mcp-tunnel-deck/releases) when the release gate has passed. Extract to a writable user-owned directory, run `TunnelDeck.exe`. No installer, services or elevation. Existing services default to observe mode; enable autostart only after reviewing their commands and optionally setting an IP allowlist. Settings, DPAPI ciphertext, Relay queue and logs live beside the executable. Do not copy these folders into Git.

Private GitHub update checks require a user-provided fine-grained read-only token scoped to this repository (Contents: read). Enter it locally into the vault under `github-release-token`; no token is required for offline operation. External tunnel-client installations are never automatically replaced. The managed client is downloaded from official OpenAI GitHub Releases and verified against GitHub's published asset digest.

Build locally: `cargo test --all-targets`, `cargo build --release`. The release workflow is deliberately opt-in (manual or the initial dedicated release-workflow commit), not a build on normal pushes.

## Recommended MCP and session continuity

[Recommended MCP catalog (#14)](https://github.com/lgg/mcp-tunnel-deck/issues/14) is a bundled, searchable first pass with eight upstream entries. Installation guides, OS instructions, GitHub releases, direct official BrowserOS Windows installer link, PATH prerequisites, read-only Docker MCP Toolkit profile inventory and explicit loopback MCP inspection are separate. Adding a profile is observe-only and never creates a tunnel. STDIO-only servers need an explicitly configured compatible client/gateway; Docker Toolkit inventory is not proof an individual server is enabled or authenticated. No automatic package installation.

[Session continuity (#15)](https://github.com/lgg/mcp-tunnel-deck/issues/15) starts with a deterministic local checkpoint editor and handoff export (`data/checkpoint.json`, `data/handoff.md`). Store non-secret project context, branch/commit, goals, constraints, results and remaining work. The state machine distinguishes transient failure, exhausted context, quota, approval, uncertainty and completion; it does not dispatch tasks or automatically send chat messages. Full supervised recovery through documented supported APIs and [optional AI summarization providers (#16)](https://github.com/lgg/mcp-tunnel-deck/issues/16) remain open. Quotas require waiting for capacity; no automatic limit bypass. [Release stabilization (#17)](https://github.com/lgg/mcp-tunnel-deck/issues/17) tracks Windows verification. #12 remains deferred.

## Extended first release candidate

The first unpublished release candidate now adds multiple independent development sessions, explicit runner status ingestion, optional reviewed handoff providers, and Docker profile-specific local STDIO verification. See [continuity and Docker](docs/continuity-and-docker.md). Includes an explicit bounded local runner protocol. A fresh Windows verification pass is required before release.

## Protocol compatibility follow-up

The protocol-audit branch adds loopback legacy SSE inspection (use a URL ending in /sse), authenticated Streamable HTTP inspection through a saved profile's vault reference, and an opt-in tools-only [STDIO → HTTP adapter](docs/stdio-bridge.md). These changes are not in the currently running v0.1.0 release candidate build. The branch requires its own Windows verification. No automatic tunnel or package install is performed.

### User catalog extensions

Place one recommendation JSON object per file in data/catalog/ (copy the shape from catalog/recommended.json), with a unique ID and HTTPS documentation/source links. Refresh the Recommended page to load extensions. Custom entries cannot claim an official direct installer URL; they are descriptive and cannot install or run commands automatically. Duplicate IDs or malformed extensions are rejected.

Runner configuration is stored per session in runner-settings.json. Arguments and working directory are plain local settings: never put credentials in command-line arguments. The runner must obtain its credentials through its own supported local authentication.

## Current published version and next release

[v0.1.0 Windows x64 Portable](https://github.com/lgg/mcp-tunnel-deck/releases/tag/v0.1.0) is published. Windows automated tests, compile, portable preflight, three-frame GUI smoke and publication passed in [run 48521395114](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48521395114). Real-machine acceptance remains distinct. This branch prepares v0.2.0 with authenticated SSE, allowlisted STDIO bridge, per-session runner settings, custom catalog entries and explicit Codex CLI resume. Its changes must pass their own final Windows gate before release. See docs/continuity-and-docker.md and docs/stdio-bridge.md.

## v0.3.0: multiple providers and redesigned Windows surfaces

See [provider architecture and setup](docs/tunnel-providers.md). OpenAI, Cloudflare, ngrok and Custom coexist; Gemini CLI configuration can be copied without credentials. A new black theme, grouped settings, separate translucent Mini View and custom tray popover follow HomeRun's behavior while retaining monochrome styling. Existing v0.2.0 OpenAI profile data stays compatible. No automatic public exposure or unverified remote access claim.

## Updating and migrating existing profiles

See [update transaction and migration acceptance](docs/update-and-migration.md). The v0.3.1 candidate includes recovery fencing, embedded runtime assets, safe observed import, version-specific staging and restart continuity. Real-machine verification is required. v0.3.0 is a published stable release; the v0.3.1 update/rollback fixtures must pass a separate release gate.

## v0.3.2 lifecycle hardening

IP authorization now expires using observation time and two clocks, rather than a controller delivery timestamp. Relay checks its own lease immediately before dispatch; diagnostics are single-flight and bounded. These follow-up changes require the v0.3.2 final Windows gate. v0.3.1 remains a published, verified stable release.

## Windows Mini View and tray

See [Windows shell behavior and acceptance](docs/windows-shell.md). The v0.3.2 candidate replaces the synchronous egui auxiliary windows with independently handled native Windows windows, while retaining the main egui application. It must pass the new hidden-root native interaction test before release.
