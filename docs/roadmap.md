# Roadmap and acceptance

The Windows portable app is the supported product. Track implementation and evidence separately: source changes, automated Windows CI and physical acceptance are not interchangeable.

| Area | Implemented | Remaining acceptance / roadmap |
| --- | --- | --- |
| #1–#5 Architecture, lifecycle, process, tunnels, discovery | Modular Rust core, profiles, dependency order, Windows startup, IP gate, provider adapters and MCP inspection | Live provider/transport acceptance and OS-specific measurements |
| #6 Relay | Local opt-in durable queue and explicit one-shot jobs | Live BrowserOS peer interoperability and review of uncertain outcomes |
| #7 Vault | Windows DPAPI, private data ACLs and secret references | Real migration/ACL validation; encrypted export deferred |
| #8, #24 Desktop | Independent native shell, tray navigation, keyboard and mouse regression fixtures, EN/RU | Windows 10 physical input, multiple monitors and DPI, actual resource measurements |
| #9 Diagnostics | Bounded logs and diagnostics, health freshness and recovery | Real sleep/resume, VPN and external service tests |
| #10–#11 Updates / release | Verified package staging, one-shot resume and rollback fixtures | Real upgrade between published versions and existing user profiles |
| #14 MCP catalog | Versioned catalog, verified upstream assets, external extensions, prerequisite/config/handshake evidence | Broader live provider/platform testing |
| #15–#16 Continuity | Local checkpoints, heartbeat/history/recovery, safe-boundary pause, Codex CLI adapter and structured budgeted provider drafts | Actual provider and recovery acceptance |
| #12 Cross-platform | Platform boundary exists | macOS/Linux native services, vaults, packaging and encrypted portability are deferred |

Do not close tasks merely because a fixture was authored. See the [open issues](https://github.com/lgg/mcp-tunnel-deck/issues) and [Windows acceptance checklist](windows-acceptance.md).
