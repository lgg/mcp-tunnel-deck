"use strict";
const root=document.getElementById("app"), notice=document.getElementById("notice");
const view=new URLSearchParams(location.search).get("view")||"main", isMain=view==="main";
const invoke=(op,payload={})=>window.__TAURI__.core.invoke("request",{op,payload});
let S=null,C=null,base=null,dict={},locales=["system","en","ru"],page="overview",dirty=false,revision=0,saveWait=null,invalid=new Map(),session=null,sessionBase=null,sessionDirty=false,sessionList=[],recommendations=[],selectedSession="legacy",toastTimer,pollTimer,probeTimer,importBusy=false,summary=null,sessionMeta=null,runnerReport=null,search="",busy=false;
const t=(key,fallback)=>dict[key]||fallback||key.replaceAll("_"," ");
const clone=x=>JSON.parse(JSON.stringify(x));
const glyphs={overview:["M3 3h7v7H3z","M14 3h7v7h-7z","M3 14h7v7H3z","M14 14h7v7h-7z"],profiles:["M4 6h16M4 12h16M4 18h16","M8 3v6m8 0v6m-8 0v6"],discovery:["M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0","m12 12 6-6","M12 3v3M3 12h3"],recommended:["m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2L12 17.3l-5.6 2.9 1.1-6.2L3 9.6l6.2-.9z"],sessions:["M5 4h14v16H5z","M8 8h8M8 12h8M8 16h5"],settings:["M4 7h16M4 17h16","M8 4v6m8 4v6"],relay:["M12 8v5l3 2","M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0"],diagnostics:["M3 12h4l3-7 4 14 3-7h4"],updates:["M20 11a8 8 0 0 0-14-5L3 9m0-5v5h5","M4 13a8 8 0 0 0 14 5l3-3m0 5v-5h-5"],mini:["M3 4h18v16H3z","M12 12h6v5h-6z"],hide:["M4 12h16"],exit:["M10 4H4v16h6","M9 12h12m-5-5 5 5-5 5"],open:["M7 17 17 7M7 7h10v10"],close:["m6 6 12 12M18 6 6 18"],play:["m8 5 12 7-12 7z"],stop:["M6 6h12v12H6z"],copy:["M8 8h12v12H8z","M16 8V4H4v12h4"],folder:["M3 6h7l2 2h9v12H3z"],welcome:["M12 3v4m0 10v4M3 12h4m10 0h4","m6 6 2 2m8 8 2 2m0-12-2 2m-8 8-2 2"],chevron:["m9 6 6 6-6 6"],shield:["M12 3 21 7v5c0 5-9 9-9 9S3 17 3 12V7z","m8 12 3 3 5-6"],plus:["M12 5v14M5 12h14"],check:["m5 12 4 4L19 6"],clock:["M12 8v5l3 2","M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0"],power:["M12 3v8","M7 5a8 8 0 1 0 10 0"]};
function icon(name){const n=document.createElementNS("http://www.w3.org/2000/svg","svg");for(const [k,v] of Object.entries({viewBox:"0 0 24 24",width:"18",height:"18",fill:"none",stroke:"currentColor","stroke-width":"1.65","stroke-linecap":"round","stroke-linejoin":"round","aria-hidden":"true"}))n.setAttribute(k,v);n.classList.add("icon");for(const d of glyphs[name]||glyphs.chevron){const path=document.createElementNS("http://www.w3.org/2000/svg","path");path.setAttribute("d",d);n.append(path)}return n}
let tabs={settings:"general",sessions:"checkpoint",relay:"queue",diagnostics:"health"},wizardStep=0,wizardId="",wizardName="",wizardEndpoint="",wizardProvider="open_ai",wizardNew=false,wizardTarget="";
function tabbed(group,items){
 if(!items.some(([key])=>key===tabs[group]))tabs[group]=items[0][0];
 const bar=el("div","tabs");bar.setAttribute("role","tablist");bar.setAttribute("aria-label",t(group));
 const select=(key,focus=false)=>{tabs[group]=key;draw();if(focus)document.getElementById("tab-"+group+"-"+key)?.focus()};
 for(const [index,[key,label]] of items.entries()){const b=btn(label,()=>select(key,true),{id:"tab-"+group+"-"+key});b.setAttribute("role","tab");b.setAttribute("aria-controls","panel-"+group+"-"+key);b.setAttribute("aria-selected",String(tabs[group]===key));b.tabIndex=tabs[group]===key?0:-1;if(tabs[group]===key)b.classList.add("selected");b.addEventListener("keydown",ev=>{let next=index;if(ev.key==="ArrowRight")next=(index+1)%items.length;else if(ev.key==="ArrowLeft")next=(index+items.length-1)%items.length;else if(ev.key==="Home")next=0;else if(ev.key==="End")next=items.length-1;else return;ev.preventDefault();select(items[next][0],true)});bar.append(b)}
 const item=items.find(([key])=>key===tabs[group]);const content=el("div","tab-content stack");content.id="panel-"+group+"-"+item[0];content.setAttribute("role","tabpanel");content.setAttribute("aria-labelledby","tab-"+group+"-"+item[0]);content.append(item[2]);return append(el("div","stack"),bar,content)
}
function intro(title,hint,...actions){return append(el("div","section-intro"),append(el("div"),el("h2","",title),text(hint)),actions.length?row(...actions):null)}
const isManaged=e=>["direct","cmd","power_shell"].includes(e.mode);
const uncertainMcp=e=>["probe_timeout","probe_unknown","probe_auth_required","probe_auth_failed","probe_unsupported","probe_non_mcp"].includes(e.mcp);
const entryTone=e=>!e.provider&&uncertainMcp(e)?null:e.healthy;
const entryStatus=e=>e.provider?(e.healthy===true?"provider_ready":e.state):e.mcp||(e.mode==="observe"?"health_unknown":e.state);
function metricCounts(entries){const counts=[0,0,0,0];for(const e of entries){if(e.healthy===true){counts[e.provider?1:0]++;continue}if(["waiting","dependency","backoff"].includes(e.state)||(!e.provider&&uncertainMcp(e))||(e.provider&&e.desired&&e.state!=="failed")){counts[2]++;continue}if(e.state==="failed"||e.state==="stopped"||e.healthy===false){counts[3]++;continue}counts[2]++}return counts}
function readableMessage(message){const known={"Waiting for update verification or interruption acknowledgement":"runtime_starting","Update verified; requested profiles will start through the IP gate":"runtime_ready","Update verified; automatic startup cancelled by user":"runtime_cancelled","Configuration saved":"runtime_saved","Display preferences saved without stopping workloads":"runtime_saved","Stop managed profiles and Relay before changing configuration":"runtime_stop_first","Configuration is locked during update":"runtime_locked"};return known[message]?t(known[message]):message}
let lastMessage=null;
function announceRuntime(){const message=S?.message||"";if(lastMessage===null){lastMessage=message;return}if(message===lastMessage)return;lastMessage=message;if(!message||message==="Update verified; requested profiles will start through the IP gate"||message==="Waiting for update verification or interruption acknowledgement")return;if(isMain)toast(readableMessage(message),/failed|not saved|rejected|cancelled|error/i.test(message))}
const liveCache=new WeakMap();
function patchLive(id,signature,build){const n=document.getElementById(id);if(!n)return;const key=JSON.stringify(signature);if(liveCache.get(n)===key||n.querySelector("button.pending"))return;const focused=document.activeElement;if(focused&&n.contains(focused)&&/^(INPUT|SELECT|TEXTAREA)$/.test(focused.tagName))return;const opened=new Set([...n.querySelectorAll("details[open] > summary")].map(x=>x.textContent));const focusKey=focused&&n.contains(focused)&&focused.tagName==="BUTTON"?focused.id||focused.textContent:null;n.replaceChildren(build());for(const d of n.querySelectorAll("details"))if(opened.has(d.querySelector("summary")?.textContent))d.open=true;if(focusKey){const target=[...n.querySelectorAll("button")].find(b=>(b.id||b.textContent)===focusKey);if(target&&!target.disabled)target.focus({preventScroll:true})}liveCache.set(n,key)}

