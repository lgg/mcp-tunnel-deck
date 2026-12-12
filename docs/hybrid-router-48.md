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
- B1–B4 Docker detection/profile management/catalog matrix: remaining.
- C1–C5 native adapters, generic setup, remote transport, route assignment: remaining; existing five adapters preserved.
- D1–D4 unified onboarding, dedicated Router page, recommended setup, revision/UX: remaining.
- E1–E4 protocol fidelity, tool policy, security, cloud setup: partial source design only; actual proofs pending.
- F1–F5 mixed topology tests, real binary, Windows UX/resources, docs/release, follow-ups: remaining.

No remote CI triggered. Local execution environment lacks Rust and cannot resolve github.com for downloading upstream assets. The final Windows gate must fetch the pinned binary and exercise authenticated mixed topology, failure isolation and real call behavior before release. Do not mark the roadmap complete until all original issue gates are satisfied.

## Follow-up implementation
Added private binary installation receipts, exact review digest, source inspection and dedicated EN/RU Router page; local profile creation uses the existing configuration revision and impact review. Secret rotations stop the router and dependent tunnel before rebuilding; upstream processes remain separate. Still uncompiled. Upstream v0.10.1 `src/admin.rs` also starts an unconditional 10-second `health_check()` loop even without admin credentials; it pings rather than lists tools, but its resource impact and #28 compatibility must be assessed before final candidate selection. Do not mark the 12-hour/event-driven criterion complete. Secure remote sources, guard forwarding, full generic installation and Docker setup are still pending.

## Guarded runtime checkpoint

The existing owned-process supervisor launches a headless TunnelDeck router wrapper, not the upstream binary directly. The wrapper validates the registered binary receipt and saved content-addressed plan, resolves each reviewed credential from the vault, starts a loopback-only bearer-authenticated forwarding route per source, then owns the upstream proxy in an existing job/process wrapper. Caller authorization is not forwarded upstream; upstream authorization is independent. Redirects/proxies are disabled, and the existing request/response bounds apply. Local and saved explicitly authorized LAN profiles are eligible, and LAN authorization/endpoint changes invalidate the saved route. Public HTTPS routing, offline-source isolation under the actual upstream implementation, legacy SSE, Docker lifecycle and catalog, setup and provider completion remain pending. The added negative tests have not been executed. No intermediate CI. Stable master and release remain v0.7.2. Roadmap baseline: 1/27 criteria (A1 inspected), 26 remaining; no completion claim for uncompiled implementation.
