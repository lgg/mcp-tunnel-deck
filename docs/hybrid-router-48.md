# Hybrid MCP Router — implementation checkpoint (#48)

Base: stable TunnelDeck v0.7.2, merge cf851b0b081f6fdf72689cff3015ea5e4e01b33e. This is a development branch, not a released feature.

## Candidate evaluation (source evidence, not executed compatibility)

| Candidate | Verified evidence | Decision |
|---|---|---|
| joshrotenberg/mcp-proxy v0.10.1 | Rust, MIT OR Apache-2.0, Windows x64 ZIP, SHA-256; source `src/main.rs` accepts `--config` and `--check`, not a documented version option. TOML supports exact filters, scoped bearer tokens, management credential separation, timeout/concurrency, direct tool exposure. Upstream tests use POST to root `/`. | Leading candidate; pinned for real binary gate. |
| TBXark/mcp-proxy v1.8.0 | Go Windows amd64 tar.gz, STDIO/legacy SSE/Streamable HTTP configuration, tool filters. | Fallback if upstream Rust protocol/interoperability gates fail. |
| IBM/mcp-context-forge v1.1.3 | Python application and database deployment; considerably broader operational footprint. | Not preferred for native lightweight Windows. |
| Docker MCP Gateway | Official CLI supports profiles and stdio/sse/streaming. Docker optional; use it as an upstream, not sole router. | Keep Docker lifecycle separate. |

Sources: https://github.com/joshrotenberg/mcp-proxy/tree/v0.10.1 ; https://github.com/TBXark/mcp-proxy/tree/v1.8.0 ; https://github.com/IBM/mcp-context-forge/releases ; https://docs.docker.com/reference/cli/docker/mcp/gateway/run/ ; https://docs.docker.com/ai/mcp-catalog-and-toolkit/cli/ .

Pin: `mcp-proxy-x86_64-pc-windows-msvc.zip`, asset ID 834332381, 11,335,168 bytes, SHA-256 `b2748a29586dc3fe49ed2f0ad67f4e64f3fd1782196b03ec7c493359d16ba4d0`. Keep upstream license notices in extracted archive; no repackaged upstream binary in this checkpoint.

## Architecture / security

Router is a typed extension of an ordinary owned profile, no second process controller. Its generated TOML is content-addressed in private storage. Supervisor preparation validates the binary receipt and runs the actual upstream `--check`. Local sources are existing standalone profiles, including native STDIO adapters already exposed through TunnelDeck's bridge. Router owns no upstream process. Router sources must be explicitly reviewed and have nonempty exact allowlists; scoped bearer token also limits client tool names; admin credentials absent, resources/prompts hidden, no retry/hedge/cache, read-only annotations required unless write access explicitly approved. Ingress and upstream credentials use separate DPAPI references; no plaintext credential in generated configuration or argv. Stable namespace names use lower-case alphanumerics and `__` separator.

This slice supports typed local and explicitly authorized saved LAN Streamable HTTP routes at source-code level. Do not treat it as public HTTPS support, generic legacy SSE adaptation, complete Docker management, validated actual tool-call compatibility, or a finished release. Upstream source inspection is not runtime proof. Must test the exact binary and actual routes before selecting it definitively.

## Checkpoint matrix

- A1 existing architecture, workflows, stable base reviewed. Complete for this pass; preserve existing controller.
- A2 comparison and pinned source reviewed; actual binary protocol, resource/failure tests pending.
- A3 typed plan, pinned installer, config generation and supervisor preparation implemented, uncompiled; lifecycle/repair UI and proof pending.
- A4 ingress config implemented, tunnel integration and actual negative test pending.
- B1–B5 Docker detection/profile management/catalog matrix: see current checkpoint below.
- C1–C5 native adapters, generic setup, remote transport, route assignment: remaining; existing five adapters preserved.
- D1–D4 unified onboarding, dedicated Router page, recommended setup, revision/UX: remaining.
- E1–E4 protocol fidelity, tool policy, security, cloud setup: partial source design only; actual proofs pending.
- F1–F5 mixed topology tests, real binary, Windows UX/resources, docs/release, follow-ups: remaining.

