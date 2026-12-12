# Windows shell and UI acceptance

## Why the implementation changed
The v0.3.1 user report shows the Mini View clipped at the bottom, immovable, with unresponsive controls, and the tray missing Mini View switching. Prior GUI CI opened immediate egui child viewports while intentionally leaving the root visible, so it did not cover the reported transition. The suspected freeze mechanism is synchronous nested GPU viewport rendering combined with hiding the root; the actual machine hang has not been captured in a debugger.

HomeRun reference: `apps/desktop/src-tauri/src/window.rs`, `tray.rs`, `apps/desktop/src/pages/MiniView.tsx` and `TrayPanel.tsx`. HomeRun uses independently owned main/mini/tray windows, shows mini before hiding main, restores main on toggle, hides panel on blur, keeps mini on screen, and uses an explicit tray action list. TunnelDeck now adapts those behaviors with a native Win32 GDI shell instead of copying the Tauri/WebView runtime.

## Native shell
- Tray icon, mini and panel all live on an independent Windows message thread. No egui immediate or deferred child viewports; main rendering is not involved in native drawing, dragging or menu dispatch.
- The mini is borderless, translucent, optionally topmost (default on), skip-taskbar, physically sized for monitor DPI, and uses a native caption hit region for dragging. The controls remain ordinary client hit regions. Position persists on move completion and close; off-screen positions are clamped on activation/display change.
- Left click toggles a custom status/action panel near the notification icon. Right click offers Open Main Window, Toggle Mini View, Hide View, Start All, Stop All and Quit. Panel closes on blur or Escape.
- Main hides only after mini shows successfully, and mini remains until main visibility is confirmed on restore. If native shell initialization fails, main remains available and close-to-tray is disabled. Normal quit signals the controller through the root close path. The Windows shell owns the tray icon rather than a GPU callback.
- New Windows UI defaults read the user's display/UI language rather than regional formatting. Settings show System language, Русский and English; language/theme preview updates immediately in the main window, and saved preferences update tray labels. Display-only changes do not replace or stop managed profiles.
- Main uses explicit theme selection, opaque black root background, larger labeled controls, primary save buttons and revised navigation. The mini has independent non-wrapping metric columns and a dedicated status row.

## Automated acceptance
The Windows portable smoke must render root Profiles/Settings, then actually hide the root; verify the mini is visible and its header returns HTCAPTION; move the window and confirm exact persisted coordinates; send native button messages to restore main; show the tray panel and toggle mini, hide all from the panel, restore root again, and quit through the panel. This replaces the earlier three-frame-only child-viewport marker. Existing updater/rollback, provider, vault and IP tests remain required. These are native message/visibility checks rather than actual physical mouse input.

## Physical desktop checklist
On the user's Windows 10, test repeated mini/main/tray switching, drag across displays with different DPI and unplug/reconnect, left and right tray click, click-away dismissal, hide and quit from each view, system/English/Russian settings, black theme and narrow-window forms. Confirm MCP calls before and after switches. Record actual screenshots and any startup-error/native-shell-error files. No claim of visual pixel-equivalence or physical acceptance until this is done.

The tray status list is bounded to the configured maximum of 100 profiles, displays four rows at a time, and supports mouse-wheel navigation for additional profiles. Smoke also requires a marker from the actual native tray Quit button and clean process exit. Appearance-only save is tested with a real harmless managed child whose PID must remain unchanged.

## Follow-up native input hardening
Native buttons capture and release mouse input, cancel stale presses on cancellation/hide/deactivation, and accept Tab/Shift+Tab or arrow navigation and Enter/Space activation with a visible focus outline. The hidden-root smoke exercises cancellation, normal mouse clicks and keyboard-driven tray Hide. Native dispatch batches are bounded; a disconnected shell command channel exits and partially initialized auxiliary windows are destroyed. A tunnel row uses tunnel readiness, not its local MCP endpoint health. These follow-up changes require a fresh Windows build and acceptance; they are not evidence of physical input or a new release.

Root restoration is now acknowledged only after the actual root is visible for at least 100ms; native controls stay available during the asynchronous transition, and failed close requests do not hide them. Redraws are driven by changed status data and native messages. Profile JSON editing drafts retain invalid input across collapsed editors, page and language changes, block config saves and updates until fixed/discarded, and follow the correct profile after another profile is removed. Form widths are constrained on narrower windows. These changes remain source-only until verified by Windows CI.

The release candidate uses charcoal (not pure black) desktop surfaces. Application replacement is disabled while session/runner drafts or profile configuration edits remain unsaved. Changes to checkpoint content invalidate prior runner confirmation and summary preview. Client installation is blocked until configuration edits are saved or discarded.

## v0.5.0 regression follow-up

A real v0.4.0 freeze was reported despite passing the synthetic native smoke. Replace non-client modal drag with captured client mouse input; no synchronous foreground activation or repaint calls on the shell thread. A separate bounded wake worker signals the root renderer without blocking native input. The smoke exercises actual captured drag messages, canceled presses, restore and tray quit. Physical Windows input, GPU and display behavior still require #26. If the main renderer fails on a particular GPU, use `--renderer glow` and report the renderer and Windows build.

## v0.5.0 reliability architecture

The mini/panel message pump owns its own native windows. The Explorer tray runs on a separate message thread without a native modal menu; either tray mouse button opens the custom panel. Geometry writes are coalesced on background writers. Drag movement is coalesced outside the window callback. Native input, the renderer and controller do not wait on each other's locks; the root consumes the last available snapshot. A shell heartbeat watchdog restores the root and disables shell hiding if its pump stalls; a stale tray heartbeat prevents tray-only hiding. Root restore is acknowledged by a new completed egui update and a visible root, not visibility alone. This is a frame/update acknowledgement, not proof of GPU presentation. The mini power button requests normal exit; if the renderer does not handle it, explicit Exit can request controller shutdown and exit only after the runtime has finished. No automatic force termination or restart of the application. During update transactions, exit fallback is blocked. Physical desktop acceptance remains necessary.

The release smoke runs three complete hide/drag/restore/panel cycles, including an artificial 1.8 s root update delay and evidence that the mini stayed visible before acknowledgement. It checks persisted geometry, canceled input, and native exit, not physical mouse hardware or every GPU driver.
