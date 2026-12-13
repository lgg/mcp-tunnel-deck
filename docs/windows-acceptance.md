# Windows migration and acceptance

## Before changing existing tunnels

1. Extract the portable archive in a writable user-owned folder; compare the ZIP SHA-256 with the published .sha256 file. Launch as the same Windows account that will use the vault. No administrator rights are needed. Do not use a shared writeable directory.
2. Existing BrowserOS Neo and Mobile MCP remain untouched. Confirm their actual local ports; defaults are Neo 9010, Mobile MCP 9020, optional Relay 9030. In Profiles, choose Find existing tunnel profiles (read-only AppData YAML inventory) and add the desired profiles in observation mode. Confirm each actual MCP endpoint and health port. The usual health ports are 8080, 8081, 8082; never launch two clients on the same health port or against the same tunnel ID.
3. In Settings choose your existing official tunnel-client.exe or the managed mode; save while owned workloads are stopped. In Updates explicitly check/download the official binary if using managed mode. Enter existing Tunnel ID and API-key values in the vault locally, then reference their IDs in the selected managed profile. Imported YAML can have its own environment/file references: inspect them and remove unintended plaintext in the original file yourself. TunnelDeck does not rewrite it. Test doctor before handover. Never paste secrets into chat or logs.
4. Stop the old tunnel using its own controls, confirm its health listener is free, switch the imported profile to managed launch, save and start. Verify its actual control-plane readiness and a harmless MCP request. Repeat individually. Do not terminate externally observed processes from TunnelDeck. To revert, stop the owned process, switch to observe and start the original profile manually; original YAML is unchanged.
5. For optional IP guard, configure exact public IPv4/IPv6 allowlist and trusted HTTPS lookup. Test a disallowed VPN exit and an unavailable network; no managed workloads should start until an allowed result. Already-running workloads stay alive unless you opt into stop-on-mismatch. Observed IP is not proof VPN is off; routing may change between checks.
6. Relay is disabled by default. Enable only if needed. Configure exact local approved chat aliases and fixed messages in the Relay settings, leave dry-run enabled initially, then test a harmless probe. A successful send means observed submission, not completion of the chat response. Resolve an uncertain state manually, never automatically replay it. No arbitrary remote prompts, scripts, recursive scheduling or bypass of platform limits.

## Automated vs real machine checks

The release workflow tests Rust units and mock loopback MCP/health peers, builds the Windows executable, executes its self-check in a clean extracted folder and launches the GUI briefly. A mock success is not a real BrowserOS, Mobile MCP, OpenAI tunnel or VPN acceptance result. Record real results separately: actual tunnel readiness, stop/start/restart, reboot and tray, missing npx/ADB, IP changes and sleep/resume, multiple monitors and DPI, EN/RU layout, idle CPU and memory separate from children, updater/rollback, Relay probe and dry-run. Verify that raw keys, chat messages and child output are absent from diagnostic exports.

Streamable HTTP and legacy SSE use explicit loopback URLs and distinguish auth-required, unsupported, unknown, timeout and unreachable states. The app protects its data and logs with current-user/System ACLs; shared writable executable parents select a separate private per-user workspace in v0.6.1. Junctions and multiply linked files remain rejected for trusted data. Preserve and review existing data before any manual migration. Real-machine measurements and live interoperability remain manual acceptance in #26. A portable DPAPI vault is tied to the current Windows user; it is not a cross-machine export format. #12 remains roadmap.

## New catalog and checkpoint checks

- Recommended: verify upstream links, PATH evidence, Docker Toolkit profile inventory, actual MCP handshake and observe-only profile import are distinct. No automatic tunnel or install. Test Docker not installed, Toolkit disabled, and installed but disconnected server. STDIO and gateway authentication require supported configuration and are not inferred.
- Sessions: save a non-secret checkpoint, reload it, export handoff, verify quota waits, context exhaustion produces a handoff recommendation, uncertain state requires inspection and completion does not retry. This UI is a manual checkpoint foundation, not an unattended chat orchestrator. Optional reviewed provider drafts, token/cost ceilings, heartbeat and recovery are implemented; validate actual provider accounts and supported models separately.

## Dedicated Windows release runner

The release gate uses GitHub-hosted Windows x64 (windows-2022), an interactive desktop session (not Session 0), x64 MSVC Rust/Cargo and Git. The release gate uses disposable private directories and default/no live profiles; never point test fixtures at your production MCP configuration. Windows PowerShell 5.1 and built-in .NET ACL APIs are used without depending on the PowerShell Security module inherited from PowerShell 7. The publication stage uses GitHub API and the checked artifact, not Linux tools or a second compilation. The repository token is scoped by job. If publication fails, rerun only the failed publication job.

The Windows gate is implemented in `scripts/windows-release-gate.ps1`. The lightweight plan validates all release script syntax before Windows work. Preflight checks the open PR and functional build inputs, then creates a private fixture root. Cargo's integration test targets produce the ordinary executable for packaging. No build is repeated in publication. The runner user needs Rust/Cargo on PATH or in `%USERPROFILE%\.cargo\bin` and a working x64 MSVC build environment. The workflow never installs system dependencies or changes the runner account.

Process lifecycle regression fixtures separately verify dropping the supervisor, root-process crashes, dependency loss, explicit stop and cancellation of a session runner. Only the spawned job is terminated; the unrelated-process fixture verifies external processes are preserved.


