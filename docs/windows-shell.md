# Native Windows Mini View and tray

## Architecture

TunnelDeck uses native Win32 GDI auxiliary windows rather than egui child viewports. The root dashboard, native mini/panel pump, Explorer tray host, controller runtime, and coalesced geometry writers have separate execution paths.

- Mini View is borderless, translucent, optionally topmost, excluded from the taskbar and sized for monitor DPI. Dragging uses captured client mouse input rather than a modal caption loop. Movement is coalesced outside the window callback. Buttons cancel stale presses on cancellation, hiding and deactivation; keyboard navigation uses Tab/Shift+Tab or arrows and Enter/Space.
- The tray icon runs on its own message thread. Either mouse button toggles the nonmodal custom panel near the notification icon. The panel lists status and actions; it closes on blur or Escape. No synchronous Explorer update runs on the mini thread.
- Main hides only after the mini is visible. On restore, the mini remains available until the visible dashboard acknowledges a new completed egui update. This is a UI frame acknowledgement, not proof of GPU presentation. Failed restores keep the mini controls available. While hidden, the main skips normal page rendering.
- A shell heartbeat watchdog requests restoration of the root and disables shell hiding if its pump stalls. A stale tray heartbeat prevents tray-only hiding. Startup failure keeps the root available. The watchdog does not terminate or restart processes automatically.
- The mini power button requests normal exit. If the root renderer does not handle it, explicit Exit can request controller shutdown and exit only after the runtime finishes. Exit fallback is blocked during update transactions. A stalled controller or operating system may still prevent graceful shutdown.
- The native shell uses bounded queues and nonblocking snapshots. Geometry writes are coalesced in background workers; geometry persistence is best effort. Normal controller shutdown stops only owned process trees. No automatic replay of uncertain external work.

The main renderer uses the existing WGPU default; `TunnelDeck.exe --renderer glow` selects the alternative renderer for troubleshooting GPU/driver issues.

## Automated acceptance

The Windows portable smoke must exercise three actual hidden-root cycles: captured drag, persisted coordinates, canceled press, restore, custom tray panel, keyboard Hide, and clean native Quit. It deliberately delays a root update by 1.8 seconds and requires evidence that the visible root did not cause the mini to disappear before a new frame acknowledgement. It checks Win32 message delivery rather than physical mouse hardware. Unit tests cover restore acknowledgement, hit regions, keyboard focus, negative monitor coordinates and geometry persistence. The same Windows portable executable is used for updater/rollback verification.

## Physical desktop checklist

The v0.4.0 freeze reproduced on the owner's machine despite an earlier successful synthetic smoke. Its precise driver or deadlock stack is not captured. v0.5.0 reduces multiple independent blocking paths, but physical acceptance is still required: see [#26](https://github.com/lgg/mcp-tunnel-deck/issues/26).

1. Confirm the new version in the dashboard and repeat main → mini → main with existing configuration and a clean portable directory.
2. Hold and release the header, drag across monitors and DPI boundaries, move the pointer outside the widget, cancel a press, unplug/reconnect displays.
3. Exercise both tray buttons, panel click-away/Escape, hide, restore and the power button. Test repeated rapid switching and leaving Mini View visible for several minutes.
4. Verify MCP/tunnel status, calls and managed process continuity. Display-only settings must not stop processes.
5. If the issue recurs, report Windows build, renderer, monitor/DPI and reproduction action. Attach sanitized native-shell-error.txt or startup-error.txt if present; never upload private routes or vault contents.

Historical implementation details are available in Git history.
