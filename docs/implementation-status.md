# Development status

This branch contains a first implementation pass for issues #1–#11: Rust modules, JSON/TOML launch adapters, EN/RU catalogs, configuration, IP gate, Windows job ownership, tunnel-client integration, discovery and inspector, durable opt-in Relay, DPAPI, dashboard/tray/compact view, diagnostics and verified update staging/rollback. The user’s original tunnels and older Task Relay repository are untouched.

Static review corrected duplicate profile/secret references, case-insensitive environment collisions, imported YAML target consistency, bounded archive extraction and post-verification replacement checks. Unit and fake-peer integration tests are authored. They have not been executed in the development tool environment because no Rust compiler is available. The final Windows CI is the build gate; do not mark issues closed or claim a release before checking actual results.

Real Windows UX, resource measurements, actual BrowserOS Neo/Mobile MCP/tunnel/VPN and updater rollback acceptance remain unverified. Streamable HTTP is implemented; legacy SSE and richer discovery diagnostics remain incomplete. Compiled extension points are split into modules but a complete typed provider abstraction for every protocol/parser is not yet demonstrated. No claim of full issue completion; #12 explicitly deferred.

## Second pass

Initial Windows CI [run 48516521149](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48516521149) failed compiling the FakeNeo fixture (E0277). Changed its handler to the same Result<CallToolResult, McpError> contract used by production tools. Added curated catalog, explicit Docker Toolkit inventory, deterministic checkpoint and handoff, duplicate endpoint / health port checks, and additional documentation. #14–#17 track further work. Individual Docker server configuration discovery, STDIO bridge, complete multi-session recovery/AI backends, and live testing are not complete. No published version existed at the start of this pass, so the first package remains v0.1.0.

## Third pass

Windows CI 48518878833 passed tests, release compilation, archive creation and executable self-check, but failed early GUI launch (exit 1). The root cause was not visible in logs. Added a GUI startup diagnostic file, switched default renderer to wgpu (DirectX 12 on Windows, optional Glow via --renderer glow), and require explicit three-frame smoke marker/clean exit. The new code has not been built yet. Extended Docker inventory and explicit STDIO handshake, multiple sessions, bounded local runner with safe retry result protocol, and explicit script/Ollama/OpenAI/DeepSeek handoff summarization. No published prior version; integrated into first candidate. Native API/CLI agent-specific adapters, general STDIO-to-HTTP bridge, actual machine acceptance remain open. Do not equate static changes with successful release.

## Protocol audit follow-up

Branch develop/protocol-audit adds same-origin legacy SSE, partial/paginated metadata reporting, request generation fencing for inspector results, vault-backed HTTP bearer probes, and a tools-only loopback STDIO bridge with explicit allowlist and authentication policy. Terminal runner states now require manual review before a repeat. These are source changes only; no new Windows verification has run yet. Native agent-specific recovery adapters, authenticated legacy SSE and forwarding of prompts/resources/sampling are not implemented. Existing v0.1.0 CI 48521395114 checks a different immutable head (676467c); do not claim these follow-up changes passed that build.

Additional protocol follow-up: persistent per-session runner settings, durable bridge dispatch marker, JSON catalog extensions and real local protocol regression fixtures (legacy SSE roundtrip, blocked cross-origin SSE endpoint, bearer and Origin/Host policy). New tests are authored, not yet run. No additional CI was launched during the in-progress v0.1.0 workflow.

Further static review added same-origin authenticated SSE, a bounded SSE reconnect policy, per-session JSON editor synchronization, and opt-in IP stop-on-mismatch while a local runner is executing. Added authenticated SSE fixture. Changes remain uncompiled on the follow-up branch.

Added an explicit Codex CLI adapter using documented noninteractive JSONL and explicit thread resume. It consumes a reviewed local checkpoint, saves only thread identity/outcome, and does not retry failed agent turns or bypass provider limits. Fixture tests authored; actual Windows/CLI acceptance still required.

## Verified publication of v0.1.0

The Windows job and publish job of run 48521395114 completed successfully. PR #13 merged into master at bf85cbce7cab483af24e618b2dac160c1859112e; v0.1.0 is published with Windows x64 ZIP and SHA-256. Prior sections describe historical development states, not the current publication status. Follow-up PR #18 targets v0.2.0 and requires a separate build. Full real-machine MCP/tunnel/VPN, provider acceptance, UX/resource measurements and richer bridge capabilities remain open. No claim that every issue is closed. #12 stays roadmap.

## Follow-up update and migration audit

