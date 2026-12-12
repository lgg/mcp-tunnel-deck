# Implementation status

Current stable release: [v0.6.0](https://github.com/lgg/mcp-tunnel-deck/releases/tag/v0.6.0), merged PR #32, commit `5e954fc888fb976dbdd6c26009c2a9826f378408`. [Windows release gate 48920012520](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48920012520) succeeded: 150 Rust tests, seven frontend assertions, packaged Tauri window cycles and four updater transaction scenarios. v0.6.1 is a candidate until its exact Windows gate completes.

The previous v0.5.0 release included audit A01–A08 and native-shell reliability work; v0.6.0 replaced the native shell with Tauri. Public token-free updates and Rust core functionality remain. The original freeze stack is unknown. Physical desktop acceptance and actual external providers remain #26; roadmap implementation acceptance remains #28; other platforms #12. See [native shell](windows-shell.md) and [CHANGELOG](../CHANGELOG.md).

Post-release repository maintenance corrects branch-list enumeration and separates branch cleanup from the build. No change to the published binary or tag is required.

## v0.6.0 (published)

The interface moves to Tauri 2 with local bundled assets and three distinct windows, using HomeRun as the architecture reference. The existing Rust core, DPAPI, data schema, IPC controller actions and update transaction remain. Application-level eframe/WGPU/DirectX 12 dependencies are removed. A new locked Windows portable gate is required. Physical startup and mini regression acceptance remain in #26.


v0.6.0 was published as stable after [CI 48920012520](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48920012520), PR #32, merge 5e954fc888fb976dbdd6c26009c2a9826f378408: 150 Rust tests, seven frontend assertions, packaged Tauri window cycles and four updater scenarios. The physical report then identified an ACL startup rejection (shared writable parent), not a renderer problem. v0.6.1 adds private per-user storage fallback and shared-parent regression gates; pending final verification. See [Windows shell](windows-shell.md) for storage and manual-update boundaries.