const equal=(a,b)=>JSON.stringify(a)===JSON.stringify(b);
const el=(tag,cls,txt)=>{const n=document.createElement(tag);if(cls)n.className=cls;if(txt!==undefined&&txt!==null)n.textContent=String(txt);return n};
const append=(n,...children)=>{for(const child of children.flat()){if(child!==null&&child!==undefined)n.append(child instanceof Node?child:document.createTextNode(String(child)))}return n};
const row=(...children)=>append(el("div","row"),...children);
const spread=(...children)=>append(el("div","row spread"),...children);
const panel=(title,...children)=>append(el("section","panel"),title?el("h2","",title):null,...children);
const text=(v)=>el("p","muted",v);
const pre=(v)=>el("pre","",typeof v==="string"?v:JSON.stringify(v,null,2));
const detail=(title,...children)=>append(el("details"),el("summary","",title),...children);
const grid=(...children)=>append(el("div","grid2"),...children);
const stateBadge=(v,ok)=>append(el("span","badge"),el("i","dot "+(ok===true?"ok":ok===false?"bad":"")),t(v||"health_unknown"));
function toast(s,err=false){notice.textContent=String(s||"");notice.classList.toggle("danger-text",err);clearTimeout(toastTimer);if(s)toastTimer=setTimeout(()=>{notice.textContent=""},err?10000:4000)}
async function call(op,p={},silent=false){try{return await invoke(op,p)}catch(e){if(!silent)toast(e,true);throw e}}
function btn(label,fn,opts={}){const b=el("button",opts.primary?"primary":opts.danger?"danger":opts.subtle?"subtle":"");if(opts.icon)b.append(icon(opts.icon));const caption=el("span","button-label",label);b.append(caption);if(opts.iconOnly){b.classList.add("icon-only");caption.classList.add("sr-only")}b.title=opts.title||label;b.setAttribute("aria-label",opts.title||label);b.type="button";if(opts.id)b.id=opts.id;b.disabled=!!opts.disabled;b.addEventListener("click",async ev=>{ev.stopPropagation();if(b.disabled)return;b.disabled=true;b.classList.add("pending");b.setAttribute("aria-busy","true");try{await fn()}catch(e){toast(e,true)}finally{if(b.isConnected){b.classList.remove("pending");b.removeAttribute("aria-busy");b.disabled=!!opts.disabled;if(S)updateLive()}}});return b}
function act(key,op,p={},opts={}){return btn(t(key),async()=>{await call(op,p);await poll(true)},{icon:({start:"play",start_all:"play",stop:"stop",stop_all:"stop",restart_all:"updates",restart_now:"updates",refresh:"updates",scan:"discovery",add:"plus"})[key],...opts})}
function win(action,id,label){const title=t(action==="main"?"open_window":action==="mini"?"toggle_widget":action==="hide"?"hide_view":"exit");return btn(label||title,()=>call("window",{action}),{id,icon:({main:"open",mini:"mini",hide:"hide",quit:"power"})[action],iconOnly:!!label,title})}
function link(label,url){return btn(label,()=>call("open_https",{url}),{subtle:true})}
function copy(label,value){return btn(label,async()=>{const v=typeof value==="function"?await value():value;await navigator.clipboard.writeText(v);toast(t("copied","Copied"))})}
function changed(scope){if(scope==="session"){sessionDirty=true;summary=null;call("summary_cancel",{},true).catch(()=>{})}else{dirty=true;queueKeys()}refreshSave()}
let reportedDirty=null;function reportDrafts(){if(!isMain)return;const value=dirty||sessionDirty||invalid.size>0;if(value!==reportedDirty){reportedDirty=value;call("dirty",{dirty:value},true).catch(()=>{reportedDirty=null})}}function refreshSave(){reportDrafts();const b=document.getElementById("save-config");if(b){b.disabled=!dirty||saveSubmitting||!!saveWait||invalid.size>0||S?.busy||S?.startupPending;b.querySelector(".button-label").textContent=(saveSubmitting||saveWait)?t("save_requested"):t("save")}const s=document.getElementById("draft-status");if(s)s.textContent=(saveSubmitting||saveWait)?t("save_requested"):invalid.size?t("invalid_json"):dirty?t("unsaved","Unsaved changes"):"";const u=document.getElementById("apply-app");if(u)u.disabled=u.classList.contains("pending")||dirty||sessionDirty||!S?.updates?.staged||S?.busy||S?.startupPending||S?.relay?.desired||!!S?.runner?.active||S?.docker?.busy||S?.runner?.handoffBusy||S?.doctorBusy||S?.storage?.relocated}
function input(obj,key,label,options={}){const scope=options.scope||"config";const isJson=!!options.json;const old=obj[key]??options.defaultValue;const labelNode=el("label","field");const title=el("span","",label||t(key));let node;
 if(options.choices){node=el("select");for(const item of options.choices){const [v,l]=Array.isArray(item)?item:[item,t(item)];const opt=el("option","",l);opt.value=v;node.append(opt)}node.value=old??""}
 else if(options.multi||isJson){node=el("textarea",isJson?"code":"");node.value=isJson?JSON.stringify(old??options.default??{},null,2):old??""}
 else{node=el("input");node.type=options.number?"number":options.secret?"password":"text";node.value=old??"";if(options.min!==undefined)node.min=options.min;if(options.max!==undefined)node.max=options.max}
 const token=options.token||scope+":"+ownerId(obj)+":"+key;if(invalid.has(token)){node.value=invalid.get(token);node.classList.add("invalid")}
 const commit=()=>{try{let value=isJson?JSON.parse(node.value):options.number?Number(node.value):options.nullable&&node.value===""?null:node.value;
 if(options.number&&(node.value.trim()===""||!Number.isFinite(value)||!Number.isInteger(value)||options.min!==undefined&&value<options.min||options.max!==undefined&&value>options.max))throw Error("Invalid number");
 if(isJson&&options.array&&!Array.isArray(value))throw Error("Expected an array");if(isJson&&options.map&&(value===null||typeof value!=="object"||Array.isArray(value)))throw Error("Expected an object");
 invalid.delete(token);node.classList.remove("invalid");if(!equal(obj[key],value)){const previous=obj[key];obj[key]=value;if(options.changed)options.changed(value,previous);changed(scope)}
 }catch(e){invalid.set(token,node.value);node.classList.add("invalid");changed(scope)}refreshSave()};
 node.addEventListener(options.choices?"change":"input",commit);if(options.blur){node.addEventListener("blur",()=>options.blur());node.addEventListener("keydown",ev=>{if(ev.key==="Enter"&&!options.multi&&!isJson){ev.preventDefault();options.blur()}})}if(options.secret)node.autocomplete="off";
 append(labelNode,title,node);return labelNode
}
function check(obj,key,label,scope="config",after){const n=el("input");n.type="checkbox";n.checked=!!obj[key];if(!controls.has(obj))controls.set(obj,new Map());controls.get(obj).set(key,n);n.addEventListener("change",()=>{obj[key]=n.checked;if(after)after();changed(scope)});return append(el("label","check"),el("span","check-label",label||t(key)),n,el("span","switch-track"))}
function textInput(label,placeholder="",secret=false){const n=el("input");n.type=secret?"password":"text";n.placeholder=placeholder;n.autocomplete="off";return [append(el("label","field"),el("span","",label),n),n]}
function jsonForm(obj,keys,scope="config"){return keys.map(k=>input(obj,k,t(k),{scope,multi:typeof obj[k]==="string"&&obj[k].length>120,number:typeof obj[k]==="number",json:obj[k]!==null&&typeof obj[k]==="object",array:Array.isArray(obj[k]),map:obj[k]!==null&&!Array.isArray(obj[k])&&typeof obj[k]==="object"}))}
function metrics(){const counts=metricCounts(S?.entries||[]);return append(el("div","metrics"),...["metric_mcp","metric_tunnels","metric_attention","metric_offline"].map((k,i)=>append(el("div","metric"),append(el("div","metric-label"),icon(["profiles","discovery","clock","power"][i]),el("small","",t(view==="mini"?["mini_mcp","mini_tunnels","mini_waiting","mini_offline"][i]:k))),el("b","",counts[i]))))}
function live(id){const n=el("div");n.id=id;return n}
function date(sec){return sec?new Date(sec*1000).toLocaleString():"—"}
function liveEntries(full){
 const entries=S?.entries||[];
 if(!entries.length)return append(el("div","empty"),icon("profiles"),text(t("empty_profiles")));
 const list=el("div","list");
 for(const e of entries){
  const managed=isManaged(e);
  const info=append(el("div","entry-info"),append(el("div","entry-title"),el("b","",e.name),el("small","",e.provider||"MCP")),full&&e.endpoint?el("p","muted endpoint",e.endpoint):null);
  if(full){const marks=row();for(const c of e.confirmations||[]){const mark=stateBadge(c.checked?(c.stale?"web_needs_recheck":"web_confirmed"):"web_not_confirmed",c.checked&&!c.stale?true:null);mark.prepend(el("span","consumer-name",c.label));marks.append(mark)}info.append(marks);if(e.detail)info.append(detail(t("details_ui"),text(e.detail)))}
  const actions=append(el("div","entry-actions"),stateBadge(entryStatus(e),entryTone(e)));
  if(full)actions.append(row(managed?act(e.desired?"stop":"start",e.desired?"stop":"start",{id:e.id},{disabled:S.busy||S.startupPending}):btn(t("test_mcp"),async()=>{const p=C.profiles.find(p=>p.id===e.id);if(p)await probe(p,true)},{disabled:S.startupPending||!e.endpoint}),managed&&e.desired?act("restart_now","restart",{id:e.id}):null,btn(t("edit_profile"),()=>{openProfiles.add(e.id);navigate("profiles")},{subtle:true})));
  list.append(append(el("div","entry"),info,actions));
 }
 return list;
}
function updateLive(){if(!S)return;document.body.classList.toggle("light",!(isMain&&C?C.dark:S.dark));const context=document.querySelector(".head-context");if(context)context.textContent=S.startupPending?t("runtime_starting"):"";const dot=document.querySelector(".mini-indicator");if(dot){dot.dataset.ready=String(!S.startupPending);dot.title=t(S.startupPending?"runtime_starting":"mini_runtime_ready")}
 patchLive("metrics",[(S.entries||[]).map(e=>[e.provider,e.healthy,e.state,e.mcp,e.desired])],metrics);patchLive("quick-actions",[(S.entries||[]).map(e=>e.mode),S.busy,S.startupPending],quickActions);
 patchLive("entries",[S.entries,S.busy,S.startupPending,C?.profiles,dirty],()=>isMain?connectionBoard(base?.profiles||[]):liveEntries(false));
 const gateBox=document.getElementById("gate");if(gateBox)gateBox.hidden=!isMain&&S.gate==="disabled";patchLive("gate",[S.gate],()=>append(el("div","gate-line"),icon("shield"),el("span","",t("ip_guard")),stateBadge(S.gate,S.gate==="ip_allowed"?true:S.gate==="ip_mismatch"?false:null)));
 if(isMain){for(const p of C?.profiles||[]){patchLive("health-"+p.id,[p,S.records,S.pending,S.remote],()=>profileHealth(p));patchLive("marks-"+p.id,[p,base?.profiles?.find(v=>v.id===p.id),S.entries?.find(e=>e.id===p.id)],()=>webMarks(p))}
 if(page==="discovery")patchLive("discovery-live",[S.discovery],discoveryResults);
 if(page==="relay")patchLive("relay-live",[S.relay],relayResults);
 if(page==="updates")patchLive("updates-live",[S.updates,S.storage,S.startupPending,S.busy,S.runner,S.relay,dirty,sessionDirty,C?.tunnel_client],updateResults);
 if(page==="diagnostics")patchLive("diagnostics-live",[S.entries,S.events,S.doctorBusy,S.message,S.busy,S.startupPending,tabs.diagnostics],diagnosticsResults);
 if(page==="recommended")patchLive("docker-live",[S.docker],dockerResults);
 if(page==="sessions"){patchLive("runner-live",[S.runner],runnerLive);patchLive("summary-result",[S.runner],summaryResult)}
 if(page==="welcome"){patchLive("wizard-client",[S.updates,S.entries,S.busy,S.startupPending,dirty],clientPanel);patchLive("wizard-process",[wizardId,S.entries,S.busy,S.startupPending,dirty],()=>{const p=C?.profiles?.find(p=>p.id===wizardId),e=S.entries?.find(e=>e.id===wizardId);return p&&e?row(stateBadge(entryStatus(e),entryTone(e)),isManaged(e)?act(e.desired?"stop":"start",e.desired?"stop":"start",{id:e.id},{disabled:dirty||S.busy||S.startupPending}):text(t("external_monitor_ui")),e.detail?text(e.detail):null):text(t("health_unknown"))});patchLive("wizard-health",[wizardId,S.records,S.pending,S.entries],()=>{const p=C?.profiles?.find(p=>p.id===wizardId);return p?profileHealth(p):text(t("setup_select_profile"))});patchLive("wizard-web",[wizardTarget,wizardId,S.entries,base?.profiles,C?.profiles],()=>{const p=C?.profiles?.find(p=>p.id===(wizardTarget||wizardId));return p?webMarks(p):text(t("setup_select_profile"))});patchLive("wizard-tunnel",[wizardTarget,S.entries,S.busy,S.startupPending],()=>{const e=S.entries?.find(e=>e.id===wizardTarget);return e?row(stateBadge(e.healthy===true?"provider_ready":e.state,e.healthy),stateBadge(e.localMcp===true?"local_verified_ui":"local_not_verified_ui",e.localMcp===true?true:null),e.healthy===true&&e.localMcp===true?text(t("internal_ready_ui")):null,e.detail?text(e.detail):null,e.mode!=="observe"?act(e.desired?"stop":"start",e.desired?"stop":"start",{id:e.id},{disabled:S.busy||S.startupPending}):text(t("setup_observe_only"))):text(t("setup_save_tunnel_first"))})}
 announceRuntime();refreshSave()}
}
function queueKeys(){clearTimeout(probeTimer);probeTimer=setTimeout(()=>{if(C)call("draft_keys",{profiles:C.profiles},true).catch(()=>{})},350)}
let lastProbes=new Map();const ownerIds=new WeakMap();let nextOwner=0;const controls=new WeakMap();const openProfiles=new Set();function ownerId(obj){if(!ownerIds.has(obj))ownerIds.set(obj,++nextOwner);return ownerIds.get(obj)}function clearInvalid(scope){for(const k of invalid.keys())if(k.startsWith(scope+":"))invalid.delete(k)}function setControl(obj,key,value){const n=controls.get(obj)?.get(key);if(n)n.checked=!!value}
async function probe(p,manual){const signature=JSON.stringify([norm(p.endpoint),p.origin,p.lan_authorized,(p.probe_auth_secret||"").toLowerCase()]);if(!manual&&(!C.mcp_checks.enabled||lastProbes.get(p.id)===signature))return;if(!p.endpoint)return;try{await call("draft_keys",{profiles:C.profiles},true);await call("test_mcp",{profile:p,manual},!manual);lastProbes.set(p.id,signature);await poll(true)}catch(e){if(manual)toast(e,true)}}
function norm(u){try{return new URL(u).href}catch{return u}}
function profileHealth(p){const rec=S.records?.find(r=>r.endpoint===norm(p.endpoint)&&r.origin===p.origin&&r.secret===(p.probe_auth_secret||"").toLowerCase());const pending=S.pending?.some(r=>r.endpoint===norm(p.endpoint)&&r.origin===p.origin&&r.secret===(p.probe_auth_secret||"").toLowerCase());const list=append(el("div","stack"),row(stateBadge(pending?"checking_mcp":rec?.status||"health_unknown",rec?.fresh&&rec.status==="reachable"?true:null),rec?el("small","",t("checks_last")+" "+date(rec.at)+(rec.fresh?"":" · "+t("checks_stale"))):null),rec?.success?text(t("checks_last_success")+" "+date(rec.success)):null);
 if(p.tunnel?.remote_url){const r=S.remote?.find(r=>r.url===p.tunnel.remote_url&&r.secret===(p.tunnel.remote_probe_secret||"").toLowerCase());list.append(text(t("remote_test")+": "+(r?t(r.status)+" · "+date(r.at):t("health_unknown"))))}
 return list}