The develop/update-continuity-audit branch extends the v0.3.0 candidate with profile cards, safe bulk observed import, dependency-aware tunnel creation, stable-release staging with version validation, a binary/configuration-bound one-shot update plan, transaction lock, verified atomic swap and recovery acknowledgement. User locale/adapter overrides live under data; runtime defaults are embedded. The helper/restart success and rollback PowerShell fixture is prepared for the next final Windows gate. No CI has yet compiled this branch. Existing v0.3.0 CI runs an earlier head; do not infer test results for this branch from that run. Live Neo/Mobile handover, actual Windows GUI visual acceptance and different-version update remain open.

## Verified v0.3.0 baseline

Windows job 149122491115 in run 48538035769 passed the unit/integration suite, release build, portable preflight and multi-viewport GUI smoke. Only Cargo.lock changed in the final dependency pin. PR #20 merged at d909200e9d6011165205361b2a2698746af45d06, and recovery publication run 48541723814 published stable v0.3.0 with the verified artifact. The update-continuity branch now incorporates that baseline and prepares v0.3.1. The final gate uses a pre-pinned lockfile to avoid changing the PR head during publishing, and includes the isolated Windows update transaction fixture.

## Discovery and local data follow-up

Source-only audit on develop/discovery-vault-audit: saved endpoints are prioritized over opportunistic port candidates, known probes continue if listener enumeration is unavailable, individual health observations expire, and provider installation invalidates old health samples. Vault reads are bounded and non-regular local data files are rejected. Inspector displays discovered PID and capabilities. Added candidate priority, health expiry and malformed vault fixtures. These changes are not in the current v0.3.1 release run and have not yet been compiled. No extra CI triggered.

## v0.3.1 combined recovery candidate

Run 48544166597 passed compilation, automated tests, GUI and actual update/resume fixture; rollback fixture timed out using corrupt executable bytes. No stable v0.3.1 was published. Follow-up fixes suppress Windows loader/error dialogs for update processes, reject malformed PE before replacement, add bounded child termination and phase diagnostics, test immediate-exit and hung valid Windows executables plus malformed PE rejection, and wait for legacy/new readiness handshake completion. Discovery/vault audit integrated into the same release candidate. All follow-up changes require the single final Windows gate; live desktop, actual external MCP handover and different-version update remain open.

## Lifecycle follow-up

Source-only audit of current release candidate found a queued IP result could be stamped when the controller received it, rather than when it was actually observed, and one tick reused authorization across sequential awaited port checks. Follow-up records both monotonic and wall-clock observation times, requires fresh authorization immediately before each launch, expires health readings across wall-clock sleep/adjustment, retains a bounded existing-workload grace period during explicit launch rechecks, and performs a fresh IP check before an explicitly requested doctor. Unit fixtures added. This follow-up is separate from the in-flight v0.3.1 gate and has not been compiled or run.

Relay's permission is also an expiring lease shared with its independent worker. It is checked before job claim and again immediately before the tool call after MCP initialization. A stale/blocked lease allows only a pre-dispatch retry; it never replays an uncertain dispatch. Added a fixture verifying expiry without a controller refresh. These follow-up changes remain unverified until the next combined gate.

Provider diagnostic tasks are now single-flight and tracked. They cannot overlap config replacement or an app/client update; stop-all and shutdown cancel them. Relay authorization is refreshed/revoked on controller events rather than only timer ticks.

The follow-up additionally revokes Relay authorization at the beginning of stop/restart/shutdown, retries a startup whose lease expired while preparing the queue, and limits diagnostic process stdout/stderr and execution time. Windows diagnostic output regression fixture added.

## Published v0.3.1 baseline and v0.3.2 candidate

Run 48548243496 passed 73 automated tests, Release build, clean portable/GUI smoke, all five Windows update fixtures (success and managed resume, immediate failed startup rollback, hung startup rollback, IP guard, malformed PE). The publish job failed solely because Windows checkout CRLF differed from Linux LF in Cargo.lock. Recovery run 48552992022 verified exact lockfile contents after line-ending normalization, artifact SHA-256, and identical tested/merged trees; stable v0.3.1 is published, master 10967b5585f51350bdfbfdec802d18e7b8fbf627. v0.3.2 includes the subsequent IP freshness/Relay/diagnostic hardening in PR #23 and LF attributes. Separate final Windows gate required. Live actual migration, physical display behavior and different-version update remain open; do not infer them from CI.

## Reported native shell regression and combined v0.3.2 candidate

User reported v0.3.1 Mini View freezing after root hide; the old CI never hid the root. Replaced immediate GPU child viewports with independent Win32 shell and native interaction/visibility smoke. Main/theme/language improvements and appearance-only settings without workload stops. Also fixed v0.3.2 run 48553939221 diagnostic fixture (the successful child emitted more than 64 bytes); the actual output cap remains enforced; the fixture now runs a deterministic child Rust test harness instead of Windows shell quoting, checks overflow, successful output and timeout. See docs/windows-shell.md. The combined code candidate is uncompiled until the next final Windows gate. Physical desktop acceptance remains required.
