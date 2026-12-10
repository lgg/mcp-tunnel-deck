# Development status

This branch contains a first implementation pass for issues #1–#11: Rust modules, JSON/TOML launch adapters, EN/RU catalogs, configuration, IP gate, Windows job ownership, tunnel-client integration, discovery and inspector, durable opt-in Relay, DPAPI, dashboard/tray/compact view, diagnostics and verified update staging/rollback. The user’s original tunnels and older Task Relay repository are untouched.

Static review corrected duplicate profile/secret references, case-insensitive environment collisions, imported YAML target consistency, bounded archive extraction and post-verification replacement checks. Unit and fake-peer integration tests are authored. They have not been executed in the development tool environment because no Rust compiler is available. The final Windows CI is the build gate; do not mark issues closed or claim a release before checking actual results.

Real Windows UX, resource measurements, actual BrowserOS Neo/Mobile MCP/tunnel/VPN and updater rollback acceptance remain unverified. Streamable HTTP is implemented; legacy SSE and richer discovery diagnostics remain incomplete. Compiled extension points are split into modules but a complete typed provider abstraction for every protocol/parser is not yet demonstrated. No claim of full issue completion; #12 explicitly deferred.

## Second pass

Initial Windows CI [run 48516521149](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48516521149) failed compiling the FakeNeo fixture (E0277). Changed its handler to the same Result<CallToolResult, McpError> contract used by production tools. Added curated catalog, explicit Docker Toolkit inventory, deterministic checkpoint and handoff, duplicate endpoint / health port checks, and additional documentation. #14–#17 track further work. Individual Docker server configuration discovery, STDIO bridge, complete multi-session recovery/AI backends, and live testing are not complete. No published version existed at the start of this pass, so the first package remains v0.1.0.
