# Implementation status

Current stable release: [v0.5.0](https://github.com/lgg/mcp-tunnel-deck/releases/tag/v0.5.0), merged PR #31, commit `734f7471dee48a2f80b02c452c8b7703576afe14`. [Windows release gate 48913733680](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48913733680) succeeded on GitHub-hosted Windows x64: 156 tests passed, zero failed or ignored, three native hidden-root cycles with delayed root update, four updater transaction scenarios, and publication of the exact verified ZIP and SHA-256. v0.4.1 was superseded and never published.

The release includes audit A01–A08, nonmodal captured dragging, independent Explorer tray host, coalesced geometry I/O, bounded input, root-frame acknowledgement, watchdogs, explicit Exit and public token-free updates. The original freeze stack is unknown. Physical desktop acceptance and actual external providers remain #26; roadmap implementation acceptance remains #28; other platforms #12. See [native shell](windows-shell.md) and [CHANGELOG](../CHANGELOG.md).

Post-release repository maintenance corrects branch-list enumeration and separates branch cleanup from the build. No change to the published binary or tag is required.
