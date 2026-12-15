//! Tauri desktop boundary. All service/process ownership stays in the Rust controller.
use anyhow::{anyhow,bail,Context,Result};
use mcp_tunnel_deck::{config::{Config,Profile},controller::{Action,Snapshot},supervisor_ipc::Client as SupervisorClient,discovery,mcp_health,web_confirmation::Consumer,checkpoint::Checkpoint,runner,handoff_backend,sessions,tunnel,recommended,replace_app,i18n::Catalog,vault::{DpapiVault,SecretProvider}};
use serde::{de::DeserializeOwned,Serialize};
use serde_json::{json,Value};
use std::{fs,path::{Path,PathBuf},sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8,Ordering}},time::{Duration,Instant,SystemTime}};
use tauri::{AppHandle,Manager,WebviewWindow,WebviewWindowBuilder,WebviewUrl,PhysicalPosition,RunEvent,WindowEvent};
use tauri::menu::{Menu,MenuItem,PredefinedMenuItem};
use tauri::tray::{TrayIconBuilder,TrayIconEvent,MouseButton,MouseButtonState};

const MAIN:&str="main";const MINI:&str="mini";const PANEL:&str="tray-panel";
struct SourceReview{revision:u64,draft_hash:String,review:String,settings:mcp_tunnel_deck::bridge::Settings,tools:std::collections::BTreeMap<String,String>}
struct RouterInventoryReview{revision:u64,at:std::time::Instant,tools:std::collections::BTreeSet<String>}
struct RouterReview{revision:u64,at:std::time::Instant,digest:String}
struct Desktop{
 controller:SupervisorClient,initial:Config,root:PathBuf,portable:PathBuf,_lock:fs::File,
 ready:AtomicU8,tray:AtomicBool,mini_passthrough:AtomicBool,quitting:AtomicBool,drafts:AtomicBool,onboarding_done:AtomicBool,
 transition:tokio::sync::Mutex<()>,tray_anchor:Mutex<Option<[i32;4]>>,preview:Mutex<Option<(String,String,handoff_backend::Settings,String)>>,
 save_inflight:Mutex<Option<(u64,String)>>,router_installing:AtomicBool,source_operation:AtomicBool,source_review:Mutex<Option<SourceReview>>,router_review:Mutex<Option<RouterReview>>,router_inventory:Mutex<std::collections::BTreeMap<String,RouterInventoryReview>>,
 autostart:bool,post_update:Option<String>,require_intent:bool,interrupted:bool,smoke:bool,relocated:bool,legacy_data:bool,
}
impl Desktop{
 fn snapshot(&self)->Result<Snapshot>{let mut state=read_runtime_snapshot(&self.controller.snapshot)?;if !self.controller.online()&&!self.quitting.load(Ordering::Acquire){state.message="Background Supervisor unavailable; reopen TunnelDeck to reconnect".into();for e in &mut state.entries{e.reachable=None;e.tunnel_ready=None;e.pid=None;e.mcp_status=None;e.state=mcp_tunnel_deck::supervisor::State::Failed;}state.relay.alive=false;}Ok(state)}
 fn config(&self,s:&Snapshot)->Config{s.saved_config.clone().unwrap_or_else(||self.initial.clone())}
 fn send(&self,a:Action)->Result<Value>{if self.quitting.load(Ordering::Acquire){bail!("TunnelDeck is shutting down");}self.controller.send(a)?;Ok(json!({"accepted":true}))}
 fn applying(&self,s:&Snapshot)->bool{self.save_inflight.lock().map(|pending|pending.as_ref().is_some_and(|(revision,id)|*revision==s.config_revision&&s.apply_id!=*id)).unwrap_or(true)}
 fn editable(&self,s:&Snapshot)->Result<()>{if !self.controller.online(){bail!("Background Supervisor unavailable");}if s.startup_pending||s.updates.busy||s.updates.exit_for_update||self.quitting.load(Ordering::Acquire){bail!("Configuration is locked during startup/update/shutdown");}Ok(())}
}
fn read_runtime_snapshot(snapshot:&Mutex<Snapshot>)->Result<Snapshot>{
 // The controller publishes an already constructed in-memory snapshot under this lock.
 // Wait for that short critical section instead of rejecting an otherwise valid IPC request.
 snapshot.lock().map(|s|s.clone()).map_err(|_|anyhow!("Runtime snapshot unavailable"))
}
type Shared=Arc<Desktop>;
fn field<T:DeserializeOwned>(v:&Value,key:&str)->Result<T>{serde_json::from_value(v.get(key).cloned().ok_or_else(||anyhow!("Missing field: {key}"))?).with_context(||format!("Invalid field: {key}"))}
fn val<T:Serialize>(v:T)->Result<Value>{Ok(serde_json::to_value(v)?)}
fn stamp(t:SystemTime)->u64{t.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs()}
fn entry_state(state:mcp_tunnel_deck::supervisor::State)->&'static str{use mcp_tunnel_deck::supervisor::State::*;match state{Observed=>"external",Stopped=>"stopped",WaitingForIp=>"waiting",WaitingForDependency=>"dependency",Running=>"running",Backoff=>"backoff",Failed=>"failed"}}
fn view(s:&Snapshot,c:&Config,full:bool)->Value{
 let rows:Vec<_>=s.entries.iter().map(|e|{
  let health=if e.provider.is_some(){e.tunnel_ready}else{e.reachable};
  let mut v=json!({"id":e.id,"name":e.name,"state":entry_state(e.state),"desired":e.desired,"mode":e.mode,"healthy":health,"provider":e.provider.map(|p|p.label()),"mcp":e.mcp_status.map(|p|p.key())});
  if full{let marks:Vec<_>=Consumer::ALL.iter().map(|v|{let mark=s.web_confirmations.as_ref().and_then(|store|store.get(&e.id,*v));json!({"consumer":v,"label":v.label(),"docs":v.docs(),"guidance":v.guidance(),"checked":mark.is_some(),"at":mark.map(|m|m.confirmed_at),"stale":mark.and_then(|m|m.stale).map(|r|r.key())})}).collect();v["confirmations"]=json!(marks);v["localMcp"]=json!(e.reachable);v["tunnelReady"]=json!(e.tunnel_ready);v["dependencies"]=json!(c.profiles.iter().find(|p|p.id==e.id).map(|p|p.depends_on.clone()).unwrap_or_default());}
  v["localMcp"]=json!(e.reachable);v["pid"]=json!(e.pid);if full{v["browserWatch"]=json!(c.profiles.iter().find(|p|p.id==e.id).is_some_and(|p|p.browser_watch));v["pid"]=json!(e.pid);v["endpoint"]=json!(e.endpoint);v["detail"]=json!(e.detail);v["failures"]=json!(e.failures);}
  v
 }).collect();
 let mut out=json!({"version":env!("CARGO_PKG_VERSION"),"revision":s.config_revision,"dark":c.dark,"locale":c.locale,"entries":rows,
 "gate":match s.gate{mcp_tunnel_deck::gate::Gate::Disabled=>"disabled",mcp_tunnel_deck::gate::Gate::Allowed(_)=>"ip_allowed",mcp_tunnel_deck::gate::Gate::Mismatch(_)=>"ip_mismatch",mcp_tunnel_deck::gate::Gate::Unavailable=>"ip_unavailable"},
 "widgetControlsOnHover":c.widget_controls_on_hover,"widgetShowTitle":c.widget_show_title,"widgetShowIndicator":c.widget_show_indicator,"startupPending":s.startup_pending,"busy":s.updates.busy,"exitForUpdate":s.updates.exit_for_update});
 if !full{return out;}
 let records:Vec<_>=s.mcp_records.iter().map(|(k,r)|json!({"endpoint":k.endpoint,"origin":k.origin,"secret":k.secret_ref,"status":r.status.key(),"at":stamp(r.checked_at()),"revision":r.checked_at().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos().to_string(),"success":r.last_success.map(stamp),"fresh":r.fresh(c.mcp_checks.stale_after())})).collect();
 let pending:Vec<_>=s.mcp_pending.iter().map(|k|json!({"endpoint":k.endpoint,"origin":k.origin,"secret":k.secret_ref})).collect();
 let remote:Vec<_>=s.remote_records.iter().map(|((url,secret),(status,at))|json!({"url":url,"secret":secret,"status":status.key(),"at":stamp(*at)})).collect();
 let info=|i:&discovery::ServerInfo|json!({"name":i.name,"version":i.version,"protocol":i.protocol_version,"capabilities":i.capabilities,"tools":i.tools,"resources":i.resources,"prompts":i.prompts,"transport":format!("{:?}",i.transport),"complete":i.metadata_complete});
 let release=|r:&mcp_tunnel_deck::updates::Release|json!({"tag":r.tag_name,"body":r.body});
 out["config"]=json!(c);out["message"]=json!(s.message);out["applyId"]=json!(s.apply_id);out["applyError"]=json!(s.apply_error);out["records"]=json!(records);out["pending"]=json!(pending);out["remote"]=json!(remote);out["remotePending"]=json!(s.remote_pending);out["webError"]=json!(s.web_confirmation_error);out["refreshNotices"]=json!(s.refresh_notices);out["refreshError"]=json!(s.refresh_error);
 out["relay"]=json!({"enabled":s.relay.enabled,"desired":s.relay.desired,"alive":s.relay.alive,"paused":s.relay.paused,"jobs":s.relay.jobs,"error":s.relay.error});
 out["updates"]=json!({"client":s.updates.latest_client.as_ref().map(release),"app":s.updates.latest_app.as_ref().map(release),"version":s.updates.version,"message":s.updates.message,"clientMessage":s.updates.client_message,"busy":s.updates.busy,"staged":s.updates.staged,"stagedVersion":s.updates.staged_version});
 out["discovery"]=json!({"scanning":s.scanning,"done":s.scan_done,"total":s.scan_total,"cancelled":s.scan_cancelled,"found":s.found.iter().map(|f|json!({"origin":f.origin,"interface":f.interface,"endpoint":f.endpoint,"pid":f.pid,"process":f.process,"status":f.status.key(),"info":f.info.as_ref().map(info)})).collect::<Vec<_>>(),"inspector":s.inspector.as_ref().map(info),"endpoint":s.inspector_endpoint,"status":s.inspector_status.map(|p|p.key())});
 out["docker"]=json!({"status":s.docker_status,"busy":s.docker_probe_busy,"error":s.docker_probe_error,"profiles":s.docker_inventory.as_ref().map(|d|d.profiles.iter().map(|p|json!({"id":p.id,"servers":p.servers.iter().map(|v|json!({"name":v.name,"kind":v.kind})).collect::<Vec<_>>()})).collect::<Vec<_>>()),"probe":s.docker_probe.as_ref().map(|p|json!({"profile":p.profile,"server":p.server,"tools":p.tools}))});
 out["runner"]=json!({"active":s.runner_active,"paused":s.runner_pause_requested,"message":s.runner_message,"handoffBusy":s.handoff_busy,"handoffResult":s.handoff_result,"handoffError":s.handoff_error,"handoffOwner":s.handoff_owner});
 out["events"]=json!(s.events);out["doctorBusy"]=json!(s.doctor_busy);out["doctor"]=json!({"profile":s.doctor_profile,"result":s.doctor_result,"ok":s.doctor_ok,"revision":s.doctor_revision});out
}
fn open_https(input:&str)->Result<Value>{
 let url=reqwest::Url::parse(input)?;
 if url.scheme()!="https"||!url.username().is_empty()||url.password().is_some()||url.host_str().is_none(){bail!("Only explicit HTTPS documentation links are supported");}
 #[cfg(windows)]{
  use windows_sys::Win32::UI::{Shell::ShellExecuteW,WindowsAndMessaging::SW_SHOWNORMAL};
  let verb:Vec<u16>="open".encode_utf16().chain(Some(0)).collect();let address:Vec<u16>=url.as_str().encode_utf16().chain(Some(0)).collect();
  let r=unsafe{ShellExecuteW(std::ptr::null_mut(),verb.as_ptr(),address.as_ptr(),std::ptr::null(),std::ptr::null(),SW_SHOWNORMAL)};
  if r as isize<=32{bail!("Could not open browser");}
 }
 #[cfg(not(windows))]bail!("This release supports Windows only");
 #[allow(unreachable_code)]Ok(Value::Null)
}
fn setup_outcome(root:&Path)->Option<&'static str>{let path=root.join("onboarding-v1");if !mcp_tunnel_deck::sessions::plain_file_for_ui(&path)||!fs::metadata(&path).is_ok_and(|m|m.len()==4){return None;}match fs::read(&path).ok()?.as_slice(){b"done"=>Some("done"),b"skip"=>Some("skip"),_=>None}}
fn setup_completed(root:&Path)->bool{setup_outcome(root).is_some()}
fn open_storage(path:&Path)->Result<Value>{
 #[cfg(windows)]{
  use std::os::windows::ffi::OsStrExt;
  use windows_sys::Win32::UI::{Shell::ShellExecuteW,WindowsAndMessaging::SW_SHOWNORMAL};
  let verb:Vec<u16>="open".encode_utf16().chain(Some(0)).collect();
  let dir:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
  anyhow::ensure!(mcp_tunnel_deck::sessions::plain_directory_for_ui(path),"Storage directory is not available");
  let r=unsafe{ShellExecuteW(std::ptr::null_mut(),verb.as_ptr(),dir.as_ptr(),std::ptr::null(),std::ptr::null(),SW_SHOWNORMAL)};
  anyhow::ensure!(r as isize>32,"Could not open storage folder");
 }
 #[cfg(not(windows))]bail!("Windows Explorer is unavailable");
 #[allow(unreachable_code)]Ok(Value::Null)
}
fn data(d:&Desktop,label:&str,op:&str,p:Value)->Result<Value>{
 let main=label==MAIN;
 if !main&&!matches!(op,"snapshot"|"catalog"|"start_all"|"stop_all"){bail!("This operation is available only in the main window");}
 let s=d.snapshot()?;let c=d.config(&s);let id=||field::<String>(&p,"id");
 let session=||field::<String>(&p,"session");
 let store=sessions::SessionStore::new(&d.root);
 match op{
 "snapshot"=>{let mut v=view(&s,&c,main);if main{v["storage"]=json!({"relocated":d.relocated,"legacyData":d.legacy_data,"dataPath":d.root.display().to_string()});v["setupSuggested"]=json!(!d.onboarding_done.load(Ordering::Acquire)&&!d.autostart&&d.post_update.is_none());v["setupOutcome"]=json!(setup_outcome(&d.root));}v["smoke"]=json!(d.smoke);v["supervisorOnline"]=json!(d.controller.online());Ok(v)},
 "catalog"=>{let locale=if c.locale=="system"{mcp_tunnel_deck::platform::system_locale()}else{c.locale};let catalog=Catalog::load_portable(&locale,&d.portable,&d.root).or_else(|_|Catalog::builtin("en"))?;Ok(json!({"strings":catalog.dictionary(),"locales":mcp_tunnel_deck::i18n::available_portable(&d.portable,&d.root),"system":mcp_tunnel_deck::platform::system_locale()}))},
 "start_all"=>d.send(Action::StartAll),"stop_all"=>d.send(Action::StopAll),"restart_all"=>d.send(Action::RestartAll),
 "start"=>d.send(Action::Start(id()?)),"stop"=>d.send(Action::Stop(id()?)),"stop_pair"=>{if !field::<bool>(&p,"confirmed")?{bail!("Confirm pair stop");}d.send(Action::StopPair(id()?))},"restart"=>{let id=id()?;if c.profiles.iter().any(|v|v.id==id&&v.browser_watch)&&p.get("confirmed").and_then(Value::as_bool)!=Some(true){bail!("Confirm BrowserOS restart (may close browser windows)");}d.send(Action::Restart(id))},
 "preview_config"=>{d.editable(&s)?;let expected=field::<u64>(&p,"revision")?;anyhow::ensure!(expected==s.config_revision,"Configuration changed; reload before saving");let next:Config=field(&p,"config")?;next.validate()?;val(mcp_tunnel_deck::controller::preview_apply(&c,&next,&s))},
 "reset_defaults"=>{let mut next=Config::default();next.profiles.clear();val(next)},
 "save_config"=>{d.editable(&s)?;anyhow::ensure!(!d.router_installing.load(Ordering::Acquire)&&!d.source_operation.load(Ordering::Acquire),"Finish the active hybrid operation before saving");let expected=field::<u64>(&p,"revision")?;if expected!=s.config_revision{bail!("Configuration changed; reload before saving");}let next:Config=field(&p,"config")?;next.validate()?;let mut pending=d.save_inflight.lock().map_err(|_|anyhow!("Save lock unavailable"))?;if pending.as_ref().is_some_and(|(r,id)|*r==expected&&s.apply_id!=*id){bail!("A configuration save is pending");}let canonical=serde_json::to_value(&next)?;let approved:mcp_tunnel_deck::controller::ApplyImpact=field(&p,"impact")?;let request_id:String=field(&p,"requestId")?;anyhow::ensure!(uuid::Uuid::parse_str(&request_id).is_ok(),"Invalid configuration request ID");anyhow::ensure!(approved==mcp_tunnel_deck::controller::preview_apply(&c,&next,&s),"Configuration impact changed; review and save again");d.send(Action::ApplyReviewed(next,expected,approved,request_id.clone()))?;*pending=Some((expected,request_id.clone()));Ok(json!({"accepted":true,"config":canonical,"requestId":request_id}))},
 "default_profile"=>val(Profile{id:format!("profile-{}",uuid::Uuid::new_v4().simple()),name:"MCP".into(),..Default::default()}),
 "new_tunnel"=>{let cfg:Config=field(&p,"config")?;let local:Option<String>=field(&p,"local")?;let mut profile=tunnel::new_binding(&cfg,local.as_deref())?;let binding=profile.tunnel.as_mut().context("Missing new binding")?;let mut used=std::collections::BTreeSet::new();for v in &cfg.profiles{if let Some(t)=&v.tunnel{used.insert(t.health_port);if let Some(port)=t.lan_forward_port{used.insert(port);}}if v.origin==discovery::Origin::Local{if let Ok(u)=v.endpoint_url(){if let Some(port)=u.port_or_known_default(){used.insert(port);}}}}used.insert(cfg.relay.port);binding.health_port=(binding.health_port..=65535).filter(|p|!used.contains(p)).find(|p|std::net::TcpListener::bind(("127.0.0.1",*p)).is_ok()).context("No free local health port")?;val(profile)},
 "import_openai"=>{let cfg:Config=field(&p,"config")?;let mut next=cfg;let mut count=0;for entry in tunnel::default_inventory()?{if tunnel::add_observed(&mut next,&entry)?{count+=1;}}Ok(json!({"config":next,"count":count}))},
 "draft_keys"=>{let profiles:Vec<Profile>=field(&p,"profiles")?;if profiles.len()>100{bail!("Too many profiles");}d.send(Action::DraftKeys(profiles.iter().filter_map(|p|mcp_health::Key::of(p).map(|k|(p.id.clone(),k))).collect()))},
 "test_mcp"=>{let profile:Profile=field(&p,"profile")?;let manual:bool=field(&p,"manual")?;profile.endpoint_url()?;d.send(Action::TestMcp(profile,manual))},
 "network_interfaces"=>val(discovery::lan_interfaces()?),
 "scan_lan"=>{anyhow::ensure!(field::<bool>(&p,"confirmed")?,"Confirm authorized private LAN scan");let interface=discovery::selected_interface(&field::<String>(&p,"interface")?)?;let endpoints=discovery::lan_targets(&interface,&field::<Vec<String>>(&p,"endpoints")?)?;d.send(Action::ScanLan(interface,endpoints))},
 "inspect_lan"=>{anyhow::ensure!(field::<bool>(&p,"confirmed")?,"Confirm authorized private LAN inspection");let interface=discovery::selected_interface(&field::<String>(&p,"interface")?)?;let endpoint=field::<String>(&p,"endpoint")?;discovery::lan_targets(&interface,&[endpoint.clone()])?;d.send(Action::InspectLan(interface,endpoint))},
 "inspect_saved"=>d.send(Action::InspectProfile(id()?)),"scan"=>{let scope=p.get("scope").map(|v|serde_json::from_value(v.clone())).transpose()?.unwrap_or_default();d.send(Action::ScanScope(scope))},"scan_cancel"=>d.send(Action::CancelScan),"inspect"=>{let endpoint=field::<String>(&p,"endpoint")?;discovery::validate_endpoint(&endpoint)?;d.send(Action::Inspect(endpoint))},
 "test_remote"=>{let profile:Profile=field(&p,"profile")?;let t=profile.tunnel.context("Missing tunnel")?;if t.provider.is_default(){bail!("OpenAI private routes do not support public HTTPS testing");}if !t.remote_probe_secret.is_empty()&&t.remote_probe_secret.eq_ignore_ascii_case(&profile.probe_auth_secret){bail!("Use separate origin and remote credentials");}discovery::validate_remote(&t.remote_url)?;d.send(Action::TestRemote(t.remote_url,t.remote_probe_secret))},
 "acknowledge_tools"=>{d.editable(&s)?;d.send(Action::AcknowledgeTools(id()?,field(&p,"fingerprint")?))},
 "confirm_web"=>{d.editable(&s)?;let revision=field::<u64>(&p,"revision")?;anyhow::ensure!(revision==s.config_revision&&!d.applying(&s),"Configuration changed; review web confirmation again");d.send(Action::ConfirmWeb(id()?,field(&p,"consumer")?,field(&p,"confirmed")?,revision))},
 "generate_route"=>{d.editable(&s)?;let id=format!("lan-route-{}",uuid::Uuid::new_v4().simple());let token=zeroize::Zeroizing::new(mcp_tunnel_deck::lan_forwarder::new_capability());DpapiVault::new(d.root.join("secrets")).put(&id,token.as_bytes())?;Ok(json!(id))},
 "route_url"=>{let reference:String=field(&p,"reference")?;let port:u16=field(&p,"port")?;let token=DpapiVault::new(d.root.join("secrets")).get(&reference)?;val(mcp_tunnel_deck::lan_forwarder::route_url(port,std::str::from_utf8(&token)?)?)},
 "gemini_config"=>val(mcp_tunnel_deck::tunnel_provider::gemini_config(&field(&p,"profile")?)?),
 "save_secret"=>{d.editable(&s)?;anyhow::ensure!(!d.source_operation.load(Ordering::Acquire)&&!d.router_installing.load(Ordering::Acquire),"Source review or installation in progress");*d.source_review.lock().map_err(|_|anyhow!("Source review unavailable"))?=None;*d.router_review.lock().map_err(|_|anyhow!("Router review unavailable"))?=None;d.router_inventory.lock().map_err(|_|anyhow!("Router inventory unavailable"))?.clear();let reference:String=field(&p,"reference")?;let token=zeroize::Zeroizing::new(field::<String>(&p,"value")?);DpapiVault::new(d.root.join("secrets")).put(&reference,token.as_bytes())?;d.send(Action::SecretChanged(reference))},
 "save_tunnel_credentials"=>{d.editable(&s)?;if !field::<bool>(&p,"confirmed")?{bail!("Confirm tunnel credentials");}let id=zeroize::Zeroizing::new(field::<String>(&p,"id")?);let key=zeroize::Zeroizing::new(field::<String>(&p,"key")?);let (id_ref,key_ref)=DpapiVault::new(d.root.join("secrets")).put_tunnel_pair(id.as_bytes(),key.as_bytes())?;Ok(json!({"idRef":id_ref,"keyRef":key_ref}))},
 "relay_start"=>d.send(Action::RelayStart),"relay_stop"=>d.send(Action::RelayStop),"relay_pause"=>d.send(Action::RelayPause(field(&p,"paused")?)),"relay_cancel"=>d.send(Action::RelayCancel(id()?)),"relay_resolve"=>d.send(Action::RelayResolve(id()?)),
 "recommendations"=>val(recommended::load_extensions(&d.root.join("catalog"))?),
 "runtime_candidates"=>val(mcp_tunnel_deck::adapter::runtime_candidates_with_managed(&d.root)?),
 "stdio_profile"=>{d.editable(&s)?;if !field::<bool>(&p,"confirmed")?{bail!("Confirm bridge tool access");}let mut profile:Profile=field(&p,"profile")?;profile.validate()?;anyhow::ensure!(profile.origin==discovery::Origin::Local&&profile.tunnel.is_none(),"Choose a local MCP profile");let kind:String=field(&p,"kind")?;let path:PathBuf=field(&p,"path")?;let port:u16=field(&p,"port")?;let tools:std::collections::BTreeSet<String>=field(&p,"tools")?;let adb_path:Option<PathBuf>=p.get("adbPath").and_then(Value::as_str).filter(|v|!v.is_empty()).map(PathBuf::from);let mut settings=mcp_tunnel_deck::adapter::stdio_settings_with_adb(&kind,&path,&d.root,port,tools,c.ip.clone(),adb_path.as_deref())?;
 let reference=format!("{}-local-auth",profile.id);let vault=DpapiVault::new(d.root.join("secrets"));if vault.get(&reference).is_err(){vault.put(&reference,format!("{}{}",uuid::Uuid::new_v4().simple(),uuid::Uuid::new_v4().simple()).as_bytes())?;}settings.token_secret_ref=reference.clone();settings.validate()?;
 let directory=d.root.join("bridge-config");mcp_tunnel_deck::platform::secure_private_directory(&directory)?;let file=directory.join(format!("{}-{}.json",kind,uuid::Uuid::new_v4().simple()));mcp_tunnel_deck::config::atomic_write(&file,&serde_json::to_vec_pretty(&settings)?)?;
 profile.mode=mcp_tunnel_deck::config::LaunchMode::Direct;profile.browser_watch=false;profile.executable=std::env::current_exe()?.to_string_lossy().into_owned();profile.args=vec!["--bridge".into(),file.to_string_lossy().into_owned()];profile.endpoint=format!("http://127.0.0.1:{port}/mcp");profile.probe_auth_secret=reference;profile.shell_command.clear();profile.cwd=None;profile.env.clear();profile.env.insert("TUNNELDECK_ADAPTER_RUNTIME".into(),settings.executable.to_string_lossy().into_owned());if let Some(adb)=settings.env.get("ADB_PATH"){profile.env.insert("ADB_PATH".into(),adb.clone());}profile.secret_env.clear();profile.restart=field(&p,"restart")?;profile.auto_start=field(&p,"autoStart")?;profile.hide_console=true;profile.startup_grace_seconds=180;profile.validate()?;val(profile)},

 "import_candidates"=>val(tunnel::default_inventory()?.iter().filter_map(|v|v.observed().ok()).map(|p|json!({"name":p.name,"endpoint":p.endpoint,"path":p.tunnel.as_ref().and_then(|b|b.profile_file.as_ref())})).collect::<Vec<_>>()),
 "adapter_catalog"=>val(mcp_tunnel_deck::adapter::portable_adapters(&d.portable,&d.root)?.iter().map(|a|json!({"id":a.id,"name":a.name,"endpoint":a.endpoint,"prerequisites":a.prerequisites,"hint":a.setup_hint})).collect::<Vec<_>>()),
 "browser_profile"=>{d.editable(&s)?;if !field::<bool>(&p,"confirmed")?{bail!("Confirm executable monitoring");}let mut profile:Profile=field(&p,"profile")?;profile.endpoint=field(&p,"endpoint")?;val(mcp_tunnel_deck::adapter::browser_profile(profile,&field::<PathBuf>(&p,"path")?,field(&p,"restart")?,field(&p,"autoStart")?)?)},
 "adapters"=>{let mut rows=Vec::new();for a in mcp_tunnel_deck::adapter::portable_adapters(&d.portable,&d.root)?{rows.push(a.profile()?);}val(rows)},
 "resolve_asset"=>{let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build()?;val(runtime.block_on(recommended::resolve_windows_asset(&id()?))?)},
 "docker_inventory"=>d.send(Action::DockerInventory),"docker_probe"=>{if !field::<bool>(&p,"confirmed")?{bail!("Confirm the Docker probe");}d.send(Action::DockerProbe(id()?))},
 "sessions"=>val(store.list()?),
 "session_new"=>Ok(json!({"id":uuid::Uuid::new_v4().simple().to_string(),"checkpoint":Checkpoint::default(),"runner":runner::Settings::default(),"backend":handoff_backend::Settings::default()})),
 "session_load"=>{let id=session()?;let cp=if id==sessions::LEGACY&&!store.list()?.iter().any(|(i,_)|i==&id){Checkpoint::default()}else{store.load(&id)?};Ok(json!({"id":id,"checkpoint":cp,"runner":runner::Settings::load(&d.root,&id)?,"backend":handoff_backend::Settings::load(&d.root,&id)?}))},
 "session_save"=>{d.editable(&s)?;let id=session()?;if s.runner_active.as_deref()==Some(id.as_str())||s.handoff_busy{bail!("Session is active");}store.save(&id,&field(&p,"checkpoint")?)?;Ok(Value::Null)},
 "session_export"=>val(store.handoff(&session()?,&field(&p,"checkpoint")?)?),
 "runner_report"=>{let id=session()?;let report=store.report(&id)?;report.validate(&id,mcp_tunnel_deck::relay::now())?;val(report)},
 "runner_state"=>{let id=session()?;Ok(json!({"state":runner::state(&d.root,&id)?,"history":runner::history(&d.root,&id)?}))},
 "runner_save"|"runner_dry"|"runner_start"=>{d.editable(&s)?;let id=session()?;if s.runner_active.is_some()||s.handoff_busy{bail!("A runner or summary is active");}let settings:runner::Settings=field(&p,"settings")?;settings.validate()?;if op=="runner_dry"{runner::dry_run(&d.root,&id,&settings)?;return Ok(Value::Null);}if op=="runner_start"{if !field::<bool>(&p,"confirmed")?{bail!("Confirm local process execution");}store.save(&id,&field(&p,"checkpoint")?)?;}else{store.load(&id)?;}settings.save(&d.root,&id)?;if op=="runner_start"{d.send(Action::StartRunner(id,settings))}else{Ok(Value::Null)}},
 "runner_ack"=>{d.editable(&s)?;if s.runner_active.is_some(){bail!("Runner is active");}runner::acknowledge(&d.root,&session()?)?;Ok(Value::Null)},
 "runner_pause"=>d.send(Action::PauseRunner(field(&p,"paused")?)),"runner_stop"=>d.send(Action::StopRunner),
 "codex_thread"=>val(mcp_tunnel_deck::codex_adapter::load_thread(&d.root,&session()?)?),
 "codex_config"=>{let path=PathBuf::from(field::<String>(&p,"executable")?);let mode:String=field(&p,"mode")?;if !path.is_absolute()||!path.is_file()||(mode!="new"&&uuid::Uuid::parse_str(&mode).is_err()){bail!("Select a valid Codex executable and session UUID or new");}let mut settings:runner::Settings=field(&p,"settings")?;settings.executable=std::env::current_exe()?;settings.args=vec!["--codex-runner".into(),path.to_string_lossy().into_owned(),mode];settings.retry_limit=0;settings.heartbeat_seconds=30;val(settings)},
 "backend_save"=>{d.editable(&s)?;let id=session()?;store.load(&id)?;let settings:handoff_backend::Settings=field(&p,"settings")?;settings.save(&d.root,&id)?;Ok(Value::Null)},
 "summary_preview"=>{let id=session()?;let settings:handoff_backend::Settings=field(&p,"settings")?;let cp:Checkpoint=field(&p,"checkpoint")?;settings.validate()?;let input=cp.handoff()?;let budget=settings.preview_budget(&input)?;let token=uuid::Uuid::new_v4().to_string();*d.preview.lock().map_err(|_|anyhow!("Preview lock unavailable"))?=Some((token.clone(),id,settings,input.clone()));Ok(json!({"input":input,"budget":budget,"token":token}))},
 "summary_cancel"=>{*d.preview.lock().map_err(|_|anyhow!("Preview lock unavailable"))?=None;Ok(Value::Null)},
 "summary_send"=>{d.editable(&s)?;if !field::<bool>(&p,"confirmed")?||s.handoff_busy{bail!("Review the exact summary input first");}let token=field::<String>(&p,"token")?;let mut preview=d.preview.lock().map_err(|_|anyhow!("Preview lock unavailable"))?;anyhow::ensure!(preview.as_ref().is_some_and(|(reviewed,_,_,_)|reviewed==&token),"Reviewed summary changed; preview again");let(_,id,settings,input)=preview.take().context("No reviewed summary")?;d.send(Action::Summarize(id,settings,input))},
 "client_version"=>d.send(Action::CheckClientVersion),"client_check"=>d.send(Action::CheckClient),"client_install"=>{d.editable(&s)?;if !field::<bool>(&p,"confirmed")?{bail!("Confirm official client installation");}d.send(Action::InstallClient)},
 "app_check"=>d.send(Action::CheckApp),"app_stage"=>{if d.relocated{bail!("Manual update required for relocated storage");}d.send(Action::StageApp)},"app_apply"=>{if d.relocated{bail!("Manual update required for relocated storage");}if d.drafts.load(Ordering::Acquire){bail!("Save or discard drafts before updating");}if !field::<bool>(&p,"confirmed")?{bail!("Confirm update");}d.send(Action::ApplyStaged)},
 "update_discard"=>{if d.relocated{bail!("Manual update recovery required for relocated storage");}d.send(Action::DiscardUpdateIntent)},"export_diagnostics"=>d.send(Action::ExportDiagnostics),"doctor"=>d.send(Action::Doctor(id()?)),
 "open_https"=>open_https(&field::<String>(&p,"url")?),
 "open_storage"=>open_storage(&d.root),
 "setup_progress"=>{let path=d.root.join("setup-progress.json");if !sessions::plain_file_for_ui(&path)||fs::metadata(&path)?.len()>65536{Ok(Value::Null)}else{Ok(serde_json::from_slice(&fs::read(path)?)?)}},
 "save_setup_progress"=>{let progress:Value=field(&p,"progress")?;let step=field::<u8>(&progress,"step")?;let stage=field::<String>(&progress,"stage")?;let ids:Vec<String>=field(&progress,"ids")?;let skipped:Vec<String>=field(&progress,"skipped")?;let done:Vec<String>=field(&progress,"done")?;let local=field::<String>(&progress,"id")?;let choice=field::<String>(&progress,"choice")?;let target=field::<String>(&progress,"target")?;let single=field::<bool>(&progress,"single")?;let another=field::<bool>(&progress,"another")?;let created:Vec<String>=progress.get("created").map(|v|serde_json::from_value(v.clone())).transpose()?.unwrap_or_default();
  let draft=match progress.get("draft").filter(|v|!v.is_null()){None=>Value::Null,Some(v)=>{let path:String=field(v,"path")?;let adb:String=field(v,"adb")?;let script:String=v.get("script").and_then(Value::as_str).unwrap_or("").to_owned();let endpoint:String=field(v,"endpoint")?;let port:i64=field(v,"port")?;anyhow::ensure!([&path,&adb,&script,&endpoint].iter().all(|s|s.len()<=4096&&!s.contains('\0')),"Invalid onboarding draft");let endpoint=if discovery::validate_endpoint(&endpoint).is_ok(){endpoint}else{String::new()};json!({"path":path,"adb":adb,"script":script,"endpoint":endpoint,"port":port,"restart":field::<bool>(v,"restart")?,"autoStart":field::<bool>(v,"autoStart")?,"stop":field::<bool>(v,"stop")?})}};
 anyhow::ensure!(step<=5&&matches!(stage.as_str(),"mcp"|"tunnels")&&ids.len()<=100&&skipped.len()<=100&&done.len()<=100&&created.len()<=100&&ids.iter().chain(skipped.iter()).chain(done.iter()).chain(created.iter()).chain([&local,&choice,&target]).all(|s|s.len()<=80&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')),"Invalid onboarding progress");
 let safe=json!({"step":step,"stage":stage,"ids":ids,"skipped":skipped,"done":done,"created":created,"draft":draft,"id":local,"choice":choice,"target":target,"single":single,"another":another});
 let bytes=serde_json::to_vec(&safe)?;anyhow::ensure!(bytes.len()<=65536,"Setup progress exceeds size limit");mcp_tunnel_deck::config::atomic_write(&d.root.join("setup-progress.json"),&bytes)?;Ok(Value::Null)},
 "onboarding_reset"=>{d.editable(&s)?;anyhow::ensure!(c.profiles.is_empty()&&!c.relay_enabled&&!d.applying(&s),"Save the empty reset configuration first");let queue=d.root.join("relay.sqlite3");if queue.exists(){mcp_tunnel_deck::relay::Queue::open(&queue)?.set_paused(true)?;}for name in ["setup-progress.json","onboarding-v1"]{let path=d.root.join(name);if path.exists(){anyhow::ensure!(sessions::plain_file_for_ui(&path),"Unsafe onboarding file");fs::remove_file(path)?;}}d.onboarding_done.store(false,Ordering::Release);Ok(Value::Null)},
 "onboarding_finish"|"clear_setup_progress"=>{let path=d.root.join("setup-progress.json");if path.exists(){anyhow::ensure!(sessions::plain_file_for_ui(&path),"Unsafe setup progress file");}if op=="onboarding_finish"{let outcome:String=field(&p,"outcome")?;anyhow::ensure!(matches!(outcome.as_str(),"done"|"skip"),"Explicit onboarding outcome required");if outcome=="done"{anyhow::ensure!(path.is_file()&&fs::metadata(&path)?.len()<=65536,"Missing setup progress");let progress:Value=serde_json::from_slice(&fs::read(&path)?)?;let ids:Vec<String>=field(&progress,"ids")?;anyhow::ensure!(field::<u8>(&progress,"step")?==5&&!ids.is_empty()&&ids.iter().all(|id|c.profiles.iter().any(|v|&v.id==id&&v.tunnel.is_none())&&s.entries.iter().any(|e|&e.id==id&&e.reachable==Some(true))),"Setup requires verified local MCPs");}mcp_tunnel_deck::config::atomic_write(&d.root.join("onboarding-v1"),outcome.as_bytes())?;d.onboarding_done.store(true,Ordering::Release);}if path.exists(){fs::remove_file(path)?;}Ok(Value::Null)},
 "setup_client_ready"=>{c.tunnel_client.binary(&d.portable)?;Ok(Value::Null)},
 "client_location"=>val(c.tunnel_client.binary(&d.portable).ok()),
 "smoke_catalog" if d.smoke=>{let locale=field::<String>(&p,"locale")?;anyhow::ensure!(matches!(locale.as_str(),"en"|"ru"),"Invalid smoke locale");val(Catalog::builtin(&locale)?.dictionary())},
 "smoke_layout_report" if d.smoke=>{let pass=field::<String>(&p,"pass")?;anyhow::ensure!(matches!(pass.as_str(),"compact"|"standard"),"Invalid smoke pass");let error=field::<String>(&p,"error")?;let width=field::<u32>(&p,"width")?;let count=field::<u32>(&p,"count")?;if !error.is_empty(){mcp_tunnel_deck::config::atomic_write(&d.root.join("layout-smoke-error.txt"),error.chars().take(2000).collect::<String>().as_bytes())?;bail!("Frontend layout smoke failed");}anyhow::ensure!(count==41&&if pass=="compact"{width>=630&&width<=760}else{width>=900},"Incomplete or incorrectly sized layout smoke");mcp_tunnel_deck::config::atomic_write(&d.root.join(format!("layout-smoke-{pass}.txt")),format!("{count} rendered views, viewport {width}px").as_bytes())?;Ok(Value::Null)},
 _=>bail!("Unknown operation")
 }
}
#[tauri::command]
async fn request(window:WebviewWindow,state:tauri::State<'_,Shared>,op:String,payload:Value)->Result<Value,String>{
 let label=window.label().to_owned();if !matches!(label.as_str(),MAIN|MINI|PANEL){return Err("Unknown desktop surface".into());}
 let d=state.inner().clone();
 #[cfg(windows)]
 if op=="pick_directory"&&label==MAIN{let owner=window.hwnd().map_err(|e|e.to_string())?.0 as usize;return tauri::async_runtime::spawn_blocking(move||mcp_tunnel_deck::platform::pick_directory(owner).and_then(val).map_err(|e|e.to_string())).await.map_err(|e|e.to_string())?;}
 #[cfg(windows)]
 if op=="pick_executable"&&label==MAIN{let owner=window.hwnd().map_err(|e|e.to_string())?.0 as usize;return tauri::async_runtime::spawn_blocking(move||mcp_tunnel_deck::platform::pick_executable(owner).and_then(val).map_err(|e|e.to_string())).await.map_err(|e|e.to_string())?;}
 if op=="pick_script"&&label==MAIN{let owner=window.hwnd().map_err(|e|e.to_string())?.0 as usize;return tauri::async_runtime::spawn_blocking(move||mcp_tunnel_deck::platform::pick_script(owner).and_then(val).map_err(|e|e.to_string())).await.map_err(|e|e.to_string())?;}
 if op=="pick_archive"&&label==MAIN{let owner=window.hwnd().map_err(|e|e.to_string())?.0 as usize;return tauri::async_runtime::spawn_blocking(move||mcp_tunnel_deck::platform::pick_archive(owner).and_then(val).map_err(|e|e.to_string())).await.map_err(|e|e.to_string())?;}
 if matches!(op.as_str(),"source_preview"|"source_stage"|"docker_change"|"docker_catalog"|"docker_status"|"docker_profiles_now"|"source_recipe"|"source_package"|"source_load")&&label==MAIN{
  let result:Result<Value>=async{
   use mcp_tunnel_deck::source_setup::{self,Draft};
   use std::collections::BTreeSet;
   let s=d.snapshot()?;d.editable(&s)?;anyhow::ensure!(!d.applying(&s),"Configuration save pending");
   anyhow::ensure!(!d.source_operation.swap(true,Ordering::AcqRel),"A source or Docker operation is already running");
   struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release);}}
   let _reset=Reset(&d.source_operation);anyhow::ensure!(!d.router_installing.load(Ordering::Acquire),"Installation operation in progress");
   if op=="docker_status"{return val(source_setup::docker_status().await);}
   if op=="docker_catalog"{return val(source_setup::docker_catalog().await?);}
   if op=="docker_profiles_now"{return val(mcp_tunnel_deck::recommended::docker_inventory().await?.profiles);}
   let revision=field::<u64>(&payload,"revision")?;anyhow::ensure!(revision==s.config_revision,"Configuration changed; review again");
   anyhow::ensure!(field::<bool>(&payload,"confirmed")?,"Confirm exact source or Docker operation");
   let cfg=d.config(&s);let vault=DpapiVault::new(d.root.join("secrets"));
   if op=="source_load"{let id:String=field(&payload,"id")?;let profile=cfg.profiles.iter().find(|p|p.id==id).context("Source profile no longer exists")?;return val(Draft::from_profile(profile,&d.root)?);}
   if op=="source_package"{
    let runtime:source_setup::PackageRuntime=field(&payload,"runtime_kind")?;
    let directory:PathBuf=field(&payload,"directory")?;
    let selected=payload.get("runtime").and_then(Value::as_str).filter(|v|!v.is_empty()).map(PathBuf::from);
    let spec:String=field(&payload,"package")?;let draft=runtime.prepare(selected.as_deref(),&directory,field(&payload,"id")?,field(&payload,"port")?,&spec).await?;
    let now=d.snapshot()?;anyhow::ensure!(now.config_revision==revision&&!d.applying(&now),"Configuration changed during package preparation");
    draft.validate_links(&cfg)?;return val(draft);
   }
   if op=="source_recipe"{
    let recipe:source_setup::Recipe=field(&payload,"recipe")?;
    let directory:PathBuf=field(&payload,"directory")?;
    let selected=payload.get("runtime").and_then(Value::as_str).filter(|v|!v.is_empty()).map(PathBuf::from);
    let draft=recipe.prepare(selected.as_deref(),&directory,&d.root,field(&payload,"id")?,field(&payload,"port")?).await?;
    let now=d.snapshot()?;anyhow::ensure!(now.config_revision==revision&&!d.applying(&now),"Configuration changed during recipe preparation");
    draft.validate_links(&cfg)?;return val(draft);
   }
   if op=="docker_change"{
    let id:String=field(&payload,"id")?;let server:String=field(&payload,"server")?;
    // Refuse to edit Docker's persisted membership while our managed gateway
    // may use it. A changed allowlist must be explicitly reviewed afterwards.
    anyhow::ensure!(!cfg.profiles.iter().any(|p|p.env.get("TUNNELDECK_DOCKER_PROFILE")==Some(&id)),"Remove the managed source after reviewing its routes before changing this Docker profile");
    anyhow::ensure!(!s.docker_probe_busy,"A Docker metadata probe is active");
    let inventory=source_setup::docker_change(field(&payload,"operation")?,&id,&server).await?;
    return Ok(json!({"completed":true,"profiles":inventory.profiles}));
   }
   let draft:Draft=field(&payload,"draft")?;draft.validate_links(&cfg)?;
   let old=cfg.profiles.iter().find(|p|p.id==draft.id).cloned();
   if let Some(p)=&old{let _=Draft::from_profile(p,&d.root)?;}
   let raw=serde_json::to_vec(&draft)?;use sha2::{Digest,Sha256};let draft_hash=format!("{:x}",Sha256::digest(&raw));
   if op=="source_preview"{
    *d.source_review.lock().map_err(|_|anyhow!("Source review lock unavailable"))?=None;
    let settings=draft.settings(&d.root,cfg.ip.clone(),BTreeSet::from(["preview-only".into()])).await?;
    let tools=mcp_tunnel_deck::bridge::preview_catalog(&settings,Some(&vault)).await?.into_iter().filter(|tool|!source_setup::management_tool(&tool.name)).collect::<Vec<_>>();
    let reviewed=tools.iter().map(|tool|(tool.name.clone(),tool.digest.clone())).collect::<std::collections::BTreeMap<_,_>>();
    anyhow::ensure!(!reviewed.is_empty()&&reviewed.len()==tools.len()&&reviewed.len()<=1000,"Invalid or duplicate upstream tool inventory");
    let names=reviewed.keys().cloned().collect::<BTreeSet<_>>();
    let mut digest_settings=settings.clone();digest_settings.allowed_tools=names.clone();digest_settings.tool_digests=reviewed.clone();
    let review=draft.digest(revision,&digest_settings,&names)?;
    let now=d.snapshot()?;anyhow::ensure!(now.config_revision==revision&&!d.applying(&now),"Configuration changed during source preview");
    *d.source_review.lock().map_err(|_|anyhow!("Source review lock unavailable"))?=Some(SourceReview{revision,draft_hash,review:review.clone(),settings,tools:reviewed});
    return Ok(json!({"review":review,"tools":names,"metadata":tools,"revision":revision}));
   }
   let review:String=field(&payload,"review")?;let selected:BTreeSet<String>=field(&payload,"tools")?;
   let settings={
    let guard=d.source_review.lock().map_err(|_|anyhow!("Source review lock unavailable"))?;
    let stored=guard.as_ref().context("Inspect the source before saving")?;
    anyhow::ensure!(stored.revision==revision&&stored.draft_hash==draft_hash&&stored.review==review&&!selected.is_empty()&&selected.iter().all(|name|stored.tools.contains_key(name)),"Source or selected tools changed; review again");
    let mut settings=stored.settings.clone();settings.tool_digests=selected.iter().map(|name|(name.clone(),stored.tools[name].clone())).collect();settings.allowed_tools=selected;settings
   };
   // A selected aggregate tool must still be granted by the replacement bridge.
   for r in cfg.profiles.iter().filter_map(|p|p.router.as_ref()){for source in &r.sources{if source.selection.profile_id==draft.id{anyhow::ensure!(source.selection.tools.is_subset(&settings.allowed_tools),"Remove affected router grants before narrowing the source allowlist");}}}
   let same_port=old.as_ref().and_then(|p|p.endpoint_url().ok()).and_then(|u|u.port_or_known_default())==Some(draft.port);
   let root=d.root.clone();let mut profile=tauri::async_runtime::spawn_blocking(move||{
    let vault=DpapiVault::new(root.join("secrets"));
    let _listener=if same_port{None}else{Some(std::net::TcpListener::bind(("127.0.0.1",draft.port)).context("Source port already occupied")?)};
    draft.stage(&settings,&root,&vault)
   }).await??;
   if let Some(old)=old{profile.restart=old.restart;profile.stop_with_tunnel=old.stop_with_tunnel;profile.depends_on=old.depends_on;profile.startup_grace_seconds=old.startup_grace_seconds;}
   let now=d.snapshot()?;anyhow::ensure!(now.config_revision==revision&&!d.applying(&now),"Configuration changed during source staging");
   let mut next=cfg.clone();if let Some(p)=next.profiles.iter_mut().find(|p|p.id==profile.id){*p=profile.clone();}else{next.profiles.push(profile.clone());}next.validate()?;
   *d.source_review.lock().map_err(|_|anyhow!("Source review lock unavailable"))?=None;
   val(profile)
  }.await;return result.map_err(|e|e.to_string());
 }
 if op=="retire_direct"&&label==MAIN{
  let result:Result<Value>=async{
   let s=d.snapshot()?;d.editable(&s)?;anyhow::ensure!(!d.applying(&s)&&field::<bool>(&payload,"confirmed")?,"Confirm retirement of the exact old route");
   let revision=field::<u64>(&payload,"revision")?;anyhow::ensure!(revision==s.config_revision,"Configuration changed; review migration again");
   let (tx,rx)=tokio::sync::oneshot::channel();
   d.send(Action::RetireDirect{direct:field(&payload,"direct")?,shared:field(&payload,"shared")?,consumer:field(&payload,"consumer")?,revision,reply:tx})?;
   tokio::time::timeout(Duration::from_secs(15),rx).await.context("Migration acknowledgement timed out; inspect status without retrying")??.map_err(anyhow::Error::msg)?;
   Ok(json!({"completed":true}))
  }.await;return result.map_err(|e|e.to_string());
 }
 if matches!(op.as_str(),"hybrid_history"|"hybrid_restore")&&label==MAIN{
  let result:Result<Value>=async{
   let s=d.snapshot()?;d.editable(&s)?;anyhow::ensure!(!d.applying(&s),"Configuration save pending");
   let revision=field::<u64>(&payload,"revision")?;anyhow::ensure!(revision==s.config_revision,"Configuration changed; reload history");
   let cfg=d.config(&s);let id:String=field(&payload,"id")?;let current=cfg.profiles.iter().find(|p|p.id==id).context("Profile no longer exists")?;
   let rows=mcp_tunnel_deck::hybrid_history::list(&d.root,current)?;
   if op=="hybrid_history"{return val(rows.iter().map(|row|json!({"digest":row.digest,"at":row.at,"name":row.profile.name,"endpoint":row.profile.endpoint,"router":row.profile.router.is_some()})).collect::<Vec<_>>());}
   let digest:String=field(&payload,"digest")?;let old=rows.into_iter().find(|row|row.digest==digest).context("History entry no longer available")?.profile;
   if let Some(plan)=old.router{ return Ok(json!({"router":plan,"id":id,"auto_start":old.auto_start})); }
   val(mcp_tunnel_deck::source_setup::Draft::from_profile(&old,&d.root)?)
  }.await;return result.map_err(|e|e.to_string());
 }
 if op=="runtime_install_private"&&label==MAIN{
  let result:Result<Value>=async{let s=d.snapshot()?;d.editable(&s)?;anyhow::ensure!(field::<bool>(&payload,"confirmed")?&&!d.applying(&s),"Confirm private runtime installation");
   anyhow::ensure!(!d.router_installing.swap(true,Ordering::AcqRel),"Installation operation already running");struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release);}}let _reset=Reset(&d.router_installing);
   anyhow::ensure!(!d.source_operation.load(Ordering::Acquire),"Source operation in progress");let root=d.root.parent().context("Missing workspace")?.join("runtimes");mcp_tunnel_deck::platform::secure_private_directory(&root)?;
   let kind:String=field(&payload,"kind")?;let path=match kind.as_str(){"node"=>mcp_tunnel_deck::updates::install_node(&root,&d.root).await?,"uv"=>mcp_tunnel_deck::updates::install_uv(&root,&d.root).await?,_=>bail!("Unsupported private runtime")};val(path)
  }.await;return result.map_err(|e|e.to_string());
 }
 if matches!(op.as_str(),"component_list"|"component_remove"|"native_zip_install")&&label==MAIN{
  let result:Result<Value>=async{
   let s=d.snapshot()?;d.editable(&s)?;anyhow::ensure!(!d.applying(&s),"Configuration save pending");
   let root=d.root.clone();
   if op=="component_list"{let config=d.config(&s);return tauri::async_runtime::spawn_blocking(move||val(mcp_tunnel_deck::updates::component_usage(&root,&config)?)).await?;}
   anyhow::ensure!(field::<bool>(&payload,"confirmed")?&&field::<u64>(&payload,"revision")?==s.config_revision,"Confirm removal of the exact unused installation");
   anyhow::ensure!(!d.router_installing.swap(true,Ordering::AcqRel),"Installation operation already running");struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release);}}let _reset=Reset(&d.router_installing);
   anyhow::ensure!(!d.source_operation.load(Ordering::Acquire)&&!d.applying(&s),"Another hybrid operation is active");
   if op=="native_zip_install"{
    let directory:PathBuf=field(&payload,"directory")?;let archive:PathBuf=field(&payload,"archive")?;let sha:String=field(&payload,"sha256")?;let exe:String=field(&payload,"executable")?;
    return tauri::async_runtime::spawn_blocking(move||val(mcp_tunnel_deck::updates::install_native_zip(&directory,&archive,&sha,&exe,&root)?)).await?;
   }
   let key:String=field(&payload,"key")?;let config=d.config(&s);tauri::async_runtime::spawn_blocking(move||mcp_tunnel_deck::updates::remove_component(&root,&key,&config)).await??;
   Ok(json!({"completed":true}))
  }.await;return result.map_err(|e|e.to_string());
 }
 if op=="router_install"&&label==MAIN{
  let result:Result<Value>=async{let s=d.snapshot()?;d.editable(&s)?;anyhow::ensure!(field::<bool>(&payload,"confirmed")?,"Confirm installation of the pinned router");anyhow::ensure!(!d.router_installing.swap(true,Ordering::AcqRel),"Router installation is already running");
   struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release);}}
   let _reset=Reset(&d.router_installing);anyhow::ensure!(!d.applying(&s)&&!d.source_operation.load(Ordering::Acquire),"Another hybrid operation is active");let selected:PathBuf=field(&payload,"directory")?;val(mcp_tunnel_deck::updates::install_router(&selected,&d.root).await?)
  }.await;return result.map_err(|e|e.to_string());
 }
 if matches!(op.as_str(),"router_preview"|"router_stage")&&label==MAIN{
  let result:Result<Value>=async{
   use mcp_tunnel_deck::router::{Plan,BinaryReceipt,Selection};
   let s=d.snapshot()?;d.editable(&s)?;let revision=field::<u64>(&payload,"revision")?;anyhow::ensure!(revision==s.config_revision&&!d.applying(&s),"Configuration changed; review router again");
   anyhow::ensure!(!d.source_operation.swap(true,Ordering::AcqRel),"Source or router operation in progress");struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release);}}let _reset=Reset(&d.source_operation);anyhow::ensure!(!d.router_installing.load(Ordering::Acquire),"Installation operation in progress");
   let cfg=d.config(&s);let id:String=field(&payload,"id")?;anyhow::ensure!(id.starts_with("router-")&&id.len()<=80&&id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')),"Invalid router profile ID");
   let old=cfg.profiles.iter().find(|p|p.id==id);anyhow::ensure!(old.is_none_or(|p|p.router.is_some()),"Router profile ID is occupied");
   let binary:BinaryReceipt=field(&payload,"binary")?;let check=binary.clone();let root=d.root.clone();tauri::async_runtime::spawn_blocking(move||check.verify_registered(&root)).await??;
   let port=field::<u16>(&payload,"port")?;let selections:Vec<Selection>=field(&payload,"sources")?;
   if let Some(old)=old{if old.router.as_ref().is_some_and(|r|r.port!=port){anyhow::ensure!(!cfg.profiles.iter().any(|p|p.depends_on.contains(&id)),"Detach linked tunnels before changing the router listener port");}}
   let auto_start=payload.get("auto_start").and_then(Value::as_bool).unwrap_or_else(||old.is_some_and(|p|p.auto_start));
   let reference=old.and_then(|p|p.router.as_ref()).map(|r|r.ingress_secret.clone()).unwrap_or_else(||format!("{id}-ingress"));
   let plan=Plan::build(&cfg,&id,binary,port,reference,selections)?;
   let mut profile=plan.clone().profile(id.clone(),old.map(|p|p.name.clone()).unwrap_or_else(||"MCP Router".into()))?;
   profile.auto_start=auto_start;if let Some(old)=old{profile.restart=old.restart;}
   use sha2::{Digest,Sha256};let review=format!("{:x}",Sha256::digest(serde_json::to_vec(&(revision,&profile))?));
   let mut next=cfg.clone();next.profiles.retain(|p|p.id!=id);next.profiles.push(profile.clone());next.validate()?;
   if op=="router_preview"{
    let inventory=d.router_inventory.lock().map_err(|_|anyhow!("Router inventory unavailable"))?;
    for source in &plan.sources{
     let prior=old.and_then(|p|p.router.as_ref()).and_then(|p|p.sources.iter().find(|prior|prior.selection.profile_id==source.selection.profile_id));
     let unchanged=prior.is_some_and(|p|p.endpoint==source.endpoint&&p.secret_ref==source.secret_ref&&p.origin==source.origin&&p.authorized==source.authorized&&p.selection.namespace==source.selection.namespace&&source.selection.tools.is_subset(&p.selection.tools)&&(!source.selection.allow_write||p.selection.allow_write));
     if !unchanged{anyhow::ensure!(inventory.get(&source.selection.profile_id).is_some_and(|v|v.revision==revision&&v.at.elapsed()<=Duration::from_secs(600)&&source.selection.tools.is_subset(&v.tools)),"Inspect each new or expanded source grant before reviewing the router");}
    }
    let now=d.snapshot()?;anyhow::ensure!(now.config_revision==revision&&!d.applying(&now),"Configuration changed during router review");
    *d.router_review.lock().map_err(|_|anyhow!("Router review unavailable"))?=Some(RouterReview{revision,at:std::time::Instant::now(),digest:review.clone()});
    return Ok(json!({"review":review,"config":plan.render()?,"endpoint":plan.endpoint(),"sources":plan.sources,"impact":mcp_tunnel_deck::controller::preview_apply(&cfg,&next,&s)}));
   }
   anyhow::ensure!(field::<bool>(&payload,"confirmed")?&&field::<String>(&payload,"review")?==review,"Review exact router sources and permissions first");
   {let mut stored=d.router_review.lock().map_err(|_|anyhow!("Router review unavailable"))?;anyhow::ensure!(stored.as_ref().is_some_and(|v|v.revision==revision&&v.digest==review&&v.at.elapsed()<=Duration::from_secs(600)),"Router review expired or changed");*stored=None;}
   let vault=DpapiVault::new(d.root.join("secrets"));if vault.get(&plan.ingress_secret).is_err(){anyhow::ensure!(old.is_none(),"Existing router credential unavailable; repair before applying");let token=zeroize::Zeroizing::new(format!("{}{}",uuid::Uuid::new_v4().simple(),uuid::Uuid::new_v4().simple()));vault.put(&plan.ingress_secret,token.as_bytes())?;}
   mcp_tunnel_deck::router::prepare(&profile,&d.root,&vault).await?;
   let now=d.snapshot()?;anyhow::ensure!(now.config_revision==revision&&!d.applying(&now),"Configuration changed during router validation; review again");val(profile)
  }.await;return result.map_err(|e|e.to_string());
 }
 if op=="router_inspect_source"&&label==MAIN{
  let result:Result<Value>=async{let s=d.snapshot()?;d.editable(&s)?;anyhow::ensure!(!d.applying(&s)&&!d.source_operation.swap(true,Ordering::AcqRel),"Configuration or source operation pending");struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release);}}let _reset=Reset(&d.source_operation);anyhow::ensure!(!d.router_installing.load(Ordering::Acquire),"Installation operation in progress");
   let cfg=d.config(&s);let id:String=field(&payload,"id")?;let p=cfg.profiles.iter().find(|p|p.id==id&&p.tunnel.is_none()&&p.router.is_none()).context("Choose a saved source")?;
   d.router_inventory.lock().map_err(|_|anyhow!("Router inventory unavailable"))?.remove(&id);
   let secret=if p.probe_auth_secret.is_empty(){None}else{Some(DpapiVault::new(d.root.join("secrets")).get(&p.probe_auth_secret)?)};
   let token=secret.as_ref().map(|x|std::str::from_utf8(x)).transpose()?;
   let(name,tools)=discovery::inspect_router_tools(&p.endpoint,p.origin,p.lan_authorized,token).await?;
   let now=d.snapshot()?;anyhow::ensure!(now.config_revision==s.config_revision&&!d.applying(&now),"Configuration changed during source inspection");
   let mut inventory=d.router_inventory.lock().map_err(|_|anyhow!("Router inventory unavailable"))?;inventory.retain(|_,v|v.revision==s.config_revision&&v.at.elapsed()<=Duration::from_secs(600));
   inventory.insert(id.clone(),RouterInventoryReview{revision:s.config_revision,at:std::time::Instant::now(),tools:tools.iter().cloned().collect()});
   Ok(json!({"id":id,"revision":s.config_revision,"status":"reachable","tools":tools,"name":name,"endpoint":p.endpoint}))
  }.await;return result.map_err(|e|e.to_string());
 }
 if op=="relay_schedule"&&label==MAIN{
   let result:Result<Value>=async{let s=d.snapshot()?;d.editable(&s)?;if !field::<bool>(&payload,"confirmed")?{bail!("Confirm the exact scheduled task");}let (tx,rx)=tokio::sync::oneshot::channel();let revision=field::<u64>(&payload,"revision")?;anyhow::ensure!(revision==s.config_revision&&!d.applying(&s),"Configuration changed; review the scheduled task again");d.send(Action::RelaySchedule(field(&payload,"kind")?,field(&payload,"target")?,field(&payload,"key")?,field(&payload,"delay")?,revision,tx))?;let job=tokio::time::timeout(Duration::from_secs(10),rx).await.context("Task acknowledgement timed out; inspect the queue before retrying")??.map_err(anyhow::Error::msg)?;val(job)}.await;return result.map_err(|e|e.to_string());
 }
 if op=="probe_endpoint"&&label==MAIN{let endpoint:String=field(&payload,"endpoint").map_err(|e|e.to_string())?;discovery::validate_endpoint(&endpoint).map_err(|e|e.to_string())?;let (status,_)=discovery::probe_outcome(&endpoint,false).await;return Ok(json!({"status":status.key()}));}
 if op=="provider_latest"&&label==MAIN{let kind:String=field(&payload,"kind").map_err(|e|e.to_string())?;let result:Result<Value>=async{let tag=mcp_tunnel_deck::updates::public_provider_release(&kind).await?;val(tag)}.await;return result.map_err(|e|e.to_string());}
 if op=="provider_version"&&label==MAIN{
  let result:Result<Value>=async{let kind:String=field(&payload,"kind")?;let path:PathBuf=field(&payload,"path")?;let binary=mcp_tunnel_deck::platform::validate_provider_executable(&kind,&path)?;if kind=="custom"{return val(json!({"path":binary,"version":null}));}if !field::<bool>(&payload,"confirmed")?{bail!("Confirm executing the selected client for version inspection");}let version=mcp_tunnel_deck::platform::provider_version(&kind,&binary).await?;val(json!({"path":binary,"version":version}))}.await;return result.map_err(|e|e.to_string());
 }
 if op=="verify_client_path"&&label==MAIN{
  let result:Result<Value>=async{let s=d.snapshot()?;d.editable(&s)?;if !field::<bool>(&payload,"confirmed")?{bail!("Confirm client executable");}let path:PathBuf=field(&payload,"path")?;let settings=tunnel::ClientSettings{mode:tunnel::ClientMode::External,external_exe:path,managed_version:String::new()};let binary=settings.binary(&d.portable)?;if !binary.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case("tunnel-client.exe")){bail!("Select tunnel-client.exe");}val(tunnel::version(&binary).await?)}.await;return result.map_err(|e|e.to_string());
 }
 if op=="adb_check"&&label==MAIN{let path=payload.get("adbPath").and_then(Value::as_str).filter(|v|!v.is_empty()).map(PathBuf::from);return mcp_tunnel_deck::adapter::adb_check_with_path(path.as_deref()).await.and_then(val).map_err(|e|e.to_string());}
 if op=="prerequisite_versions"&&label==MAIN{let result:Result<Value>=async{if !field::<bool>(&payload,"confirmed")?{bail!("Confirm prerequisite executable checks");}let kind:String=field(&payload,"kind")?;let path:PathBuf=field(&payload,"path")?;mcp_tunnel_deck::updates::verify_managed_binary(&d.root,&path)?;val(mcp_tunnel_deck::adapter::prerequisite_versions(&kind,&path).await?)}.await;return result.map_err(|e|e.to_string());}
 if op=="stdio_profile"&&label==MAIN{
  let result:Result<()>=async{if !field::<bool>(&payload,"confirmed")?{bail!("Confirm bridge tool access");}let kind:String=field(&payload,"kind")?;let path:PathBuf=field(&payload,"path")?;mcp_tunnel_deck::adapter::validate_stdio_runtime(&kind,&path).await}.await;
  result.map_err(|e|e.to_string())?;
 }
 if op=="stdio_preview"&&label==MAIN{
  let result:Result<Value>=async{let s=d.snapshot()?;d.editable(&s)?;if !field::<bool>(&payload,"confirmed")?{bail!("Confirm stdio metadata preview");}let kind:String=field(&payload,"kind")?;let path:PathBuf=field(&payload,"path")?;let port:u16=field(&payload,"port")?;let config=d.config(&s);mcp_tunnel_deck::adapter::validate_stdio_runtime(&kind,&path).await?;let adb_path=payload.get("adbPath").and_then(Value::as_str).filter(|v|!v.is_empty()).map(PathBuf::from);let settings=mcp_tunnel_deck::adapter::stdio_settings_with_adb(&kind,&path,&d.root,port,std::collections::BTreeSet::from(["preview-only".into()]),config.ip.clone(),adb_path.as_deref())?;val(mcp_tunnel_deck::bridge::preview(&settings).await?)}.await;return result.map_err(|e|e.to_string());
 }
 if op=="mobile_profile"&&label==MAIN{
  let result:Result<Value>=async{let s=d.snapshot()?;d.editable(&s)?;if !field::<bool>(&payload,"confirmed")?{bail!("Confirm npm package execution");}let kind:String=field(&payload,"kind")?;anyhow::ensure!(matches!(kind.as_str(),"android-us-all"|"mobile-mcp"),"Unsupported Node adapter");let android=kind=="android-us-all";anyhow::ensure!(!d.source_operation.swap(true,Ordering::AcqRel),"Source operation in progress");struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release);}}let _reset=Reset(&d.source_operation);anyhow::ensure!(!d.router_installing.load(Ordering::Acquire),"Runtime installation in progress");let adb_path=payload.get("adbPath").and_then(Value::as_str).filter(|v|!v.is_empty()).map(PathBuf::from);let node:PathBuf=field(&payload,"node")?;mcp_tunnel_deck::updates::verify_managed_binary(&d.root,&node)?;let mut profile=mcp_tunnel_deck::adapter::node_profile_with_adb(field(&payload,"profile")?,&node,field(&payload,"port")?,field(&payload,"restart")?,field(&payload,"autoStart")?,android,adb_path.as_deref()).await?;if !android{let script=payload.get("script").and_then(Value::as_str).filter(|v|!v.is_empty()).map(PathBuf::from);profile=mcp_tunnel_deck::adapter::prepared_mobile_profile(profile,&d.root,script.as_deref()).await?;}else{let state=d.root.parent().context("Missing workspace")?.join("runtime-state");mcp_tunnel_deck::platform::secure_private_directory(&state)?;let runtime=state.join(&profile.id);mcp_tunnel_deck::platform::secure_private_directory(&runtime)?;profile.cwd=Some(runtime.clone());profile.env.insert("npm_config_cache".into(),runtime.join("npm-cache").to_string_lossy().into_owned());}if android{let reference=&profile.probe_auth_secret;let vault=DpapiVault::new(d.root.join("secrets"));if vault.get(reference).is_err(){vault.put(reference,format!("{}{}",uuid::Uuid::new_v4().simple(),uuid::Uuid::new_v4().simple()).as_bytes())?;}}val(profile)}.await;
  return result.map_err(|e|e.to_string());
 }
 if op=="smoke_rail_report"&&d.smoke&&label==MAIN{
  let expected:u32=field(&payload,"expected").map_err(|e|e.to_string())?;let width:u32=field(&payload,"width").map_err(|e|e.to_string())?;let error:String=field(&payload,"error").map_err(|e|e.to_string())?;
  if ![640,660,760,900,1000].contains(&expected)||width.abs_diff(expected)>3||!error.is_empty(){let message=format!("Rail at {expected}, viewport {width}: {error}");mcp_tunnel_deck::config::atomic_write(&d.root.join("layout-smoke-error.txt"),message.as_bytes()).map_err(|e|e.to_string())?;return Err(message);}
  mcp_tunnel_deck::config::atomic_write(&d.root.join(format!("rail-smoke-{expected}.txt")),format!("Rail geometry and repeated toggles, viewport {width}px").as_bytes()).map_err(|e|e.to_string())?;return Ok(Value::Null);
 }
 if op=="smoke_capture"&&d.smoke{
  let name:String=field(&payload,"name").map_err(|e|e.to_string())?;let valid=match label.as_str(){MAIN=>matches!(name.as_str(),"compact"|"standard"),MINI=>name=="mini",PANEL=>name=="tray-panel",_=>false};if !valid{return Err("Invalid visual smoke capture".into());}
  #[cfg(windows)]if matches!(std::env::var("GITHUB_ACTIONS").as_deref(),Ok("true"))&&matches!(std::env::var("TUNNELDECK_CAPTURE_SMOKE").as_deref(),Ok("1")){capture_smoke_webview(&window,&d.root.join(format!("visual-{name}.png"))).await.map_err(|e|e.to_string())?;}
  return Ok(Value::Null);
 }
 if op=="smoke_aux_layout"&&d.smoke&&matches!(label.as_str(),MINI|PANEL){let error:String=field(&payload,"error").map_err(|e|e.to_string())?;let file=if error.is_empty(){format!("layout-smoke-{label}.txt")}else{"layout-smoke-error.txt".into()};let message=if error.is_empty(){"Auxiliary controls fit transparent window".into()}else{error};mcp_tunnel_deck::config::atomic_write(&d.root.join(file),message.as_bytes()).map_err(|e|e.to_string())?;return Ok(Value::Null);}
 if op=="ready"{d.ready.fetch_or(match label.as_str(){MAIN=>1,MINI=>2,_=>4},Ordering::Release);return Ok(Value::Null);}
 if op=="dirty"{if label!=MAIN{return Err("Only the main window tracks drafts".into());}d.drafts.store(field(&payload,"dirty").map_err(|e|e.to_string())?,Ordering::Release);return Ok(Value::Null);}
 if op=="aux_material"&&matches!(label.as_str(),MAIN|MINI|PANEL){
  let enabled=field::<bool>(&payload,"enabled").map_err(|e|e.to_string())?;
  #[cfg(windows)] {
    use tauri::window::{Color,Effect,EffectsBuilder};
    // Native compositor blur samples the desktop; HTML backdrop-filter cannot cross HWNDs.
    // Avoid acrylic on Windows 10 because of documented drag/resize regressions.
    let dark=payload.get("dark").and_then(Value::as_bool).unwrap_or(true);let tint=if dark{Color(12,12,15,100)}else{Color(245,245,248,100)};
    let system_transparency=winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").and_then(|k|k.get_value::<u32,_>("EnableTransparency")).unwrap_or(1)!=0;
    let enabled=enabled&&system_transparency;
    let result=if enabled{window.set_effects(EffectsBuilder::new().effect(Effect::Blur).color(tint).build())}else{window.set_effects(None)};
    return result.map(|_|json!(enabled)).map_err(|e|e.to_string());
  }
  #[cfg(not(windows))] {let _=enabled;return Ok(json!(false));}
 }
 if op=="resize_aux"&&matches!(label.as_str(),MINI|PANEL){let height=field::<u32>(&payload,"height").map_err(|e|e.to_string())?;let (min,max)=if label==MINI{(55,180)}else{(130,390)};if !(min..=max).contains(&height){return Err("Invalid auxiliary height".into());}let _serial=d.transition.lock().await;let current=window.inner_size().map_err(|e|e.to_string())?;let scale=window.scale_factor().map_err(|e|e.to_string())?;if (current.height as f64/scale-height as f64).abs()>1.{window.set_size(tauri::LogicalSize::new(current.width as f64/scale,height as f64)).map_err(|e|e.to_string())?;let anchor=if label==PANEL{*d.tray_anchor.lock().map_err(|_|"Tray anchor unavailable".to_string())?}else{None};if let Some(anchor)=anchor{place_tray_panel(&window,anchor).map_err(|e|e.to_string())?;}else{keep_on_screen(&window,None).map_err(|e|e.to_string())?;}}return Ok(Value::Null);}
 if op=="window"{
  let action: String=field(&payload,"action").map_err(|e|e.to_string())?;
  if action=="drag"&&matches!(label.as_str(),MAIN|MINI){if label==MINI&&d.mini_passthrough.load(Ordering::Acquire){return Err("Widget interaction is disabled".into());}return window.start_dragging().map(|_|Value::Null).map_err(|e|e.to_string());}
  let _serial=d.transition.lock().await;
  let app=window.app_handle();
  let result:Result<()>=match action.as_str(){
    "main"=>show_main(app),"mini"=>toggle_mini(app,&d),"hide"=>hide_all(app,&d),"close_panel"=>window.hide().map_err(Into::into),
    "mini_passthrough" if matches!(label.as_str(),MINI|PANEL)=>match field::<bool>(&payload,"enabled"){Ok(enabled)=>set_mini_passthrough(app,&d,enabled),Err(e)=>Err(e)},
    "minimize" if label==MAIN=>window.minimize().map_err(Into::into),
    "maximize" if label==MAIN=>(||{if window.is_maximized()?{window.unmaximize()?;}else{window.maximize()?;}Ok(())})(),
    "close_main" if label==MAIN=>window.close().map_err(Into::into),
    "compact" if label==MAIN=>(||{window.unmaximize()?;window.set_size(tauri::LogicalSize::new(860.,600.))?;keep_on_screen(&window,None)})(),
    "quit"=>{if d.source_operation.load(Ordering::Acquire)||d.router_installing.load(Ordering::Acquire){Err(anyhow!("Finish the current source or router operation before exiting"))}else if d.snapshot().map(|s|d.applying(&s)).unwrap_or(true){Err(anyhow!("Wait for configuration application to finish"))}else if !(label==MAIN&&payload.get("discard").and_then(Value::as_bool)==Some(true)){show_main(app).and_then(|_|get(app,MAIN)?.eval("document.getElementById('main-quit')?.click()").map_err(anyhow::Error::from))}else if d.snapshot().map(|s|s.updates.busy||s.updates.exit_for_update).unwrap_or(true){Err(anyhow!("Wait for the active update operation"))}else{d.drafts.store(false,Ordering::Release);if d.smoke&&d.root.join("gui-smoke-ok").is_file(){let _=fs::write(d.root.join("gui-smoke-quit"),"Tauri frontend Exit button dispatched");}begin_exit(app,&d,false);Ok(())}},_=>Err(anyhow!("Unknown window operation"))
  };return result.map(|_|Value::Null).map_err(|e|e.to_string());
 }
 let maximized=op=="snapshot"&&label==MAIN&&window.is_maximized().unwrap_or(false);
 let mini_visible=op=="snapshot"&&label!=MAIN&&window.app_handle().get_webview_window(MINI).is_some_and(|w|w.is_visible().unwrap_or(false));
 tauri::async_runtime::spawn_blocking(move||{let mut result=data(&d,&label,&op,payload).map_err(|e|e.to_string())?;if op=="snapshot"{result["maximized"]=json!(maximized);result["miniVisible"]=json!(mini_visible);result["miniPassthrough"]=json!(d.mini_passthrough.load(Ordering::Acquire));result["trayReady"]=json!(d.tray.load(Ordering::Acquire)&&d.ready.load(Ordering::Acquire)&4!=0);}Ok(result)}).await.map_err(|e|e.to_string())?
}
// Capture only the explicitly enabled disposable WebView2 fixture, not the
// user's desktop or any other window. PNGs are evidence of HTML layout,
// not evidence of physical desktop refraction.
#[cfg(windows)]
fn decode_smoke_png(encoded:&str)->Result<Vec<u8>>{
 let mut out=Vec::with_capacity(encoded.len()*3/4);let mut acc=0u32;let mut bits=0u32;
 for b in encoded.bytes(){let v=match b{b'A'..=b'Z'=>b-b'A',b'a'..=b'z'=>b-b'a'+26,b'0'..=b'9'=>b-b'0'+52,b'+'=>62,b'/'=>63,b'='=>break,_=>bail!("Invalid screenshot encoding")};acc=(acc<<6)|v as u32;bits+=6;if bits>=8{bits-=8;out.push((acc>>bits) as u8);}}
 anyhow::ensure!(out.len()>512&&out.starts_with(b"\x89PNG\r\n\x1a\n"),"WebView2 screenshot is not a PNG");Ok(out)
}
#[cfg(windows)]
async fn capture_smoke_webview(window:&WebviewWindow,path:&Path)->Result<()>{
 use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
 use windows::core::w;
 let (tx,rx)=tokio::sync::oneshot::channel::<std::result::Result<String,String>>();
 let pending=Arc::new(Mutex::new(Some(tx)));
 window.with_webview(move|webview|{
  let completed=pending.clone();
  let handler=CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move|result,json|{
   if let Ok(mut guard)=completed.lock(){if let Some(tx)=guard.take(){let _=tx.send(result.map(|_|json).map_err(|e|e.to_string()));}}Ok(())
  }));
  let result=unsafe{webview.controller().CoreWebView2().and_then(|view|view.CallDevToolsProtocolMethod(w!("Page.captureScreenshot"),w!("{\"format\":\"png\",\"fromSurface\":true}"),&handler))};
  if let Err(e)=result{if let Ok(mut guard)=pending.lock(){if let Some(tx)=guard.take(){let _=tx.send(Err(e.to_string()));}}}
 })?;
 let json=tokio::time::timeout(Duration::from_secs(8),rx).await.context("Visual smoke capture timed out")??.map_err(anyhow::Error::msg)?;
 let value:Value=serde_json::from_str(&json)?;let encoded=value.get("data").and_then(Value::as_str).context("Screenshot missing PNG data")?;
 let bytes=decode_smoke_png(encoded)?;mcp_tunnel_deck::config::atomic_write(path,&bytes)?;Ok(())
}
fn get(app:&AppHandle,label:&str)->Result<WebviewWindow>{app.get_webview_window(label).with_context(||format!("Window {label} unavailable"))}
fn set_mini_passthrough(app:&AppHandle,d:&Desktop,enabled:bool)->Result<()>{
 let mini=get(app,MINI)?;if enabled==d.mini_passthrough.load(Ordering::Acquire){return Ok(());}if enabled{anyhow::ensure!(mini.is_visible()?&&d.tray.load(Ordering::Acquire)&&d.ready.load(Ordering::Acquire)&4!=0,"Show the widget and wait for tray recovery before enabling click-through");}
 mini.set_ignore_cursor_events(enabled)?;d.mini_passthrough.store(enabled,Ordering::Release);Ok(())
}
fn reset_mini_passthrough(app:&AppHandle,d:&Desktop)->Result<()>{if d.mini_passthrough.load(Ordering::Acquire){set_mini_passthrough(app,d,false)?;}Ok(())}
fn show_main(app:&AppHandle)->Result<()>{
 let d=app.state::<Shared>();if d.ready.load(Ordering::Acquire)&1==0{bail!("Dashboard is still initializing");}
 let w=get(app,MAIN)?;w.show()?;w.unminimize()?;w.set_focus()?;
 if w.is_visible()?{reset_mini_passthrough(app,&d)?;if let Some(m)=app.get_webview_window(MINI){m.hide()?;}if let Some(p)=app.get_webview_window(PANEL){p.hide()?;}}
 Ok(())
}
fn clamp_axis(pos:i32,size:u32,start:i32,extent:u32,margin:i32)->i32{
 let a=start as i64;let lo=a+margin as i64;let hi=a+extent as i64-size as i64-margin as i64;if hi<lo{start}else{(pos as i64).clamp(lo,hi) as i32}
}
fn keep_on_screen(w:&WebviewWindow,preferred:Option<[i32;2]>)->Result<()>{
 let pos=w.outer_position()?;let size=w.outer_size()?;let [x,y]=preferred.unwrap_or([pos.x,pos.y]);
 let monitors=w.available_monitors()?;let overlap=|m:&tauri::window::Monitor|{
  let a=m.work_area();let left=(x as i64).max(a.position.x as i64);let right=(x as i64+size.width as i64).min(a.position.x as i64+a.size.width as i64);
  let top=(y as i64).max(a.position.y as i64);let bottom=(y as i64+size.height as i64).min(a.position.y as i64+a.size.height as i64);(right-left).max(0)*(bottom-top).max(0)
 };
 let selected=monitors.iter().max_by_key(|m|overlap(m)).filter(|m|overlap(m)>0).cloned();
 let had=selected.is_some();if let Some(m)=selected.or(w.primary_monitor()?).or_else(||monitors.first().cloned()){
  let a=m.work_area();let margin=(12.*m.scale_factor()).round() as i32;
  let x=if had{x}else{a.position.x.saturating_add(a.size.width as i32).saturating_sub(size.width as i32).saturating_sub(margin)};
  let y=if had{y}else{a.position.y.saturating_add(margin)};
  w.set_position(PhysicalPosition::new(clamp_axis(x,size.width,a.position.x,a.size.width,margin),clamp_axis(y,size.height,a.position.y,a.size.height,margin)))?;
 }Ok(())
}
fn toggle_mini(app:&AppHandle,d:&Desktop)->Result<()>{
 let m=get(app,MINI)?;if m.is_visible()?{let before=m.outer_position()?;keep_on_screen(&m,None)?;if m.outer_position()?!=before{return Ok(());}return show_main(app);}
 if d.ready.load(Ordering::Acquire)&2==0{bail!("Mini View is still initializing");}
 reset_mini_passthrough(app,d)?;let c=d.config(&d.snapshot()?);m.set_always_on_top(c.widget_always_on_top)?;keep_on_screen(&m,None)?;m.show()?;m.unminimize()?;m.set_focus()?;
 if m.is_visible()?{get(app,MAIN)?.hide()?;get(app,PANEL)?.hide()?;}Ok(())
}
fn hide_all(app:&AppHandle,d:&Desktop)->Result<()>{
 if !d.tray.load(Ordering::Acquire)||d.ready.load(Ordering::Acquire)&4==0{bail!("Tray controls are not ready; leave a window visible");}
 reset_mini_passthrough(app,d)?;get(app,PANEL)?.hide()?;get(app,MINI)?.hide()?;get(app,MAIN)?.hide()?;Ok(())
}
// Physical monitor/work rectangles and anchor coordinates use the same coordinate space.
fn tray_popup_position(anchor:[i32;4],monitor:[i32;4],work:[i32;4],size:[u32;2],margin:i32)->[i32;2]{
 let [x,y,w,h]=anchor;let [mx,my,mw,mh]=monitor;let [ax,ay,aw,ah]=work;
 let cx=x.saturating_add(w/2);let cy=y.saturating_add(h/2);
 let gaps=[(ax-mx).max(0),(ay-my).max(0),(mx+mw-ax-aw).max(0),(my+mh-ay-ah).max(0)];
 let distances=[(cx-mx).abs(),(cy-my).abs(),(mx+mw-cx).abs(),(my+mh-cy).abs()];
 let edge=(0..4).min_by_key(|&i|(if gaps[i]>0{0}else{1},distances[i])).unwrap_or(3);
 let (px,py)=match edge{
  0=>(x.saturating_add(w).saturating_add(margin),cy-size[1] as i32/2),
  1=>(cx-size[0] as i32/2,y.saturating_add(h).saturating_add(margin)),
  2=>(x-size[0] as i32-margin,cy-size[1] as i32/2),
  _=>(cx-size[0] as i32/2,y-size[1] as i32-margin)
 };
 [clamp_axis(px,size[0],ax,aw.max(0) as u32,margin),clamp_axis(py,size[1],ay,ah.max(0) as u32,margin)]
}
fn place_tray_panel(p:&WebviewWindow,anchor:[i32;4])->Result<()>{
 let [x,y,w,h]=anchor;let cx=x+w/2;let cy=y+h/2;
 if let Some(m)=p.monitor_from_point(cx as f64,cy as f64)?.or(p.primary_monitor()?){
  let a=m.work_area();let origin=m.position();let extent=m.size();let margin=(8.*m.scale_factor()).round() as i32;
  let size=p.outer_size()?;let current_scale=p.scale_factor()?;let target_scale=m.scale_factor();let size=if (current_scale-target_scale).abs()>0.01{tauri::PhysicalSize::new((size.width as f64/current_scale*target_scale).round() as u32,(size.height as f64/current_scale*target_scale).round() as u32)}else{size};
  let available_width=a.size.width.saturating_sub((margin.max(0) as u32).saturating_mul(2)).max(1);let available_height=a.size.height.saturating_sub((margin.max(0) as u32).saturating_mul(2)).max(1);
  let fit=[size.width.min(available_width),size.height.min(available_height)];
  let pos=tray_popup_position(anchor,[origin.x,origin.y,extent.width as i32,extent.height as i32],[a.position.x,a.position.y,a.size.width as i32,a.size.height as i32],fit,margin);
  p.set_position(PhysicalPosition::new(pos[0],pos[1]))?;
  if fit!=[size.width,size.height]{p.set_size(tauri::PhysicalSize::new(fit[0],fit[1]))?;p.set_position(PhysicalPosition::new(pos[0],pos[1]))?;}
 }else{keep_on_screen(p,None)?;}Ok(())
}
fn show_tray_panel(app:&AppHandle,anchor:[i32;4])->Result<()>{
 let p=get(app,PANEL)?;if p.is_visible()?{p.hide()?;return Ok(());}
 place_tray_panel(&p,anchor)?;*app.state::<Shared>().tray_anchor.lock().map_err(|_|anyhow!("Tray anchor unavailable"))?=Some(anchor);p.show()?;p.set_focus()?;Ok(())
}
fn panel_near(app:&AppHandle,x:i32,top:i32,bottom:i32)->Result<()>{show_tray_panel(app,[x,top,0,bottom-top])}
fn begin_exit(app:&AppHandle,d:&Shared,for_update:bool){
 if !for_update&&(d.drafts.load(Ordering::Acquire)||d.snapshot().map(|s|s.updates.busy||s.updates.exit_for_update||d.applying(&s)).unwrap_or(true)){return;}
 if d.quitting.swap(true,Ordering::AcqRel){return;}
 let stop=for_update||d.smoke||d.snapshot().map(|s|d.config(&s).stop_on_exit).unwrap_or(true);
 if !stop{d.controller.detach();app.exit(0);return;}
 let app=app.clone();let d=d.clone();
 std::thread::spawn(move||{match d.controller.stop(){Ok(())=>app.exit(0),Err(e)=>{let _=fs::write(d.root.join("supervisor-error.txt"),format!("Supervisor shutdown: {e:#}"));d.quitting.store(false,Ordering::Release);}}});
}
fn load_position(path:&Path)->Option<[i32;2]>{let bytes=fs::read(path).ok()?;if bytes.len()>1024{return None;}let p:[f64;2]=serde_json::from_slice(&bytes).ok()?;if p.iter().all(|n|n.is_finite()&&n.abs()<100000.){Some([p[0].round() as i32,p[1].round() as i32])}else{None}}
fn install_events(w:&WebviewWindow,d:&Shared){
 let label=w.label().to_string();let win=w.clone();let app=w.app_handle().clone();let d=d.clone();
 let writer=if label==MINI{crate::ui_io::LatestWriter::start(d.root.join("widget-position.json")).ok()}else if label==MAIN{crate::ui_io::LatestWriter::start(d.root.join("window.json")).ok()}else{None};
 w.on_window_event(move|event|match event{
  WindowEvent::CloseRequested{api,..}=>{
   if d.quitting.load(Ordering::Acquire){return;}api.prevent_close();
   let app=app.clone();let d=d.clone();let label=label.clone();
   tauri::async_runtime::spawn(async move{let _serial=d.transition.lock().await;if label==MAIN{let close=d.snapshot().map(|s|d.config(&s).close_to_tray).unwrap_or(false);if close{let _=hide_all(&app,&d);}else if let Ok(main)=get(&app,MAIN){let _=main.eval("document.getElementById('main-quit')?.click()");}}else if label==MINI{let _=show_main(&app);}else if let Ok(p)=get(&app,PANEL){let _=p.hide();}});
  },
  WindowEvent::Focused(false) if label==PANEL=>{let _=win.hide();},
  WindowEvent::Moved(pos) if label==MINI=>{if let Some(w)=&writer{if let Ok(bytes)=serde_json::to_vec(&[pos.x,pos.y]){w.submit(bytes);}}},
  WindowEvent::Moved(_)|WindowEvent::Resized(_) if label==MAIN=>{if let Some(w)=&writer{if let(Ok(pos),Ok(size),Ok(scale))=(win.outer_position(),win.inner_size(),win.scale_factor()){if !win.is_maximized().unwrap_or(true)&&!win.is_minimized().unwrap_or(true)&&size.width>=320&&size.height>=230&&scale>0.{let b=[pos.x as f64/scale,pos.y as f64/scale,size.width as f64/scale,size.height as f64/scale];if let Ok(bytes)=serde_json::to_vec(&b){w.submit(bytes);}}}}},
  _=>{}
 });
}
fn window(app:&tauri::App,label:&str,cache:&Path,main:bool,w:f64,h:f64)->Result<WebviewWindow>{
 let builder=WebviewWindowBuilder::new(app,label,WebviewUrl::App(format!("index.html?view={label}").into())).title(if main{"TunnelDeck"}else if label==MINI{"TunnelDeck Mini"}else{"TunnelDeck Tray"})
  .inner_size(w,h).visible(main).decorations(false).resizable(main).skip_taskbar(!main).always_on_top(!main).focused(main)
  .data_directory(cache.to_path_buf()).devtools(false).on_new_window(|_,_|tauri::webview::NewWindowResponse::Deny).on_navigation(|url|{
    matches!(url.scheme(),"http"|"https")&&url.host_str()==Some("tauri.localhost")||url.scheme()=="tauri"&&url.host_str()==Some("localhost")
  }).on_page_load(|w,payload|{if matches!(payload.event(),tauri::webview::PageLoadEvent::Started){let mask=match w.label(){MAIN=>1,MINI=>2,_=>4};w.state::<Shared>().ready.fetch_and(!mask,Ordering::AcqRel);}});
 let builder=builder.transparent(true).shadow(false);let builder=if main{builder.min_inner_size(640.,460.)}else{builder};
 Ok(builder.build()?)
}
fn monitor(app:AppHandle,d:Shared){
 std::thread::spawn(move||{
  let start=Instant::now();let mut resumed=false;let mut marked=false;let mut smoke_done=false;let mut auto_hidden=false;
  while !d.quitting.load(Ordering::Acquire){
   let ready=d.ready.load(Ordering::Acquire);
   if ready&1!=0&&!resumed{let _=fs::remove_file(d.portable.join("startup-error.txt"));
    if let Some(nonce)=&d.post_update{
     if !marked{match replace_app::mark_started(&d.root,nonce){Ok(())=>marked=true,Err(_)=>{}}}
     if marked&&!replace_app::helper_active(&d.root)&&!replace_app::marker_pending(&d.root,nonce){
      let plan=Config::load(&d.root.join("config.json")).and_then(|saved|mcp_tunnel_deck::update_resume::Plan::take(&d.root,&saved,nonce));
      match plan{Ok(Some(p))=>{let _=d.send(Action::ResumeStartup(Some(p.profiles)));},Ok(None) if !d.require_intent=>{let _=d.send(Action::ResumeStartup(None));},_=>{}}
      resumed=true;
     }
    }else if !d.interrupted{if d.snapshot().is_ok_and(|s|s.startup_pending){let _=d.send(Action::ResumeStartup(None));}resumed=true;}
    if d.interrupted{resumed=true;}
   }
   if d.autostart&&!auto_hidden&&ready==7&&d.tray.load(Ordering::Acquire){auto_hidden=true;let _=hide_all(&app,&d);}
   if let Ok(s)=d.snapshot(){if s.updates.exit_for_update{begin_exit(&app,&d,true);break;}}
   if d.smoke&&!smoke_done&&ready==7&&resumed&&d.snapshot().is_ok_and(|s|!s.startup_pending){
    smoke_done=true;let a=app.clone();let state=d.clone();
    tauri::async_runtime::spawn(async move{let result=smoke_cycle(&a,&state).await;if let Err(e)=result{let _=fs::write(state.root.join("native-shell-error.txt"),format!("Tauri smoke: {e:#}"));begin_exit(&a,&state,false);}});
   }
   if d.smoke&&start.elapsed()>Duration::from_secs(85){begin_exit(&app,&d,false);break;}
   std::thread::sleep(Duration::from_millis(100));
  }
 });
}
async fn wait_for(mut condition:impl FnMut()->Result<bool>)->Result<()>{
 let start=Instant::now();loop{if condition()?{return Ok(());}if start.elapsed()>Duration::from_secs(8){bail!("Window transition did not complete");}tokio::time::sleep(Duration::from_millis(80)).await;}
}
fn click(w:&WebviewWindow,id:&str)->Result<()>{w.eval(format!("document.getElementById({})?.click()",serde_json::to_string(id)?))?;Ok(())}
async fn smoke_cycle(app:&AppHandle,d:&Shared)->Result<()>{
 let main=get(app,MAIN)?;let mini=get(app,MINI)?;let panel=get(app,PANEL)?;
 // Exercise the real packaged frontend at two logical widths, in both locales/themes.
 // Clear markers from an earlier start of the same disposable fixture.
 for file in ["layout-smoke-compact.txt","layout-smoke-standard.txt","layout-smoke-error.txt","layout-smoke-mini.txt","layout-smoke-tray-panel.txt"]{let path=d.root.join(file);if path.exists(){fs::remove_file(path)?;}}
 for (pass,width,height,locale,dark) in [("compact",660.,520.,"ru",true),("standard",1000.,680.,"en",false)]{
  main.unmaximize()?;main.set_size(tauri::LogicalSize::new(width,height))?;keep_on_screen(&main,None)?;
  tokio::time::sleep(Duration::from_millis(300)).await;
  main.eval(format!("runLayoutSmoke({},{},{})",serde_json::to_string(pass)?,serde_json::to_string(locale)?,dark))?;
  let marker=d.root.join(format!("layout-smoke-{pass}.txt"));let error=d.root.join("layout-smoke-error.txt");
  let start=Instant::now();
  loop{if error.is_file(){bail!("Layout smoke {pass}: {}",fs::read_to_string(error)?);}if marker.is_file(){break;}if start.elapsed()>Duration::from_secs(22){bail!("Layout smoke {pass} did not complete");}tokio::time::sleep(Duration::from_millis(100)).await;}
 }
 for (width,height) in [(640u32,460.),(660,520.),(760,520.),(900,600.),(1000,680.)]{
  let marker=d.root.join(format!("rail-smoke-{width}.txt"));if marker.exists(){fs::remove_file(&marker)?;}
  main.set_size(tauri::LogicalSize::new(width as f64,height))?;keep_on_screen(&main,None)?;tokio::time::sleep(Duration::from_millis(300)).await;
  main.eval(format!("runRailSmoke({width})"))?;wait_for(||{let error=d.root.join("layout-smoke-error.txt");if error.is_file(){bail!("Rail layout: {}",fs::read_to_string(error)?);}Ok(marker.is_file())}).await?;
 }
 main.set_size(tauri::LogicalSize::new(1000.,680.))?;keep_on_screen(&main,None)?;
 anyhow::ensure!(d.onboarding_done.load(Ordering::Acquire)&&setup_completed(&d.root),"Onboarding completion was not persisted");
 click(&main,"window-maximize")?;wait_for(||Ok(main.is_maximized()?)).await?;
 main.eval("(async()=>{for(let i=0;i<30;i++){const b=document.getElementById('window-maximize');if(b&&!b.disabled){b.click();return}await new Promise(r=>setTimeout(r,80))}})()")?;wait_for(||Ok(!main.is_maximized()?)).await?;
 click(&main,"window-minimize")?;wait_for(||Ok(main.is_minimized()?)).await?;show_main(app)?;wait_for(||Ok(main.is_visible()?&&!main.is_minimized()?)).await?;
 if d.config(&d.snapshot()?).close_to_tray{click(&main,"window-close")?;wait_for(||Ok(!main.is_visible()?)).await?;show_main(app)?;wait_for(||Ok(main.is_visible()?)).await?;}

 for cycle in 0..3{
  click(&main,"main-mini")?;wait_for(||Ok(mini.is_visible()?&&!main.is_visible()?)).await?;
  if cycle==0{mini.eval("runAuxLayoutSmoke()")?;wait_for(||{if d.root.join("layout-smoke-error.txt").is_file(){bail!("Mini layout: {}",fs::read_to_string(d.root.join("layout-smoke-error.txt"))?);}Ok(d.root.join("layout-smoke-mini.txt").is_file())}).await?;}
  if cycle==0{set_mini_passthrough(app,d,true)?;set_mini_passthrough(app,d,true)?;anyhow::ensure!(d.mini_passthrough.load(Ordering::Acquire),"Mini click-through not enabled");panel_near(app,500,500,520)?;wait_for(||Ok(panel.is_visible()?)).await?;panel.eval("(async()=>{for(let i=0;i<20;i++){await poll(true);const b=document.getElementById('tray-passthrough');if(S?.miniPassthrough&&b&&!b.disabled){b.click();return}await new Promise(r=>setTimeout(r,150))}})()")?;wait_for(||Ok(!d.mini_passthrough.load(Ordering::Acquire))).await?;panel.hide()?;}
  let before=mini.outer_position()?;mini.set_position(PhysicalPosition::new(before.x-5,before.y+5))?;
  tokio::time::sleep(Duration::from_millis(180)).await;
  click(&mini,"mini-open")?;wait_for(||Ok(main.is_visible()?&&!mini.is_visible()?)).await?;
  panel_near(app,500,500,520)?;wait_for(||Ok(panel.is_visible()?)).await?;
  if cycle==0{panel.eval("runAuxLayoutSmoke()")?;wait_for(||{if d.root.join("layout-smoke-error.txt").is_file(){bail!("Tray layout: {}",fs::read_to_string(d.root.join("layout-smoke-error.txt"))?);}Ok(d.root.join("layout-smoke-tray-panel.txt").is_file())}).await?;}
  click(&panel,"tray-hide")?;wait_for(||Ok(!main.is_visible()?&&!mini.is_visible()?&&!panel.is_visible()?)).await?;
  show_main(app)?;wait_for(||Ok(main.is_visible()?)).await?;
  fs::write(d.root.join("native-shell-smoke-phase.txt"),format!("{}",cycle+1))?;
 }
 anyhow::ensure!(load_position(&d.root.join("widget-position.json")).is_some(),"Mini position not persisted");
 fs::write(d.root.join("gui-smoke-ok"),"compact RU/dark and standard EN/light layout passes; native maximize/minimize/restore; onboarding persisted; three Tauri frontend button cycles; moved mini; native click-through and tray recovery; tray panel; restore")?;
 click(&main,"main-mini")?;wait_for(||Ok(mini.is_visible()?&&!main.is_visible()?)).await?;
 click(&mini,"mini-quit")?;Ok(())
}
#[allow(clippy::too_many_arguments)]
pub fn run(config:Config,root:PathBuf,portable:PathBuf,cache:PathBuf,lock:fs::File,autostart:bool,post_update:Option<String>,require_intent:bool,smoke:bool,relocated:bool,legacy_data:bool)->Result<()>{
 let interrupted=post_update.is_none()&&replace_app::interrupted(&root);
 let controller=SupervisorClient::connect_or_launch(root.clone())?;
 let onboarding_done=setup_completed(&root);
 let d=Arc::new(Desktop{controller,initial:config,root,portable,_lock:lock,ready:AtomicU8::new(0),tray:AtomicBool::new(false),mini_passthrough:AtomicBool::new(false),quitting:AtomicBool::new(false),drafts:AtomicBool::new(false),onboarding_done:AtomicBool::new(onboarding_done),transition:tokio::sync::Mutex::new(()),tray_anchor:Mutex::new(None),preview:Mutex::new(None),save_inflight:Mutex::new(None),router_installing:AtomicBool::new(false),source_operation:AtomicBool::new(false),source_review:Mutex::new(None),router_review:Mutex::new(None),router_inventory:Mutex::new(std::collections::BTreeMap::new()),autostart,post_update,require_intent,interrupted,smoke,relocated,legacy_data});
 let setup=d.clone();
 let app=tauri::Builder::default().manage(d.clone()).invoke_handler(tauri::generate_handler![request]).setup(move|app|{
  let main=window(app,MAIN,&cache,true,1000.,680.)?;
  if let Ok(bytes)=fs::read(setup.root.join("window.json")){if bytes.len()<1024{if let Ok(b)=serde_json::from_slice::<[f64;4]>(&bytes){if b.iter().all(|v|v.is_finite())&&(640.0..5000.0).contains(&b[2])&&(460.0..5000.0).contains(&b[3]){let _=main.set_size(tauri::LogicalSize::new(b[2],b[3]));let _=main.set_position(tauri::LogicalPosition::new(b[0],b[1]));let _=keep_on_screen(&main,None);}}}}
  install_events(&main,&setup);
  let mini=window(app,MINI,&cache,false,390.,140.)?;let _=mini.set_always_on_top(setup.initial.widget_always_on_top);let _=keep_on_screen(&mini,load_position(&setup.root.join("widget-position.json")));install_events(&mini,&setup);
  let panel=window(app,PANEL,&cache,false,340.,390.)?;install_events(&panel,&setup);
  let icon=app.default_window_icon().cloned().unwrap_or_else(||tauri::image::Image::new_owned(icon_rgba(),32,32));
  let locale=if setup.initial.locale=="system"{mcp_tunnel_deck::platform::system_locale()}else{setup.initial.locale.clone()};
  let catalog=Catalog::load_portable(&locale,&setup.portable,&setup.root).or_else(|_|Catalog::builtin("en"))?;
  let open=MenuItem::with_id(app,"td-open",catalog.get("open_window"),true,None::<&str>)?;
  let widget=MenuItem::with_id(app,"td-widget",catalog.get("toggle_widget"),true,None::<&str>)?;
  let recover=MenuItem::with_id(app,"td-recover",catalog.get("mini_interactive_ui"),true,None::<&str>)?;
  let start=MenuItem::with_id(app,"td-start",catalog.get("start_all"),true,None::<&str>)?;
  let stop=MenuItem::with_id(app,"td-stop",catalog.get("stop_all"),true,None::<&str>)?;
  let restart=MenuItem::with_id(app,"td-restart",catalog.get("restart_all"),true,None::<&str>)?;
  let exit=MenuItem::with_id(app,"td-exit",catalog.get("exit"),true,None::<&str>)?;
  let sep1=PredefinedMenuItem::separator(app)?;let sep2=PredefinedMenuItem::separator(app)?;
  let menu=Menu::with_items(app,&[&open,&widget,&recover,&sep1,&start,&stop,&restart,&sep2,&exit])?;
  match TrayIconBuilder::with_id("tunneldeck").icon(icon).tooltip("TunnelDeck").menu(&menu).show_menu_on_left_click(false).on_menu_event(|app,event|{
   let id=event.id().as_ref().to_string();let app=app.clone();let d=app.state::<Shared>().inner().clone();
   tauri::async_runtime::spawn(async move{
    match id.as_str(){
     "td-stop"=>{let _=d.send(Action::StopAll);},
     "td-start"|"td-restart"=>{if d.snapshot().is_ok_and(|s|!s.startup_pending&&!s.updates.busy){let _=d.send(if id=="td-start"{Action::StartAll}else{Action::RestartAll});}},
     "td-exit"=>{let _serial=d.transition.lock().await;if show_main(&app).is_ok(){if let Ok(w)=get(&app,MAIN){let _=w.eval("document.getElementById('main-quit')?.click()");}}},
     "td-open"|"td-widget"|"td-recover"=>{let _serial=d.transition.lock().await;let result=match id.as_str(){"td-open"=>show_main(&app),"td-widget"=>toggle_mini(&app,&d),_=>reset_mini_passthrough(&app,&d)};if let Err(e)=result{let _=fs::write(d.root.join("native-shell-error.txt"),format!("Tray command: {e:#}"));}},
     _=>{}
    }
   });
  }).on_tray_icon_event(|tray,event|{
   if let TrayIconEvent::Click{button:MouseButton::Left,button_state:MouseButtonState::Up,rect,position,..}=event{
    let app=tray.app_handle().clone();// TrayIconEvent reports physical coordinates on Windows. Do not apply a second DPI multiplier.
    let size=rect.size.to_physical::<u32>(1.);let pos=rect.position.to_physical::<i32>(1.);let cursor=PhysicalPosition::new(position.x.round() as i32,position.y.round() as i32);
    let anchor=if size.width==0||size.height==0||(cursor.x-pos.x-size.width as i32/2).abs()>200||(cursor.y-pos.y-size.height as i32/2).abs()>200{[cursor.x,cursor.y,0,0]}else{[pos.x,pos.y,size.width as i32,size.height as i32]};
    tauri::async_runtime::spawn(async move{let d=app.state::<Shared>().inner().clone();let _serial=d.transition.lock().await;if d.ready.load(Ordering::Acquire)&4!=0{if let Err(e)=show_tray_panel(&app,anchor){let _=fs::write(d.root.join("native-shell-error.txt"),format!("Tray placement: {e:#}"));}}else{let _=show_main(&app);}});
   }
  }).build(app){Ok(_)=>{setup.tray.store(true,Ordering::Release);},Err(e)=>{let _=fs::write(setup.root.join("native-shell-error.txt"),format!("Tray initialization: {e}"));}}
  monitor(app.handle().clone(),setup.clone());Ok(())
 }).build(tauri::generate_context!())?;
 app.run(move|app,event|if let RunEvent::ExitRequested{api,..}=event{if !d.controller.stopped.load(Ordering::Acquire){api.prevent_exit();begin_exit(app,&d,false);}});
 Ok(())
}
fn icon_rgba()->Vec<u8>{let mut out=Vec::with_capacity(4096);for y in 0..32{for x in 0..32{let edge=(3..=28).contains(&x)&&(3..=28).contains(&y);let line=((7..=24).contains(&x)&&matches!(y,9|10|21|22))||((9..=22).contains(&y)&&matches!(x,7|8|23|24))||((13..=18).contains(&x)&&(14..=17).contains(&y));let v=if line{235}else{35};out.extend([v,v,v,if edge{255}else{0}]);}}out}
#[cfg(test)]mod tests{use super::*;
 #[test]fn snapshot_read_waits_for_inflight_publication(){
  let snapshot=Mutex::new(Snapshot::default());let mut publishing=snapshot.lock().unwrap();
  std::thread::scope(|scope|{
   let(started,ready)=std::sync::mpsc::channel();let(done,result)=std::sync::mpsc::channel();let shared=&snapshot;
   scope.spawn(move||{started.send(()).unwrap();done.send(read_runtime_snapshot(shared).map(|s|s.config_revision).unwrap()).unwrap();});
   ready.recv().unwrap();let premature=result.recv_timeout(Duration::from_millis(50));
   publishing.config_revision=7;drop(publishing);
   assert!(matches!(premature,Err(std::sync::mpsc::RecvTimeoutError::Timeout)));
   assert_eq!(result.recv_timeout(Duration::from_secs(2)).unwrap(),7);
  });
 }
 #[test]fn tray_popup_fits_each_edge_and_negative_monitor(){
  let m=[-1920,0,1920,1080];let size=[360,390];
  for (anchor,work) in [([-50,1040,24,24],[-1920,0,1920,1040]),([-50,5,24,24],[-1920,40,1920,1040]),([-1915,500,24,24],[-1880,0,1880,1080]),([-35,500,24,24],[-1920,0,1880,1080]),([-50,1070,24,10],m)]{
   let [x,y]=tray_popup_position(anchor,m,work,size,12);assert!(x>=work[0]+12&&y>=work[1]+12);assert!(x+360<=work[0]+work[2]-12&&y+390<=work[1]+work[3]-12);
  }
  assert_eq!(tray_popup_position([-50,1040,24,24],m,[-1920,0,1920,1040],size,8)[1],642);
  assert_eq!(tray_popup_position([-50,5,24,24],m,[-1920,40,1920,1040],size,12)[1],52);
  assert_eq!(tray_popup_position([-1915,500,24,24],m,[-1880,0,1880,1080],size,12)[0],-1868);
  assert_eq!(tray_popup_position([-35,500,24,24],m,[-1920,0,1880,1080],size,12)[0],-412);
  assert_eq!(tray_popup_position([-50,1070,24,10],m,m,size,16)[1],664);
 }
 #[test]fn negative_monitor_coordinates(){assert_eq!(clamp_axis(-1500,350,-1920,1920,12),-1500);assert_eq!(clamp_axis(-2500,350,-1920,1920,12),-1908);}
 #[test]fn mini_snapshot_does_not_expose_config(){let v=view(&Snapshot::default(),&Config::default(),false);assert!(v.get("config").is_none());assert!(v.get("records").is_none());}
}

#[cfg(test)]
#[test]fn onboarding_requires_explicit_persistent_marker(){let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("onboarding-v1");assert!(!setup_completed(tmp.path()));fs::write(&path,b"bad").unwrap();assert!(!setup_completed(tmp.path()));mcp_tunnel_deck::config::atomic_write(&path,b"done").unwrap();assert!(setup_completed(tmp.path()));assert_eq!(setup_outcome(tmp.path()),Some("done"));mcp_tunnel_deck::config::atomic_write(&path,b"skip").unwrap();assert_eq!(setup_outcome(tmp.path()),Some("skip"));}
