# Build once, verify once, publish the same Windows Portable ZIP

A Git commit SHA is provenance, not a reason to rebuild. The release plan compares tracked build inputs (path, file mode and blob identity); only README.md, README.ru.md, CHANGELOG.md, Markdown under docs/, and the explicitly enumerated release-only automation files are excluded. All other files are included by default, including new files, Cargo dependencies, version metadata, UI, assets, runtime configuration, tests and build/verification scripts. Documentation inside a reused ZIP may be older than the release notes.

The release workflow separates build/package, GUI smoke, updater smoke, and publication. Build uploads the ZIP and checksum before any GUI/updater work. A failed stage can be retried without rebuilding successful stages. A new run searches prior same-repository release runs for a non-expired artifact with identical functional inputs and build recipe; matching successful GUI/updater gates are reused. The selected ZIP is verified by its manifest and SHA-256, never recompiled to change a commit SHA. Publication-only changes do not affect build identity. A changed gate recipe invalidates that gate; a change to the shared build/test script is conservatively considered a build input.

Publication validates the actual proposed merge and merged contents, not commit equality or full-tree equality. A documentation-only merge, cherry-pick, or new commit with identical functional contents can use the existing ZIP. SHA checks remain only for provenance, race protection and preventing an already-published release/tag from being moved. Branch protections and failed verification gates are not bypassed.

Use the release workflow's manual dispatch for the final candidate; master dispatch only reuses existing artifacts (or no-ops for an already-published identical version). Release branch workflow edits may also trigger the final gate. Do not start a build after merge, after a docs-only change, or to recover failed publication. If the artifact expired and no release exists, a rebuild is unavoidable; if functional inputs changed, validate the new content.

The existing v0.8.1 run 49064713581 passed 208 Rust tests and packaging but failed GUI layout and did not upload the ZIP under the old workflow. That historical artifact cannot be recovered through Actions. Fix the real GUI defect before starting the new release gate.

Reusing an artifact and recording already-passed stages use lightweight Linux jobs, not Windows runners. Existing release tags remain immutable; an existing compatible draft is resumed without rebuilding. The policy tests create a disposable Git repository and exercise real docs-only commits/merges and ZIP checksum checks.

A PR head moving to a documentation-only commit while the workflow is queued is also accepted: preflight compares its functional inputs, rather than requiring the same SHA. Checkout SHA and artifact SHA remain provenance, not rebuild keys.
