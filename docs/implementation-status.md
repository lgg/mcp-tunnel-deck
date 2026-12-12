# Implementation status

Current stable release: [v0.5.0](https://github.com/lgg/mcp-tunnel-deck/releases/tag/v0.5.0), merged PR #31, commit `734f7471dee48a2f80b02c452c8b7703576afe14`. [Windows release gate 48913733680](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48913733680) succeeded on GitHub-hosted Windows x64: 156 tests passed, zero failed or ignored, three native hidden-root cycles with delayed root update, four updater transaction scenarios, and publication of the exact verified ZIP and SHA-256. v0.4.1 was superseded and never published.

The release includes audit A01–A08, nonmodal captured dragging, independent Explorer tray host, coalesced geometry I/O, bounded input, root-frame acknowledgement, watchdogs, explicit Exit and public token-free updates. The original freeze stack is unknown. Physical desktop acceptance and actual external providers remain #26; roadmap implementation acceptance remains #28; other platforms #12. See [native shell](windows-shell.md) and [CHANGELOG](../CHANGELOG.md).

Post-release repository maintenance corrects branch-list enumeration and separates branch cleanup from the build. No change to the published binary or tag is required.

## v0.6.0 (published)

The interface moves to Tauri 2 with local bundled assets and three distinct windows, using HomeRun as the architecture reference. The existing Rust core, DPAPI, data schema, IPC controller actions and update transaction remain. Application-level eframe/WGPU/DirectX 12 dependencies are removed. A new locked Windows portable gate is required. Physical startup and mini regression acceptance remain in #26.


v0.6.0 was published as stable after [CI 48920012520](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48920012520), PR #32, merge 5e954fc888fb976dbdd6c26009c2a9826f378408: 150 Rust tests, seven frontend assertions, packaged Tauri window cycles and four updater scenarios. The physical report then identified an ACL startup rejection (shared writable parent), not a renderer problem. v0.6.1 adds private per-user storage fallback and shared-parent regression gates; pending final verification. See [Windows shell](windows-shell.md) for storage and manual-update boundaries.
