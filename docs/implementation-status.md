# Implementation status

Current published baseline: [v0.4.0](https://github.com/lgg/mcp-tunnel-deck/releases/tag/v0.4.0), PR #29, master `646ee57cf67012f78d0d0bcc76d933e6bc6dbfb1`. [Release gate 48802909516](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48802909516) passed 149 tests, native GUI and updater checks; the published ZIP and checksum were verified. Historical development notes are available in Git history and [CHANGELOG](../CHANGELOG.md).

## v0.4.1 candidate

The owner reported a recurring mini-window freeze in v0.4.0 despite the earlier synthetic GUI smoke. The candidate removes modal non-client drag, synchronous foreground activation and cross-thread egui repaint calls from the native shell, using a bounded independent wake worker. Captured mouse movement and persisted position are tested through the actual native message path. The candidate also addresses stale MCP health, secret-reference case handling, route changes, pending launch checks, obsolete draft requests, protocol/auth distinction, web confirmation and mini status. A new Windows gate is required; physical Windows 10/11 acceptance remains #26. No claims of physical verification.

The repository is public; release checks and downloads no longer require a token. Windows x64 portable remains the only distribution. GitHub-hosted release automation replaces the self-hosted runner. Future platform support remains #12; implementation acceptance remains #28 until verified.
