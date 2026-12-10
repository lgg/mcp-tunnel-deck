# Development status

Not a release. No CI has been triggered. Rust compiler not available in the execution environment; authored tests have not run.

Source implemented: portable config, dependency ordering, IP gate, process-supervisor state machine with Windows Job Object wrapper and fixed diagnostic codes, loopback MCP discovery, read-only YAML inventory, DPAPI, locale catalogs, data-only adapter manifests, asynchronous controller, preliminary egui dashboard/profile editor/settings/compact view, durable relay queue, official Rust SDK MCP server and downstream worker, local target settings and queue manager. The old browser script is reused with stricter tab-ownership checks; live compatibility remains unverified.

Still required: native tray and Windows startup, complete tunnel management and verified official client acquisition/update, discovery of listening ports and SDK inspector, full adapter/locale UX, self-updater and release workflow, stronger UI and recovery tests, review and Windows build/acceptance. No first-release issue is closed. Do not merge until the release gate is met.