function webMarks(p){const e=S.entries?.find(e=>e.id===p.id);const saved=base?.profiles?.find(v=>v.id===p.id);if(!e||!saved||!equal(saved,p)||!p.endpoint)return el("div");return append(el("div","stack"),el("h3","",t("web_confirm_title")),text(t("web_confirm_hint")),...e.confirmations.map(c=>row(el("span","",c.label),stateBadge(c.checked?(c.stale?"web_needs_recheck":"web_confirmed"):"web_not_confirmed",c.checked&&!c.stale?true:null),c.at?el("small","",date(c.at)):null,btn(t(c.checked?"web_reconfirm":"confirm_manual_ui"),async()=>{if(confirm(t("confirm_manual_hint")))await call("confirm_web",{id:p.id,consumer:c.consumer,confirmed:true})}),c.checked?btn(t("web_not_working"),()=>call("confirm_web",{id:p.id,consumer:c.consumer,confirmed:false})):null,link(t("official_install"),c.docs))))}
function resetRoute(p){p.lan_authorized=false;setControl(p,"lan_authorized",false);routeChanged(p);lastProbes.delete(p.id)}
function routeChanged(p){if(p.tunnel){p.tunnel.external_route_ack=false;setControl(p.tunnel,"external_route_ack",false)}}
function profileEditor(p){
 const tunnel=p.tunnel, body=el("div","stack");const choices=[["observe",t("external")],["direct",t("direct")],["cmd","CMD"],["power_shell","PowerShell"]];
 const endpoint=()=>probe(p,false);
 const fields=grid(input(p,"name",t("name")),input(p,"origin",t("mcp_origin"),{choices:[["local",t("origin_local")],["lan",t("origin_lan")]],changed:()=>{resetRoute(p);if(p.origin==="lan"&&!p.tunnel){p.mode="observe";p.auto_start=false}draw()}}),input(p,"endpoint",t("endpoint"),{changed:()=>resetRoute(p),blur:endpoint}),input(p,"mode",t("launch_mode"),{choices:tunnel?choices.slice(0,2):p.origin==="lan"?choices.slice(0,1):choices,changed:()=>draw()}));
 append(body,fields,detail(t("advanced_connection"),grid(input(p,"id",t("id")),input(p,"probe_auth_secret",t("probe_auth"),{changed:()=>resetRoute(p),blur:endpoint}))),p.origin==="lan"?text(t("lan_origin_hint")):null,p.origin==="lan"?check(p,"lan_authorized",t("lan_origin_ack"),"config",endpoint):null,row(btn(t("test_mcp"),()=>probe(p,true)),btn(t("inspect_saved"),async()=>{await call("inspect_saved",{id:p.id});navigate("discovery")})),live("health-"+p.id),live("marks-"+p.id));
 if(tunnel){
 const types=[["open_ai","OpenAI"],["cloudflare","Cloudflare"],["ngrok","ngrok"],["custom","Custom"]];
 body.append(input(tunnel,"provider",t("provider"),{defaultValue:"open_ai",choices:types,changed:(v)=>{p.tunnel={provider:v,health_port:tunnel.health_port,ready_path:v==="custom"?"/ready":""};p.mode="observe";p.auto_start=false;p.executable="";p.args=[];p.env={};p.secret_env={};draw()}}));
 const provider=tunnel.provider||"open_ai";const docs={open_ai:"https://github.com/openai/tunnel-client",cloudflare:"https://developers.cloudflare.com/tunnel/",ngrok:"https://ngrok.com/docs/gateway/agent/",custom:"https://github.com/lgg/mcp-tunnel-deck/blob/master/docs/tunnel-providers.md"};
 body.append(row(link(t("official_install"),docs[provider]||docs.open_ai),text(t(provider==="open_ai"?"provider_setup_openai":provider==="cloudflare"?"provider_setup_cf":provider==="ngrok"?"provider_setup_ngrok":"provider_setup_custom"))));
 body.append(detail(t("web_setup_title"),text(t(provider==="open_ai"?"web_openai_route_hint":"web_https_route_hint")),...(S.entries?.find(e=>e.id===p.id)?.confirmations||[]).map(c=>append(el("div"),link(c.label,c.docs),text(t(c.guidance)))),text(t("web_grok_unverified"))));
 body.append(grid(input(tunnel,"health_port",t("health_port"),{number:true,min:1024,max:65535,changed:()=>routeChanged(p)}),...(provider==="open_ai"||provider==="ngrok"?[input(tunnel,"profile_file",t("profile_file"),{nullable:true,changed:()=>routeChanged(p)})]:[])));
 if(provider==="open_ai"){body.append(grid(input(tunnel,"tunnel_id_secret",t("tunnel_id_ref")),input(tunnel,"api_key_secret",t("api_key_ref"))),text(t("remote_openai_unavailable")))}
 else{body.append(grid(input(tunnel,"provider_name",t("provider_name"),{changed:()=>routeChanged(p)}),input(tunnel,"provider_secret",t("provider_secret"),{changed:()=>routeChanged(p)}),input(tunnel,"ready_path",t("provider_ready_path"),{changed:()=>routeChanged(p)}),input(tunnel,"remote_url",t("remote_url")),input(tunnel,"remote_probe_secret",t("remote_probe_secret"))),row(btn(t("remote_test"),()=>call("test_remote",{profile:p})),text(t("remote_test_hint"))))}
 if(p.origin==="lan"){body.append(check(tunnel,"lan_forward_auth",t("lan_forward_auth"),"config",()=>routeChanged(p)),text(t("lan_relay_hint")));if(provider!=="open_ai"&&p.mode==="direct"){body.append(input(tunnel,"lan_forward_port",t("lan_relay_port"),{defaultValue:10080,number:true,min:1024,max:65535,changed:()=>routeChanged(p)}),row(btn(t("lan_generate_route"),async()=>{tunnel.lan_forward_secret=await call("generate_route");tunnel.lan_forward_port=tunnel.lan_forward_port||10080;routeChanged(p);changed("config");draw()}),copy(t("lan_copy_route"),()=>call("route_url",{reference:tunnel.lan_forward_secret||"",port:tunnel.lan_forward_port||10080}))),text(t("lan_external_mapping")))}}
 if(p.mode==="direct"&&provider!=="open_ai")body.append(check(tunnel,"external_route_ack",t("provider_ack")));
 }else{
 body.append(row(btn(t("add_tunnel_for_mcp"),async()=>{const next=await call("new_tunnel",{config:C,local:p.id});C.profiles.push(next);openProfiles.add(next.id);changed("config");draw()}),copy(t("gemini_export"),()=>call("gemini_config",{profile:p})),link("Gemini CLI MCP","https://geminicli.com/docs/tools/mcp-server/")))
 }
 if(p.mode==="direct"&&(!tunnel||(tunnel.provider||"open_ai")!=="open_ai"))body.append(detail(t("process_settings"),input(p,"executable",t("executable"),{changed:()=>routeChanged(p)}),input(p,"args",t("args"),{json:true,array:true,default:[],changed:()=>routeChanged(p)})));
 if(["cmd","power_shell"].includes(p.mode))body.append(input(p,"shell_command",t("shell_command"),{multi:true}));
 if(p.mode!=="observe")body.append(panel(t("process_behavior"),check(p,"auto_start",t("autostart")),check(p,"restart",t("restart")),check(p,"hide_console",t("hide_console"))),detail(t("advanced_process"),input(p,"cwd",t("cwd"),{nullable:true}),grid(input(p,"env",t("environment"),{json:true,map:true,changed:()=>routeChanged(p)}),input(p,"secret_env",t("secret_environment"),{json:true,map:true,changed:()=>routeChanged(p)})),input(p,"depends_on",t("deps"),{json:true,array:true,default:[]})));
 body.append(detail(t("danger_zone"),btn(t("remove"),()=>{if(confirm(t("remove")+" "+p.name+"?")){C.profiles=C.profiles.filter(x=>x!==p);for(const key of invalid.keys())if(key.startsWith("config:"+ownerId(p)+":")||(p.tunnel&&key.startsWith("config:"+ownerId(p.tunnel)+":")))invalid.delete(key);changed("config");draw()}},{danger:true})));
 const details=detail(t("edit_profile"),body);details.open=openProfiles.has(p.id);details.addEventListener("toggle",()=>{if(details.open)openProfiles.add(p.id);else openProfiles.delete(p.id)});const card=panel(null,spread(append(el("div"),el("h2","",p.name||"MCP"),text(p.endpoint||"—")),stateBadge(p.mode==="observe"?"external":"launch_mode")),details);card.id="editor-"+p.id;return card
}
let saveSubmitting=false;
async function saveDraft(){if(invalid.size)throw Error(t("invalid_json"));if(!dirty)return;if(saveSubmitting||saveWait||S.busy||S.startupPending)throw Error(t("runtime_locked"));const submitted=clone(C);saveSubmitting=true;refreshSave();try{const result=await call("save_config",{config:submitted,revision});saveWait={rev:revision,at:Date.now(),message:S.message,expected:result.config,submitted};await poll(true)}finally{saveSubmitting=false;refreshSave()}}
async function waitSaved(){const started=Date.now();while(saveWait&&Date.now()-started<9000){await new Promise(r=>setTimeout(r,150));await poll(true)}if(dirty||saveWait)throw Error(readableMessage(S.message)||t("save_failed_ui"))}
function configToolbar(){const save=btn(t("save"),saveDraft,{primary:true,id:"save-config",icon:"check"});return append(el("div","toolbar"),row(save,btn(t("discard_draft"),()=>{if(!dirty||confirm(t("discard_draft")+"?")){C=clone(S.config);base=clone(C);revision=S.revision;dirty=false;clearInvalid("config");lastProbes.clear();queueKeys();draw()}}),Object.assign(el("span","status"),{id:"draft-status"})))}
function storageNotice(){
 const s=S.storage;if(!s)return null;
 const controls=row(btn(t("storage_copy"),async()=>{await navigator.clipboard.writeText(s.dataPath);toast(t("copied"))},{icon:"copy"}),btn(t("storage_open"),()=>call("open_storage"),{icon:"folder"}));
 const expanded=detail(t("storage_show"),pre(s.dataPath),controls,s.relocated?text(t("storage_relocated_hint")):null,s.legacyData?text(t("storage_legacy_hint")):null);
 return panel(null,append(el("div","storage-title"),icon("folder"),append(el("div"),el("h2","",t(s.relocated?"storage_relocated":"storage_path")),text(s.relocated?t("storage_relocated_short"):t("storage_portable_short")))),expanded);
}
function quickActions(){const canManage=(S.entries||[]).some(isManaged);return row(act("start_all","start_all",{},{primary:true,disabled:!canManage||S.busy||S.startupPending}),act("stop_all","stop_all",{},{disabled:!canManage}),act("restart_all","restart_all",{},{disabled:!canManage||S.busy||S.startupPending}))}
// The graph is derived from saved dependency IDs, not matching names or guessed endpoints.
function connectionGroups(profiles){
 const origins=profiles.filter(p=>!p.tunnel),tunnels=profiles.filter(p=>p.tunnel),ids=new Set(origins.map(p=>p.id));
 return {groups:origins.map(p=>({local:p,tunnels:tunnels.filter(t=>t.depends_on?.includes(p.id))})),unlinked:tunnels.filter(t=>!(t.depends_on||[]).some(id=>ids.has(id)))};
}
function openSetup(id,step=2){wizardId=id;wizardTarget="";wizardNew=false;wizardStep=step;return navigate("welcome")}
function connectionCard(p,isTunnel=false){
 const e=S.entries?.find(e=>e.id===p.id),saved=base?.profiles?.some(v=>v.id===p.id),managed=p.mode!=="observe";
 const info=append(el("div","connection-info"),append(el("div","entry-title"),icon(isTunnel?"discovery":"profiles"),el("b","",p.name)),text(isTunnel?(e?.provider||p.tunnel?.provider||"OpenAI"):p.endpoint),stateBadge(e?entryStatus(e):"unsaved",e?entryTone(e):null),text(managed?t("managed_process_ui"):t("external_monitor_ui")));
 if(e?.detail)info.append(detail(t("details_ui"),text(e.detail)));
 if(isTunnel&&e){info.append(stateBadge(e.localMcp===true?"local_verified_ui":"local_not_verified_ui",e.localMcp===true?true:null));if(e.healthy===true&&e.localMcp===true)info.append(text(t("internal_ready_ui")))}
 const actions=row(saved&&managed?act(e?.desired?"stop":"start",e?.desired?"stop":"start",{id:p.id},{disabled:dirty||S.busy||S.startupPending}):saved&&!isTunnel?btn(t("test_mcp"),()=>probe(p,true),{icon:"diagnostics"}):null,
 saved&&managed&&e?.desired?act("restart_now","restart",{id:p.id}):null,
 btn(t("edit_profile"),()=>{openProfiles.add(p.id);navigate("profiles");requestAnimationFrame(()=>document.getElementById("editor-"+p.id)?.scrollIntoView({block:"start"}))},{subtle:true,icon:"settings"}),
 saved&&!isTunnel?btn(t("setup_start"),()=>openSetup(p.id),{subtle:true,icon:"chevron"}):null,
 saved&&isTunnel?btn(t("setup_step_web"),()=>{wizardTarget=p.id;wizardId=p.depends_on?.find(id=>base.profiles.some(x=>x.id===id&&!x.tunnel))||"";wizardStep=4;navigate("welcome")},{subtle:true,icon:"chevron"}):null);
 return append(el("div","connection-card"),info,actions)
}
function connectionBoard(profiles){
 const g=connectionGroups(profiles),container=el("div","connection-board");
 if(!g.groups.length&&!g.unlinked.length)return append(el("div","empty"),icon("profiles"),text(t("empty_profiles")));
 container.append(append(el("div","connection-head"),el("b","",t("local_mcp_column")),el("span",""),el("b","",t("tunnel_column"))));
 for(const {local,tunnels} of g.groups){
  const right=el("div","stack");for(const tunnel of tunnels)right.append(connectionCard(tunnel,true));
  right.append(btn(t(tunnels.length?"add_another_tunnel":"add_tunnel_for_mcp"),()=>openSetup(local.id,3),{icon:"plus",subtle:true,disabled:dirty||!base?.profiles?.some(p=>p.id===local.id)}));
  if(!tunnels.length)right.prepend(text(t("no_tunnel_ui")));
  container.append(append(el("div","connection-pair"),connectionCard(local),append(el("div","connection-arrow"),icon("chevron")),right));
 }
 if(g.unlinked.length)container.append(panel(t("unlinked_tunnels_ui"),text(t("unlinked_hint_ui")),...g.unlinked.map(p=>connectionCard(p,true))));
 return container
}

