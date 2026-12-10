# Changelog

## v0.1.0 — release candidate

- Windows x64 portable Rust dashboard and tray, compact view, EN/RU catalogs.
- Owned process supervision, dependency ordering, IP allowlist, observation-only profiles and official tunnel-client lifecycle.
- Loopback MCP discovery and inspector, optional durable Relay, current-user DPAPI vault, redacted diagnostic events and verified release updates.
- See Windows acceptance checklist for migration and outstanding real-machine checks.

- Added searchable recommended MCP catalog, official installation links, PATH evidence, explicit Docker profile inventory and observe-only import.
- Added script-first session checkpoint and manual handoff export; automated recovery and optional model providers are planned, not shipped as complete.
- Fixed initial Windows CI test handler signature and hardened duplicate endpoints and health-port conflicts.

- Added isolated session checkpoints, reviewed optional handoff model providers, and a bounded explicit local runner protocol.
- Added Docker profile/server inventory and local STDIO probe with explicit approval.
- Added startup diagnostics and DirectX-capable rendering path; GUI smoke requires actual frames.

## Unreleased protocol follow-up

- Legacy SSE inspection constrained to the configured origin; metadata pagination/failure indicators and stale inspection fencing.
- Optional vault-backed bearer authentication for saved Streamable HTTP profiles.
- Explicit allowlisted local STDIO-to-HTTP tools bridge with optional vault token and no automatic tunneling.
- Guard against replaying completed or terminal runner states without manual review.
