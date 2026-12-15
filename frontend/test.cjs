// No external test dependencies: exercise pure frontend helpers and IPC shape.
const assert=require("node:assert/strict"),fs=require("node:fs"),vm=require("node:vm");
const src=fs.readFileSync(require("node:path").join(__dirname,"app.js"),"utf8");
const documentListeners=new Map(),windowListeners=new Map();
const register=map=>(type,listener,capture=false)=>{const entries=map.get(type)||[];entries.push({listener,capture});map.set(type,entries)};
const env={document:{getElementById:()=>({}),addEventListener:register(documentListeners)},location:{search:"?view=main"},URLSearchParams,URL,window:{addEventListener:register(windowListeners)},console};
vm.createContext(env);
vm.runInContext(src.replace(/\nboot\(\);\s*$/,"\n"),env);
assert.equal(vm.runInContext('versionCompare("v0.6.0","0.5.0")',env),1);
assert.equal(vm.runInContext('versionCompare("v0.5.0","0.6.0")',env),-1);
assert.equal(vm.runInContext('versionCompare("v0.6.0","0.6.0")',env),0);
assert.equal(vm.runInContext('norm("http://127.0.0.1:8080/mcp")',env),"http://127.0.0.1:8080/mcp");
assert.equal(vm.runInContext('(()=>{let p={lan_authorized:true,tunnel:{external_route_ack:true}};resetRoute(p);return !p.lan_authorized&&!p.tunnel.external_route_ack})()',env),true);
assert.equal(vm.runInContext('(()=>{const a={},b={};return ownerId(a)===ownerId(a)&&ownerId(a)!==ownerId(b)})()',env),true);
assert.equal(vm.runInContext('(()=>{invalid.set("config:1:args","[");invalid.set("session:2:args","[");clearInvalid("config");return invalid.has("session:2:args")&&!invalid.has("config:1:args")})()',env),true);
assert.deepEqual(JSON.parse(vm.runInContext('JSON.stringify(metricCounts([{healthy:true},{provider:"OpenAI",healthy:true},{healthy:false,state:"external",mcp:"probe_timeout"},{healthy:false,state:"external",mcp:"unreachable"},{state:"waiting"},{state:"stopped"},{state:"external"}]))',env)),[1,1,3,2]);
assert.equal(vm.runInContext('isManaged({mode:"observe"})',env),false);
assert.equal(vm.runInContext('isManaged({mode:"direct"})',env),true);
assert.equal(vm.runInContext('(()=>{dict={runtime_ready:"Localized"};return readableMessage("Update verified; requested profiles will start through the IP gate")})()',env),"Localized");
const en=JSON.parse(fs.readFileSync(require("node:path").join(__dirname,"../locales/en.json"),"utf8"));
const ru=JSON.parse(fs.readFileSync(require("node:path").join(__dirname,"../locales/ru.json"),"utf8"));
assert.deepEqual(Object.keys(en).sort(),Object.keys(ru).sort());
for(const key of ["recipe_windows_prepare_ui","recipe_windows_confirm_ui","recipe_windows_repair_ui","catalog_hint_windows-mcp"])assert.ok(en[key]&&ru[key],key);
assert.equal(vm.runInContext('isWindowsRecipe({kind:"native",args:"[\\\"windows-mcp==0.9.1\\\"]"})',env),true);
assert.equal(vm.runInContext('isWindowsRecipe({kind:"native",args:"bad json"})',env),false);
assert.equal(vm.runInContext('(()=>{const d={id:"source-test",name:"Renamed",port:"9051",executable:"uvx.exe",cwd:"workspace",auto_start:true};const r=recipeInitial("windows",d);return r.existing===d&&r.runtime===d.executable&&r.directory===d.cwd})()',env),true);
for(const key of ["welcome","setup_step_mcp","setup_step_test","setup_step_tunnel","setup_step_web","setup_step_finish","storage_copy","storage_open","metric_mcp","metric_tunnels","metric_attention","metric_offline","compact_window_ui"])assert.ok(en[key]&&ru[key],key);
assert.equal(vm.runInContext('entryTone({healthy:false,mcp:"probe_timeout"})',env),null);
assert.equal(vm.runInContext('entryTone({provider:"OpenAI",healthy:false,mcp:"probe_timeout"})',env),false);
assert.equal(vm.runInContext('entryStatus({mode:"observe",state:"external"})',env),"health_unknown");
assert.equal(vm.runInContext('entryStatus({provider:"OpenAI",healthy:true,state:"running"})',env),"provider_ready");
assert.deepEqual(JSON.parse(vm.runInContext('JSON.stringify(Object.keys(pages))',env)).filter(k=>k==="welcome"||k==="settings"),["welcome","settings"]);
assert.equal(vm.runInContext('Object.keys(pages)[0]',env),"welcome");
assert.equal(vm.runInContext('Object.keys(pages).at(-1)',env),"settings");
assert.equal(vm.runInContext('builtins.length',env),5);
assert.equal(vm.runInContext('adapterMatch([{id:"custom",endpoint:"http://127.0.0.1:9010/mcp"}],{id:"browser-neo",endpoint:"http://127.0.0.1:9010/mcp"})',env),"conflict");
assert.equal(vm.runInContext('adapterMatch([{id:"browser-neo",endpoint:"http://127.0.0.1:9011/mcp"}],{id:"browser-neo",endpoint:"http://127.0.0.1:9010/mcp"}).id',env),"browser-neo");
assert.equal(vm.runInContext('adapterMatch([{id:"browser-neo",tunnel:{}}],{id:"browser-neo"})',env),"conflict");
assert.deepEqual(JSON.parse(vm.runInContext('JSON.stringify(runningCounts([{pid:42,state:"running",healthy:false},{pid:43,state:"running",provider:"OpenAI"},{state:"external",healthy:true},{pid:44,state:"backoff"}]))',env)),[1,1]);
assert.equal(vm.runInContext('(()=>{S={entries:[{id:"browser-neo",pid:42,desired:true}],records:[{endpoint:"http://127.0.0.1:9010/mcp",origin:"local",secret:"",fresh:true,status:"reachable"}]};setupChoice="browser-neo";const p={id:"browser-neo",endpoint:"http://127.0.0.1:9010/mcp",origin:"local",mode:"observe"};return wizardLocalReady(p)})()',env),true);
assert.equal(vm.runInContext('wizardLocalReady({id:"browser-neo",endpoint:"http://127.0.0.1:9010/mcp",origin:"local",mode:"direct",browser_watch:true})',env),true);
assert.equal(vm.runInContext('(()=>{resetRuntime({id:"browser-neo",endpoint:"http://127.0.0.1:9010/mcp",mode:"direct",executable:"D:/BrowserOS/browseros.exe"},"browser-neo");return setupPath})()',env),"D:/BrowserOS/browseros.exe");
assert.deepEqual(JSON.parse(vm.runInContext('JSON.stringify(pendingTunnelIds(["a","b","c"],["b"],[{id:"a",endpoint:"http://127.0.0.1:8000/mcp"},{id:"b",endpoint:"http://127.0.0.1:8001/mcp"}]))',env)),["a"]);
assert.equal(vm.runInContext('connectionGroups([{id:"a"},{id:"t",tunnel:{},depends_on:["a"]},{id:"u",tunnel:{},depends_on:["x"]}]).groups[0].tunnels[0].id',env),"t");
assert.equal(vm.runInContext('connectionGroups([{id:"a"},{id:"u",tunnel:{},depends_on:["x"]}]).unlinked[0].id',env),"u");
assert.equal(vm.runInContext('JSON.stringify(setupProgress()).includes("credentials")',env),false);
assert.equal(vm.runInContext('(()=>{resetRuntime({id:"mobile-mcp",endpoint:"http://127.0.0.1:9020/mcp",mode:"direct",executable:"D:/node/node.exe",env:{ADB_PATH:"D:/platform-tools/adb.exe"}},"mobile-mcp");return setupAdbPath})()',env),"D:/platform-tools/adb.exe");
for(const k of [...new Set(src.match(/["'][a-z][a-z0-9_]*_ui["']/g)||[])].map(k=>k.slice(1,-1)))assert.ok(en[k]&&ru[k],k);
console.log("Frontend helpers, five adapters, locale parity and setup state assertions passed");

assert.equal(vm.runInContext('miniGestureTarget({target:{closest:()=>null}})',env),true);
assert.equal(vm.runInContext('miniGestureTarget({target:{closest:()=>({})}})',env),false);
assert.equal(vm.runInContext('miniDragDistance({pointerId:1,clientX:0,clientY:0},{pointerId:1,buttons:1,clientX:3,clientY:0})',env),false);
assert.equal(vm.runInContext('miniDragDistance({pointerId:1,clientX:0,clientY:0},{pointerId:1,buttons:1,clientX:4,clientY:0})',env),true);
assert.equal(vm.runInContext('miniDragDistance({pointerId:1,clientX:0,clientY:0},{pointerId:2,buttons:1,clientX:10,clientY:0})',env),false);
assert.equal(vm.runInContext('miniDragDistance({pointerId:1,clientX:0,clientY:0},{pointerId:1,buttons:0,clientX:10,clientY:0})',env),false);
assert.equal(vm.runInContext('(()=>{wizardId="one";wizardTarget="";const a=credentialScope();wizardId="two";return a!==credentialScope()})()',env),true);
assert.equal(vm.runInContext('(()=>{resetRuntime({id:"desktop-commander",endpoint:"http://127.0.0.1:9043/mcp",mode:"direct",executable:"D:/TunnelDeck.exe",env:{TUNNELDECK_ADAPTER_RUNTIME:"D:/node/node.exe"}},"desktop-commander");return setupPath})()',env),"D:/node/node.exe");

assert.equal(vm.runInContext('removablePlaceholder("x",["x"],[{id:"x",mode:"observe",origin:"local"}],[])',env),true);
assert.equal(vm.runInContext('removablePlaceholder("x",[],[{id:"x",mode:"observe",origin:"local"}],[])',env),false);
assert.equal(vm.runInContext('removablePlaceholder("x",["x"],[{id:"x",mode:"direct",origin:"local"}],[])',env),false);
assert.equal(vm.runInContext('removablePlaceholder("x",["x"],[{id:"x",mode:"observe",origin:"local"},{id:"t",depends_on:["x"]}],[])',env),false);
assert.equal(vm.runInContext('removablePlaceholder("x",["x"],[{id:"x",mode:"observe",origin:"local"}],[{id:"x",desired:true}])',env),false);
assert.equal(vm.runInContext('(()=>{base={profiles:[{id:"x",mode:"observe",endpoint:"http://127.0.0.1:9020/mcp"}]};restoreSetup({step:2,id:"x",choice:"mobile-mcp",created:["x"],draft:{path:"D:/node/node.exe",adb:"D:/adb.exe",port:9040,restart:false,autoStart:true,stop:false}});return setupPath==="D:/node/node.exe"&&setupAdbPath==="D:/adb.exe"&&setupPort===9040&&!setupRestart&&setupAutostart&&!setupStop&&setupCreated.includes("x")})()',env),true);

assert.equal(vm.runInContext('(()=>{restoreSetup({step:2,id:"x",choice:"mobile-mcp",draft:{endpoint:""}});return setupEndpoint})()',env),"http://127.0.0.1:9020/mcp");

assert.equal(vm.runInContext('(()=>{page="welcome";wizardStep=2;wizardId="x";localWaitEpoch=11;return localWaitCurrent(11,"x")&&!localWaitCurrent(10,"x")&&!localWaitCurrent(11,"y")})()',env),true);
assert.equal(vm.runInContext('(()=>{wizardStep=3;return localWaitCurrent(11,"x")})()',env),false);

assert.equal(vm.runInContext('widgetHealth([{mode:"direct",desired:false,healthy:false,state:"stopped"}])',env),"idle");
assert.equal(vm.runInContext('widgetHealth([{mode:"direct",desired:true,healthy:true,state:"running"}])',env),"ready");
assert.equal(vm.runInContext('widgetHealth([{mode:"direct",desired:true,healthy:true,provider:"OpenAI",localMcp:false}])',env),"waiting");
assert.equal(vm.runInContext('widgetHealth([{mode:"direct",desired:true,healthy:false,state:"backoff"}])',env),"waiting");
assert.equal(vm.runInContext('widgetHealth([{mode:"direct",desired:true,healthy:true,state:"running",confirmations:[{checked:false}]}])',env),"ready");

assert.equal(vm.runInContext('widgetHealth([{mode:"direct",desired:false,state:"failed",healthy:false}])',env),"waiting");
assert.equal(vm.runInContext('widgetHealth([{mode:"observe",state:"external",healthy:false}])',env),"waiting");

assert.equal(vm.runInContext('discoveryName({endpoint:"http://127.0.0.1:9010/mcp",process:"browser",info:{name:"BrowserOS Neo"}})',env),"BrowserOS Neo");

assert.equal(vm.runInContext('Object.keys(pages).includes("tunnels")',env),true);
assert.equal(vm.runInContext('providerDefinitions.length',env),3);

assert.equal(vm.runInContext('autoScope("settings")&&autoScope("relay")&&!autoScope("profiles")&&!autoScope("mixed")',env),true);
assert.equal(vm.runInContext('widgetHealth([],true)',env),"waiting");
assert.equal(vm.runInContext('widgetHealth([{mode:"direct",desired:false,state:"stopped",healthy:false},{mode:"direct",desired:true,state:"running",healthy:true}])',env),"ready");

assert.equal(vm.runInContext('impactNeeded({restart:[],stop:[],monitor:[],relay:false,ip:false})',env),false);
assert.equal(vm.runInContext('impactNeeded({restart:["t"],stop:[],monitor:[],relay:false,ip:false})',env),true);
assert.equal(vm.runInContext('configDiff({profiles:[{id:"a",name:"old"}],dark:true},{profiles:[{id:"a",name:"new"}],dark:false}).profiles.join(",")',env),"a");
assert.equal(vm.runInContext('configDiff({profiles:[],dark:true},{profiles:[],dark:false}).settings',env),1);

assert.ok(!/\b(?:window\.)?confirm\s*\(/.test(src),"All application confirmation dialogs must be asynchronous");
assert.ok(src.includes("dialog.showModal()"),"Styled application-owned confirmation dialog");

assert.equal(vm.runInContext('(()=>{invalid.clear();invalid.set("session:1:x","bad");return !invalidFor("config")&&invalidFor("session")})()',env),true);
assert.equal(vm.runInContext('(()=>{invalid.set("config:2:x","bad");return invalidFor("config")&&invalidFor("session")})()',env),true);

assert.ok(src.includes("const previous=C,previousDirty=dirty"),"Cancelled reset must preserve validation owner identity");
assert.ok(src.includes("else if(recovered){changed(scope)}"),"Correcting invalid input to original value resumes autosave");
assert.ok(src.includes('live("adapter-state-"+id)'),"Adapter verification status updates independently of controls");

const optical=require("./glass.js");
const g=optical.lensGeometry(470,320,22);assert.ok(g);assert.equal(optical.lensGeometry(5000,200,20),null);assert.deepEqual(optical.bevelVector(235,160,470,320,22,23),[0,0]);const a=optical.bevelVector(8,160,470,320,22,23),b=optical.bevelVector(462,160,470,320,22,23);assert.ok(a[0]>0&&b[0]<0);assert.ok(Math.abs(a[0]+b[0])<1e-8);const map=optical.lensPixels(new Uint8ClampedArray(g.pw*g.ph*4),g);assert.equal(map.length,g.pw*g.ph*4);assert.ok(map.every((v,i)=>i%4!==3||v===255));assert.deepEqual(optical.pointInRect(8,50,{left:10,top:10,width:20,height:30}),{x:0,y:30});

assert.equal(vm.runInContext('processActionOutcome("stop",{}, {desired:false,state:"stopped"})',env),true);
assert.equal(vm.runInContext('processActionOutcome("start",{}, {desired:true,state:"dependency"})',env),null);
assert.equal(vm.runInContext('processActionOutcome("restart",{pid:17},{desired:true,state:"running",pid:17})',env),null);
assert.equal(vm.runInContext('processActionOutcome("restart",{pid:17},{desired:true,state:"running",pid:18})',env),true);
assert.equal(vm.runInContext('processActionOutcome("start",{}, {desired:false,state:"failed"})',env),false);

// Post-release audit regressions: acknowledged autosaves, stale providers and bounded disclosure state.
assert.equal(vm.runInContext('saveCompletionError(false,true,"",true)',env),"");
assert.notEqual(vm.runInContext('saveCompletionError(false,true,"",false)',env),"");
assert.equal(vm.runInContext('saveCompletionError(false,true,"backend rejected",true)',env),"backend rejected");
assert.notEqual(vm.runInContext('saveCompletionError(true,false,"",true)',env),"");
assert.equal(vm.runInContext('(()=>{changeProviderDraft("ngrok","first");const epoch=providerEpoch.ngrok;changeProviderDraft("ngrok","second");return providerResultCurrent("ngrok",epoch)})()',env),false);
assert.equal(vm.runInContext('(()=>{disclosureState.clear();for(let i=0;i<600;i++)rememberDisclosure(String(i),true);return disclosureState.size===512&&!disclosureState.has("0")&&disclosureState.has("599")})()',env),true);

assert.equal(vm.runInContext('(()=>{S={records:[{endpoint:"http://127.0.0.1:9010/mcp",origin:"local",secret:"",status:"reachable"}],pending:[],remote:[]};const p={endpoint:"http://127.0.0.1:9010/mcp",origin:"local"};const old=JSON.stringify(profileHealthSignature(p));S.records.push({endpoint:"http://127.0.0.1:9020/mcp",origin:"local",secret:"",status:"reachable"});return old===JSON.stringify(profileHealthSignature(p))})()',env),true);

assert.equal(vm.runInContext('(()=>{session={checkpoint:{goal:"before"},runner:{},backend:{}};sessionDirty=true;const first=sessionDraftSignature();session.checkpoint.goal="after";return first!==sessionDraftSignature()})()',env),true);

assert.equal(vm.runInContext('(()=>{selectedSession="test";session={checkpoint:{goal:"before"},runner:{},backend:{}};sessionBase=clone(session);invalid.clear();const sent=clone(session.checkpoint);session.checkpoint.goal="after";acknowledgeSession("test",{checkpoint:sent});return sessionDirty&&sessionBase.checkpoint.goal==="before"&&session.checkpoint.goal==="after"})()',env),true);
assert.equal(vm.runInContext('(()=>{const before=JSON.stringify(sessionBase);return !acknowledgeSession("other",{checkpoint:{goal:"wrong"}})&&before===JSON.stringify(sessionBase)})()',env),true);

assert.equal(vm.runInContext('routerSources({profiles:[{id:"a",origin:"local",endpoint:"http://127.0.0.1:9010/mcp"},{id:"b",origin:"local",endpoint:"http://127.0.0.1:9020/sse"},{id:"c",origin:"local",endpoint:"http://127.0.0.1:9030/",router:{}}]}).map(p=>p.id).join(",")',env),"a");

assert.equal(vm.runInContext('routerSources({profiles:[{id:"r",origin:"remote",endpoint:"https://mcp.example.com/mcp",lan_authorized:true},{id:"x",origin:"remote",endpoint:"https://mcp.example.com/mcp",lan_authorized:false}]}).map(p=>p.id).join(",")',env),"r");
assert.equal(vm.runInContext('sourcePayload({id:"source-a",name:"A",port:"9050",kind:"native",executable:"C:/a.exe",cwd:"C:/work",args:"[\\\"--stdio\\\"]",env:"{}",secret_env:"{}",auto_start:false}).source.args[0]',env),"--stdio");

assert.equal(vm.runInContext(`routeState({id:"a"},{profiles:[{id:"r",router:{sources:[{selection:{profile_id:"a"}}]}},{id:"t",tunnel:{},depends_on:["a"]}]}).kind`,env),"both");
assert.equal(vm.runInContext(`pendingTunnelIds(["a"],[],[{id:"a",endpoint:"http://127.0.0.1:9050/mcp"},{id:"r",router:{sources:[{selection:{profile_id:"a"}}]}}]).length`,env),0);

assert.equal(vm.runInContext(`routerSourceGroup({origin:"local",env:{TUNNELDECK_DOCKER_PROFILE:"tools"}})`,env),"docker");
assert.equal(vm.runInContext(`routerSourceGroup({origin:"remote"})`,env),"remote");
assert.equal(vm.runInContext(`routerSourceGroup({origin:"local"})`,env),"native");

assert.equal(documentListeners.get("pointerdown")?.length,1);
assert.equal(documentListeners.get("pointerdown")[0].capture,true);
assert.equal(documentListeners.get("scroll")?.length,1);
assert.equal(documentListeners.get("scroll")[0].capture,true);
assert.ok(windowListeners.get("resize")?.length);
assert.ok(windowListeners.get("blur")?.length);
for(const event of ["pointerdown","scroll","resize","blur"]){
 const entries=(event==="pointerdown"||event==="scroll"?documentListeners:windowListeners).get(event);
 for(const {listener} of entries)listener({target:{}});
}
console.log("Glass listbox dismissal listeners registered and safe with no active popup");

assert.deepEqual(JSON.parse(vm.runInContext('JSON.stringify(choicePopupPosition({left:600,top:40,bottom:76,width:250},660,520))',env)),{width:250,maxHeight:300,left:402,top:81,bottom:null});
assert.deepEqual(JSON.parse(vm.runInContext('JSON.stringify(choicePopupPosition({left:12,top:440,bottom:476,width:120},640,520))',env)),{width:160,maxHeight:300,left:12,top:null,bottom:85});
assert.equal(vm.runInContext('choicePopupPosition({left:12,top:530,bottom:560,width:120},640,520)',env),null);

const mixedTopology=JSON.parse(vm.runInContext('JSON.stringify(topologyGroups([{id:"a"},{id:"b"},{id:"c"},{id:"r",router:{sources:[{selection:{profile_id:"a"}},{selection:{profile_id:"b"}}]}},{id:"t1",tunnel:{},depends_on:["r"]},{id:"t2",tunnel:{},depends_on:["a"]},{id:"t3",tunnel:{},depends_on:["missing"]}]))',env));
assert.deepEqual(mixedTopology.aggregated.map(r=>[r.router.id,r.sources.map(p=>p.id),r.tunnels.map(p=>p.id)]),[["r",["a","b"],["t1"]]]);
assert.deepEqual(mixedTopology.direct.map(r=>[r.local.id,r.tunnels.map(p=>p.id)]),[["a",["t2"]]]);
assert.deepEqual(mixedTopology.unlinkedSources.map(p=>p.id),["c"]);
assert.deepEqual(mixedTopology.unlinkedTunnels.map(p=>p.id),["t3"]);
const peekaboo=JSON.parse(fs.readFileSync(require("node:path").join(__dirname,"../catalog/recommended.json"),"utf8")).entries.find(r=>r.id==="peekaboo");
assert.ok(peekaboo&&peekaboo.command===""&&peekaboo.endpoint===""&&peekaboo.windows_download==="");
console.log("Mixed direct/aggregated topology and macOS candidate assertions passed");

assert.ok(vm.runInContext('Object.keys(pages).includes("wizard")',env));
for(const key of ["wizard","wizard_add_ui","wizard_edit_ui","wizard_repair_ui","wizard_remove_ui","welcome_resume_ui","welcome_incomplete_ui"])assert.ok(en[key]&&ru[key],key);

assert.equal(vm.runInContext('(()=>{setupIds=[];base={profiles:[]};return onboardingReady()})()',env),false);
