# Changelog

## v0.8.3 — guided Windows MCP setup (#40)

- Verified pinned portable uv/uvx bootstrap when no runtime is detected; preflight installs Python 3.14 and Windows MCP 0.9.1 dependencies after explicit approval, without modifying global PATH.
- Windows MCP is a native managed source with explicit STDIO transport, desktop ownership control enabled, exact tool review and authenticated loopback bridge; reuse direct or Router tunnel configuration.
- Guided default working folder, searchable catalog entry and in-place recipe preparation/repair retaining source identity and linked routes; shared lifecycle and history remain in use.
- Real upstream package metadata/bridge integration gate added. Physical/VM desktop input and account acceptance remain distinct from automated metadata verification.

## v0.8.2 — Liquid Glass, desktop UX and build-once release pipeline

- Frameless main window with integrated minimize, maximize/restore and close controls; native dragging, existing close-to-tray semantics and restored geometry persistence.
- Native Windows blur with a readable solid fallback, shared pointer-responsive highlights and bounded in-document optical bevels for panels and selection popups. Desktop refraction is not simulated by a CSS-only effect.
- Mini widget larger borderless icons, header-contained help, clear click-through state and centered tray branding. Tray popup uses actual physical tray bounds, taskbar edge, monitor work area and target DPI.
- Responsive sidebar with animated collapse/hover expansion, controlled scrollbars and restored Hide to tray glyph. Accessible glass listboxes, refined disclosure animations and aligned input/Browse controls across all pages.
- Expanded native GUI and viewport regression gates, plus isolated WebView2 screenshot artifacts. Physical Windows compositor, mixed-DPI/auto-hide behavior and owner visual acceptance remain separately verifiable (#26, #50).

- Constrained field, catalog, and nested grid tracks for compact windows; long selector labels no longer determine page width. Popup position, keyboard focus, scroll and dynamic disabled states share the same data source.
- Build-once CI: independent Cargo, GUI, updater and publish jobs, persistent verified ZIP, content-based reuse across documentation-only commits and merges. No duplicate post-merge build.

## v0.8.0 — Hybrid MCP Router

- Optional native pinned mcp-proxy aggregation of reviewed local, Docker Gateway and authorized remote MCP sources through one authenticated tunnel; independent direct routes remain supported.
- Guided source setup for existing native executables, verified ZIP imports, exact npm/uv packages, five optional pinned recipes, Docker profile/catalog actions and legacy SSE adaptation.
- Explicit tool grants and namespaces, guarded ingress and upstream credentials, public DNS checks, Windows listener ownership and live IP authorization.
- Reviewed route migration, reversible retirement of old direct tunnels, five-entry launch history, side-by-side installation repair and protected removal.
- Grouped Router interface, source status and events, EN/RU setup and expanded real-binary protocol/GUI verification gates. See [setup and limitations](docs/HYBRID_ROUTER.md). Physical/account acceptance remains separate (#26).

## v0.7.2 — Transactional reliability and bounded process stops

- Fence Relay queue admission and worker claims during settings changes; query actual running work and prioritize outstanding jobs.
- Return an explicit rejection while startup is held; avoid waiting on a busy queue mutex for status snapshots.
- Preserve immutable session write snapshots and atomically switch session controls after loading metadata.
- Bind handoff sending to the exact reviewed preview token and manual web evidence to the configuration revision.
- Terminate owned processes in dependency order and await root exits concurrently during bulk stops, updates and configuration replacement.
- Add regression coverage; physical/live acceptance remains separate (#26).

## v0.7.1 — Runtime and asynchronous workflow reliability

- Preserve newer drafts during autosave acknowledgement and avoid false external-change conflicts.
- Fence locally reviewed Relay jobs to the saved configuration revision; discard stale provider and session results.
- Cancel superseded endpoint inspections; validate LAN host bits using the selected interface prefix and deduplicate equivalent targets.
- Bound disclosure state, avoid unsupported glass work and repeated visibility handlers, reduce idle queue database churn, and avoid rebuilding unaffected profile health controls on unrelated probes.
- Add regression coverage for these source findings; physical desktop and live connector acceptance remain separate (#26).

## v0.7.0 — Black Liquid Glass and guided setup recovery

- Adopt the approved deep-black glass direction, custom metallic SVG icons, cursor-driven highlights and fading, bounded optical displacement for dialogs, and native translucent auxiliary window effects where supported. No static glare wallpaper or continuous animation loop.
- Refine centered onboarding, adapter status/progress, explicit skips, saved draft recovery and safe setup reset. Use asynchronous application dialogs; restore focus and preserve edits across live updates.
- Review configuration impacts before applying changes; preserve unaffected processes, external browser windows and manual stop intent. Distinguish queued requests from confirmed process state.
- Add native tray controls, widget interaction recovery, adaptive auxiliary sizing, widget preferences, collapsible sidebar, paired profile dashboard and separate app/client update views.
- Improve diagnostics, Relay scheduling, sessions, catalog, settings, and explicit Mobile MCP endpoint repair. Use native TCP listener enumeration and selected private LAN interfaces for authorized exact endpoints.
- Preserve security controls, local DPAPI credentials, safe release verification and rollback. Add regression tests and rendered WebView2 checks. Physical GPU performance, actual device/connector/account acceptance and optical distortion of external desktop windows are not established by automated tests; desktop compositor blur and internal refraction are distinct.

## v0.6.5 — Clean-install recovery and floating widget

- Make the entire non-interactive mini widget draggable; retain translucent styling, position persistence and always-on-top. Triple-click or use the shield to enable native click-through; restore interaction from the tray. Reset click-through when leaving Mini View.
- Offer the official WebView2 runtime download when desktop initialization fails at that stage on a fresh Windows installation.
- Preserve non-secret onboarding draft paths, endpoints, ports and supervision preferences across restarts. Remove only newly created, inactive, unreferenced observation placeholders when explicitly skipped.
- Preserve credentials across redraws only within the same tunnel form; create independent DPAPI references before saving configuration. Never persist credentials in setup progress.
- Serialize wizard configuration mutations without blocking the runtime; cancel obsolete readiness watchers and metadata checks. Keep start targets and supervision preferences bound to the confirmed operation. Skip-all clears only wizard-owned unconfigured observations. Reconfigure BrowserOS monitoring without closing the browser.
- Avoid redundant auxiliary confirmation serialization, metric repaint and duplicate click-through toggles.
- Add gesture, tray recovery, credential, resume and incremental configuration regression coverage. Live device and account acceptance remains separate.

## v0.6.4 — Streamlined clean Windows setup

- Welcome now resolves the newest matching BrowserOS Neo x64 installer from official stable release assets, including namespaced tags and four-part versions. Ambiguous assets fall back to the official release page.
- Fresh runtime detection and Node/npm/NPX version checks work after installing prerequisites without restarting TunnelDeck. Preserve the selected installed runtime when reopening managed setup.
- Configure Android platform-tools with a selected absolute adb.exe path, and use that same validated path for device checks and managed launch/bridge configuration.
- Add official links for all five adapters, complete the recommended catalog, and prevent accidental reuse of unrelated profiles on matching endpoints.
- Resume MCP process control from the tunnel step; expose a detected tunnel-client directly in Welcome. Show tracked running process counts separately from verified MCP and tunnel readiness.
- Keep explicit opt-in forced MCP shutdown off by default. Ordinary tunnel stop continues to preserve the associated MCP.
- Add regression assertions and rendered control checks; verify the exact portable build before publishing. Physical device and live account validation remain separate.

## v0.6.3 — Clean-install workflow and MCP/tunnel pairs

- Start from an empty configuration on a fresh install; Welcome guides five selectable MCPs first, then one linked tunnel at a time. Persist non-secret progress across restarts and allow skipping either stage.
- Detect BrowserOS Neo, Node/npm/NPX, ADB, uvx and tunnel-client using current Windows paths; provide official installer links and refresh discovery without restarting the app.
- Manage Mobile MCP and us-all via loopback HTTP; use an authenticated, explicit tool-allowlisted local bridge for minhalvp and Desktop Commander.
- Monitor a selected BrowserOS executable in the current Windows session without taking ownership or closing it by default. Explicit restart and opt-in pair stop target the selected executable.
- Group MCPs with linked tunnels; independent start/stop/restart and pair-stop preference (off by default). Preserve unrelated running MCPs when adding local profiles or selecting/installing a client.
- Separate local handshake, provider readiness and user-confirmed web access; use DPAPI references for credentials and verify the official client archive, including reuse of an already-installed version.
- Expand regression coverage to 72 rendered desktop states, persistent setup progress, process ownership and incremental configuration changes. Live devices and OpenAI account acceptance remain manual checks.


## v0.6.2 — Guided setup and complete desktop UI refresh

- Compact responsive monochrome dashboard with icon navigation and window actions, centered status counts, readable profile actions and no permanent startup message.
- HomeRun-inspired native transparent Mini View and tray; short metric labels, keyboard-accessible controls and saved positioning.
- First-run setup guides a local MCP profile, real protocol test, optional provider configuration and explicitly confirmed web clients. OpenAI setup can use an existing verified client and local DPAPI references; no automatic public exposure or tool execution.
- Tabbed settings, sessions, task Relay and diagnostics; clearer recommended/discovery cards and application/client update status.
- Storage location is collapsed by default with copy and Explorer actions restricted to the active data directory. Keep v0.6.1 private-storage fallback and updater policy intact.
- Gate the exact Windows portable binary on rendered compact Russian/dark and standard English/light views, mini/tray fit, persistent setup marker, previous shared-parent and updater checks.

## v0.6.1 — Safe startup from shared Windows folders

- Select a stable private per-user workspace when the portable parent is writable by other users; keep ordinary private portable layouts unchanged.
- Keep existing untrusted adjacent data untouched, show its presence and the active data directory, and use the same storage for the bridge and desktop.
- Keep managed client updates and release checks available. Automatic application replacement remains restricted to private portable folders; use manual verified updates at the same executable path in fallback mode.
- Exercise shared-parent startup and storage reuse without relaxing ACL or updater regression tests.

## v0.6.0 — Tauri desktop migration

- Replace egui/eframe, WGPU and the custom Win32 shell with Tauri 2 and bundled local WebView2 views, matching the HomeRun architecture.
- Preserve Rust MCP, tunnel, Relay, session, runner, vault and verified updater functionality and portable data format.
- Isolate WebView2 cache, preserve private directory validation, and report real startup stage and errors.
- Exercise frontend IPC window transitions and clean exit on the exact packaged Windows executable.

## v0.5.0 — Responsive native shell and public Windows release

- Isolate Explorer tray operations and geometry persistence from native input; bound command queues and coalesce drag movement.
- Keep the mini available until a new root frame acknowledges restoration; recover the root when the shell heartbeat stops, and provide explicit mini Exit with controller shutdown fallback.
- Exercise three hidden-root cycles with delayed root rendering, canceled input and native tray exit using the same portable executable.
- Replace modal mini-window dragging and cross-thread foreground/repaint interactions with captured native input and asynchronous root-window signaling.
- Revoke LAN exposure on detected route changes; invalidate case-insensitive secret references and superseded draft checks.
- Refresh expired launch prerequisites with bounded retry intervals; distinguish authenticated non-MCP responses from authorization failures and age mini status.
- Check and download public stable releases without a token. Use GitHub-hosted Windows x64 for the single portable release gate and prune integrated staging branches safely.

## v0.4.0 — Trusted LAN MCP and cloud web connection workflow

- Add explicit local/trusted-LAN origin selection and validated HTTP/SSE diagnostics; protect LAN boundaries without remote process management or automatic public exposure.
- Guarded loopback Streamable HTTP relay for managed LAN tunnel adapters, reviewed external provider route mapping and explicit public HTTPS protocol checks with pinned DNS and separate credentials.
- Replace frequent MCP handshake polling with a configurable scheduler: default 12 hours, event-only, presets, custom intervals, auto-off and manual Test MCP. Keep operational readiness and IP Guard separate.
- Per-client manual web confirmation with durable timestamps, staleness, inline reconfirm/revoke, and independent MCP/provider/remote status. Product-specific web setup guidance, no automatic AI calls.
- English/Russian workflow and acceptance documentation; new boundary, queue, draft and confirmation fixtures. Legacy SSE LAN relay/OAuth rewriting and real provider/account acceptance are not implied; see #26.

## v0.3.4 — Windows reliability and session continuity

- Versioned launch, protocol, health, profile and catalog contracts; preserve authenticated, unsupported, unknown, timed-out and unreachable MCP states.
- Private Windows data/vault ACLs, reject shared writable parents, redirected paths and multiply linked files; preserve existing same-user DPAPI data.
- Owned process-tree recovery and mock tunnel-client integration, redacted diagnostic export, verified release downloads and failed-stage cleanup.
- Resolve architecture-specific assets from curated upstream releases; distinguish local configuration, executable and protocol evidence.
- Durable runner history, heartbeat, interrupted-run reconciliation, explicit dry-run and pause/resume at safe dispatch boundaries.
- Reviewed structured AI handoff drafts with explicit provider selection, token/cost ceilings, OpenAI Responses token count and continuation, and no automatic retry/fallback.
- Expanded Windows automated fixtures; physical and live acceptance remains #26, other platforms remain #12.

## v0.3.3 — desktop interaction and configuration reliability

- Native Mini View and tray: mouse capture, cancellation, keyboard focus, acknowledged root restoration and bounded message processing.
- Persistent profile and runner JSON drafts; invalid input blocks saving and updating. Explicit save or discard before session switches.
- Harden local configuration, session-state validation and locale loading; add regression tests.
- Consolidate development and release-recovery branch history, refresh the product documentation and brand mark, and use one exact-source release gate.

## v0.3.2 — native Windows shell, lifecycle and diagnostics

- Replace frozen synchronous Mini View with independent native translucent Windows widget and tray; explicit Main/Mini/Hide/Quit, DPI and position recovery, real hidden-root interaction smoke.
- Refine black main theme, forms/navigation and Windows UI language selection; save display-only preferences without stopping workloads.

- Time-limited IP authorizations with actual observation timestamps, sleep/clock-change invalidation, per-launch freshness and independent Relay dispatch checks.
- Single-flight diagnostics fenced against config and updates, bounded diagnostic subprocess output, immediate Relay revocation on stop.
- LF checkout for lockfile and automation sources to avoid cross-platform publication mismatch.
- Windows automated release gate completed; see release v0.3.2.

## v0.3.1 — update continuity and migration

- Discovery prioritizes saved endpoints, expires stale health samples, reports process ID and capabilities. Bounded vault reads and regular-file validation.
- Noninteractive updater failure handling, verified PE sanity checks, bounded child termination and legacy readiness handshake fencing.

- Transaction lock, verified backup, atomic executable swap, interrupted-update acknowledgement and one-shot managed profile restoration behind IP checks.
- Explicit staged release version, retryable isolated staging, embedded current runtime assets and custom override directories.
- Safe bulk observed import, linked tunnel creation, profile cards and update regression fixtures.
- Windows end-to-end update/rollback fixtures, including failed/hung valid executables and malformed PE rejection; see release v0.3.1.

## v0.3.0

- Per-profile tunnel provider abstraction with OpenAI compatibility, externally managed Cloudflare and ngrok, and configurable custom command adapter.
- Gemini CLI local MCP configuration export.
- True black monochrome theme, grouped settings, wider form controls and card-based dashboard.
- Independent translucent Mini View, position recovery, custom tray panel and dynamic monochrome tray status.
- Multi-viewport Windows smoke test and provider regression tests; real desktop and provider acceptance remains to be verified.

## v0.2.0 — release candidate

- Legacy SSE and authenticated Streamable HTTP/SSE probing; same-origin restrictions and accurate incomplete metadata.
- Opt-in local STDIO-to-HTTP tools bridge with explicit allowlist, vault token, persistent uncertainty marker and no automatic tunneling.
- Per-session runner settings and safe terminal replay checks, opt-in stop on IP mismatch, isolated JSON editing.
- User-authored JSON catalog extensions; explicit Codex CLI new/resume setup, durable thread ID and conservative JSONL turn verification.
- Additional protocol, authorization, persistence and parser regression fixtures. Subject to new Windows build and real-machine acceptance.

## v0.1.0 — published

- Windows x64 portable Rust dashboard, tray and compact view; monochrome EN/RU UI.
- IP-gated process supervision, existing tunnel profiles and official tunnel-client management; discovery, Relay and DPAPI.
- Recommended MCP catalog, Docker profile inventory and opt-in local STDIO probe; multiple checkpoints, bounded local runner and reviewed optional handoff model providers.
- Verified update staging, diagnostic export, DirectX-capable rendering and portable GUI smoke.
- Published after passing Windows automated tests, release build, portable preflight and GUI smoke: https://github.com/lgg/mcp-tunnel-deck/releases/tag/v0.1.0.
