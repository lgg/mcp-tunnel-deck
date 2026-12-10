# Implementation status — development branch

This is not a release. No CI has been triggered. Source has not been compiled in the available environment (Rust toolchain unavailable and network cannot resolve its distribution host).

Implemented first-pass source: validated portable config, dependency ordering, IP gate and HTTPS provider, process-supervisor state machine, local MCP initialize discovery, read-only tunnel YAML inventory, DPAPI secret provider, locale catalogs, SQLite queue persistence and recovery, data-only adapter loader, asynchronous runtime controller and preliminary egui dashboard/profile editor/settings/compact view. Tests are authored but not executed.

Known gaps: Windows Job Objects/process-tree ownership, shell launch integration tests, redacted output capture, more efficient/event-driven health polling, system-native locale detection, full tray/always-on-top widget, more complete diagnostics and native startup, complete profile editor validation, official MCP SDK sessions, relay worker and compatible MCP tools with safe local target approval, official tunnel client profile lifecycle/acquisition/update, self-updater and release workflow, acceptance and audit. Do not mark first-release issues done or merge this branch until completed and verified.
