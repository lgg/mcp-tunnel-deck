"use strict";
const assert=require("node:assert/strict");
const {excluded,treeKey,jobRecipe,trustedBranch}=require("./release-reuse.cjs");
const line=(file,sha="a")=>"100644 blob "+sha.repeat(40)+"\t"+file;
const base=[line("Cargo.lock"),line("src/main.rs"),line("frontend/app.js"),line("tests/windows_process.rs"),line("scripts/windows-release-gate.ps1")];
const key=entries=>treeKey(entries.join("\n"));
for(const name of ["README.md","README.ru.md","CHANGELOG.md","docs/windows-shell.md",".github/workflows/release.yml","scripts/publish-windows-release.ps1","scripts/release-reuse.cjs"]){assert.ok(excluded(name));assert.equal(key([...base,line(name)]),key([...base,line(name,"b")]))}
for(const name of ["Cargo.toml","Cargo.lock","src/main.rs","frontend/app.js","frontend/style.css","locales/ru.json","assets/logo.svg","adapters/mobile-mcp.json","catalog/recommended.json","tauri.conf.json","build.rs","tests/windows_process.rs","scripts/windows-release-gate.ps1","scripts/windows-update-smoke.ps1","docs/runtime.json","frontend/README.md","new-source.xyz"]){assert.equal(excluded(name),false);assert.notEqual(key([...base,line(name)]),key([...base,line(name,"b")]))}
assert.notEqual(key(base),key(base.slice(1)));assert.notEqual(key(base),key([...base,line("src/new.rs")]));
assert.notEqual(key([line("src/main.rs")]),key([line("src/renamed.rs")]));
const wf="jobs:\n  build:\n    runs-on: windows-2022\n    steps:\n      - run: cargo test\n  gui:\n    steps:\n      - run: smoke\n  publish:\n    steps:\n      - run: publish\n";
assert.equal(jobRecipe(wf,"build"),jobRecipe(wf.replace("run: publish","run: publish-v2"),"build"));
assert.equal(jobRecipe(wf,"build"),jobRecipe(wf.replace("run: smoke","run: smoke-v2"),"build"));
assert.notEqual(jobRecipe(wf,"gui"),jobRecipe(wf.replace("run: smoke","run: smoke-v2"),"gui"));
assert.notEqual(jobRecipe(wf,"build"),jobRecipe(wf.replace("cargo test","cargo build"),"build"));
assert.equal(jobRecipe(wf,"updater"),null);assert.ok(trustedBranch("master"));assert.ok(trustedBranch("release/v0.8.1"));assert.equal(trustedBranch("feature/random"),false);
console.log("Release reuse policy regression tests passed");
