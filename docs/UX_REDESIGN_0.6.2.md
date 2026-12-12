# TunnelDeck v0.6.2 — UX implementation and acceptance roadmap

## Goal
Use HomeRun's working Tauri architecture as the reference for a compact, polished, approachable desktop app. Keep the existing controller and security model. The reported v0.6.1 physical startup and mini freeze are improved; this change addresses the screenshot-based layout and first-run usability complaints without replacing Tauri.

## Design contract
- Dark gray and light neutral surfaces, consistent 13–14 px typography, 34–36 px controls, visible keyboard focus, semantic green/red only for actual status.
- Icon sidebar (208/184 px, compact 58 px rail); one-line version/platform footer in standard mode, version plus full tooltip in compact mode. Mini, tray-hide and exit live in the sidebar. Default main size 1000 × 680 logical px, compact action 860 × 600, minimum 640 × 460. Scroll vertically, never overlap or horizontally clip forms.
- HomeRun reference: apps/desktop/src/pages/MiniView.tsx, apps/desktop/src/index.css, apps/desktop/src-tauri/src/window.rs. Native transparent, undecorated mini/tray windows with translucent rounded surfaces and centered counts; no WGPU or new renderer. CSS backdrop blur does not guarantee desktop compositor blur.
- Stateful live sections update only when their input changes; keep focus and expanded details when possible. No global persistent raw startup message. Localized status feedback and explicit confirmations remain.
- First-run guide is optional and reopenable; only persist its completion marker in trusted data. No automatic tunnel or web confirmation.

## Screen specification and implementation
- [x] Overview: quick actions and IP policy, four accurate centered counts, profiles with named web-client marks and actions appropriate to observe/managed mode, collapsed storage location at bottom.
- [x] Profiles: explicit Add MCP / tunnel / imports / adapters, expanded new editor, separate advanced connection/process fields and destructive action.
- [x] Discovery: scan/inspect, readable results, empty state and add flow.
- [x] Recommended: responsive search/card grid and Docker inventory.
- [x] Settings: appearance, Windows behavior, IP policy, MCP checks, client, secrets, storage. Explicit save, switches and custom selects, plain IP list. Compact window reset.
- [x] Sessions: empty/new state or selected session, master-detail where space permits, checkpoint/runner/handoff tabs, advanced budget and history.
- [x] Relay: queue, settings and target tabs, status/empty states, existing safe task controls.
- [x] Diagnostics: health and events tabs, redacted export, storage details; retain technical information on demand.
- [x] Updates: installed/available application and client versions, release notes, verified staged/rollback policy; shared-folder manual replacement is unchanged.
- [x] Welcome: six screens (welcome, MCP, test, tunnel, manual client confirmation, finish), existing/new local profile, real saved-config acknowledgement and protocol checks, explicit optional OpenAI credential setup or provider editor, no secret values in config; no auto exposure or auto start.
- [x] Native mini and tray: translucent separately built surfaces, compact four counts, drag, restore, exit, existing geometry and visibility guards.

## Verification
- [x] Source-level review against v0.6.1 and HomeRun; JS syntax and locale key parity. In-memory DOM fixture constructed all 31 screen/subtab states with observed and managed profiles. BrowserOS was unavailable, so no external browser screenshot review is claimed.
- [x] Add helper regressions for status grouping and localization, real packaged UI smoke at 660 × 520 (RU/dark) and 1000 × 680 (EN/light), 31 views each including all subtabs and onboarding, auxiliary fit/transparent body and persistent marker.
- [ ] Final GitHub-hosted Windows gate: compile, existing Rust tests, helper assertions, actual WebView2 layout, native window cycles, shared-parent repeat starts, updater rollback, artifact digest and exact-tree publication.
- [ ] Physical acceptance: real Windows 10/11 at varied DPI, desktop translucency, actual pointer drag, onboarding with real authorized MCP/provider, long strings and navigation. Record in #26. Automated DOM geometry does not establish visual taste or physical compositor behavior.

## Boundaries
Existing native confirmation dialogs for destructive/security-sensitive operations stay explicit. Advanced JSON launch arguments remain available behind details; no feature removal is intended. Legacy shared-folder data is not automatically imported. Windows Portable remains the sole distribution.
