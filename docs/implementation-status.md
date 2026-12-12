# Implementation status

Current stable release: [v0.6.1](https://github.com/lgg/mcp-tunnel-deck/releases/tag/v0.6.1), PR #33, merge `12413649297b3312f48f40d6c6a1001d7d6bb26a`. [CI 48922527722](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48922527722) passed 153 Rust tests, seven frontend assertions, shared-parent GUI launch/relaunch and four updater transaction scenarios. The exact verified ZIP was published and staging branches cleaned.

v0.6.0 introduced Tauri/WebView2 instead of egui/WGPU; v0.6.1 fixed the reported shared-parent ACL rejection by using sticky private LocalAppData storage, preserving trusted portable layouts and restricting executable auto-replacement to private directories. The user subsequently confirmed physical startup and no mini freeze in their observed test, but reported layout and usability problems.

v0.6.2 candidate implements the [UX roadmap](UX_REDESIGN_0.6.2.md) and extends the final gate with actual compact/standard WebView2 layout checks. Publication remains contingent on that exact CI. Physical/live acceptance #26, roadmap acceptance #28, other platforms #12 remain separate. See [CHANGELOG](../CHANGELOG.md) for historical changes.