function overview(){return append(el("div","stack"),panel(null,intro(t("quick_actions"),t("overview_hint")),live("quick-actions"),live("gate")),live("metrics"),panel(null,intro(t("profiles"),t("overview_profiles_hint"),btn(t("add_mcp_ui"),()=>{wizardStep=1;wizardNew=false;navigate("welcome")},{icon:"plus"})),live("entries")),storageNotice())}
function profiles(){
 const add=async(op,payload={})=>{const p=await call(op,payload);C.profiles.push(p);openProfiles.add(p.id);changed("config");draw()};
 const tools=row(btn(t("add_mcp_ui"),()=>{wizardStep=1;wizardNew=false;return navigate("welcome")},{primary:true,icon:"plus"}),btn(t("advanced_connection"),()=>add("default_profile"),{icon:"settings"}),btn(t("import_openai"),async()=>{if(!confirm(t("import_observe_hint")))return;const r=await call("import_openai",{config:C});C=r.config;changed("config");draw();toast(t("import_added")+": "+r.count)}),btn(t("adapters","Launch adapters"),async()=>{const rows=await call("adapters");const box=document.getElementById("adapters-list");box.replaceChildren(...rows.map(p=>row(el("span","",p.name),btn(t("add"),()=>{C.profiles.push(p);openProfiles.add(p.id);changed("config");draw()},{icon:"plus"}))))}));
 return append(el("div","stack"),configToolbar(),panel(null,intro(t("profiles"),t("profiles_hint_ui")),tools,live("adapters-list")),C.profiles.length?append(el("div","stack"),panel(t("connections_ui"),connectionBoard(C.profiles)),Object.assign(detail(t("advanced_profiles_ui"),...C.profiles.map(profileEditor)),{open:openProfiles.size>0})):panel(null,append(el("div","empty"),icon("profiles"),text(t("empty_profiles")))));
}
function listInput(obj,key,label,hint){const field=el("label","field");const node=el("textarea");node.value=(obj[key]||[]).join("\n");node.addEventListener("input",()=>{obj[key]=node.value.split(/[\s,;]+/).filter(Boolean);changed("config")});return append(field,el("span","",label),node,text(hint))}
function settings(){
 const policy=C.mcp_checks,ip=C.ip,tc=C.tunnel_client;
 const [secretRef,ref]=textInput(t("secret_id"),"reference"),[secretValue,token]=textInput(t("secret_value"),"",true);
 const general=panel(t("appearance"),text(t("appearance_hint_ui")),input(C,"locale",t("language"),{choices:locales.map(v=>[v,v==="system"?t("system_language"):v==="ru"?"Русский":v==="en"?"English":v])}),check(C,"dark",t("dark_theme"),"config",()=>document.body.classList.toggle("light",!C.dark)));
 const windows=panel(t("windows_behavior"),text(t("windows_hint_ui")),check(C,"start_with_windows",t("start_with_windows")),check(C,"close_to_tray",t("close_to_tray")),check(C,"widget_always_on_top",t("widget_always_on_top")),btn(t("compact_window_ui"),()=>call("window",{action:"compact"}),{icon:"mini"}));
 const network=panel(t("ip_guard"),text(t("network_hint_ui")),check(ip,"enabled",t("enabled")),listInput(ip,"allowed",t("allowed_ip"),t("ip_list_hint")),check(ip,"stop_on_mismatch",t("stop_on_mismatch")),detail(t("advanced_connection"),input(ip,"lookup_url",t("lookup_url"))));
 const checks=panel(t("checks_title"),text(t("checks_hint")),check(policy,"enabled",t("checks_auto")),input(policy,"interval",t("checks_interval"),{choices:[["events",t("checks_events_only")],["minutes15",t("checks_15m")],["hour1",t("checks_1h")],["hours6",t("checks_6h")],["hours12",t("checks_12h")],["hours24",t("checks_24h")],["custom",t("checks_custom")]],changed:()=>draw()}),policy.interval==="custom"?grid(input(policy,"custom_value",t("checks_custom"),{number:true,min:1,max:525600}),input(policy,"custom_unit",t("checks_unit"),{choices:[["minutes",t("checks_minutes")],["hours",t("checks_hours")],["days",t("checks_days")]]})):null,text(t("checks_bounds")),el("h3","",t("checks_events_ui")),...[["on_startup","checks_startup"],["on_start","checks_process"],["on_config","checks_config"],["on_network","checks_network"]].map(([k,label])=>check(policy,k,t(label))));
 const client=panel(t("tunnel_client"),text(t("provider_update_hint")),input(tc,"mode",t("launch_mode"),{choices:[["external",t("client_external_ui")],["managed",t("client_managed_ui")]],changed:()=>draw()}),tc.mode==="external"?input(tc,"external_exe",t("executable")):append(el("div","stack"),text(t("client_install_hint_ui")),btn(t("updates"),()=>navigate("updates"),{icon:"updates"}),detail(t("advanced_connection"),input(tc,"managed_version",t("managed_version")))));
 const secrets=panel(t("secrets"),text(t("vault_hint")),secretRef,secretValue,btn(t("save_secret"),async()=>{try{if(!ref.value.trim()||!token.value)throw Error(t("secret_required_ui"));await call("save_secret",{reference:ref.value,value:token.value});toast(t("secret_saved"))}finally{token.value=""}},{primary:true,icon:"shield"}));
 return append(el("div","stack"),configToolbar(),tabbed("settings",[["general",t("appearance"),general],["windows",t("windows_behavior"),windows],["network",t("ip_guard"),network],["checks",t("checks_title"),checks],["client",t("tunnel_client"),client],["secrets",t("secrets"),secrets],["storage",t("storage_path"),storageNotice()||text(t("health_unknown"))]]));
}
function discoveryResults(){const d=S.discovery||{};return append(el("div","stack"),panel(null,spread(el("h2","",t("discovery_results_ui")),stateBadge(d.scanning?"scanning":"discovery_ready_ui")),!d.scanning&&!(d.found||[]).length?text(t("discovery_empty_ui")):null), ...(d.found||[]).map(f=>panel(f.endpoint,row(stateBadge(f.status),text(f.process||""),act("inspect","inspect",{endpoint:f.endpoint}),btn(t("add"),async()=>{let p=await call("default_profile");p.endpoint=f.endpoint;p.name=f.info?.name||f.process||"MCP";C.profiles.push(p);openProfiles.add(p.id);changed("config");navigate("profiles")})))),d.inspector?panel(d.inspector.name+" "+d.inspector.version,text(d.endpoint+" · "+d.inspector.transport),detail("Capabilities",pre(d.inspector.capabilities)),detail("Tools",pre(d.inspector.tools)),detail("Resources",pre(d.inspector.resources)),detail("Prompts",pre(d.inspector.prompts))):d.status?text(t(d.status)):null)}
function discoveryPage(){const [label,endpoint]=textInput(t("endpoint"),"http://127.0.0.1:9000/mcp");return append(el("div","stack"),panel(t("discovery"),text(t("discovery_hint")),row(act("scan","scan")),label,btn(t("inspect"),()=>call("inspect",{endpoint:endpoint.value}))),live("discovery-live"))}
function dockerResults(){const d=S.docker||{};return append(el("div","stack"),d.status?text(d.status):null,d.error?text(d.error):null,...(d.profiles||[]).map(p=>panel(p.id,...p.servers.map(server=>spread(el("span","",server.name||t("health_unknown")),stateBadge(server.kind))),btn(t("docker_probe"),()=>{if(confirm(t("docker_probe_hint")))return call("docker_probe",{id:p.id,confirmed:true})},{disabled:d.busy}))),d.probe?panel(t("operation_result_ui"),text(d.probe.profile),text(d.probe.server),detail(t("details_ui"),pre(d.probe.tools))):null)}
function recommendationPage(){const [searchLabel,searchInput]=textInput(t("search"),"MCP");searchInput.value=search;const list=el("div","catalog-grid");function render(){list.replaceChildren(...recommendations.filter(r=>(r.name+" "+r.category+" "+r.hint).toLowerCase().includes(search.toLowerCase())).map(r=>panel(r.name,text(r.category+" · "+r.transport),text(r.hint),text(r.windows),r.prerequisites?.length?text(r.prerequisites.join(", ")):null,row(r.source?.startsWith("https:")?link(t("source"),r.source):null,r.install?.startsWith("https:")?link(t("official_install"),r.install):null,r.releases?.startsWith("https:")?link(t("release_notes"),r.releases):null,r.command?copy(t("copy_command"),r.command):null,["browser-neo","github","docker-gateway"].includes(r.id)?btn(t("resolve_asset"),async()=>{const url=await call("resolve_asset",{id:r.id});if(url)await call("open_https",{url});else toast(t("asset_missing"))}):null),r.endpoint?row(btn(t("verify_mcp"),()=>{navigate("discovery");return call("inspect",{endpoint:r.endpoint})}),btn(t("add"),async()=>{const p=await call("default_profile");p.name=r.name;p.endpoint=r.endpoint;C.profiles.push(p);openProfiles.add(p.id);changed("config");navigate("profiles")})):null)))}searchInput.addEventListener("input",()=>{search=searchInput.value;render();if(!list.children.length)list.append(panel(null,text(t("catalog_empty_ui"))))});render();if(!list.children.length)list.append(panel(null,text(t("catalog_empty_ui"))));return append(el("div","stack"),panel(null,intro(t("recommended"),t("catalog_hint_ui")),row(searchLabel,btn(t("refresh"),async()=>{recommendations=await call("recommendations");render()},{icon:"updates"}))),list,panel(t("docker_inventory"),text(t("docker_hint_ui")),act("docker_inventory","docker_inventory"),live("docker-live")))}
function relayResults(){const r=S.relay||{};return append(el("div","stack"),row(stateBadge(r.alive?"running":"stopped",r.alive),act(r.desired?"stop":"start",r.desired?"relay_stop":"relay_start"),act(r.paused?"resume":"pause","relay_pause",{paused:!r.paused})),r.error?text(r.error):null,!(r.jobs||[]).length?append(el("div","empty"),icon("relay"),text(t("relay_empty_ui"))):null,...(r.jobs||[]).map(j=>panel(j.kind+" · "+j.target,row(stateBadge(j.status),text(date(j.due)),j.status==="pending"?act("cancel","relay_cancel",{id:j.id}):null,j.status==="uncertain"?btn(t("resolve"),()=>{if(confirm(t("resolve")+"?"))return call("relay_resolve",{id:j.id})}):null),text(j.detail))))}
function relayRaw(){const r=C.relay;const [aliasLabel,alias]=textInput(t("target_alias"));return append(el("div","stack"),configToolbar(),panel(t("relay"),check(C,"relay_enabled",t("enabled")),grid(input(r,"port",t("port"),{number:true,min:1024,max:65535}),input(r,"neo_url",t("neo_url"))),check(r,"chat_enabled",t("chat_enabled")),live("relay-live")),panel(t("targets"),...Object.entries(r.targets||{}).map(([id,target])=>detail(id,input(target,"url",t("url")),input(target,"message",t("message"),{multi:true}),input(target,"max_per_day",t("max_per_day"),{number:true,min:1,max:10000}),check(target,"dry_run",t("dry_run")),btn(t("remove"),()=>{delete r.targets[id];changed("config");draw()},{danger:true}))),aliasLabel,btn(t("add"),()=>{const id=alias.value.trim();if(!id||Object.hasOwn(r.targets,id))throw Error("Unique target alias required");r.targets[id]={url:"",message:"",max_per_day:1,dry_run:true};changed("config");draw()})))}
function relayPage(){const raw=relayRaw();const [toolbar,settingsPanel,targets]=[...raw.children];const runtime=settingsPanel.querySelector("#relay-live");const queue=panel(t("relay_queue_ui"),text(t("relay_warning")),runtime);return append(el("div","stack"),toolbar,tabbed("relay",[["queue",t("relay_queue_ui"),queue],["settings",t("relay_settings"),settingsPanel],["targets",t("targets"),targets]]))}
function activeOpenAi(){return (S.entries||[]).some(e=>e.provider==="OpenAI Secure MCP Tunnel"&&isManaged(e)&&(e.desired||e.pid))}
function clientPanel(){
 const u=S.updates||{},installed=u.version||"",newer=u.client&&(!installed||versionCompare(u.client.tag,installed)>0),blocked=dirty||sessionDirty||S.busy||S.startupPending||activeOpenAi()||S.runner?.active||S.docker?.busy||S.runner?.handoffBusy||S.doctorBusy;
 return panel(t("tunnel_client"),append(el("div","version-grid"),append(el("div","version-info"),el("small","",t("installed_ui")),el("strong","",installed||t("not_checked_ui"))),append(el("div","version-info"),el("small","",t("available_ui")),el("strong","",u.client?.tag||t("not_checked_ui")))),row(act("check_version","client_version",{},{disabled:S.busy||S.startupPending}),act("check_updates","client_check",{},{disabled:S.busy||S.startupPending}),newer?btn(t("install_client"),async()=>{if(confirm(t("install_client_confirm_ui")))await call("client_install")},{primary:true,icon:"updates",disabled:!!blocked}):null),activeOpenAi()?text(t("stop_openai_ui")):null,dirty||sessionDirty?text(t("setup_save_first")):null,detail(t("client_options_ui"),text(t("provider_update_hint")),btn(t("client_external_ui"),()=>{tabs.settings="client";navigate("settings")},{icon:"settings"})),u.message?text(updateMessage(u.message)):null);
}
function updateMessage(message){if(!message)return "";const m=message.match(/^Official client release (.+)$/);if(m)return t("client_release_found_ui")+" "+m[1];const a=message.match(/^Application release (.+)$/);if(a)return t("app_release_found_ui")+" "+a[1];const known={"Managed client installed; previous versions retained":"client_installed_ui","Stop managed OpenAI tunnels and active diagnostic/runner jobs before installing the client":"stop_openai_ui","Check client releases before installation":"check_client_first_ui"};return known[message]?t(known[message]):message}

