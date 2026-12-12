// No external test dependencies: exercise pure frontend helpers and IPC shape.
const assert=require("node:assert/strict"),fs=require("node:fs"),vm=require("node:vm");
const src=fs.readFileSync(require("node:path").join(__dirname,"app.js"),"utf8");
const env={document:{getElementById:()=>({})},location:{search:"?view=main"},URLSearchParams,URL,window:{addEventListener:()=>{}},console};
vm.createContext(env);
vm.runInContext(src.replace(/\nboot\(\);\s*$/,"\n"),env);
assert.equal(vm.runInContext('versionCompare("v0.6.0","0.5.0")',env),1);
assert.equal(vm.runInContext('versionCompare("v0.5.0","0.6.0")',env),-1);
assert.equal(vm.runInContext('versionCompare("v0.6.0","0.6.0")',env),0);
assert.equal(vm.runInContext('norm("http://127.0.0.1:8080/mcp")',env),"http://127.0.0.1:8080/mcp");
assert.equal(vm.runInContext('(()=>{let p={lan_authorized:true,tunnel:{external_route_ack:true}};resetRoute(p);return !p.lan_authorized&&!p.tunnel.external_route_ack})()',env),true);
assert.equal(vm.runInContext('(()=>{const a={},b={};return ownerId(a)===ownerId(a)&&ownerId(a)!==ownerId(b)})()',env),true);
assert.equal(vm.runInContext('(()=>{invalid.set("config:1:args","[");invalid.set("session:2:args","[");clearInvalid("config");return invalid.has("session:2:args")&&!invalid.has("config:1:args")})()',env),true);
console.log("7 frontend helper assertions passed");
