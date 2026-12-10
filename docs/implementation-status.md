# Implementation status — development branch

This branch is not a release. Source has not yet been compiled in the available environment (Rust toolchain unavailable and network cannot resolve its distribution host). No CI has been triggered.

Implemented first-pass code: schema validation, dependency ordering, IP gate and HTTPS provider, process-supervisor state machine, loopback MCP initialize discovery, read-only tunnel YAML inventory, DPAPI secret provider, locale catalogs, SQLite queue persistence and recovery. Unit tests are authored but not executed.

Still required: Windows process tree ownership (Job Objects), correct shell launch integration tests, redacted output capture, full dependency/health orchestrator, native tray/widget, adapter manifests, system locale detection, complete profile editor, official MCP SDK sessions, full relay worker and compatible MCP tools with safe local target approval, official tunnel client profile lifecycle/acquisition/update, app updater and release workflow, acceptance and audit. Do not mark the first-release issues done or merge this branch until completed and verified.