function updateResults(){
 const u=S.updates||{},newer=!!u.app&&versionCompare(u.app.tag,S.version)>0;
 const installed=append(el("div","version-info"),el("small","",t("installed_ui")),el("strong","","v"+S.version));
 const available=append(el("div","version-info"),el("small","",t("available_ui")),el("strong","",u.app?.tag||t("not_checked_ui")));
 const app=panel(t("app_update_settings"),append(el("div","version-grid"),installed,available),S.storage?.relocated?detail(t("manual_update_details_ui"),text(t("storage_manual_update_hint"))):null,
 row(act("check_updates","app_check",{},{primary:true,disabled:u.busy}),link(t("release_notes"),"https://github.com/lgg/mcp-tunnel-deck/releases/latest"),newer?(S.storage?.relocated?btn(t("storage_manual_download"),()=>call("open_https",{url:"https://github.com/lgg/mcp-tunnel-deck/releases/latest"}),{icon:"open"}):act("stage_update","app_stage",{},{disabled:u.busy})):null),
 u.app?stateBadge(newer?"update_available_ui":"up_to_date_ui",newer?null:true):null,
 newer&&u.app?.body?detail(t("release_notes"),pre(u.app.body.slice(0,4000))):null,
 u.staged?panel(t("staged_version")+" "+u.stagedVersion,btn(t("apply_update"),()=>{if(dirty||sessionDirty)throw Error(t("unsaved"));if(confirm(t("update_restart_hint")))return call("app_apply",{confirmed:true})},{id:"apply-app",primary:true,disabled:dirty||sessionDirty||u.busy||S.startupPending||S.relay?.desired||S.runner?.active||S.docker?.busy||S.runner?.handoffBusy||S.doctorBusy})):null,
 S.startupPending?row(text(t("update_interrupted")),S.storage?.relocated?text(t("storage_manual_update_hint")):btn(t("update_discard"),()=>{if(confirm(t("update_discard")+"?"))return call("update_discard")})):null);
 const client=clientPanel();
 return append(el("div","stack"),app,client,u.busy?panel(null,stateBadge("working_ui")):null,u.message?panel(t("operation_result_ui"),text(updateMessage(u.message))):null);
}
function versionCompare(a,b){const x=String(a).replace(/^v/,"").split(".").map(Number),y=String(b).replace(/^v/,"").split(".").map(Number);for(let i=0;i<3;i++){if(x[i]!==y[i])return x[i]>y[i]?1:-1}return 0}
function diagnosticsResults(){
 if(tabs.diagnostics==="events"){
  const events=[...(S.events||[])].reverse();const box=el("div","event-list");
  for(const e of events){const name=S.entries.find(p=>p.id===e.profile)?.name||e.profile;box.append(append(el("div","event-row"),el("small","",date(e.at)),el("span","",name),stateBadge(({Observed:"external",Stopped:"stopped",WaitingForIp:"waiting",WaitingForDependency:"dependency",Running:"running",Backoff:"backoff",Failed:"failed"})[e.state]||"health_unknown"),el("small","","PID "+(e.pid??"—"))))}
  return panel(t("events"),events.length?box:text(t("events_empty_ui")),events.length?detail(t("details_ui"),pre(events)):null,S.message?detail(t("operation_result_ui"),text(readableMessage(S.message))):null);
 }
 return append(el("div","stack"),...S.entries.map(e=>panel(e.name,spread(stateBadge(entryStatus(e),entryTone(e)),text("PID "+(e.pid??"—")+" · "+t("failures")+" "+e.failures)),row(e.provider?act("doctor","doctor",{id:e.id},{disabled:S.doctorBusy||S.busy||S.startupPending}):btn(t("test_mcp"),async()=>{const p=C.profiles.find(p=>p.id===e.id);if(p)await probe(p,true)},{disabled:S.startupPending||!e.endpoint})),e.detail?detail(t("details_ui"),text(e.detail)):null)),S.entries.length?null:panel(null,text(t("empty_profiles"))));
}
function diagnosticsPage(){const health=live("diagnostics-live");return append(el("div","stack"),panel(null,intro(t("diagnostics"),t("diagnostics_hint_ui"),act("export_diagnostics","export_diagnostics"))),tabbed("diagnostics",[["health",t("health_ui"),health],["events",t("events"),health],["storage",t("storage_path"),storageNotice()||text(t("health_unknown"))]]))}
async function loadSession(id){if(sessionDirty&&!confirm(t("discard_draft")+"?"))return;session=await call(id?"session_load":"session_new",id?{session:id}:{});sessionBase=clone(session);selectedSession=session.id;sessionDirty=false;clearInvalid("session");summary=null;runnerReport=null;sessionMeta=null;try{sessionMeta=await call("runner_state",{session:selectedSession},true)}catch{}draw()}
async function refreshSessions(){sessionList=await call("sessions")}
function runnerLive(){const r=S.runner||{};return append(el("div","stack"),text(r.message),r.active?row(text(t("running")+": "+r.active),act(r.paused?"runner_resume":"runner_pause","runner_pause",{paused:!r.paused}),act("stop","runner_stop")):null)}
function summaryResult(){const r=S.runner||{};return append(el("div"),r.handoffBusy?text(t("running")):null,r.handoffError?text(r.handoffError):null,r.handoffResult?pre(r.handoffResult):null)}
function sessionsRaw(){if(!session)return panel(null,append(el("div","empty"),icon("sessions"),el("h2","",t("sessions_empty_ui")),text(t("sessions_empty_hint")),row(btn(t("session_new"),()=>loadSession(null),{primary:true,icon:"plus"}),btn(t("refresh"),async()=>{await refreshSessions();if(sessionList.length)await loadSession(sessionList[0][0]);else draw()},{icon:"updates"}))));
 const cp=session.checkpoint,r=session.runner,b=session.backend;
 const sessionSave=async()=>{if(invalid.size)throw Error(t("invalid_json"));await call("session_save",{session:selectedSession,checkpoint:cp});sessionBase.checkpoint=clone(cp);sessionDirty=!equal(session,sessionBase);await refreshSessions();toast(t("session_saved"));draw()};
 const runnerSave=async(op)=>{if(invalid.size)throw Error(t("invalid_json"));if(op==="runner_start"&&!confirm(t("runner_confirm")))return;await call(op,{session:selectedSession,settings:r,checkpoint:cp,confirmed:op==="runner_start"});if(op==="runner_save"||op==="runner_start"){sessionBase.runner=clone(r);if(op==="runner_start")sessionBase.checkpoint=clone(cp);sessionDirty=!equal(session,sessionBase)}toast(t(op==="runner_dry"?"runner_dry_ok":"session_saved"));await poll(true)};
 const [exeLabel,exe]=textInput(t("codex_executable"),"C:\\path\\codex.exe"),[threadLabel,thread]=textInput(t("codex_thread"),"new");
 return append(el("div","stack"),panel(t("sessions"),row(btn(t("session_new"),()=>loadSession(null),{disabled:!!S.runner?.active||S.runner?.handoffBusy}),btn(t("refresh"),async()=>{await refreshSessions();draw()}),btn(t("discard_draft"),()=>{session=clone(sessionBase);sessionDirty=false;clearInvalid("session");summary=null;draw()})),...sessionList.map(([id,name])=>row(el("span","",name),btn(id===selectedSession?t("session_selected"):t("session_load"),()=>loadSession(id),{disabled:id===selectedSession||!!S.runner?.active||S.runner?.handoffBusy}))),text("ID: "+selectedSession)),
 panel(t("checkpoint"),grid(input(cp,"project",t("session_project"),{scope:"session"}),input(cp,"branch",t("session_branch"),{scope:"session"}),input(cp,"commit",t("session_commit"),{scope:"session"}),input(cp,"outcome",t("session_status"),{scope:"session",choices:["ready","running","transient_failure","context_full","quota_limited","approval_required","uncertain","completed","stopped"]})),...["goal","constraints","completed","remaining","verification","next_action"].map(k=>input(cp,k,t("session_"+(k==="completed"?"completed_steps":k==="next_action"?"next":k)),{scope:"session",multi:true})),grid(input(cp,"retry_count",t("retry_count"),{scope:"session",number:true,min:0,max:1000}),input(cp,"retry_limit",t("retry_limit"),{scope:"session",number:true,min:0,max:1000})),row(btn(t("save"),sessionSave,{primary:true}),btn(t("session_export"),async()=>toast(await call("session_export",{session:selectedSession,checkpoint:cp}))),btn(t("runner_report_read"),async()=>{runnerReport=await call("runner_report",{session:selectedSession});draw()})),runnerReport?pre(runnerReport):null),
 panel(t("local_runner"),text(t("local_runner_hint")),detail("Codex CLI",text(t("codex_hint")),exeLabel,threadLabel,row(btn(t("codex_saved"),async()=>{thread.value=await call("codex_thread",{session:selectedSession})||""}),btn(t("codex_new"),()=>{thread.value="new"}),btn(t("codex_configure"),async()=>{session.runner=await call("codex_config",{settings:r,executable:exe.value,mode:thread.value});changed("session");draw()}))),input(r,"executable",t("executable"),{scope:"session"}),input(r,"cwd",t("cwd"),{scope:"session"}),input(r,"args",t("args"),{scope:"session",json:true,array:true}),grid(input(r,"timeout_seconds",t("runner_timeout"),{scope:"session",number:true,min:5,max:86400}),input(r,"retry_limit",t("runner_retries"),{scope:"session",number:true,min:0,max:5}),input(r,"heartbeat_seconds",t("runner_heartbeat"),{scope:"session",number:true,min:0,max:300})),row(btn(t("runner_save"),()=>runnerSave("runner_save")),btn(t("runner_dry_run"),()=>runnerSave("runner_dry")),btn(t("runner_start"),()=>runnerSave("runner_start"),{primary:true,disabled:!!S.runner?.active}),btn(t("runner_ack"),async()=>{if(confirm(t("runner_ack")+"?"))await call("runner_ack",{session:selectedSession})})),live("runner-live"),btn(t("refresh"),async()=>{sessionMeta=await call("runner_state",{session:selectedSession});draw()}),sessionMeta?detail(t("runner_history"),pre(sessionMeta)):null),
 panel(t("handoff_backend"),input(b,"provider",t("handoff_backend"),{scope:"session",choices:[["script",t("backend_script")],["local",t("backend_local")],["open_ai",t("backend_openai")],["deep_seek",t("backend_deepseek")]],changed:(v)=>{if(v!=="open_ai"){b.previous_response_id="";b.store_response=false}draw()}}),input(b,"model",t("backend_model"),{scope:"session"}),input(b,"secret_ref",t("backend_secret"),{scope:"session"}),detail(t("backend_limits_ui"),text(t("backend_price_hint")),...[["input_limit","backend_input_limit"],["output_limit","backend_output_limit"],["max_cost_microusd","backend_cost_limit"],["input_price_microusd_per_million","backend_input_price"],["output_price_microusd_per_million","backend_output_price"]].map(([k,label])=>input(b,k,t(label),{scope:"session",number:true,min:0,max:1000000000})),input(b,"previous_response_id",t("backend_previous_response"),{scope:"session"}),check(b,"store_response",t("backend_store_response"),"session")),text(t("backend_privacy")),row(btn(t("backend_save"),async()=>{await call("backend_save",{session:selectedSession,settings:b});sessionBase.backend=clone(b);sessionDirty=!equal(session,sessionBase);toast(t("session_saved"))}),btn(t("backend_preview"),async()=>{summary=await call("summary_preview",{session:selectedSession,settings:b,checkpoint:cp});draw()})),summary?panel(t("backend_review"),text(summary.budget),pre(summary.input),row(btn(t("backend_send"),async()=>{if(confirm(t("backend_review"))){await call("summary_send",{confirmed:true});summary=null;draw()}},{primary:true}),btn(t("cancel"),async()=>{await call("summary_cancel");summary=null;draw()}))):null,live("summary-result")))
}
function sessionsPage(){const raw=sessionsRaw();if(!session)return append(el("div","stack"),panel(null,intro(t("sessions"),t("session_intro"))),raw);const [picker,checkpoint,runner,backend]=[...raw.children];picker.classList.add("session-picker");const body=tabbed("sessions",[["checkpoint",t("checkpoint"),checkpoint],["runner",t("local_runner"),runner],["handoff",t("handoff_backend"),backend]]);return append(el("div","stack"),panel(null,intro(t("sessions"),t("session_intro"))),append(el("div","session-layout"),picker,body))}
let runtimeCandidates=null,adapterCatalog=[],setupChoice="",setupPath="",setupPort=9020,setupRestart=true,setupAutostart=false;
async function detectRuntime(){runtimeCandidates=await call("runtime_candidates");adapterCatalog=await call("adapter_catalog");draw()}
function choiceCard(id,name,hint,fn){return append(el("div","setup-feature"),icon(id==="mobile-mcp"?"profiles":"discovery"),el("b","",name),text(hint),btn(t("setup_select_ui"),fn,{icon:"chevron"}))}
async function selectAdapter(id){
 if(dirty||saveWait)throw Error(t("setup_save_first"));
 const rows=await call("adapters");const preset=rows.find(p=>p.id===id);if(!preset)throw Error(t("adapter_missing_ui"));
 const existing=C.profiles.find(p=>p.id===preset.id||(!p.tunnel&&norm(p.endpoint)===norm(preset.endpoint)));
 if(existing){if(existing.tunnel)throw Error(t("adapter_missing_ui"));wizardId=existing.id}
 else{C.profiles.push(preset);wizardId=preset.id;changed("config");await saveDraft();await waitSaved()}
 setupChoice=id;wizardNew=false;wizardTarget="";setupPath="";setupPort=Number(new URL(C.profiles.find(p=>p.id===wizardId).endpoint).port)||9020;
 runtimeCandidates=await call("runtime_candidates");wizardGo(2);
}
function runtimeSetup(p){
 if(!p||p.origin!=="local"||!["mobile-mcp","browser-neo"].includes(setupChoice||p.id))return null;
 const mobile=(setupChoice||p.id)==="mobile-mcp",c=runtimeCandidates||{},candidate=mobile?c.node:c.browser;
 const [path]=wizardField(mobile?t("node_path_ui"):t("browser_path_ui"),setupPath||candidate||"","",v=>setupPath=v);
 const prefs=el("div","stack"),restart=el("input"),auto=el("input");restart.type=auto.type="checkbox";restart.checked=setupRestart;auto.checked=setupAutostart;restart.addEventListener("change",()=>setupRestart=restart.checked);auto.addEventListener("change",()=>setupAutostart=auto.checked);
 prefs.append(append(el("label","plain-check"),restart,text(t("restart_owned_ui"))),append(el("label","plain-check"),auto,text(t("autostart"))));
 const current=S.entries?.find(e=>e.id===p.id);
 return panel(t("managed_setup_ui"),text(t(mobile?"mobile_manage_hint_ui":"browser_manage_hint_ui")),row(btn(t("detect_runtime_ui"),detectRuntime,{icon:"discovery"}),link(t(mobile?"install_node_ui":"install_browser_ui"),mobile?"https://nodejs.org/en/download":"https://www.browseros.com/")),runtimeCandidates?row(stateBadge(candidate?"runtime_found_ui":"runtime_missing_ui",!!candidate),mobile?stateBadge(c.npx?"npx_found_ui":"npx_missing_ui",!!c.npx):null,mobile?stateBadge(c.adb?"adb_found_ui":"adb_missing_ui",c.adb?true:null):null):null,mobile?link(t("install_adb_ui"),"https://developer.android.com/tools/releases/platform-tools"):null,path,mobile?pre("node npx-cli.js -y @mobilenext/mobile-mcp@1.0.21 --listen 127.0.0.1:"+setupPort):null,prefs,current?.healthy===true&&p.mode==="observe"?text(t("external_already_running_ui")):null,
 btn(t("save_managed_ui"),async()=>{
  if(dirty||saveWait)throw Error(t("setup_save_first"));
  if(!setupPath&&!candidate)throw Error(t("runtime_missing_ui"));
  if(!confirm(t(mobile?"confirm_mobile_launch_ui":"confirm_browser_launch_ui")))return;
  const prepared=await call(mobile?"mobile_profile":"browser_profile",{profile:p,[mobile?"node":"path"]:setupPath||candidate,port:setupPort,restart:setupRestart,autoStart:setupAutostart,confirmed:true});
  C.profiles=C.profiles.map(x=>x.id===p.id?prepared:x);changed("config");await saveDraft();await waitSaved();await call("start",{id:p.id});await poll(true)
 },{primary:true,icon:"play",disabled:!!(dirty||S.busy||S.startupPending||current?.desired||current?.pid||current?.healthy===true&&p.mode==="observe")}));
}