## Trusted LAN, web clients and economical diagnostics (#28)

Record actual results, account type, provider version, transport and Windows build in #26. Do not treat source review or a mock fixture as live acceptance.

- [ ] Migrate an existing v0.3.4 local/observed/imported profile; confirm old data, DPAPI references, no automatic new public exposure and updater rollback behavior. Keep a backup of data/config.json before saving new schema fields; an older binary may not understand new settings.
- [ ] On a second trusted PC run a harmless Streamable HTTP MCP. Scope the firewall to TunnelDeck; verify local use remains working while the tunnel is active. Verify IPv4 and available ULA IPv6, invalid and unauthorized addresses, no remote process control; inspect legacy SSE where available.
- [ ] Test OpenAI private LAN binding, Cloudflare and ngrok independently using real authenticated provider routes; verify exact guarded origin, host/path mapping and credential separation. Record unsupported SSE/OAuth combinations honestly. Test Custom with a controlled trusted agent. Disable or stop the local agent and confirm the relay denies traffic.
- [ ] Observe the request count in a controlled MCP fixture: enter a valid endpoint, blur/Enter/save, change to invalid text, repeated unchanged focus, switch credential, rapid edits, manual Test. Check no per-keystroke requests or old results applied to changed address.
- [ ] Save each interval, including 33 hours and 3 days; disable automatic checks, use manual Test, toggle independent events, test sleep/wake and relevant network change; verify process readiness and IP Guard remain separate. Verify fresh protocol evidence is required for a new managed tunnel and a stale/unknown diagnostic cannot itself restart an owned process.
- [ ] Verify EN/RU profile cards, actual field focus, disabled/unknown/stale status and no confirmation dialogs. Confirm individual clients, restart app/tunnel/owned MCP or change auth/route, preserve stale mark and timestamp, reconfirm/revoke manually. Local or remote protocol success must not change user evidence.
- [ ] Verify public HTTPS remote Test on an authorized fixture (valid TLS, DNS-only public addresses, independent auth, no redirects) and blocked private address/DNS responses. Verify ChatGPT web, Gemini web and Claude web only with actual supported accounts; record unavailable plans/regions, no Grok web compatibility claim.
- [ ] Verify the actual Windows portable release archive and SHA-256, native shell, multi-monitor/DPI and update transactions. Physical/live checks remain separate from the automated release gate.

## v0.5.0 native-shell regression

Repeat the physical checklist in [Windows shell](windows-shell.md) on the previously affected PC. Verify that delayed dashboard restoration leaves native controls responsive and that explicit mini Exit works without Task Manager. Automated Win32 smoke does not replace physical input/GPU acceptance.

## v0.6.0 Tauri migration

Validate clean/migrated startup, portable cache isolation, all dashboard sections, manual and automatic MCP checks, saved drafts, web confirmations, vault, Relay, sessions, provider setup, updater and all native window transitions. No WGPU or DirectX command-line override is required. See [Windows desktop](windows-shell.md). Record physical results in #26.

## v0.6.1 shared-parent startup

- Launch from a normal private directory: verify existing adjacent data, DPAPI, automatic updater and GUI behavior.
- Launch the exact ZIP from a directory allowing Authenticated Users to modify it: verify the main window, mini, tray and Exit, active private data location and manual-update notice. Restart at the same path and verify settings and DPAPI remain accessible. Do not automatically import adjacent untrusted data.
- Keep the original application directory and private fallback directory backed up before migrating. Manual replacement at the same executable path reuses fallback data; copying the executable to a different directory intentionally selects a different workspace. Moving the original legacy folder into a private directory allows explicit review and recovery.
- Confirm the original failing machine can start without administrator rights; record the actual Windows build and path type in #26.

## v0.6.2 UX acceptance

Follow [the screen-by-screen UX roadmap](UX_REDESIGN_0.6.2.md). Verify both themes and EN/RU at minimum size, default size, maximized and different DPI; explicitly test real provider setup, mini transparency and mouse drag, storage Copy/Open, profile save/discard and no persistent startup message. Keep existing shared-parent and update checks.

## v0.8.2 — visual polish (#50)

- [ ] Windows 10 and 11: compare the main and mini window over a patterned desktop, verify native transparency/blur and solid fallback with OS transparency disabled, both themes, keyboard focus, resize edges, snap, minimize/restore, maximize/restore, native close-to-tray and guarded exit. Measure interactive/idle CPU and RAM; compare HomeRun and lgg.github.io references.
- [ ] At 640/660/760/900/1000 logical px, use sidebar collapse/expand, keyboard navigation and temporary hover expansion; verify no extra horizontal scroll, persistent preference, long RU/EN strings and responsive input/Browse layouts. Review dropdown and disclosure states and all pages visually.
- [ ] Mini: verify larger borderless controls, inline hover labels without native tooltip, all display options, click-through and recovery from tray, gestures and sustained idle. Tray: verify centered identity, taskbar each edge with auto-hide enabled/disabled, negative monitor coordinates, mixed DPI and panel resizing without clipping.
- [ ] Record real environment and screenshots without credentials or unrelated desktop content. The WebView2 CI screenshots are separate from physical compositor and mixed-monitor proof.
