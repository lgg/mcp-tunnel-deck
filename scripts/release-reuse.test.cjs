"use strict";
const assert=require("node:assert/strict");
const {excluded,treeKey,jobRecipe,trustedBranch}=require("./release-reuse.cjs");
const line=(file,sha="a")=>"100644 blob "+sha.repeat(40)+"\t"+file;
const base=[line("Cargo.lock"),line("src/main.rs"),line("frontend/app.js"),line("tests/windows_process.rs"),line("scripts/windows-release-gate.ps1")];
const key=entries=>treeKey(entries.join("\n"));
for(const name of ["README.md","README.ru.md","CHANGELOG.md","docs/windows-shell.md",".github/workflows/release.yml","scripts/publish-windows-release.ps1","scripts/release-reuse.cjs","scripts/windows-release-gate.ps1","scripts/windows-update-smoke.ps1"]){assert.ok(excluded(name));assert.equal(key([...base,line(name)]),key([...base,line(name,"b")]))}
for(const name of ["Cargo.toml","Cargo.lock","src/main.rs","frontend/app.js","frontend/style.css","locales/ru.json","assets/logo.svg","adapters/mobile-mcp.json","catalog/recommended.json","tauri.conf.json","build.rs","tests/windows_process.rs","docs/runtime.json","frontend/README.md","new-source.xyz"]){assert.equal(excluded(name),false);assert.notEqual(key([...base,line(name)]),key([...base,line(name,"b")]))}
assert.notEqual(key(base),key(base.slice(1)));assert.notEqual(key(base),key([...base,line("src/new.rs")]));
assert.notEqual(key([line("src/main.rs")]),key([line("src/renamed.rs")]));
const wf="jobs:\n  build:\n    runs-on: windows-2022\n    steps:\n      - run: cargo test\n  gui:\n    steps:\n      - run: smoke\n  publish:\n    steps:\n      - run: publish\n";
assert.equal(jobRecipe(wf,"build"),jobRecipe(wf.replace("run: publish","run: publish-v2"),"build"));
assert.equal(jobRecipe(wf,"build"),jobRecipe(wf.replace("run: smoke","run: smoke-v2"),"build"));
assert.notEqual(jobRecipe(wf,"gui"),jobRecipe(wf.replace("run: smoke","run: smoke-v2"),"gui"));
assert.notEqual(jobRecipe(wf,"build"),jobRecipe(wf.replace("cargo test","cargo build"),"build"));
assert.equal(jobRecipe(wf,"updater"),null);assert.ok(trustedBranch("master"));assert.ok(trustedBranch("release/v0.8.1"));assert.equal(trustedBranch("feature/random"),false);
console.log("Release reuse policy regression tests passed");

const fs=require("node:fs"),os=require("node:os"),path=require("node:path"),{execFileSync}=require("node:child_process");
const {inputKey,same,tagAt,verify,stageRecipe,sameGates}=require("./release-reuse.cjs"),{createHash}=require("node:crypto");
const dir=fs.mkdtempSync(path.join(os.tmpdir(),"tunneldeck-release-policy-")),cwd=process.cwd();
const git=(...args)=>execFileSync("git",args,{cwd:dir,encoding:"utf8",stdio:["ignore","pipe","pipe"]}).trim();
const put=(name,data)=>{const file=path.join(dir,name);fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,data)};
const commit=msg=>{git("add","-A");git("commit","-m",msg);return git("rev-parse","HEAD")};
try{
 git("init","-b","master");git("config","user.name","Policy test");git("config","user.email","policy@example.invalid");git("config","commit.gpgsign","false");git("config","core.autocrlf","false");process.chdir(dir);
 put("Cargo.toml",'[package]\nversion = "0.8.1"\n');put("src/main.rs","original code");put("README.md","original docs");put("docs/help.md","old");
 const phases=["Preflight","Prepare","Build","Package","Smoke","Cleanup"];const gate=phases.map(p=>"    '"+p+"' {\n        "+p+" command\n    }").join("\n");put("scripts/windows-release-gate.ps1",gate);put("scripts/windows-update-smoke.ps1","updater command");put(".github/workflows/release.yml",wf+"  updater:\n    steps:\n      - run: updater\n");const source=commit("original");
 git("switch","-c","release/v0.8.1");put("README.md","updated docs");const docs=commit("docs only");assert.notEqual(source,docs);assert.equal(inputKey(source),inputKey(docs));same(source,docs);
 git("switch","master");put("docs/help.md","different docs");commit("master docs");git("merge","--no-ff","release/v0.8.1","-m","merge docs");const merged=git("rev-parse","HEAD");assert.notEqual(source,merged);same(source,merged);assert.equal(tagAt(merged),"v0.8.1");
 const name="TunnelDeck-v0.8.1-windows-x64.zip",bytes=Buffer.from("fixture archive bytes"),digest=createHash("sha256").update(bytes).digest("hex");
 put("artifact/"+name,bytes);put("artifact/"+name+".sha256",digest+"  "+name+"\n");put("artifact/verified.json",JSON.stringify({schema:1,sha:source,tag:"v0.8.1",archive:name,digest}));
 assert.equal(verify("artifact",merged,"v0.8.1").sha,source);
 put("artifact/"+name,"modified bytes");assert.throws(()=>verify("artifact",merged,"v0.8.1"),/checksum/);fs.rmSync(path.join(dir,"artifact"),{recursive:true,force:true});
 put("scripts/windows-release-gate.ps1",gate.replace("Preflight command","preflight policy changed"));const preflight=commit("preflight only");same(source,preflight);sameGates(source,preflight);
 put("scripts/windows-release-gate.ps1",gate.replace("Smoke command","GUI test changed"));const gui=commit("GUI gate only");same(source,gui);assert.equal(stageRecipe(source,"build"),stageRecipe(gui,"build"));assert.equal(stageRecipe(source,"updater"),stageRecipe(gui,"updater"));assert.notEqual(stageRecipe(source,"gui"),stageRecipe(gui,"gui"));assert.throws(()=>sameGates(source,gui),/Verification recipe changed: gui/);
 put("scripts/windows-update-smoke.ps1","updater test changed");const update=commit("updater gate only");same(gui,update);assert.equal(stageRecipe(gui,"build"),stageRecipe(update,"build"));assert.equal(stageRecipe(gui,"gui"),stageRecipe(update,"gui"));assert.notEqual(stageRecipe(gui,"updater"),stageRecipe(update,"updater"));
 put("src/main.rs","changed code");const changed=commit("code");assert.throws(()=>same(source,changed),/Functional build inputs changed/);
}finally{process.chdir(cwd);fs.rmSync(dir,{recursive:true,force:true})}
console.log("Real Git commits, docs-only merge, content change and ZIP integrity regression tests passed");