function wizardGo(step){wizardStep=step;draw();const n=document.querySelector(".content");if(n)n.scrollTop=0}
async function finishSetup(){await call("onboarding_finish");S.setupSuggested=false;wizardStep=0;await navigate("overview")}
function wizardChoice(label,value,choices,onChange){const n=el("select");for(const [v,title] of choices){const option=el("option","",title);option.value=v;n.append(option)}n.value=value;n.addEventListener("change",()=>onChange(n.value));return append(el("label","field"),el("span","",label),n)}
function wizardField(label,value,placeholder,onChange,secret=false){const n=el("input");n.type=secret?"password":"text";n.value=value;n.placeholder=placeholder;n.autocomplete="off";n.addEventListener("input",()=>onChange(n.value));return [append(el("label","field"),el("span","",label),n),n]}
async function setupLocal(){
 if(dirty||saveSubmitting||saveWait)throw Error(t("setup_save_first"));
 if(wizardNew){const name=wizardName.trim(),endpoint=wizardEndpoint.trim();if(!name||!endpoint)throw Error(t("setup_required"));const existing=C.profiles.find(p=>!p.tunnel&&norm(p.endpoint)===norm(endpoint));if(existing){wizardId=existing.id;wizardNew=false}else{const p=await call("default_profile");p.name=name;p.endpoint=endpoint;C.profiles.push(p);wizardId=p.id;openProfiles.add(p.id);changed("config");await saveDraft();await waitSaved()}}
 if(!base.profiles.some(p=>p.id===wizardId&&!p.tunnel&&p.endpoint))throw Error(t("setup_select_profile"));
 setupChoice="";runtimeCandidates=null;wizardTarget="";wizardGo(2);
}
async function setupTunnel(manage,credentials){
 if(dirty||saveSubmitting||saveWait)throw Error(t("setup_save_first"));
 const local=base.profiles.find(p=>p.id===wizardId&&!p.tunnel&&p.endpoint);if(!local)throw Error(t("setup_select_profile"));
 const p=await call("new_tunnel",{config:C,local:wizardId});
 if(wizardProvider!=="open_ai")p.tunnel={provider:wizardProvider,health_port:p.tunnel.health_port,ready_path:wizardProvider==="custom"?"/ready":""};
 if(manage){
  if(wizardProvider!=="open_ai"||!credentials?.id?.value.trim()||!credentials?.key?.value.trim())throw Error(t("setup_credentials_required"));
  if(C.tunnel_client.mode==="managed"?!C.tunnel_client.managed_version:!C.tunnel_client.external_exe)throw Error(t("setup_client_required"));try{await call("setup_client_ready",{},true)}catch{throw Error(t("setup_client_required"))}
  if(!confirm(t("setup_credentials_confirm")))return;
  const idRef=p.id+"-id",keyRef=p.id+"-key";
  try{await call("save_secret",{reference:idRef,value:credentials.id.value.trim()});await call("save_secret",{reference:keyRef,value:credentials.key.value.trim()})}finally{credentials.id.value="";credentials.key.value=""}
  p.tunnel.tunnel_id_secret=idRef;p.tunnel.api_key_secret=keyRef;p.mode="direct";p.auto_start=false;
 }
 C.profiles.push(p);openProfiles.add(p.id);wizardTarget=p.id;changed("config");
 if(manage){await saveDraft();await waitSaved();await call("start",{id:wizardTarget});await poll(true);draw()}else await navigate("profiles");
}
function welcomePage(){
 const titles=["setup_step_welcome","setup_step_mcp","setup_step_test","setup_step_tunnel","setup_step_web","setup_step_finish"];
 const progress=append(el("div","wizard-progress"),...titles.map((key,i)=>{const n=append(el("div","wizard-progress-item"),el("span","step-number",i<wizardStep?"✓":String(i+1)),el("span","step-label",t(key)));if(i===wizardStep)n.classList.add("current");if(i<wizardStep)n.classList.add("done");return n}));
 const card=el("section","panel wizard-card");const head=append(el("div","wizard-head"),append(el("div","wizard-symbol"),icon(["welcome","profiles","diagnostics","discovery","shield","check"][wizardStep])),append(el("div"),el("h2","",t(titles[wizardStep])),text(t("setup_step_count")+" "+(wizardStep+1)+" / 6")));card.append(head);if(dirty)card.append(panel(null,text(t("setup_save_first")),row(btn(t("profiles"),()=>navigate("profiles"),{icon:"profiles"}),btn(t("settings"),()=>navigate("settings"),{icon:"settings"}))));
 const next=()=>wizardGo(Math.min(5,wizardStep+1)),back=()=>wizardGo(Math.max(0,wizardStep-1));
 const footer=(...actions)=>append(el("div","wizard-footer"),row(wizardStep>0?btn(t("setup_back"),back,{subtle:true}):null,btn(t("setup_skip"),finishSetup,{subtle:true,id:"welcome-skip"})),row(...actions));
 if(wizardStep===0){
  card.append(text(t("setup_welcome_hint")),append(el("div","setup-feature-grid"),... [["profiles","setup_feature_mcp","setup_feature_mcp_hint"],["discovery","setup_feature_tunnel","setup_feature_tunnel_hint"],["shield","setup_feature_safe","setup_feature_safe_hint"]].map(([i,k,h])=>append(el("div","setup-feature"),icon(i),el("b","",t(k)),text(t(h))))),footer(btn(t("setup_start"),next,{primary:true,icon:"chevron",id:"welcome-start"})));
 }else if(wizardStep===1){
  const existing=C.profiles.filter(p=>!p.tunnel&&p.endpoint);if(!wizardId||!existing.some(p=>p.id===wizardId))wizardId=existing[0]?.id||"";
  if(!existing.length)wizardNew=true;
  const mode=append(el("div","tabs"),btn(t("setup_use_existing"),()=>{wizardNew=false;draw()},{disabled:!existing.length}),btn(t("add_mcp_ui"),()=>{wizardNew=true;draw()},{icon:"plus"}));mode.children[wizardNew?1:0].classList.add("selected");
  const [name]=wizardField(t("name"),wizardName,"My MCP",v=>wizardName=v);const [endpoint]=wizardField(t("endpoint"),wizardEndpoint,"http://127.0.0.1:9010/mcp",v=>wizardEndpoint=v);
  card.append(panel(t("recommended_adapters_ui"),append(el("div","setup-feature-grid"),choiceCard("browser-neo","BrowserOS Neo",t("browser_adapter_hint_ui"),()=>selectAdapter("browser-neo")),choiceCard("mobile-mcp","Mobile MCP",t("mobile_adapter_hint_ui"),()=>selectAdapter("mobile-mcp")),choiceCard("custom",t("other_adapter_ui"),t("custom_adapter_hint_ui"),async()=>{adapterCatalog=await call("adapter_catalog");draw()})),...adapterCatalog.filter(a=>!["browser-neo","mobile-mcp"].includes(a.id)).map(a=>row(text(a.name),btn(t("setup_select_ui"),()=>selectAdapter(a.id),{icon:"chevron"})))),text(t("setup_local_hint")),mode,wizardNew?append(el("div","stack"),name,endpoint,text(t("setup_local_only"))):wizardChoice(t("setup_select_profile"),wizardId,existing.map(p=>[p.id,p.name+" · "+p.endpoint]),v=>wizardId=v),btn(t("setup_find_mcp"),()=>navigate("discovery"),{icon:"discovery",subtle:true}),footer(btn(t("setup_continue"),setupLocal,{primary:true,disabled:S.startupPending||S.busy,icon:"chevron"})));
 }else if(wizardStep===2){
  const p=C.profiles.find(p=>p.id===wizardId);
  card.append(text(t("setup_test_hint")),p?panel(null,el("h3","",p.name),text(p.endpoint),live("wizard-health"),live("wizard-process"),btn(t("test_mcp"),()=>probe(p,true),{primary:true,icon:"diagnostics",disabled:S.startupPending}),runtimeSetup(p)):text(t("setup_select_profile")),text(t("setup_test_optional")),footer(btn(t("setup_continue"),next,{primary:true,icon:"chevron",disabled:!p})));
 }else if(wizardStep===3){
  const local=C.profiles.find(p=>p.id===wizardId);const linked=C.profiles.filter(p=>p.tunnel&&p.depends_on?.includes(wizardId));
  if(!linked.some(p=>p.id===wizardTarget))wizardTarget=linked[0]?.id||"";
  card.append(text(t("setup_tunnel_hint")));
  if(linked.length){card.append(wizardChoice(t("setup_existing_tunnel"),wizardTarget,linked.map(p=>[p.id,p.name]),v=>{wizardTarget=v;draw()}),live("wizard-tunnel"),btn(t("edit_profile"),()=>{openProfiles.add(wizardTarget);navigate("profiles")},{icon:"settings"}))}
  if(!linked.length){card.append(wizardChoice(t("provider"),wizardProvider,[["open_ai","OpenAI"],["cloudflare","Cloudflare"],["ngrok","ngrok"],["custom","Custom"]],v=>{wizardProvider=v;draw()}),text(t(({open_ai:"provider_setup_openai",cloudflare:"provider_setup_cf",ngrok:"provider_setup_ngrok",custom:"provider_setup_custom"})[wizardProvider])),btn(t("setup_prepare_tunnel"),()=>setupTunnel(false),{icon:"plus",disabled:!local||dirty||S.startupPending}));
   if(wizardProvider==="open_ai"){
    const [idField,id]=wizardField(t("setup_tunnel_id"),"","",()=>{},true),[keyField,key]=wizardField(t("setup_tunnel_key"),"","",()=>{},true);
    card.append(live("wizard-client"),panel(t("setup_openai_direct"),text(t("setup_openai_hint")),link(t("official_install"),"https://github.com/openai/tunnel-client/blob/master/docs/onboarding.md"),idField,keyField,btn(t("save_start_tunnel_ui"),()=>setupTunnel(true,{id,key}),{primary:true,disabled:!local||dirty||S.startupPending})));
   }
  }
  card.append(footer(btn(t("setup_without_tunnel"),()=>{wizardTarget="";next()},{subtle:true}),btn(t("setup_continue"),()=>{if(dirty)throw Error(t("setup_save_first"));next()},{primary:true,icon:"chevron",disabled:!wizardTarget||dirty})));
 }else if(wizardStep===4){
  const selected=C.profiles.find(p=>p.id===(wizardTarget||wizardId));
  const e=S.entries?.find(e=>e.id===selected?.id);
  card.append(text(t("setup_web_hint")),text(t("web_external_boundary_ui")),selected?el("h3","",selected.name):null,...(e?.confirmations||[]).map(c=>panel(null,spread(el("b","",c.label),link(t("official_install"),c.docs)),text(t(c.guidance)))),live("wizard-web"),footer(btn(t("setup_finish_step"),next,{primary:true,icon:"chevron"})));
 }else{
  card.append(text(t("setup_done_hint")),panel(null,el("h3","",t("setup_next_ui")),row(btn(t("profiles"),()=>navigate("profiles"),{icon:"profiles"}),btn(t("diagnostics"),()=>navigate("diagnostics"),{icon:"diagnostics"}))),footer(btn(t("add_another_mcp_ui"),()=>{wizardStep=1;wizardNew=false;wizardTarget="";wizardId="";setupChoice="";draw()},{icon:"plus"}),btn(t("setup_open_dashboard"),finishSetup,{primary:true,icon:"check",id:"welcome-finish"})));
 }
 return append(el("div","wizard stack"),progress,card);
}