No remote CI triggered. Local execution environment lacks Rust and cannot resolve github.com for downloading upstream assets. The final Windows gate must fetch the pinned binary and exercise authenticated mixed topology, failure isolation and real call behavior before release. Do not mark the roadmap complete until all original issue gates are satisfied.

## Follow-up implementation
Added private binary installation receipts, exact review digest, source inspection and dedicated EN/RU Router page; local profile creation uses the existing configuration revision and impact review. Secret rotations stop the router and dependent tunnel before rebuilding; upstream processes remain separate. Still uncompiled. Upstream v0.10.1 `src/admin.rs` also starts an unconditional 10-second `health_check()` loop even without admin credentials; it pings rather than lists tools, but its resource impact and #28 compatibility must be assessed before final candidate selection. Do not mark the 12-hour/event-driven criterion complete. Secure remote sources, guard forwarding, full generic installation and Docker setup are still pending.

## Guarded runtime checkpoint

The existing owned-process supervisor launches a headless TunnelDeck router wrapper, not the upstream binary directly. The wrapper validates the registered binary receipt and saved content-addressed plan, resolves each reviewed credential from the vault, starts a loopback-only bearer-authenticated forwarding route per source, then owns the upstream proxy in an existing job/process wrapper. Caller authorization is not forwarded upstream; upstream authorization is independent. Redirects/proxies are disabled, and the existing request/response bounds apply. Local and saved explicitly authorized LAN profiles are eligible, and LAN authorization/endpoint changes invalidate the saved route. Public HTTPS routing, offline-source isolation under the actual upstream implementation, legacy SSE, Docker lifecycle and catalog, setup and provider completion remain pending. The added negative tests have not been executed. No intermediate CI. Stable master and release remain v0.7.2. Roadmap baseline: 1/27 criteria (A1 inspected), 26 remaining; no completion claim for uncompiled implementation.


## Continuation checkpoint — 2026-12-13

Base for this pass: `caa206ee7d2c77270e8a02f1843269bd08fb7871`. Six implementation commits since that base:
- `9773fa7` — explicitly authorized public HTTPS origins, public-address DNS checks and pinned resolution, observe-only profiles and network-change invalidation.
- `b61e132` — native and Docker source drafts, structured executable/arguments/cwd, environment vault references, exact Docker catalog/profile membership operations, Docker state distinctions.
- `6252a8f` — revision-bound metadata review, executable digest and immutable bridge settings, exact reviewed tool subset, credential rotation stop behavior.
- `cd3290a` — shared source/Docker setup panels in Welcome, Router and Recommended, Explorer folder picker, localized UI and explicit review.
- `f5217be` — Docker inventory refresh with actual operation result, known management-tool exclusions and source review race fix; do not mark a newly saved source as verified.
- `b3cfe83` — legacy SSE source via the existing tools-only authenticated Streamable HTTP bridge; explicit origin and optional upstream vault reference, same-origin SSE message transport, separate local ingress credential. No upstream process ownership for SSE.

Evidence: parsed the current frontend and test file in V8 (syntax only), EN/RU key parity and referenced static UI keys checked, six extracted source-payload assertions passed (native/Docker/SSE plus three invalid argv inputs). These checks are not a full Node test run or Rust/Windows/GUI verification. Rust regression tests are added but unexecuted. GitHub MCP writes are available; this environment has no Rust compiler and cannot directly resolve github.com to fetch artifacts. No intermediate CI triggered. PR #49 stays draft; master/release stay v0.7.2.

### Remaining work and actual gates

