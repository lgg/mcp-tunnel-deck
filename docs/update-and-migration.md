# Portable update transaction and migration acceptance

## Application update
The new updater stages only a verified stable GitHub asset, checks the digest and embedded version, uses unique staging directories and records the explicit requested profile IDs with a configuration digest, exact staged EXE digest and one-shot nonce. Applying stops only owned managed profiles in reverse dependency order. Relay must be stopped and runner/handoff/Docker probe tasks finished. External processes are not touched. The helper holds a transaction lock, verifies the previous binary backup and swaps the EXE atomically on Windows. The replacement renders three root frames before signalling readiness. It may resume the requested profiles only after the helper commits the transaction; the normal fresh IP gate and port checks still apply. New helpers require an active matching resume intent rather than falling back to autostart if the intent is missing. Legacy helpers (v0.2/v0.3) cannot preserve previously requested profiles; their first upgrade uses configured autostart.

If interrupted, normal launch suppresses automatic starts. Inspect current version and data/backups; use the explicit acknowledgement in Updates only if the current EXE and backup match the recorded hashes. The tool preserves verified backups and never chooses an unknown binary or deletes unknown temp files. A failed replacement restores the verified backup; no uncertain runner or Relay call is replayed. A rollback keeps the resume intent for manual inspection. There is no automatic rollback across an unverified configuration schema change.

Runtime EN/RU defaults and the built-in Neo/Mobile adapter files are embedded in the EXE, so stale old packaged copies cannot override the new runtime defaults. Keep custom translations and adapter overrides under data/locales and data/adapters; other custom packaged entries remain available. Package documentation/other non-runtime files are refreshed by unpacking the full verified portable ZIP, not replaced by the EXE updater. User data is not overwritten.

## Existing tunnel handover
1. Keep the two current external MCPs/tunnels running. Import existing OpenAI YAML files in Profiles, add as observed, and Save. Imports retain original paths; no credentials copied.
2. Confirm underlying MCP and tunnel readiness separately. Existing local MCP profiles can supply a readiness dependency and a vault probe reference.
3. Set the actual existing tunnel-client EXE in Settings. Stop only the specific original external tunnel yourself; switch its imported profile to Direct, Save, and Start. The occupied health-port check prevents a duplicate. Repeat for the second tunnel only after the first works. Never stop both external connections before validating one.
4. To revert, stop the owned TunnelDeck profile, switch to Observe and restart the original command. Verify the remote tool calls from the consumer, not merely local health.
5. Test updater from a disposable copy first, then with real profiles. Check same config, DPAPI, SQLite data, widget position, and remote Neo/Mobile calls after restart.

## Verification
Unit tests cover resume nonce/config binding, observed imports and health-port conflict, atomic replacement and interrupted transaction acknowledgement. scripts/windows-update-smoke.ps1 exercises the actual helper/restart path on isolated fixture directories (same executable on success and a valid native executable that exits before readiness and another that hangs for rollback); it checks retained configuration, sentinel data, verified backup, journal cleanup and one-shot intent. This does not substitute for different-version real-user update and actual live tunnel acceptance.

The Windows fixture also enrolls a non-autostart harmless command that writes a local marker: successful replacement must restore it, while rollback and an enabled unavailable-IP guard must not. The settings editor now distinguishes draft from saved configuration; replacement is disabled while edits are unsaved. Manual stop during pending update cancels automatic resume. All of these cases require successful final CI before claiming verified.

Update audit: Windows loader/crash dialogs are disabled for helper and post-update startup; invalid x64 PE headers are rejected before replacement. The helper records fixed phase labels without secret data, terminates a failed child with bounded waiting, verifies rollback, and the fixture covers both immediate failure and a hung replacement. The previous CI timed out on a corrupt executable; a loader dialog is a suspected cause, not confirmed. These changes require a fresh final Windows gate.

Legacy helper compatibility: replacement waits until its readiness marker is removed by the old helper; the current helper additionally holds a transaction lock. If the handshake remains unresolved after 60 seconds, managed startup stays fenced and the user may inspect/acknowledge the interrupted transaction. Malformed PE rejection is tested separately before any swap, rather than relying on Windows to launch invalid bytes.

Public repository: v0.5.0 checks stable GitHub metadata without a token and downloads the named public ZIP through a verified HTTPS route. Existing GitHub secret references are retained for config compatibility but not used by the app updater. v0.4.0 and older may still require the previously configured token; manual portable download is available.

### v0.6.0 desktop migration

The executable is replaced using the existing verified update transaction and preserves `data/` and DPAPI references. WebView2 is required; its private `webview-cache/` is separate from application settings and need not be migrated. A failed post-update WebView startup does not acknowledge the transaction and the existing helper rolls back. Back up `data/` before manual replacement.
