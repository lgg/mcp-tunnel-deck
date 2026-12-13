# Windows desktop — Tauri 2

v0.6.0 replaces the egui/eframe/WGPU interface and hand-built Win32 GDI mini/tray shell with Tauri 2, matching the HomeRun window architecture. The bundled local HTML/CSS/JS is the only permitted webview origin. The application does not directly require DirectX 12; the system WebView2 runtime may use graphics acceleration internally.

Main, mini and tray-panel are distinct pre-created webview windows. IPC is asynchronous; blocking disk/network work runs outside the event loop. Main and mini transitions show the destination before hiding the source. Hidden tray-only mode is allowed only after the tray and panel are ready. Mini position uses physical coordinates and monitor work areas, preserving negative coordinates. Main geometry and mini position use best-effort background persistence. Exit waits for the Rust controller to stop owned processes; update transactions keep the original intent/rollback protocol.

The Rust core and portable data schema remain. Tauri cache lives in a separate private `webview-cache/` folder beside `data/`, never within the vault tree. Startup errors identify the actual initialization stage, including ACL/instance/config/WebView2 errors. No ACL weakening or automatic deletion of user data.

## Automated gate

The exact portable executable is tested using actual frontend button dispatch through Tauri IPC: three main/mini/tray hide/restore cycles, persisted mini geometry, frontend Quit and clean process exit. Existing headless process tests, DPAPI, MCP, updater rollback and lockfile checks remain required. These are automated VM checks, not physical mouse/GPU acceptance.

## Physical acceptance

On the affected Windows machine, test clean and migrated directories, repeat main/mini/tray switching and dragging across monitors/DPI boundaries, leave mini visible, test normal exit and update. Confirm actual startup stage in startup-error.txt if needed. Record results in #26. WebView2 must be installed. The exact original freeze stack was never captured; a passing VM test does not prove that the physical issue is gone.

## v0.6.1 storage fallback

The private portable layout is unchanged. For a shared writable or untrusted parent ACL the runtime selects a separate owner-only workspace under LocalAppData, keyed by the canonical executable directory. The choice is sticky for that directory, including after ACL changes. The controller, managed binaries, bridge, data, logs and WebView2 cache use the same workspace. No untrusted legacy data, adapters or locales are automatically loaded; the main UI identifies the active directory and warns about adjacent legacy data. Move the old portable directory to a private location and review it for recovery; do not merge two data trees blindly. Manual verified EXE replacement at the same original path preserves fallback data. Automatic app replacement is forbidden there because another user could replace the target; release checks and managed client updates remain available. No junction, hardlink or parent ACL validation is disabled.

## v0.6.2 UI pass

See [UX implementation and acceptance roadmap](UX_REDESIGN_0.6.2.md). Native mini/tray transparency follows HomeRun; preserve the existing window lifecycle and position handling. Real packaged layout smoke covers both narrow RU/dark and standard EN/light surfaces, navigation, subtabs and welcome screens. Native desktop blur and physical input remain manual acceptance.

## Mini interaction and recovery (v0.6.5)

Drag from any noninteractive part of the glass card, including the metric labels and values. The native drag begins after a small pointer movement; buttons keep normal clicks. Triple-click the card or use its shield button to enable native click-through. Restore interaction from the tray panel (or reopen the dashboard and mini); no global mouse hooks or tracking. Click-through is session-only and cannot be enabled before tray recovery is available. The card uses the same translucent/20px blur CSS principle as HomeRun. Real desktop compositing and mouse input still require physical acceptance. The packaged smoke checks event routing and native click-through/tray recovery separately from programmatic geometry persistence.

## v0.8.2 — visual material and window controls (#50)

All three Tauri windows are frameless and request a transparent WebView2 surface. The main caption is rendered by the local frontend, with native minimize/maximize/restore/close and threshold-based dragging. The existing native CloseRequested handler remains the single close-to-tray/guarded exit path; maximized and minimized geometry does not overwrite the restored size. On Windows, native undecorated edge resizing is supplied by Tauri. Native blur is requested through Tauri EffectsBuilder, gated by the Windows transparency preference and the browser reduced-transparency preference. If rejected, the frontend remains solid. A translucent WebView2 surface is not equivalent to Apple's OS-level Liquid Glass; the bounded SVG displacement filters only operate within the document, following the LGG site material model. Hover optical work is limited to one surface plus a bounded cache and paused for reduced motion.

The rail animates its real grid width, suppresses immediate mouse re-expansion after explicit collapse, and temporarily overlays content at compact widths. The native select remains the data/change-event source; the custom listbox provides keyboard navigation, disabled/selected semantics, dismissal and focus. Mini controls use reserved header text instead of duplicate native tooltips. Tray placement works in physical coordinates using monitor edge/work-area insets, target monitor DPI and a stored anchor for resize. Click-through is recovered through the existing tray command.

The Windows release gate must verify the original 40-view dark/RU and light/EN smoke passes, dropdown commit/cancel and focus, repeated sidebar widths (640/660/760/900/1000), custom native window transitions, tray recovery and the unchanged updater and integration gates. Four WebView2 PNGs from disposable CI fixtures (compact, standard, mini, tray) are separate Actions artifacts, never release assets and never captures of the owner's desktop. They prove frontend rendering only. Physical inspection against a patterned desktop, real auto-hidden taskbar on every edge, mixed DPI, native resize/snap behavior and idle/interaction performance remain manual acceptance; do not infer them from CI.