- A2–A4: run pinned binary against real protocol fixtures; verify failure isolation, secure ingress/admin behavior, compatibility and resource use; finish install repair/update/rollback/removal, explicit router autostart, logs and provider integration. Upstream unconditional 10-second ping loop needs resource/monitoring assessment.
- B1–B4: Docker source and profile/catalog CLI/UI code exists, but real Toolkit CLI and one real catalog member remain unverified. Complete local context revalidation at actual gateway startup, membership and lifecycle/status reconciliation, official dependency setup and recovery; verify native-only use and Docker absent/stopped/ready. B5: reviewed 28-entry catalog matrix and real catalog IDs.
- C1–C3: existing five adapters retained; generic native and SSE path implemented at source level, but guided package/ZIP install/update/repair/rollback/uninstall and five approved recipe validations remain. C4: remote HTTPS and legacy SSE source code exists; verify network boundaries, DNS failures and cancellation. C5: complete explicit router/direct/both assignment, staged verification and rollback, migration, no unrelated process restart.
- D1–D4: integrated setup panels and router page exist; complete recommended source cards, route choice/resume, per-source health/logs, stale status and config transaction audit, UI proof.
- E1–E4: real aggregate session/tools/call and permissions tests are still required; prove pagination, collisions, schema/result fidelity, bounded failures, cancellation, no unsafe management methods, refresh behavior and provider/cloud instructions.
- F1–F5: complete mixed-topology tests and real pinned binary gate, Windows test and load evidence, docs/version and single final release workflow. Publish stable release and verify assets before closing issue; update follow-up #40/#41 and physical acceptance #26.

Known review items: remote DNS currently resolved before router starts, so unavailable DNS can prevent aggregate initialization; assess fail-closed per-connection DNS and real upstream offline behavior. Docker context is validated at review but must be revalidated at start. Management-tool exclusions are exact known-name restrictions, not a proof of benign arbitrary tool behavior. SSE integration is not runtime-verified and requires compile/protocol tests. No changes to the existing release workflow or published tags.

Issue progress remains conservatively **1/27 criteria completely verified**; the six new code commits implement substantial portions of the remaining 26, but do not constitute verified completion of those compound criteria.


## Continuation from a929490 — current implementation evidence

- `918e5c8`: per-connection reviewed public DNS resolution; Docker context and selected profile fingerprint revalidation before launch.
- `2e6862a`: isolated exact-path authenticated router ingress; upstream admin inaccessible through the tunnel; independent internal token; runtime dependency and confirmation invalidation fixes.
- `738546c`: mandatory actual pinned-binary integration fixture in the existing final Windows Cargo test gate (real STDIO bridge, two HTTP fixture backends, concurrent calls, exact tools, schema fidelity, authentication, separate sessions, offline backend and direct route independence).
- `9526c7b`: five pinned recommended recipes including verified Screenshot ZIP, Windows MCP, Screencast, Chrome DevTools and Playwright; Explorer runtime/workspace selection.
- `9f66ca5`: guarded remote HTTPS direct routing, Router/Direct/Both choices, independent route state and explicit dual-route approval.
- `e420ab2`: reviewed in-place generic source edit/repair, preserve linked route identity and prevent narrowing existing router grants, full selected bridge tool schema digest checked at start.
- `e9c88a7`: paginated exact tool inspection, revision/expiry/one-use router grants, known Docker engine/socket exclusions.
- `81659fe`: keep private port reserved until child spawn; deterministic offline fixture and awaited task stop; 30-source/900-tool static regression and limit rejection.
- `9747069`: [28-component catalog matrix](hybrid-router-48-catalog.md), four verified exact registry IDs, UI excludes prohibited and unknown Docker entries.
- Final checkpoint: fixed three missing static localization references, added frontend route-choice regression cases.

### Current gates (do not repeat implemented work)

A: typed installer/receipt and runtime ownership, guarded ingress and route policy exist. Complete install repair/rollback/remove lifecycle and useful logs/autostart UX, then verify actual pinned binary, including no admin exposure, offline-at-start behavior, cancellation, and upstream 10-second health loop cost.

