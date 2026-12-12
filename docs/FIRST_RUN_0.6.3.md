# Первый запуск / clean-install acceptance — v0.6.5+

The filename is retained for existing documentation links.

1. Download the Windows x64 Portable ZIP from Releases, extract and run TunnelDeck.exe. The first launch starts with no configured profiles. Existing configuration and DPAPI vault are preserved.
2. Open Welcome. Configure or skip each MCP. Links open official installers/download pages, with no silent installation or elevation. Install prerequisites, then use Refresh detection and Check installed versions. Detection reads updated Windows PATH, including registry values; the wizard stores its non-secret step and selected IDs. Closing and reopening resumes the saved step.
3. BrowserOS Neo: use the Windows installer action (selects the newest matching stable installer), or [official releases](https://github.com/browseros-ai/BrowserOS/releases). Select the installed executable and paste the actual MCP URL shown in BrowserOS. Monitor an existing instance or start it. Restart is explicit; automatic restart when the monitored process disappears is configurable. Default stop/exit does not kill BrowserOS. The selected path and current Windows session are checked.
4. Mobile MCP: install [Node.js](https://nodejs.org/en/download) (20+) with npm/NPX, and [ADB platform-tools](https://developer.android.com/tools/releases/platform-tools) for Android. Check devices, confirm package launch. The pinned command is Node + npx-cli.js -y @mobilenext/mobile-mcp@1.0.21 --listen 127.0.0.1:9020 (port editable).
5. Android MCP us-all: Node.js 22+, NPX and ADB. Pinned @us-all/android-mcp@1.14.4 with MCP_TRANSPORT=http, loopback bind and token stored in DPAPI. Write/shell disabled by default.
6. Android MCP minhalvp: [uv/uvx](https://docs.astral.sh/uv/getting-started/installation/) and ADB. Pinned uvx mcp-server-android==0.3.1 via an authenticated loopback STDIO bridge. Preview tool metadata, then explicitly select allowed tools.
7. Desktop Commander: Node.js 22.12+, NPX. Pinned @wonderwhy-er/desktop-commander@0.3.6 --no-onboarding via the same bridge. Choose only trusted tools; some can execute commands and change files. Preview lists tools without calling them.
8. Complete each MCP after a successful local protocol handshake. Skip unavailable adapters; an unverified saved profile is never counted as ready.
9. Switch to tunnel setup after selecting the desired MCPs. Select/verify an installed official tunnel-client or install its verified Windows release. Enter the OpenAI tunnel ID and runtime API key per MCP or import an existing verified client profile. Credentials are DPAPI references, not written to the wizard progress or displayed in process arguments. Start the pair, check the MCP handshake and provider health/readiness separately.
10. Open ChatGPT connector settings and confirm actual use manually. A private OpenAI route has no general public HTTPS endpoint. Local/provider readiness is not proof of cloud-to-MCP tool execution.
11. In Overview, each MCP has its linked tunnels, with independent tunnel restart/stop and pair start/stop. The checkbox "Stop MCP when stopping the pair" is off by default. Opting in and stopping a pair also stops the associated managed MCP and any other dependent tunnels; explicit confirmation is required. Ordinary tunnel stop always preserves the MCP. External observation-only processes are never terminated. BrowserOS monitor stop disables supervision, not the browser.
12. Release gate: check incremental config saves, revision conflicts, exact-path browser process handling, local/profile/tunnel fixtures, EN/RU frontend logic, 74 WebView2 rendered states, progress persistence, private/shared-parent startup, updater and rollback. Publish only the exact verified ZIP.

## Live acceptance boundary

CI fixtures cannot prove successful installation on every clean Windows PC, an actual USB-connected phone, every upstream package release, or OpenAI account access. Perform the above procedure on a real machine with an authorized device and account. Missing prerequisites and failed checks must remain visible and actionable; do not mark a skipped or unreachable service healthy.

## Follow-up hardening

The BrowserOS download action resolves the newest unambiguous architecture-specific GitHub installer within the stable release (including four-part versions), or opens the official latest release for manual selection. Rechecking Node/NPX refreshes runtime discovery first, including newly installed Windows PATH entries; Node LTS includes npm and NPX. A built-in BrowserOS setup requires explicit process monitoring before completion. A different profile at the same endpoint is not silently repurposed. The final STDIO profile save independently validates the selected runtime, including NPX for Desktop Commander.

Android users may paste the absolute path to an extracted `adb.exe` directly in Welcome, without changing system PATH. The same validated path is used by device checks and managed launches. Overview additionally distinguishes running tracked processes from verified local/tunnel readiness.

After reopening the wizard at tunnel setup, use the local process start/restart controls to bring the selected MCP online again. If tunnel-client was already installed, Welcome offers direct verification and reuse. Overview shows process counts separately from successful protocol/provider checks; an external observed service has no owned PID claim.

## v0.6.5 workflow corrections

Explicitly skipping a newly created, inactive, unreferenced observe-only wizard placeholder removes that placeholder without stopping other running MCPs. Existing and managed profiles are never deleted merely by skipping setup. The non-secret runtime/ADB paths, endpoint, port and supervision toggles resume with the saved step; allowed STDIO tools must be previewed again. Tunnel ID/API key drafts survive redraws within the same tunnel only, not navigation or restart. New credentials use fresh DPAPI references rather than overwriting a previous binding before configuration commit. If saving configuration fails, unreferenced encrypted entries may remain; existing referenced credentials are unchanged.

Confirmed configuration mutations are serialized through a short asynchronous UI transaction. A redraw cannot unlock another write or switch its profile ID. The long startup readiness watcher is separate, cancels on leaving the step or explicit stop, and cannot report stale readiness on another adapter. Skipping the entire wizard discards its unconfigured observation placeholders in one save while preserving managed/existing profiles. BrowserOS can be reconfigured once supervision is stopped, even if its independent browser process remains open.


## v0.7.0 candidate — physical UX regression checklist (#38)

The 0.6.5 native test was not sufficient to catch the reported physical shell and layout defects. Validate the following on an actual Windows desktop before declaring the new candidate ready:

- First launch, taskbar left click and native right click; taskbar on all four edges, mixed DPI and monitor positions, first click and subsequent clicks. Confirm the native Exit and Restore widget interaction commands work even when the mini view has click-through enabled.
- Widget: actual visible card height matches its content; title and health indicator independent; hover controls, tooltip text, pass-through explanation, drag on every noninteractive region, no drag from buttons. Explicit stopped managed workloads do not produce amber. Consumer confirmations do not affect runtime health.
- Verify deep-black and light themes, English fresh default and retained explicit existing locale, collapsed sidebar and optional hover expansion. Review screenshots at 640, 1000 and a wide viewport; layout tests must reject oversized single-line inputs and switch rows, not just horizontal clipping.
- Settings/Relay: valid text debounces, blur/toggle saves; invalid input never commits; explicit retry after backend rejection; mixed profile edits never autosave. Stopped Relay settings can save without stopping unrelated MCPs. Existing active Relay is not silently restarted.
- Discovery: loopback address family, real candidate count, incremental results, cancellation, inline metadata, duplicate protection; explicit LAN host profiles remain separate. Verify Mobile MCP root vs /mcp independently, do not silently rewrite an existing endpoint.
- Tunnel Clients: native file picker, actual version checks, OpenAI verified managed update, Cloudflare latest metadata, ngrok official manual update, custom path only. Existing profiles are not silently reassigned. App Updates handles only TunnelDeck and release notes are safely rendered as text.
- Relay: a single read-only test or exact reviewed fixed message. Dry-run default for new approved targets. Inspect queue on ambiguous acknowledgement; never automatically replay an uncertain submission.
- Diagnostics: repeat identical successful and failed checks, verify profile-specific result and actionable error guidance; unmanaged tunnels must not run doctor. Verify old unlinked tunnel linkage requires explicit confirmation and exact address/auth match.

Physical acceptance remains separate from automated fixture checks. Do not publish a candidate based only on JavaScript assertions or source inspection.


### Configuration recovery and optional onboarding
The first screen shows saved MCP/tunnel counts and draft changes. Save or discard directly in the wizard. Reset Configuration removes profiles/preferences and onboarding progress, not the encrypted vault, task history, sessions or logs. External BrowserOS/MCP/tunnel processes are never terminated by configuration apply/reset; only owned children are stopped after impact review. Display/policy changes and names keep existing PIDs. A changed launch identity rebuilds only the affected profile and its dependent profiles, never its prerequisites; restore previously desired profiles only. IP guard edits re-evaluate authorization. Verify a running observed BrowserOS MCP without requiring browser management. All five built-ins are optional. Confirmations use a custom asynchronous HTML dialog instead of native JS confirm.

A reset also pauses the retained Relay queue; explicitly resume it only after reviewing old jobs. A malformed session draft cannot block saving an unrelated configuration. Packaged layout smoke opens, redraws, cancels and confirms real styled dialogs in both size/theme fixtures and asserts the wizard has in-place recovery actions.

Follow-up source audit: reset cancellation preserves validation ownership; fixing invalid input back to its original value resumes autosave; observed OpenAI tunnel creation saves without leaving the wizard; adapter verification badges update from current records; native menu/window exit requests converge on the custom confirmation. The material styling is provisional until visual approval; validate all screens on a physical desktop.


### Approved live Black Liquid Glass (E)
The reference is the owner's lgg.github.io live optics. The shared glass.js module coalesces pointer updates into one animation frame, moves a local pre-rasterizable light layer by transform and fades it on exit. No static white bands, per-pointer IPC or perpetual frame loop. Only the active modal has a cached rounded-bevel displacement filter sampling the actual WebView backdrop; rebuild is debounced after geometry changes, bounded to four maps. Unsupported engines and reduced-transparency use the standard readable material. The transparent native mini/tray request OS compositor Blur (not Acrylic) on Windows; actual desktop-window blur is separate from internal SVG refraction. Cross-HWND optical distortion is not claimed or implemented by screen capture. Reduced transparency clears the native effect. Validate physical window drag, transparency, GPU performance and all view sizes on real Windows; no FPS claim without measurement.

Local listener inventory now uses native Windows IP Helper instead of launching PowerShell. Trusted LAN discovery enumerates active private interfaces, accepts at most 32 explicitly authorized URLs inside the selected prefix, binds requests to the source IP, rejects public or cross-prefix destinations and never invokes MCP tools. Remote profiles are observe-only. No automatic broad subnet sweep. The startup PowerShell observation still requires an actual desktop/process trace; removing this helper does not establish that it caused the reported console.


### v0.7.1 post-release audit (#44)
Local Relay scheduling carries the exact reviewed saved revision. A configuration change requires a new review. Discovery cancels superseded inspections; LAN scan accepts only actual host addresses in the selected prefix (IPv4 /31 point-to-point and /32 are valid). Equivalent normalized URLs retain the first explicitly supplied port. Generic saved LAN profiles have no subnet mask, so private literal IP authorization remains explicit. Autosave acknowledgements preserve newer edits and do not misreport them as a failed write; stale provider and session responses are discarded. The stopped Relay queue is observed read-only at a bounded cadence; the current cached view can lag by one second. Physical GPU/desktop behavior still needs #26 acceptance.

Health panels only rebuild for their own probe records and pending state, not for unrelated MCP health changes. Failed queue reads preserve the last known state and expose an error instead of pretending the queue is empty.


### v0.7.2 transaction audit (#46)
Relay configuration changes temporarily fence new admissions and worker claims, reject actual running jobs independently of history length, and resume admissions if persistence fails. Outstanding jobs precede historical entries. Session saves acknowledge exactly the submitted snapshot; newer edits stay dirty. Handoff sends use a single-use preview token, and manual web evidence is revision-bound. Bulk owned-process termination preserves reverse dependency order for termination requests, with concurrent bounded root-exit waits. This does not claim that external applications or hardware can never freeze.
