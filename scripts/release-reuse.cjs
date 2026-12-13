"use strict";
const {execFileSync}=require("node:child_process");
const {createHash}=require("node:crypto");
const fs=require("node:fs"),path=require("node:path");
const repo=process.env.GITHUB_REPOSITORY,token=process.env.GH_TOKEN;
const hash=x=>createHash("sha256").update(x).digest("hex");
const git=(...args)=>execFileSync("git",args,{encoding:"utf8",maxBuffer:16*1024*1024}).trimEnd();
const releaseOnly=new Set([".github/workflows/release.yml",".github/workflows/branch-cleanup.yml","scripts/publish-windows-release.ps1","scripts/prune-integrated-branches.ps1","scripts/release-reuse.cjs","scripts/release-reuse.test.cjs","scripts/windows-release-gate.ps1","scripts/windows-update-smoke.ps1"]);
function excluded(p){return releaseOnly.has(p)||/^(README(?:\.ru)?|CHANGELOG)\.md$/.test(p)||/^docs\/.*\.md$/.test(p)}
function treeKey(lines){return hash(lines.split(lines.includes("\0")?"\0":"\n").filter(Boolean).filter(l=>{const i=l.indexOf("\t");if(i<0)throw Error("Invalid git tree entry");return !excluded(l.slice(i+1))}).join("\0"))}
function inputKey(ref){return treeKey(git("ls-tree","-r","--full-tree","-z",ref))}
function jobRecipe(yml,name){const lines=yml.replace(/\r/g,"").split("\n"),start=lines.indexOf("  "+name+":");if(start<0)return null;let end=start+1;while(end<lines.length&&!/^  [A-Za-z0-9_-]+:\s*$/.test(lines[end]))end++;return hash(lines.slice(start,end).join("\n").trimEnd())}
function gateParts(source){const lines=source.replace(/\r/g,"").split("\n"),marks=[];for(let i=0;i<lines.length;i++){const m=lines[i].match(/^    '(Preflight|Prepare|Build|Package|Smoke|Cleanup)' \{$/);if(m)marks.push([m[1],i])}if(marks.length!==6||new Set(marks.map(m=>m[0])).size!==6)throw Error("Unrecognized release gate phases");const prefix=lines.slice(0,marks[0][1]).join("\n");return Object.fromEntries([["prefix",prefix],...marks.map(([name,start],i)=>[name,lines.slice(start,marks[i+1]?.[1]??lines.length).join("\n").trimEnd()])])}
function stageRecipe(ref,name){const wf=git("show",ref+":.github/workflows/release.yml"),job=jobRecipe(wf,name);if(!job)return null;const p=gateParts(git("show",ref+":scripts/windows-release-gate.ps1")),keys=name==="build"?["prefix","Prepare","Build","Package"]:name==="gui"?["prefix","Prepare","Smoke"]:["prefix","Prepare"];return hash(JSON.stringify([job,...keys.map(k=>p[k]),name==="updater"?git("show",ref+":scripts/windows-update-smoke.ps1"):null]))}
function sameGates(a,b){for(const stage of ["build","gui","updater"])if(stageRecipe(a,stage)!==stageRecipe(b,stage))throw Error("Verification recipe changed: "+stage+"; rerun only affected stage")}
function same(a,b){if(inputKey(a)!==inputKey(b))throw Error("Functional build inputs changed; verified ZIP cannot be reused")}
function ensureRef(ref){try{git("cat-file","-e",ref+"^{commit}")}catch{git("fetch","--no-tags","origin",ref);git("cat-file","-e",ref+"^{commit}")}}
function tagAt(ref){const m=git("show",ref+":Cargo.toml").match(/^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"\s*$/m);if(!m)throw Error("Invalid package version");return "v"+m[1]}
function trustedBranch(b){return b==="master"||b==="feature/visual-polish-50"||/^release\/v\d+\.\d+\.\d+$/.test(b)}
function eligible(run){return run.status==="completed"&&run.head_repository?.full_name===repo&&["push","workflow_dispatch"].includes(run.event)&&trustedBranch(run.head_branch)&&/^[0-9a-f]{40}$/.test(run.head_sha)&&run.path===".github/workflows/release.yml"}
async function api(endpoint,allow404=false){const url=process.env.GITHUB_API_URL+"/repos/"+repo+endpoint;const res=await fetch(url,{headers:{Authorization:"Bearer "+token,Accept:"application/vnd.github+json","X-GitHub-Api-Version":"2022-11-28"}});if(allow404&&res.status===404)return null;if(!res.ok)throw Error("GitHub API "+res.status+" "+endpoint);return res.json()}
function outputs(values){fs.appendFileSync(process.env.GITHUB_OUTPUT,Object.entries(values).map(([k,v])=>k+"="+v+"\n").join(""));console.log(values)}
function verify(dir,target,tag){const m=JSON.parse(fs.readFileSync(path.join(dir,"verified.json"),"utf8"));const asset="TunnelDeck-"+tag+"-windows-x64.zip";if(m.schema!==1||! /^[0-9a-f]{40}$/.test(m.sha)||m.tag!==tag||m.archive!==asset||! /^[0-9a-f]{64}$/.test(m.digest))throw Error("Invalid portable manifest");ensureRef(m.sha);same(m.sha,target);if(tagAt(m.sha)!==tag)throw Error("Manifest version mismatch");if(hash(fs.readFileSync(path.join(dir,asset)))!==m.digest||fs.readFileSync(path.join(dir,asset+".sha256"),"utf8").trim()!==m.digest+"  "+asset)throw Error("Portable archive checksum mismatch");return m}
async function plan(){
 if(repo!=="lgg/mcp-tunnel-deck"||!token)throw Error("Invalid release context");
 const ref=process.env.GITHUB_SHA,branch=process.env.GITHUB_REF_NAME,tag=tagAt(ref),key=inputKey(ref);
 if(!trustedBranch(branch)||(branch.startsWith("release/")&&branch!=="release/"+tag))throw Error("Invalid release branch/version");
 const published=await api("/releases/tags/"+tag,true);
 if(published&&!published.draft){
  git("fetch","--no-tags","origin","refs/tags/"+tag);same("FETCH_HEAD",ref);
  const assets=(await api("/releases/"+published.id+"/assets?per_page=100"));
  const names=["TunnelDeck-"+tag+"-windows-x64.zip","TunnelDeck-"+tag+"-windows-x64.zip.sha256"];
  if(!names.every(name=>assets.some(a=>a.name===name&&a.state==="uploaded"&&a.size>0&&/^sha256:[0-9a-f]{64}$/.test(a.digest||""))))throw Error("Existing published release has missing or invalid assets; recover publication without rebuilding");
  outputs({tag,key,done:true,run:"",gui:false,updater:false});return
 }
 const recipes=Object.fromEntries(["build","gui","updater"].map(n=>[n,stageRecipe(ref,n)]));
 let best=null;
 for(let page=1;page<=10;page++){
  const data=await api("/actions/workflows/release.yml/runs?status=completed&per_page=100&page="+page);
  for(const run of data.workflow_runs||[]){
   if(!eligible(run)||run.id===Number(process.env.GITHUB_RUN_ID))continue;
   // A deleted or incompatible historical source is not a usable artifact.
   try{ensureRef(run.head_sha);if(inputKey(run.head_sha)!==key||stageRecipe(run.head_sha,"build")!==recipes.build)continue}catch(e){console.warn("Skipping unavailable prior source "+run.id+": "+e.message);continue}
   const jobs=(await api("/actions/runs/"+run.id+"/jobs?filter=latest&per_page=100")).jobs||[];
   const passed=n=>jobs.some(j=>j.name===n&&j.status==="completed"&&j.conclusion==="success");
   const stepsPassed=(name,steps)=>jobs.some(j=>j.name===name&&j.status==="completed"&&steps.every(step=>(j.steps||[]).some(s=>s.name===step&&s.conclusion==="success")));
   const buildPassed=passed("build")||stepsPassed("build",["Single Cargo release-profile build and automated tests","Assemble portable ZIP and source manifest","Run actions/upload-artifact@v4"])||stepsPassed("build",["Validate reusable ZIP without compiling","Run actions/upload-artifact@v4"]);
   if(!buildPassed)continue;
   const artifacts=(await api("/actions/runs/"+run.id+"/artifacts?name=windows-portable-verified&per_page=100")).artifacts||[];
   if(artifacts.filter(a=>a.name==="windows-portable-verified"&&!a.expired).length!==1)continue;
   let gui=false,updater=false;
   try{gui=(passed("gui")||stepsPassed("gui",["GUI smoke","Run actions/upload-artifact@v4"]))&&stageRecipe(run.head_sha,"gui")===recipes.gui;updater=(passed("updater")||stepsPassed("updater",["Verify updater transactions and rollback"]))&&stageRecipe(run.head_sha,"updater")===recipes.updater}catch(e){console.warn("Prior verification recipe unavailable: "+e.message)}
   const candidate={run:String(run.id),gui,updater,score:Number(gui)+Number(updater)};
   if(!best||candidate.score>best.score)best=candidate;
   if(best.score===2)break;
  }
  if(best?.score===2||(data.workflow_runs||[]).length<100)break;
 }
 if(branch==="master"&&!best)throw Error("No reusable verified build on master; build the changed release branch first");
 outputs({tag,key,done:false,run:best?.run||"",gui:best?.gui||false,updater:best?.updater||false});
}
module.exports={excluded,treeKey,jobRecipe,eligible,trustedBranch,inputKey,same,tagAt,verify,gateParts,stageRecipe,sameGates};
if(require.main===module){Promise.resolve().then(()=>{const [cmd,...args]=process.argv.slice(2);if(cmd==="plan")return plan();if(cmd==="same")return same(...args);if(cmd==="same-gates")return sameGates(...args);if(cmd==="verify")return verify(...args);if(cmd==="key")return console.log(inputKey(args[0]));throw Error("Unknown release reuse command")}).catch(e=>{console.error(e.message);process.exitCode=1})}