B: optional Docker status/context/inventory/profile create/add/remove and launch review implemented. Catalog identity matrix complete as source research; actual Docker Toolkit operations and at least one real authorized registry entry remain unverified. Improve lifecycle recovery and official dependency guidance. Do not equate fixture HTTP backend with Docker Gateway.

C/D: native/Docker/SSE generic setup, five pinned recipes, in-place source edit, explicit route choice and remote support implemented. Complete safe generic package lifecycle/rollback/uninstall, router lifecycle UI, route migration verification and final GUI tests. Do not silently remove old direct tunnels. Runtime dependency downloads and upstream recipe compatibility have not been executed.

E/F: exact review grants, separate authentication, guarded routing and test source exist. Execute the real Windows pinned-router gate only after remaining code is complete. Confirm actual tunnel compatibility, schema/result fidelity, offline isolation, cancellation and resource behavior. Static 30-source test is not runtime load evidence. Update docs/version and publish only verified release. #40/#41 remain follow-up, physical/account acceptance #26 is separate.

Evidence in this pass: V8 syntax parsing for app.js and test.cjs; EN/RU 900-key parity; 12 extracted payload/route/pending-tunnel assertions passed. Three missing translation references found and corrected. This is not a full Node/GUI or Rust test execution. Rust compiler and direct upstream binary download unavailable in this environment. No intermediate CI; no merge or release. Stable v0.7.2 unchanged. Compound criteria remain unverified until their required tests pass.


## Continuation from d8c138b — implementation and verification checkpoint

- `514d15a`: repair drafts remain readable after missing runtime, block port changes with linked tunnels, reviewed autostart, bounded configuration history and restoration.
- `6ca30d8`: controller-enforced, revision-bound migration retirement requires live shared processes, current MCP/provider checks, fresh explicit web confirmation; retains old direct config and supports restart. History and remove UI.
- `7fbc52f` / `c3e3863`: verified side-by-side binary repair, manifests, removal only of unchanged unused installation trees and UI.
- `a0d84ab`: native Windows listener ownership verification before ingress authorization; live IP leases, selective router/tunnel rebuild and confirmation invalidation; exact linked tunnel endpoint and credential reference.
- `4a71ee2` / `cb4551e`: local SHA-256 ZIP import, Explorer pickers, full managed-tree verification, repair regression, initially offline upstream in real-proxy test and non-ASCII path.
- `f76a73c`: actual runtime fixture with 30 sources and paginated 900 tools, calls to every source and measured elapsed time (not yet executed).
- `0cb0cdc` / `3a506cf`: guided exact npm/uv preparation, separate execution review, per-source event history and grouped controls, Docker setup guidance, migration/selective-rebuild tests.
- Final GUI smoke expanded to 40 rendered views in each locale/width pass, including Router, ZIP and package forms; README and setup guide updated.

Verification boundary: the 486-assertion frontend suite passed in a V8 compatibility harness before the later UI additions; changed JavaScript was syntax-checked, and locale keys stayed in parity. The final Windows workflow must run the real Node test suite, compile Rust, execute the pinned binary and GUI checks, and verify exact artifact publication. No Rust compiler or direct GitHub artifact network in the development sandbox. No intermediate CI. Do not equate written tests with successful tests.

Known limitations to communicate: pinned upstream 10-second protocol ping loop is independent of TunnelDeck's default 12-hour metadata checks; no repeated inventory or tool calls in routine app polling. A backend skipped during upstream initialization needs explicit router restart after recovery; no silent dynamic grant expansion. Package versions are pinned at the top level, not a fully locked transitive dependency graph; rollback restores a reviewed command, not a guaranteed offline package snapshot. Shared runtime caches are not automatically deleted. Docker engine/Toolkit and physical/account acceptance require the corresponding available host and authorized configuration; the HTTP fixture is not actual Docker Gateway. No unsupported resource/prompt or arbitrary client protocol claims. Release remains conditional on all mandatory gates.