const pages={welcome:welcomePage,overview,profiles,discovery:discoveryPage,recommended:recommendationPage,sessions:sessionsPage,relay:relayPage,diagnostics:diagnosticsPage,updates:()=>live("updates-live"),settings};
async function navigate(next){if(!pages[next])return;if(invalid.size&&next!==page){toast(t("invalid_json"),true);return}page=next;draw();const scroll=document.querySelector(".content");if(scroll)scroll.scrollTop=0;if(next==="recommended"&&!recommendations.length){recommendations=await call("recommendations");draw()}if(next==="sessions"&&!session){await refreshSessions();if(sessionList.length)await loadSession(sessionList[0][0]);else draw()}}
function draw(){
 if(!S)return;const previousScroll=document.querySelector(".content")?.scrollTop||0;root.replaceChildren();document.body.classList.toggle("aux",!isMain);document.documentElement.classList.toggle("aux",!isMain);
 if(view==="mini"){const header=append(el("div","head"),append(el("div","mini-brand"),el("span","mini-indicator"),el("b","","TunnelDeck")),row(win("main","mini-open","↗"),win("quit","mini-quit","⏻")));header.addEventListener("pointerdown",e=>{if(e.button===0&&!e.target.closest("button"))call("window",{action:"drag"}).catch(()=>{})});root.append(append(el("div","mini"),header,live("metrics"),live("gate")))}
 else if(view==="tray-panel"){root.append(append(el("div","tray"),spread(el("b","","TunnelDeck"),btn(t("close_ui"),()=>call("window",{action:"close_panel"}),{icon:"close",iconOnly:true})),live("metrics"),live("gate"),Object.assign(el("div","rows"),{id:"entries"}),row(win("main","tray-main"),win("mini","tray-mini")),row(act("start_all","start_all"),act("stop_all","stop_all")),row(win("hide","tray-hide"),win("quit","tray-quit"))))}
 else{
  const navItems=el("div","nav-items");for(const k of Object.keys(pages)){const b=btn(t(k),()=>navigate(k),{icon:k,id:"nav-"+k});if(k===page){b.classList.add("active");b.setAttribute("aria-current","page")}navItems.append(b)}
  const footer=append(el("div","nav-footer"),win("mini","main-mini"),win("hide","main-hide"),btn(t("exit"),async()=>{if((dirty||sessionDirty)&&!confirm(t("discard_draft")+"?"))return;await call("window",{action:"quit",discard:true})},{id:"main-quit",icon:"exit"}),append(el("div","bottom"),el("span","version","v"+S.version),el("span","platform-label"," · Windows Portable")));footer.querySelector(".bottom").title="v"+S.version+" · Windows Portable";
  const nav=append(el("nav","sidebar"),append(el("div","brand"),el("span","logo","↔"),el("span","brand-text","TunnelDeck")),navItems,footer);
  const head=append(el("header","top"),el("h1","",t(page)),el("span","head-context",S.startupPending?t("runtime_starting"):""));
  const content=append(el("div","content"),append(el("div","page-wrap"),pages[page]()));root.append(append(el("div","shell"),nav,append(el("div","workspace"),head,content)));content.scrollTop=previousScroll;
 }
 root.setAttribute("aria-busy","false");updateLive()
}
async function poll(force=false){if(busy)return;busy=true;try{const oldLocale=S?.locale;const next=await invoke("snapshot");S=next;if(isMain){if(!C){C=clone(S.config);base=clone(C);revision=S.revision;draw()}else if(S.revision!==revision){if(!dirty||saveWait&&equal(S.config,saveWait.expected)){const preserve=dirty&&saveWait&&!equal(C,saveWait.submitted);base=clone(S.config);revision=S.revision;saveWait=null;if(!preserve){C=clone(base);dirty=false;clearInvalid("config");draw()}else{dirty=true}}else{saveWait=null;toast(t("configuration_changed","Saved configuration changed; discard/reload before saving."),true)}}else if(saveWait&&Date.now()-saveWait.at>8000){saveWait=null;toast(S.message||"Save did not complete",true)}}if(oldLocale!==undefined&&oldLocale!==S.locale){const cat=await invoke("catalog");dict=cat.strings;locales=Array.from(new Set(["system",...cat.locales]));document.documentElement.lang=S.locale==="system"?cat.system:S.locale;draw()}updateLive()}catch(e){if(force)toast(e,true)}finally{busy=false}}
async function boot(){try{let cat;for(let i=0;i<20;i++){try{cat=await invoke("catalog");S=await invoke("snapshot");break}catch(e){if(i===19)throw e;await new Promise(r=>setTimeout(r,150))}}dict=cat.strings;locales=Array.from(new Set(["system","en","ru",...cat.locales]));document.documentElement.lang=S.locale==="system"?cat.system:S.locale;if(isMain){C=clone(S.config);base=clone(C);revision=S.revision;if(S.setupSuggested)page="welcome"}draw();await invoke("ready");if(isMain)queueKeys();clearInterval(pollTimer);pollTimer=setInterval(()=>{if(!document.hidden||isMain&&saveWait)poll()},isMain?1000:1500);document.addEventListener("visibilitychange",()=>{if(!document.hidden)poll(true)},{once:false})}catch(e){root.replaceChildren(append(el("div","boot"),el("b","","TunnelDeck"),text(String(e)),btn("Retry",boot)));toast(e,true)}}
window.addEventListener("keydown",ev=>{if(ev.key==="F5"||((ev.ctrlKey||ev.metaKey)&&ev.key.toLowerCase()==="r")){ev.preventDefault();return}if(ev.key==="Escape"&&view==="tray-panel"){call("window",{action:"close_panel"}).catch(()=>{})}if(isMain&&(ev.ctrlKey||ev.metaKey)&&ev.key.toLowerCase()==="s"&&(page==="profiles"||page==="settings"||page==="relay")){ev.preventDefault();document.getElementById("save-config")?.click()}});
// Only the packaged test executable enables this read-only rendering harness.
// It uses a transient draft fixture; never saves it or launches a managed workload.
async function runLayoutSmoke(pass,locale,dark){
 if(!isMain||!S?.smoke)return;
 const saved={C,base,page,dict,locale:document.documentElement.lang,tabs:{...tabs},wizardStep,wizardId,wizardTarget,wizardNew,session,sessionBase,selectedSession,sessionList,sessionMeta,runnerReport,summary};
 let count=0,error="";
 const check=label=>{
  const content=document.querySelector(".content"),sidebar=document.querySelector(".sidebar"),shell=document.querySelector(".shell");
  if(!content||!sidebar||!shell||!document.querySelector(".page-wrap")?.firstElementChild)throw Error(label+": missing desktop view");
  for(const node of [content,sidebar,shell])if(node.scrollWidth>node.clientWidth+3)throw Error(label+": horizontal overflow "+node.className+" "+node.scrollWidth+"/"+node.clientWidth);
  const bounds=content.getBoundingClientRect();
  for(const node of content.querySelectorAll("button,input:not([type=checkbox]),textarea,select,.panel,.tabs,.metric")){
   if(!node.getClientRects().length)continue;const r=node.getBoundingClientRect();if(r.left<bounds.left-3||r.right>bounds.right+3)throw Error(label+": clipped "+node.tagName+" "+(node.id||node.className));
  }
  if(document.querySelector("#runtime-message"))throw Error(label+": obsolete global status banner");
  count++;
 };
 const nextFrame=()=>new Promise(resolve=>requestAnimationFrame(()=>resolve()));
 try{
  dict=await invoke("smoke_catalog",{locale});document.documentElement.lang=locale;
  C=clone(C);C.dark=dark;
  let local=C.profiles.find(p=>!p.tunnel&&p.endpoint);
  if(!local){local=await invoke("default_profile");local.name="BrowserOS Neo — local MCP";local.endpoint="http://127.0.0.1:39101/mcp";C.profiles.push(local)}
  let tunnel=C.profiles.find(p=>p.tunnel&&p.depends_on?.includes(local.id));
  if(!tunnel){tunnel=await invoke("new_tunnel",{config:C,local:local.id});C.profiles.push(tunnel)}
  openProfiles.add(local.id);openProfiles.add(tunnel.id);wizardId=local.id;wizardTarget=tunnel.id;
  for(const step of [0,1,2,3,4,5]){page="welcome";wizardStep=step;draw();await nextFrame();check("welcome "+step)}
  for(const key of ["overview","profiles","discovery","recommended","sessions","settings","relay","diagnostics","updates"]){
   await navigate(key);await nextFrame();check(key);
   if(key==="sessions"&&!session){session=await invoke("session_new");sessionBase=clone(session);selectedSession=session.id;draw();await nextFrame()}
   const sets={settings:["general","windows","network","checks","client","secrets","storage"],sessions:["checkpoint","runner","handoff"],relay:["queue","settings","targets"],diagnostics:["health","events","storage"]};
   for(const tab of sets[key]||[]){const node=document.getElementById("tab-"+key+"-"+tab);if(!node)throw Error("Missing "+key+"/"+tab);node.click();await nextFrame();if(tabs[key]!==tab)throw Error("Tab did not activate "+key+"/"+tab);check(key+"/"+tab)}
  }
  if(count!==31)throw Error("Unexpected view count "+count);
  // Persist only the actual explicit onboarding completion marker, not the transient test profiles.
  await invoke("onboarding_finish");
 }catch(e){error=String(e)}finally{
  C=saved.C;base=saved.base;page="overview";dict=saved.dict;document.documentElement.lang=saved.locale;tabs=saved.tabs;wizardStep=saved.wizardStep;wizardId=saved.wizardId;wizardTarget=saved.wizardTarget;wizardNew=saved.wizardNew;session=saved.session;sessionBase=saved.sessionBase;selectedSession=saved.selectedSession;sessionList=saved.sessionList;sessionMeta=saved.sessionMeta;runnerReport=saved.runnerReport;summary=saved.summary;draw();
  try{await invoke("smoke_layout_report",{pass,error,width:document.documentElement.clientWidth,count})}catch(e){toast(e,true)}
 }
}

async function runAuxLayoutSmoke(){
 if(isMain)return;
 const target=document.querySelector(view==="mini"?".mini":".tray");let error="";
 try{if(!target||target.scrollWidth>target.clientWidth+3||target.scrollHeight>target.clientHeight+3)throw Error("Auxiliary window overflow");
  const bounds=target.getBoundingClientRect();for(const n of target.querySelectorAll(".head button,.metric,.gate-line,button#tray-hide,button#tray-quit")){const r=n.getBoundingClientRect();if(r.left<bounds.left-2||r.right>bounds.right+2||r.bottom>bounds.bottom+2)throw Error("Auxiliary control clipped "+(n.id||n.className))}
  if(getComputedStyle(document.body).backgroundColor!=="rgba(0, 0, 0, 0)")throw Error("Auxiliary body is not transparent");
 }catch(e){error=String(e)}
 await invoke("smoke_aux_layout",{error});
}

// Native exit and update actions guard unsaved drafts; do not install a blocking browser unload dialog.
boot();
