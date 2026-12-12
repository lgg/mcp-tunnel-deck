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
