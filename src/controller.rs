//! UI-independent runtime; network, discovery and downloads never block the UI thread.
use crate::{config::{Config,LaunchMode},discovery,gate::{Gate,HttpsIpProvider,ObservedAt,Authorization},supervisor::{State,Supervisor},vault::{DpapiVault,SecretProvider},relay::{Job,Queue},relay_service::RelayRuntime,tunnel,updates,platform,event_log::{Event,EventLog}};
use std::{collections::{BTreeMap,BTreeSet},path::{Path,PathBuf},sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
use tokio::sync::mpsc;
use anyhow::Context;
use crate::mcp_health::{self,Key as ProbeKey,Record as ProbeRecord};
use crate::web_confirmation::{self,Consumer,StaleReason,Store as WebStore};
#[derive(Clone,Debug,serde::Serialize,serde::Deserialize)]
pub struct Entry{pub id:String,pub name:String,pub endpoint:String,pub mode:LaunchMode,pub state:State,pub desired:bool,pub pid:Option<u32>,pub reachable:Option<bool>,pub mcp_status:Option<discovery::ProbeStatus>,pub tunnel_ready:Option<bool>,pub provider:Option<crate::tunnel_provider::Kind>,pub detail:String,pub failures:u32}
#[derive(Clone,Debug,Default,serde::Serialize,serde::Deserialize)]
pub struct RelayView{pub enabled:bool,pub desired:bool,pub alive:bool,pub paused:bool,pub jobs:Vec<Job>,pub error:String}
#[derive(Clone,Debug,Default,serde::Serialize,serde::Deserialize)]
pub struct UpdateView{pub latest_client:Option<updates::Release>,pub latest_app:Option<updates::Release>,pub version:String,pub message:String,pub client_message:String,pub busy:bool,pub staged:bool,pub staged_version:String,pub exit_for_update:bool}
#[derive(Clone,Debug,serde::Serialize,serde::Deserialize)]
pub struct Snapshot{
    pub refresh_notices:Vec<crate::refresh_tools::Notice>,pub refresh_error:String,
    pub entries:Vec<Entry>,#[serde(with="crate::supervisor_ipc::map_entries")]pub mcp_records:BTreeMap<ProbeKey,ProbeRecord>,pub mcp_pending:Vec<ProbeKey>,#[serde(with="crate::supervisor_ipc::map_entries")]pub remote_records:BTreeMap<(String,String),(discovery::ProbeStatus,std::time::SystemTime)>,pub remote_pending:Option<(String,String)>,pub web_confirmations:Option<WebStore>,pub web_confirmation_error:String,pub gate:Gate,pub message:String,pub relay:RelayView,pub updates:UpdateView,
    pub found:Vec<discovery::Found>,pub scanning:bool,pub scan_done:usize,pub scan_total:usize,pub scan_cancelled:bool,pub inspector:Option<discovery::ServerInfo>,pub inspector_status:Option<discovery::ProbeStatus>,pub inspector_endpoint:String,pub events:Vec<Event>,
    pub doctor_busy:bool,pub doctor_profile:String,pub doctor_result:String,pub doctor_ok:Option<bool>,pub doctor_revision:u64,pub startup_pending:bool,pub config_revision:u64,pub apply_id:String,pub apply_error:String,pub saved_config:Option<Config>,pub docker_status:String,pub docker_inventory:Option<crate::recommended::DockerInventory>,pub docker_probe:Option<crate::recommended::DockerProbe>,pub docker_probe_busy:bool,pub docker_probe_error:String,pub handoff_busy:bool,pub handoff_result:Option<String>,pub handoff_error:String,pub handoff_owner:String,pub runner_active:Option<String>,pub runner_message:String,pub runner_pause_requested:bool,
}
impl Default for Snapshot{fn default()->Self{Self{refresh_notices:vec![],refresh_error:String::new(),entries:vec![],mcp_records:BTreeMap::new(),mcp_pending:vec![],remote_records:BTreeMap::new(),remote_pending:None,web_confirmations:None,web_confirmation_error:String::new(),gate:Gate::Disabled,message:String::new(),relay:RelayView::default(),updates:UpdateView::default(),found:vec![],scanning:false,scan_done:0,scan_total:0,scan_cancelled:false,inspector:None,inspector_status:None,inspector_endpoint:String::new(),events:vec![],doctor_busy:false,doctor_profile:String::new(),doctor_result:String::new(),doctor_ok:None,doctor_revision:0,startup_pending:false,config_revision:0,apply_id:String::new(),apply_error:String::new(),saved_config:None,docker_status:String::new(),docker_inventory:None,docker_probe:None,docker_probe_busy:false,docker_probe_error:String::new(),handoff_busy:false,handoff_result:None,handoff_error:String::new(),handoff_owner:String::new(),runner_active:None,runner_message:String::new(),runner_pause_requested:false}}}
#[derive(serde::Serialize,serde::Deserialize)]
pub enum Action{Start(String),Stop(String),StopPair(String),#[serde(skip)]RetireDirect{direct:String,shared:String,consumer:Consumer,revision:u64,reply:tokio::sync::oneshot::Sender<Result<(),String>>},Restart(String),StartAll,StopAll,RestartAll,Apply(Config,u64),ApplyReviewed(Config,u64,ApplyImpact,String),TestMcp(crate::config::Profile,bool),DraftKeys(Vec<(String,ProbeKey)>),TestRemote(String,String),SecretChanged(String),ConfirmWeb(String,Consumer,bool,u64),AcknowledgeTools(String,String),RelayStart,RelayStop,RelayPause(bool),#[serde(skip)]RelaySchedule(String,String,String,i64,u64,tokio::sync::oneshot::Sender<Result<Job,String>>),RelayCancel(String),RelayResolve(String),Scan,ScanScope(discovery::ScanScope),ScanLan(discovery::LanInterface,Vec<String>),CancelScan,Inspect(String),InspectLan(discovery::LanInterface,String),InspectProfile(String),DockerInventory,DockerProbe(String),Summarize(String,crate::handoff_backend::Settings,String),StartRunner(String,crate::runner::Settings),PauseRunner(bool),StopRunner,Doctor(String),CheckClient,CheckClientVersion,InstallClient,CheckApp,StageApp,ApplyStaged,ResumeStartup(Option<Vec<String>>),DiscardUpdateIntent,ExportDiagnostics,Shutdown}

#[derive(Clone,Copy,Debug)]struct Reading{ok:bool,status:Option<discovery::ProbeStatus>,at:ObservedAt}
impl Reading{
 fn now(ok:bool)->Self{Self{ok,status:None,at:ObservedAt::now()}}
 fn mcp(status:discovery::ProbeStatus)->Self{Self{ok:status==discovery::ProbeStatus::Reachable,status:Some(status),at:ObservedAt::now()}}
 fn fresh(self)->Option<bool>{
  if !self.at.fresh(Duration::from_secs(60)){return None;}
  match self.status{Some(discovery::ProbeStatus::AuthRequired|discovery::ProbeStatus::AuthFailed|discovery::ProbeStatus::NonMcp|discovery::ProbeStatus::Unsupported|discovery::ProbeStatus::Unknown)=>None,_=>Some(self.ok)}
 }
 fn probe_status(self)->Option<discovery::ProbeStatus>{if self.at.fresh(Duration::from_secs(60)){self.status}else{None}}
}
fn launch_gate(enabled:bool,gate:&Gate,at:Option<ObservedAt>)->Gate{
    if !enabled{Gate::Disabled}else if at.is_some_and(|t|t.fresh(Duration::from_secs(4))){gate.clone()}else{Gate::Unavailable}
}
fn reading(map:&BTreeMap<String,Reading>,id:&str)->Option<bool>{map.get(id).copied().and_then(Reading::fresh)}
enum ResultEvent{
    RemoteCheck(u64,(String,String),discovery::ProbeStatus),McpCheck(u64,ProbeKey,discovery::ProbeStatus,Option<crate::refresh_tools::Tools>),Gate(Gate,ObservedAt,u64,u64),Health(BTreeMap<String,Reading>,BTreeMap<String,Reading>,u64),Scan(u64,anyhow::Result<Vec<discovery::Found>>),ScanProgress(u64,usize,usize,Option<discovery::Found>),
    Inspect(u64,String,discovery::ProbeStatus,Option<discovery::ServerInfo>),DockerInventory(anyhow::Result<crate::recommended::DockerInventory>),DockerProbe(u64,anyhow::Result<crate::recommended::DockerProbe>),Summary(anyhow::Result<String>),Runner(u64,anyhow::Result<crate::runner::RunState>),Doctor(u64,anyhow::Result<String>),
    ClientCheck(anyhow::Result<updates::Release>),Version(anyhow::Result<String>),
    ClientInstall(anyhow::Result<String>),AppCheck(anyhow::Result<updates::Release>),AppStage(anyhow::Result<(String,PathBuf,String)>),
}
pub struct Controller{pub tx:mpsc::UnboundedSender<Action>,pub snapshot:Arc<Mutex<Snapshot>>,pub stopped:Arc<AtomicBool>,thread:Option<std::thread::JoinHandle<()>>}
impl Controller{
    pub fn launch(config:Config,root:PathBuf,defer_start:bool)->anyhow::Result<Self>{Self::launch_with_storage(config,root,defer_start,true)}
    pub fn launch_with_storage(config:Config,root:PathBuf,defer_start:bool,app_updates:bool)->anyhow::Result<Self>{
        let runtime=tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        let(tx,rx)=mpsc::unbounded_channel();let snapshot=Arc::new(Mutex::new(Snapshot{startup_pending:defer_start,..Snapshot::default()}));let target=snapshot.clone();
        let stopped=Arc::new(AtomicBool::new(false));let done=stopped.clone();
        let thread=std::thread::Builder::new().name("tunneldeck-runtime".into()).spawn(move||{runtime.block_on(run(config,root,rx,target,defer_start,app_updates));runtime.shutdown_timeout(Duration::from_secs(2));done.store(true,Ordering::Release);})?;
        Ok(Self{tx,snapshot,stopped,thread:Some(thread)})
    }
}
impl Drop for Controller{fn drop(&mut self){let _=self.tx.send(Action::Shutdown);if let Some(t)=self.thread.take(){let _=t.join();}}}
async fn make_supervisors(config:&Config,portable:&Path,root:&Path,vault:&dyn SecretProvider)->(BTreeMap<String,Supervisor>,BTreeMap<String,crate::lan_forwarder::Forwarder>){
    let mut all=BTreeMap::new();let mut forwards=BTreeMap::new();
    for p in &config.profiles{
        let prepared=async{
            if p.router.is_some(){crate::router::prepare(p,root,vault).await}
            else if p.tunnel.is_none()&&p.mode==LaunchMode::Direct&&!p.browser_watch&&Path::new(&p.executable).is_absolute(){crate::updates::verify_managed_binary(root,Path::new(&p.executable))?;if p.args.get(1).map(String::as_str)==Some("--listen"){if let Some(script)=p.args.first().map(Path::new).filter(|p|p.is_absolute()){crate::updates::verify_managed_binary(root,script)?;}}tunnel::prepare(p,&config.tunnel_client,portable)}
            else if p.origin!=discovery::Origin::Local&&p.mode==LaunchMode::Direct{
                let b=p.tunnel.as_ref().ok_or_else(||anyhow::anyhow!("LAN process management is not supported"))?;
                let forward=crate::lan_forwarder::Forwarder::start(p,vault).await?;
                let prepared=if b.provider.is_default(){tunnel::prepare_openai_route(p,&config.tunnel_client,portable,Some(forward.url()))?}
                else if b.provider==crate::tunnel_provider::Kind::Custom{
                    let mut guarded=p.clone();guarded.endpoint=forward.url().into();
                    let mut prepared=tunnel::prepare(&guarded,&config.tunnel_client,portable)?;prepared.endpoint=p.endpoint.clone();prepared
                }else{tunnel::prepare(p,&config.tunnel_client,portable)?};
                forwards.insert(p.id.clone(),forward);
                Ok(prepared)
            }else{tunnel::prepare(p,&config.tunnel_client,portable)}
        }.await;
        let s=match prepared{Ok(p)=>Supervisor::new(p),Err(e)=>Supervisor::invalid(p.clone(),format!("{e:#}"))};all.insert(p.id.clone(),s);
    }
    (all,forwards)
}
async fn drain_forwarders(forwards:&mut BTreeMap<String,crate::lan_forwarder::Forwarder>){for (_,forward) in std::mem::take(forwards){forward.close().await;}}
fn sync_forwarders(forwards:&BTreeMap<String,crate::lan_forwarder::Forwarder>,all:&BTreeMap<String,Supervisor>,authorization:Authorization){
    for (id,forward) in forwards{
        let active=all.get(id).is_some_and(|s|s.desired&&s.pid().is_some()&&s.state==State::Running);
        forward.set_authorization(if active{authorization}else{Authorization::Blocked});
    }
}
fn request_with_dependencies(id:&str,all:&mut BTreeMap<String,Supervisor>){
    fn recurse(id:&str,all:&mut BTreeMap<String,Supervisor>,seen:&mut BTreeSet<String>){
        if !seen.insert(id.to_owned()){return;}let Some(s)=all.get(id)else{return;};let dependencies=s.profile.depends_on.clone();
        for dep in dependencies{recurse(&dep,all,seen);}
        if let Some(s)=all.get_mut(id){if !s.desired{s.request_start();}}
    }
    recurse(id,all,&mut BTreeSet::new());
}
/// Manual stop is a durable in-memory intent: stop dependent profiles before their prerequisite.
fn migration_routes<'a>(config:&'a Config,direct:&str,shared:&str)->anyhow::Result<(&'a crate::config::Profile,&'a crate::config::Profile,&'a crate::config::Profile)>{
 anyhow::ensure!(direct!=shared,"Choose separate direct and shared tunnels");
 let old=config.profiles.iter().find(|p|p.id==direct&&p.tunnel.is_some()&&p.mode==LaunchMode::Direct).context("Choose an owned direct tunnel")?;
 let new=config.profiles.iter().find(|p|p.id==shared&&p.tunnel.is_some()&&p.mode==LaunchMode::Direct).context("Choose an owned shared tunnel")?;
 let router=config.profiles.iter().find(|p|new.depends_on.contains(&p.id)&&p.router.is_some()).context("Shared tunnel must depend on a router")?;
 let plan=router.router.as_ref().context("Router missing")?;
 anyhow::ensure!(old.depends_on.len()==1&&plan.sources.iter().any(|s|old.depends_on.contains(&s.selection.profile_id)),"Direct source is not included in the shared route");
 anyhow::ensure!(new.endpoint_url()?==router.endpoint_url()?&&new.probe_auth_secret==router.probe_auth_secret,"Shared tunnel endpoint does not match router");
 anyhow::ensure!(!config.profiles.iter().any(|p|p.depends_on.contains(&old.id)),"Other profiles still depend on this direct tunnel");
 Ok((old,new,router))
}
fn pair_stop_order(id:&str,config:&Config)->Vec<String>{
 let mut affected=BTreeSet::new();if let Some(p)=config.profiles.iter().find(|p|p.id==id&&p.tunnel.is_some()){affected.extend(dependent_stop_order(id,config));for dep in &p.depends_on{if config.profiles.iter().any(|d|d.id==*dep&&d.tunnel.is_none()&&d.stop_with_tunnel){affected.extend(dependent_stop_order(dep,config));}}}config.start_order().unwrap_or_default().into_iter().rev().filter(|k|affected.contains(k)).collect()
}
fn dependent_stop_order(id:&str,config:&Config)->Vec<String>{
    let mut affected=BTreeSet::from([id.to_owned()]);
    let order=config.start_order().unwrap_or_default();
    for key in &order{
        if config.profiles.iter().find(|p|p.id==*key).is_some_and(|p|p.depends_on.iter().any(|d|affected.contains(d))){affected.insert(key.clone());}
    }
    order.into_iter().rev().filter(|key|affected.contains(key)).collect()
}
async fn stop_owned_order(ids:impl IntoIterator<Item=String>,all:&mut BTreeMap<String,Supervisor>){let mut children=Vec::new();for id in ids{if let Some(child)=all.get_mut(&id).and_then(Supervisor::begin_stop){children.push(child);}}futures_util::future::join_all(children.into_iter().map(|mut child|async move{let _=tokio::time::timeout(Duration::from_secs(5),child.wait_root()).await;})).await;}
async fn stop_dependents(id:&str,config:&Config,all:&mut BTreeMap<String,Supervisor>){stop_owned_order(dependent_stop_order(id,config),all).await;}
async fn occupied(endpoint:&str)->bool{
    let Ok(url)=discovery::validate_endpoint(endpoint)else{return false;};let Some(host)=url.host_str()else{return false;};let Some(port)=url.port_or_known_default()else{return false;};
    matches!(tokio::time::timeout(Duration::from_millis(300),tokio::net::TcpStream::connect((host.trim_matches(['[',']']),port))).await,Ok(Ok(_)))
}
async fn stop_relay(relay:&mut Option<RelayRuntime>){if let Some(runtime)=relay.take(){runtime.stop().await;}}
/// Display and startup preferences do not change managed launch identity or IP policy.
fn display_only(previous:&Config,next:&Config)->bool{
 let mut allowed=previous.clone();allowed.locale=next.locale.clone();allowed.dark=next.dark;allowed.widget_always_on_top=next.widget_always_on_top;allowed.widget_controls_on_hover=next.widget_controls_on_hover;allowed.widget_show_title=next.widget_show_title;allowed.widget_show_indicator=next.widget_show_indicator;allowed.sidebar_collapsed=next.sidebar_collapsed;allowed.sidebar_hover_expand=next.sidebar_hover_expand;allowed.close_to_tray=next.close_to_tray;allowed.start_with_windows=next.start_with_windows;allowed.mcp_checks=next.mcp_checks.clone();allowed.provider_executables=next.provider_executables.clone();for p in &mut allowed.profiles{if let Some(n)=next.profiles.iter().find(|n|n.id==p.id){live_profile_fields(p,n);}}
 match (serde_json::to_value(allowed),serde_json::to_value(next)){(Ok(a),Ok(b))=>a==b,_=>false}
}
#[derive(Clone,Debug,Default,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyImpact{pub restart:BTreeSet<String>,pub stop:BTreeSet<String>,pub monitor:BTreeSet<String>,pub relay:bool,pub ip:bool}
fn same_json<T:serde::Serialize>(a:&T,b:&T)->bool{serde_json::to_value(a).ok()==serde_json::to_value(b).ok()}
fn live_profile_fields(target:&mut crate::config::Profile,next:&crate::config::Profile){
 target.name=next.name.clone();target.auto_start=next.auto_start;target.restart=next.restart;target.stop_with_tunnel=next.stop_with_tunnel;target.startup_grace_seconds=next.startup_grace_seconds;
 if let (Some(a),Some(b))=(&mut target.tunnel,&next.tunnel){a.remote_url=b.remote_url.clone();a.remote_probe_secret=b.remote_probe_secret.clone();}
}
fn rebuild_ids(old:&Config,next:&Config)->BTreeSet<String>{
 let client_changed=!same_json(&old.tunnel_client,&next.tunnel_client);
 let ip_changed=!same_json(&old.ip,&next.ip);
 let mut ids=BTreeSet::new();
 for p in &old.profiles{
  match next.profiles.iter().find(|n|n.id==p.id){
   None=>{ids.insert(p.id.clone());},
   Some(n)=>{let mut comparison=p.clone();live_profile_fields(&mut comparison,n);
    if !same_json(&comparison,n)||(ip_changed&&n.router.is_some())||(client_changed&&n.mode==LaunchMode::Direct&&n.tunnel.as_ref().is_some_and(|t|t.provider.is_default())){ids.insert(p.id.clone());}
   }
  }
 }
 // A changed prerequisite may temporarily invalidate a dependent's connection, not its own prerequisites.
 loop{let count=ids.len();for p in old.profiles.iter().chain(&next.profiles){if p.depends_on.iter().any(|id|ids.contains(id))||p.router.as_ref().is_some_and(|r|r.sources.iter().any(|s|ids.contains(&s.selection.profile_id))){ids.insert(p.id.clone());}}if ids.len()==count{break;}}
 for p in &next.profiles{if !old.profiles.iter().any(|o|o.id==p.id){ids.insert(p.id.clone());}}
 ids
}
fn impact_for(old:&Config,next:&Config,active:impl Fn(&str)->bool,relay_active:bool)->ApplyImpact{
 let ids=rebuild_ids(old,next);let mut impact=ApplyImpact::default();
 for p in &old.profiles{if p.mode==LaunchMode::Observe||!active(&p.id)||!ids.contains(&p.id){continue;}
  let n=next.profiles.iter().find(|n|n.id==p.id);
  if p.browser_watch{impact.monitor.insert(p.id.clone());}
  else if n.is_none_or(|n|n.mode==LaunchMode::Observe){impact.stop.insert(p.id.clone());}
  else{impact.restart.insert(p.id.clone());}
 }
 impact.relay=relay_active&&(old.relay_enabled!=next.relay_enabled||!same_json(&old.relay,&next.relay));
 impact.ip=!same_json(&old.ip,&next.ip)&&(relay_active||old.profiles.iter().any(|p|p.mode!=LaunchMode::Observe&&active(&p.id)));
 impact
}
pub fn preview_apply(old:&Config,next:&Config,s:&Snapshot)->ApplyImpact{
 impact_for(old,next,|id|s.entries.iter().find(|e|e.id==id).is_some_and(|e|e.desired||e.pid.is_some()&&!old.profiles.iter().any(|p|p.id==id&&p.browser_watch)),s.relay.desired||s.relay.alive)
}

fn client_install_allowed(config:&Config,all:&BTreeMap<String,Supervisor>)->bool{
 !config.profiles.iter().any(|p|p.tunnel.as_ref().is_some_and(|t|t.provider.is_default())&&p.mode==LaunchMode::Direct&&all.get(&p.id).is_some_and(|s|s.desired||s.pid().is_some()))
}
fn save_config(previous:&Config,next:&Config,root:&Path)->anyhow::Result<()>{
    next.validate()?;
    let changed=previous.start_with_windows!=next.start_with_windows;
    let exe=std::env::current_exe()?;
    if changed{platform::set_startup(next.start_with_windows,&exe)?;}
    if let Err(e)=crate::hybrid_history::record(previous,next,root).and_then(|_|next.save(&root.join("config.json"))){if changed{let _=platform::set_startup(previous.start_with_windows,&exe);}return Err(e);}
    Ok(())
}
async fn inspect_profile(profile:&crate::config::Profile,root:&std::path::Path,metadata:bool)->(discovery::ProbeStatus,Option<discovery::ServerInfo>){
    if profile.probe_auth_secret.is_empty(){return discovery::probe_origin(&profile.endpoint,profile.origin,profile.lan_authorized,metadata,None).await;}
    let vault=DpapiVault::new(root.join("secrets"));
    let Ok(token)=vault.get(&profile.probe_auth_secret)else{return (discovery::ProbeStatus::AuthRequired,None);};
    let Ok(token)=std::str::from_utf8(&token)else{return (discovery::ProbeStatus::AuthRequired,None);};
    discovery::probe_origin(&profile.endpoint,profile.origin,profile.lan_authorized,metadata,Some(token)).await
}
async fn tcp_origin(p:&crate::config::Profile)->bool{
    // Remote sources use explicitly requested MCP checks with pinned public DNS, not raw periodic DNS/TCP probes.
    if p.origin==discovery::Origin::Remote{return false;}
    let Ok(url)=p.endpoint_url()else{return false;};
    let Some(host)=url.host_str()else{return false;};let Some(port)=url.port_or_known_default()else{return false;};
    matches!(tokio::time::timeout(Duration::from_millis(500),tokio::net::TcpStream::connect((host.trim_matches(['[',']']),port))).await,Ok(Ok(_)))
}
/// Operational checks only: no MCP initialization, metadata or tools.
async fn health_batch(config:Config,needed:BTreeSet<String>)->(BTreeMap<String,Reading>,BTreeMap<String,Reading>){
    let limit=Arc::new(tokio::sync::Semaphore::new(8));
    let mut tasks=tokio::task::JoinSet::new();
    for p in config.profiles{if p.endpoint.is_empty(){continue;}let needed=needed.contains(&p.id);if !needed&&p.tunnel.is_none(){continue;}let limit=limit.clone();tasks.spawn(async move{
        let _permit=limit.acquire_owned().await.ok()?;
        let tcp=if needed&&p.origin!=discovery::Origin::Remote{Some(Reading::now(tcp_origin(&p).await))}else{None};
        let ready=match p.tunnel{Some(t)=>Some(Reading::now(tunnel::health(&t).await.unwrap_or(false))),None=>None};
        Some((p.id,tcp,ready))
    });}
    let mut health=BTreeMap::new();let mut tunnels=BTreeMap::new();
    while let Some(Ok(result))=tasks.join_next().await{if let Some((id,tcp,ready))=result{if let Some(v)=tcp{health.insert(id.clone(),v);}if let Some(v)=ready{tunnels.insert(id,v);}}}
    (health,tunnels)
}
fn related(config:&Config,id:&str)->BTreeSet<String>{
    let mut ids=BTreeSet::from([id.to_owned()]);
    for key in config.start_order().unwrap_or_default().into_iter().rev(){if ids.contains(&key){if let Some(p)=config.profiles.iter().find(|p|p.id==key){ids.extend(p.depends_on.iter().cloned());}}}
    ids
}
fn enqueue_profiles(queue:&mut mcp_health::Queue,config:&Config,ids:Option<&BTreeSet<String>>,after_start:bool){
    if !config.mcp_checks.enabled{return;}
    for p in &config.profiles{if ids.is_none_or(|ids|ids.contains(&p.id)){queue.enqueue(p,false,after_start);}}
}
fn config_checks(queue:&mut mcp_health::Queue,previous:&Config,next:&Config,draft_checks:&BTreeMap<String,ProbeKey>){
    if !next.mcp_checks.enabled{return;}
    for p in &next.profiles{
        let old=previous.profiles.iter().find(|v|v.id==p.id);
        let endpoint_changed=old.and_then(ProbeKey::of)!=ProbeKey::of(p);
        let relevant_changed=old.map(|v|{let mut old=v.clone();old.name=p.name.clone();serde_json::to_value(old).ok()!=serde_json::to_value(p).ok()}).unwrap_or(true);
        let already_checked=endpoint_changed&&ProbeKey::of(p).as_ref()==draft_checks.get(&p.id)&&draft_checks.contains_key(&p.id);
        if !already_checked&&(endpoint_changed||(next.mcp_checks.on_config&&relevant_changed)){queue.enqueue(p,false,false);}
    }
}
fn persist_web(store:&Option<WebStore>,path:&Path,error:&mut String){if let Some(store)=store{*error=store.save(path).err().map(|e|e.to_string()).unwrap_or_default();}}
fn safe_while_starting(action:&Action)->bool{matches!(action,Action::Shutdown|Action::DraftKeys(_)|Action::ResumeStartup(_)|Action::DiscardUpdateIntent|Action::ExportDiagnostics|Action::Scan|Action::ScanScope(_)|Action::ScanLan(..)|Action::CancelScan|Action::Inspect(_)|Action::InspectLan(..)|Action::InspectProfile(_)|Action::StopAll|Action::Stop(_)|Action::StopPair(_)|Action::StopRunner|Action::RelayStop)}
fn permitted_storage_action(app_updates:bool,action:&Option<Action>)->bool{app_updates||!matches!(action,Some(Action::StageApp|Action::ApplyStaged|Action::DiscardUpdateIntent))}
async fn run(mut config:Config,root:PathBuf,mut rx:mpsc::UnboundedReceiver<Action>,shared:Arc<Mutex<Snapshot>>,defer_start:bool,app_updates:bool){
    let mut startup_pending=defer_start;
    let mut resume_cancelled=false;
    let portable=root.parent().unwrap_or(&root).to_path_buf();
    let vault=DpapiVault::new(root.join("secrets"));let (mut all,mut forwards)=make_supervisors(&config,&portable,&root,&vault).await;
    if !defer_start{let initial:Vec<_>=config.profiles.iter().filter(|p|p.auto_start).map(|p|p.id.clone()).collect();for id in initial{request_with_dependencies(&id,&mut all);}}
    let db_path=root.join("relay.sqlite3");let mut relay_snapshot_at:Option<Instant>=None;let mut relay_snapshot=(false,Vec::<Job>::new());
    let mut relay:Option<RelayRuntime>=None;let mut relay_desired=config.relay_enabled&&!defer_start;let mut relay_error=String::new();
    let mut tick=tokio::time::interval(Duration::from_secs(1));tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let(mut health,mut tunnel_health)=(BTreeMap::new(),BTreeMap::new());
    let mut draft_checks=BTreeMap::new();let mut draft_keys:BTreeMap<String,ProbeKey>=BTreeMap::new();let mut checks=mcp_health::Queue::default();let mut check_clock=mcp_health::Clock::default();let mut check_task:Option<tokio::task::JoinHandle<()>>=None;let mut check_epoch=0_u64;
    let mut remote_records:BTreeMap<(String,String),(discovery::ProbeStatus,std::time::SystemTime)>=BTreeMap::new();let mut remote_pending:Option<(String,String)>=None;let mut remote_epoch=0_u64;let mut remote_task:Option<tokio::task::JoinHandle<()>>=None;
    let mut network_hint=Some(mcp_health::route_hint(&config.profiles));let mut network_at:Option<Instant>=None;
    let refresh_path=root.join("tool-snapshots.json");
    let (mut refresh_store,mut refresh_error)=match crate::refresh_tools::Store::load(&refresh_path){Ok(mut s)=>{let error=if s.reconcile(&config){s.save(&refresh_path).err().map(|e|e.to_string()).unwrap_or_default()}else{String::new()};(Some(s),error)},Err(e)=>(None,e.to_string())};
    let web_path=root.join("web-confirmations.json");
    let (mut web,mut web_error)=match WebStore::load(&web_path){Ok(mut s)=>{let changed=s.reconcile(&config)|s.mark(None,StaleReason::AppRestart);let error=if changed{s.save(&web_path).err().map(|e|e.to_string()).unwrap_or_default()}else{String::new()};(Some(s),error)},Err(e)=>(None,e.to_string())};
    if !defer_start&&config.mcp_checks.on_startup{enqueue_profiles(&mut checks,&config,None,false);}
    let mut message=if defer_start{"Waiting for update verification or interruption acknowledgement".into()}else{String::new()};let mut gate=if config.ip.enabled{Gate::Unavailable}else{Gate::Disabled};
    let mut gate_time:Option<ObservedAt>=None;let mut running_gate_time:Option<ObservedAt>=None;let mut gate_pending=false;let mut gate_epoch=0_u64;let mut health_pending=false;let mut health_time:Option<Instant>=None;
    let mut generation=0_u64;let mut config_revision=0_u64;let mut apply_id=String::new();let mut apply_error=String::new();
    let(results_tx,mut results_rx)=mpsc::unbounded_channel::<ResultEvent>();
    let mut update=UpdateView::default();let mut staged:Option<(String,PathBuf,String)>=None;
    let mut found=vec![];let mut scanning=false;let mut scan_done=0;let mut scan_total=0;let mut scan_cancelled=false;let mut scan_epoch=0_u64;let mut scan_task:Option<tokio::task::JoinHandle<()>>=None;let mut inspector=None;let mut inspector_status=None;let mut inspector_endpoint=String::new();let mut inspect_epoch=0_u64;let mut inspect_task:Option<tokio::task::JoinHandle<()>>=None;let mut docker_status=String::new();let mut docker_pending=false;let mut docker_inventory=None;let mut docker_probe=None;let mut docker_probe_busy=false;let mut docker_probe_error=String::new();let mut docker_probe_epoch=0_u64;let mut docker_probe_task:Option<tokio::task::JoinHandle<()>>=None;let mut handoff_busy=false;let mut handoff_result=None;let mut handoff_error=String::new();let mut handoff_owner=String::new();let mut runner_active:Option<String>=None;let mut runner_message=match crate::runner::reconcile(&root){Ok(0)=>String::new(),Ok(n)=>format!("{n} interrupted runner(s) require review"),Err(_)=>"Runner recovery data needs review; no automatic replay".into()};let mut runner_control=crate::runner::RunControl::default();let mut runner_epoch=0_u64;let mut runner_task:Option<tokio::task::JoinHandle<()>>=None;
    let mut doctor_task:Option<tokio::task::JoinHandle<()>>=None;let mut doctor_epoch=0_u64;let mut doctor_profile=String::new();let mut doctor_result=String::new();let mut doctor_ok=None;let mut doctor_revision=0_u64;
    let mut events=EventLog::new(&portable.join("logs"));let mut previous_states=BTreeMap::new();
    loop{
        tokio::select!{
            action=rx.recv()=>{
                if !permitted_storage_action(app_updates,&action){update.message="Manual application update required for relocated storage".into();}else{
                match &action{Some(Action::Stop(id)|Action::Restart(id))=>{for key in dependent_stop_order(id,&config){if let Some(f)=forwards.get(&key){f.set_enabled(false);}}},Some(Action::StopPair(id))=>{for key in pair_stop_order(id,&config){if let Some(f)=forwards.get(&key){f.set_enabled(false);}}},Some(Action::StopAll|Action::RestartAll|Action::ApplyStaged|Action::Shutdown)|None=>{for f in forwards.values(){f.set_enabled(false);}},_=>{}}
                match action{
                    Some(a) if (startup_pending||update.exit_for_update)&&!safe_while_starting(&a)&&!matches!(&a,Action::ApplyReviewed(..)|Action::Apply(..)|Action::RelaySchedule(..)|Action::ConfirmWeb(..))=>{message="Startup is held until the update transaction is resolved".into();},
                    Some(Action::Start(id))=>{if !update.busy{let ids=related(&config,&id);for p in &config.profiles{if ids.contains(&p.id)&&!p.endpoint.is_empty(){checks.enqueue(p,true,false);}}request_with_dependencies(&id,&mut all);if config.ip.enabled{gate_time=None;gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);}}},
                    Some(Action::StartAll)=>{if !update.busy{let needed:BTreeSet<_>=config.profiles.iter().filter(|p|p.mode!=LaunchMode::Observe).flat_map(|p|related(&config,&p.id)).collect();for p in &config.profiles{if needed.contains(&p.id)&&!p.endpoint.is_empty(){checks.enqueue(p,true,false);}}let ids:Vec<_>=all.keys().cloned().collect();for id in ids{request_with_dependencies(&id,&mut all);}relay_desired=config.relay_enabled;relay_error.clear();if config.ip.enabled{gate_time=None;gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);}}}
                    Some(Action::Stop(id))=>{if startup_pending{resume_cancelled=true;}stop_dependents(&id,&config,&mut all).await;},
                    Some(Action::RetireDirect{direct,shared,consumer,revision,reply})=>{
                        let result: anyhow::Result<()> = async{
                         anyhow::ensure!(revision==config_revision&&!startup_pending&&!update.busy&&!update.exit_for_update,"Configuration or runtime changed; review migration again");
                         let (old,new,router)=migration_routes(&config,&direct,&shared)?;
                         anyhow::ensure!(all.get(&new.id).is_some_and(|s|s.desired&&s.pid().is_some()&&s.state==State::Running)&&all.get(&router.id).is_some_and(|s|s.desired&&s.pid().is_some()&&s.state==State::Running),"Start the shared router and tunnel first");
                         anyhow::ensure!(reading(&tunnel_health,&new.id)==Some(true)&&checks.fresh_success(new)&&checks.fresh_success(router),"Verify the shared MCP and provider readiness first");
                         anyhow::ensure!(!config.ip.enabled||launch_gate(true,&gate,gate_time).permits_start(),"IP guard blocks migration");
                         let confirmed=web.as_ref().and_then(|w|w.get(&new.id,consumer)).is_some_and(|m|m.stale.is_none()&&std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).is_ok_and(|now|now.as_secs().checked_sub(m.confirmed_at).is_some_and(|age|age<=600)));
                         anyhow::ensure!(confirmed,"Confirm the working shared route in the selected web client within the last ten minutes");
                         let mut next=config.clone();next.profiles.iter_mut().find(|p|p.id==old.id).context("Direct tunnel missing")?.auto_start=false;
                         save_config(&config,&next,&root)?;
                         for key in dependent_stop_order(&direct,&config){if let Some(f)=forwards.get(&key){f.set_enabled(false);}}
                         stop_dependents(&direct,&config,&mut all).await;
                         if let Some(s)=all.get_mut(&direct){s.profile.auto_start=false;}
                         config=next;config_revision=config_revision.wrapping_add(1);apply_id.clear();apply_error.clear();
                         message="Old direct tunnel stopped; configuration retained for rollback".into();
                         Ok(())
                        }.await;
                        let _=reply.send(result.map_err(|e|e.to_string()));
                    },
                    Some(Action::StopPair(id))=>{if startup_pending{resume_cancelled=true;}for key in pair_stop_order(&id,&config){if let Some(s)=all.get_mut(&key){if s.profile.browser_watch&&s.profile.stop_with_tunnel{if let Err(e)=s.explicit_browser_stop().await{message=format!("BrowserOS stop failed: {e}");}}else{s.stop().await;}}}},
                    Some(Action::Restart(id))=>{if !update.busy{let ids=related(&config,&id);for p in &config.profiles{if ids.contains(&p.id)&&!p.endpoint.is_empty(){checks.enqueue(p,true,true);}}if let Some(s)=all.get_mut(&id){if s.profile.browser_watch{if let Err(e)=s.explicit_browser_stop().await{message=format!("BrowserOS restart failed: {e}");continue;}}else{s.stop().await;}}request_with_dependencies(&id,&mut all);if config.ip.enabled{gate_time=None;gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);}}},
                    Some(Action::StopAll)=>{if let Some(r)=&relay{r.set_authorization(Authorization::Blocked);}if startup_pending{resume_cancelled=true;}if let Some(task)=doctor_task.take(){task.abort();let _=task.await;doctor_result="Diagnostic cancelled".into();doctor_ok=Some(false);doctor_revision=doctor_revision.wrapping_add(1);}doctor_epoch=doctor_epoch.wrapping_add(1);if let Some(task)=runner_task.take(){task.abort();let _=task.await;}if let Some(id)=runner_active.take(){let _=crate::runner::mark_uncertain(&root,&id);}runner_epoch=runner_epoch.wrapping_add(1);if let Some(task)=docker_probe_task.take(){task.abort();}docker_probe_epoch=docker_probe_epoch.wrapping_add(1);docker_probe_busy=false;relay_desired=false;stop_relay(&mut relay).await;stop_owned_order(config.start_order().unwrap_or_default().into_iter().rev(),&mut all).await;},
                    Some(Action::RestartAll)=>{if !update.busy{if config.mcp_checks.on_start{enqueue_profiles(&mut checks,&config,None,true);}if let Some(r)=&relay{r.set_authorization(Authorization::Blocked);}if let Some(task)=doctor_task.take(){task.abort();let _=task.await;doctor_result="Diagnostic cancelled".into();doctor_ok=Some(false);doctor_revision=doctor_revision.wrapping_add(1);}doctor_epoch=doctor_epoch.wrapping_add(1);if let Some(task)=runner_task.take(){task.abort();let _=task.await;}if let Some(id)=runner_active.take(){let _=crate::runner::mark_uncertain(&root,&id);}runner_epoch=runner_epoch.wrapping_add(1);if let Some(task)=docker_probe_task.take(){task.abort();}docker_probe_epoch=docker_probe_epoch.wrapping_add(1);docker_probe_busy=false;stop_relay(&mut relay).await;stop_owned_order(config.start_order().unwrap_or_default().into_iter().rev(),&mut all).await;let ids:Vec<_>=all.keys().cloned().collect();for id in ids{request_with_dependencies(&id,&mut all);}relay_desired=config.relay_enabled;relay_error.clear();if config.ip.enabled{gate_time=None;gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);}}},
                    Some(Action::RelayStart)=>{if config.relay_enabled&&!update.busy{relay_desired=true;relay_error.clear();if config.ip.enabled{gate_time=None;gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);}}},
                    Some(Action::RelayStop)=>{if let Some(r)=&relay{r.set_authorization(Authorization::Blocked);}if startup_pending{resume_cancelled=true;}relay_desired=false;stop_relay(&mut relay).await;},
                    Some(Action::RelayPause(value))=>{let result=if let Some(r)=&relay{r.pause(value)}else{Queue::open(&db_path).and_then(|q|q.set_paused(value))};if let Err(e)=result{relay_error=e.to_string();}},
                    Some(Action::RelaySchedule(kind,target,key,delay,review_revision,reply))=>{let result=if review_revision!=config_revision{Err("Configuration changed; review the scheduled task again".into())}else if update.busy||startup_pending||update.exit_for_update{Err("Runtime is busy".into())}else if let Some(r)=&relay{r.schedule_local(&kind,&target,&key,delay).map_err(|e|e.to_string())}else{Err("Start Relay before scheduling a task".into())};let _=reply.send(result);},
                    Some(Action::RelayCancel(id))=>{let result=if let Some(r)=&relay{r.cancel(&id)}else{Queue::open(&db_path).and_then(|q|q.cancel(&id))};if let Err(e)=result{relay_error=e.to_string();}},
                    Some(Action::RelayResolve(id))=>{let result=if let Some(r)=&relay{r.resolve(&id)}else{Queue::open(&db_path).and_then(|q|q.resolve(&id))};if let Err(e)=result{relay_error=e.to_string();}},
                    Some(action @ (Action::Apply(..)|Action::ApplyReviewed(..)))=>{
                        let (next,expected_revision,approved,request_id)=match action{Action::Apply(next,r)=>(next,r,ApplyImpact::default(),String::new()),Action::ApplyReviewed(next,r,impact,id)=>(next,r,impact,id),_=>unreachable!()};
                        apply_id=request_id;apply_error.clear();
                        let actual=impact_for(&config,&next,|id|all.get(id).is_some_and(|s|s.desired||s.pid().is_some()),relay_desired||relay.is_some());
                        let rebuild=rebuild_ids(&config,&next);
                        let ip_changed=!same_json(&config.ip,&next.ip);
                        let relay_changed=config.relay_enabled!=next.relay_enabled||!same_json(&config.relay,&next.relay);
                        let client_changed=!same_json(&config.tunnel_client,&next.tunnel_client);
                        let display=display_only(&config,&next);
                        let error=if expected_revision!=config_revision{Some("Configuration changed; reload before saving".to_owned())}
                        else if update.busy||startup_pending||update.exit_for_update{Some("Configuration is locked during update".into())}
                        else if let Err(e)=next.validate(){Some(format!("Configuration not saved: {e}"))}
                        else if actual!=approved{Some("Configuration impact changed; review and save again".into())}
                        else if !display&&(docker_probe_busy||runner_active.is_some()||doctor_task.is_some()||handoff_busy){Some("Finish the active diagnostic, runner or handoff before applying connection changes".into())}
                        else if relay_changed&&relay.as_ref().is_some_and(|r|!r.quiesce_if_idle().unwrap_or(false)){Some("Wait for the running Relay task before changing Relay settings".into())}
                        else{let result=save_config(&config,&next,&root);if result.is_err()&&relay_changed{if let Some(r)=&relay{r.resume_admission();}}result.err().map(|e|format!("Configuration not saved: {e}"))};
                        if let Some(error)=error{apply_error=error.clone();message=error;}
                        else{
                            // Persist first. A failed disk write must not touch any running workload.
                            let resume:BTreeSet<_>=rebuild.iter().filter(|id|all.get(*id).is_some_and(|s|s.desired)).cloned().collect();
                            let resume_relay=relay_desired&&next.relay_enabled;
                            if ip_changed{for f in forwards.values(){f.set_authorization(Authorization::Blocked);}if let Some(r)=&relay{r.set_authorization(Authorization::Blocked);}gate=if next.ip.enabled{Gate::Unavailable}else{Gate::Disabled};gate_time=None;running_gate_time=None;gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);}
                            if relay_changed{if let Some(r)=&relay{r.set_authorization(Authorization::Blocked);}stop_relay(&mut relay).await;relay_desired=resume_relay;relay_error.clear();}
                            let stop_ids:Vec<_>=config.start_order().unwrap_or_default().into_iter().rev().filter(|id|rebuild.contains(id)).collect();
                            for id in &stop_ids{if let Some(f)=forwards.get(id){f.set_enabled(false);}}
                            stop_owned_order(stop_ids.clone(),&mut all).await;
                            for id in stop_ids{
                                if let Some(f)=forwards.remove(&id){f.close().await;}
                                all.remove(&id); // Owned children only; never explicit_browser_stop.
                                health.remove(&id);tunnel_health.remove(&id);previous_states.remove(&id);
                            }
                            if config.mcp_checks!=next.mcp_checks{check_clock.reset();network_at=None;if !next.mcp_checks.enabled{draft_checks.clear();}if !next.mcp_checks.enabled&&checks.disable_auto(){if let Some(task)=check_task.take(){task.abort();}check_epoch=check_epoch.wrapping_add(1);}}
                            if !rebuild.is_empty(){
                                if let Some(task)=inspect_task.take(){task.abort();}inspect_epoch=inspect_epoch.wrapping_add(1);inspector=None;inspector_status=None;inspector_endpoint.clear();
                                for old in &config.profiles{if rebuild.contains(&old.id)&&checks.invalidate_origin(old){if let Some(task)=check_task.take(){task.abort();}check_epoch=check_epoch.wrapping_add(1);}}
                                let keys=next.profiles.iter().filter_map(ProbeKey::of).collect();if checks.retain_keys(&keys){if let Some(task)=check_task.take(){task.abort();}check_epoch=check_epoch.wrapping_add(1);}
                                config_checks(&mut checks,&config,&next,&draft_checks);draft_checks.clear();draft_keys.clear();
                                let mut delta=next.clone();delta.profiles.retain(|p|rebuild.contains(&p.id));
                                let (new,mut extra)=make_supervisors(&delta,&portable,&root,&vault).await;all.extend(new);forwards.append(&mut extra);
                                // Restore previous intent only. Do not start a previously stopped prerequisite on behalf of an edit.
                                for id in next.start_order().unwrap_or_default(){if resume.contains(&id){if let Some(s)=all.get_mut(&id){s.request_start();}}}
                                generation=generation.wrapping_add(1);health_pending=false;gate_pending=false;health_time=None;network_at=None;
                            }
                            for p in &next.profiles{if !rebuild.contains(&p.id){if let Some(s)=all.get_mut(&p.id){live_profile_fields(&mut s.profile,p);}}}
                            if web.as_mut().is_some_and(|s|s.reconcile(&next)|s.mark(Some(&rebuild),StaleReason::RuntimeChanged)){persist_web(&web,&web_path,&mut web_error);}
                            if client_changed{update.version.clear();update.client_message.clear();}
                            if let Some(store)=&mut refresh_store{if store.reconcile(&next){refresh_error=store.save(&refresh_path).err().map(|e|e.to_string()).unwrap_or_default();}}
                            let targets=crate::refresh_tools::targets(&next);for p in &next.profiles{if rebuild.contains(&p.id)&&ProbeKey::of(p).is_some_and(|k|targets.contains_key(&k)){checks.enqueue(p,true,false);}}
                            config=next;config_revision=config_revision.wrapping_add(1);message="Configuration saved".into();
                        }
                    }
                    Some(Action::TestMcp(profile,manual))=>{if manual||config.mcp_checks.enabled{if let Some(key)=ProbeKey::of(&profile){if draft_checks.len()<200||draft_checks.contains_key(&profile.id){draft_checks.insert(profile.id.clone(),key);}}checks.enqueue(&profile,manual,false);}},
                    Some(Action::DraftKeys(keys))=>{draft_keys=keys.into_iter().take(100).collect();draft_checks.retain(|id,key|draft_keys.get(id)==Some(key));let keys=config.profiles.iter().filter_map(ProbeKey::of).chain(draft_keys.values().cloned()).collect();if checks.retain_keys(&keys){if let Some(task)=check_task.take(){task.abort();}check_epoch=check_epoch.wrapping_add(1);}},
                     Some(Action::TestRemote(url,secret))=>{let secret=secret.to_ascii_lowercase();if remote_pending.is_none()&&discovery::validate_remote(&url).is_ok()&&secret.len()<=100&&secret.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){let key=(url,secret);remote_pending=Some(key.clone());remote_epoch=remote_epoch.wrapping_add(1);let epoch=remote_epoch;let tx=results_tx.clone();let root=root.clone();remote_task=Some(tokio::spawn(async move{let vault=DpapiVault::new(root.join("secrets"));let status=if key.1.is_empty(){discovery::probe_remote(&key.0,None).await}else{match vault.get(&key.1){Ok(token)=>match std::str::from_utf8(&token){Ok(value)=>discovery::probe_remote(&key.0,Some(value)).await,Err(_)=>discovery::ProbeStatus::AuthRequired},Err(_)=>discovery::ProbeStatus::AuthRequired}};let _=tx.send(ResultEvent::RemoteCheck(epoch,key,status));}));}},
                    Some(Action::AcknowledgeTools(id,fingerprint))=>{if let Some(store)=&refresh_store{let mut next=store.clone();match next.acknowledge(&id,&fingerprint).and_then(|_|next.save(&refresh_path)){Ok(())=>{refresh_store=Some(next);refresh_error.clear();},Err(e)=>refresh_error=e.to_string()}}},
                    Some(Action::ConfirmWeb(id,consumer,confirmed,review_revision))=>{if review_revision!=config_revision||startup_pending||update.busy||update.exit_for_update{web_error="Configuration changed; review web confirmation again".into();}else if let Some(store)=&web{let mut next=store.clone();match next.set(&config,&id,consumer,confirmed).and_then(|_|next.save(&web_path)){Ok(())=>{web=Some(next);web_error.clear();},Err(e)=>web_error=e.to_string()}}},
                    Some(Action::SecretChanged(id))=>{if let Some(task)=inspect_task.take(){task.abort();}inspect_epoch=inspect_epoch.wrapping_add(1);inspector=None;inspector_status=None;inspector_endpoint.clear();let id=id.to_ascii_lowercase();let generic=config.profiles.iter().filter(|p|p.args.first().is_some_and(|a|a=="--bridge")&&(p.probe_auth_secret.eq_ignore_ascii_case(&id)||p.secret_env.values().any(|r|r.eq_ignore_ascii_case(&id)))).map(|p|p.id.clone()).collect::<Vec<_>>();let source_routers=config.profiles.iter().filter(|p|p.router.as_ref().is_some_and(|r|r.sources.iter().any(|s|generic.contains(&s.selection.profile_id)))).map(|p|p.id.clone()).collect::<Vec<_>>();for key in generic.into_iter().chain(source_routers){for dep in dependent_stop_order(&key,&config){if let Some(f)=forwards.get(&dep){f.set_enabled(false);}}stop_dependents(&key,&config,&mut all).await;if let Some(s)=all.get_mut(&key){s.detail="Source credentials changed; review and explicitly start again".into();}}let routers=config.profiles.iter().filter(|p|p.router.is_some()&&p.secret_env.values().any(|r|r.eq_ignore_ascii_case(&id))).map(|p|p.id.clone()).collect::<Vec<_>>();for router in routers{for key in dependent_stop_order(&router,&config){if let Some(f)=forwards.get(&key){f.set_enabled(false);}}stop_dependents(&router,&config,&mut all).await;if let Some(p)=config.profiles.iter().find(|p|p.id==router){let replacement=match crate::router::prepare(p,&root,&vault).await{Ok(prepared)=>Supervisor::new(prepared),Err(e)=>Supervisor::invalid(p.clone(),format!("{e:#}"))};all.insert(router,replacement);}}draft_checks.retain(|_,key|key.secret_ref!=id);remote_records.retain(|key,_|key.1!=id);if remote_pending.as_ref().is_some_and(|key|key.1==id){if let Some(task)=remote_task.take(){task.abort();}remote_pending=None;remote_epoch=remote_epoch.wrapping_add(1);}let changed_routes=config.profiles.iter().filter(|p|p.tunnel.as_ref().is_some_and(|t|!t.lan_forward_secret.is_empty()&&t.lan_forward_secret.eq_ignore_ascii_case(&id))).map(|p|p.id.clone()).collect::<Vec<_>>();for key in changed_routes{if let Some(f)=forwards.remove(&key){f.set_enabled(false);}if let Some(s)=all.get_mut(&key){s.stop().await;*s=Supervisor::invalid(s.profile.clone(),"LAN route capability changed; restart TunnelDeck before starting this tunnel".into());}}let affected=web_confirmation::secret_affected(&config,&id);for key in &affected{if let Some(f)=forwards.get(key){f.set_enabled(false);if let Some(s)=all.get_mut(key){if s.desired||s.pid().is_some(){s.stop().await;s.detail="LAN credential changed; review and start again".into();}}}}if web.as_mut().is_some_and(|s|s.mark(Some(&affected),StaleReason::SecretChanged)){persist_web(&web,&web_path,&mut web_error);}if checks.invalidate_secret(&id){if let Some(task)=check_task.take(){task.abort();}check_epoch=check_epoch.wrapping_add(1);}if config.mcp_checks.enabled&&config.mcp_checks.on_config{for p in &config.profiles{if p.probe_auth_secret.eq_ignore_ascii_case(&id){checks.enqueue(p,false,false);}}}},
                    Some(action @ (Action::Scan|Action::ScanScope(_)))=>{if !scanning{let scope=match action{Action::ScanScope(s)=>s,_=>discovery::ScanScope::All};scanning=true;scan_cancelled=false;scan_done=0;scan_total=0;found.clear();scan_epoch=scan_epoch.wrapping_add(1);let epoch=scan_epoch;let tx=results_tx.clone();let endpoints=config.profiles.iter().filter(|p|p.origin==discovery::Origin::Local).map(|p|p.endpoint.clone()).collect();scan_task=Some(tokio::spawn(async move{let progress=tx.clone();let result=discovery::scan_progress(endpoints,scope,move|done,total,item|{let _=progress.send(ResultEvent::ScanProgress(epoch,done,total,item));}).await;let _=tx.send(ResultEvent::Scan(epoch,result));}));}}
                    Some(Action::ScanLan(interface,endpoints))=>{if !scanning{scanning=true;scan_cancelled=false;scan_done=0;scan_total=0;found.clear();scan_epoch=scan_epoch.wrapping_add(1);let epoch=scan_epoch;let tx=results_tx.clone();scan_task=Some(tokio::spawn(async move{let progress=tx.clone();let result=discovery::scan_lan(interface,endpoints,move|done,total,item|{let _=progress.send(ResultEvent::ScanProgress(epoch,done,total,item));}).await;let _=tx.send(ResultEvent::Scan(epoch,result));}));}}
                    Some(Action::CancelScan)=>{if let Some(task)=scan_task.take(){task.abort();scan_epoch=scan_epoch.wrapping_add(1);scanning=false;scan_cancelled=true;message="Local MCP scan cancelled".into();}}
                    Some(Action::Inspect(url))=>{if let Some(task)=inspect_task.take(){task.abort();}inspector=None;inspector_status=None;inspector_endpoint=url.clone();inspect_epoch=inspect_epoch.wrapping_add(1);let epoch=inspect_epoch;message="Inspecting MCP endpoint…".into();let tx=results_tx.clone();inspect_task=Some(tokio::spawn(async move{let (status,info)=discovery::probe_outcome(&url,true).await;let _=tx.send(ResultEvent::Inspect(epoch,url,status,info));}));}
                    Some(Action::InspectLan(interface,url))=>{if let Some(task)=inspect_task.take(){task.abort();}inspector=None;inspector_status=None;inspector_endpoint=url.clone();inspect_epoch=inspect_epoch.wrapping_add(1);let epoch=inspect_epoch;message="Inspecting authorized LAN MCP endpoint…".into();let tx=results_tx.clone();inspect_task=Some(tokio::spawn(async move{let (status,info)=discovery::probe_on_interface(&interface,&url,true).await;let _=tx.send(ResultEvent::Inspect(epoch,url,status,info));}));}
                    Some(Action::InspectProfile(id))=>{
                        if let Some(p)=config.profiles.iter().find(|p|p.id==id).cloned(){
                            if let Some(task)=inspect_task.take(){task.abort();}inspector=None;inspector_status=None;inspector_endpoint=p.endpoint.clone();inspect_epoch=inspect_epoch.wrapping_add(1);let epoch=inspect_epoch;message="Inspecting saved MCP profile…".into();let tx=results_tx.clone();let root=root.clone();
                            inspect_task=Some(tokio::spawn(async move{let (status,info)=inspect_profile(&p,&root,true).await;let _=tx.send(ResultEvent::Inspect(epoch,p.endpoint,status,info));}));
                        }
                    },
                    Some(Action::DockerInventory)=>{if !docker_pending{docker_pending=true;docker_inventory=None;docker_status="Checking Docker MCP profiles…".into();let tx=results_tx.clone();tokio::spawn(async move{let _=tx.send(ResultEvent::DockerInventory(crate::recommended::docker_inventory().await));});}},
                    Some(Action::DockerProbe(id))=>{
                        let known=docker_inventory.as_ref().map(|v:&crate::recommended::DockerInventory|v.profiles.iter().any(|p|p.id==id)).unwrap_or(false);
                        if !known{docker_probe_error="Refresh Docker inventory and choose a known profile".into();}
                        else if !docker_probe_busy&&!update.busy{
                            docker_probe_busy=true;docker_probe=None;docker_probe_error.clear();docker_probe_epoch=docker_probe_epoch.wrapping_add(1);
                            let epoch=docker_probe_epoch;let tx=results_tx.clone();let policy=config.ip.clone();
                            docker_probe_task=Some(tokio::spawn(async move{
                                let gate=policy.check(&HttpsIpProvider::new(policy.lookup_url.clone())).await;
                                let result=if gate.permits_start(){crate::recommended::probe_docker_profile(&id).await}else{Err(anyhow::anyhow!("IP guard blocked the local Gateway probe"))};
                                let _=tx.send(ResultEvent::DockerProbe(epoch,result));
                            }));
                        }
                    },
                    Some(Action::Summarize(owner,settings,input))=>{
                        if !handoff_busy&&!update.busy{handoff_busy=true;handoff_owner=owner;handoff_result=None;handoff_error.clear();let tx=results_tx.clone();let root=root.clone();
                            tokio::spawn(async move{
                                let result=async{
                                    use crate::handoff_backend::Provider;
                                    let key=if matches!(settings.provider,Provider::OpenAi|Provider::DeepSeek){Some(DpapiVault::new(root.join("secrets")).get(&settings.secret_ref).map_err(|_|anyhow::anyhow!("Provider secret unavailable"))?)}else{None};
                                    let text=match &key{Some(k)=>Some(std::str::from_utf8(k)?),None=>None};
                                    crate::handoff_backend::summarize(&settings,&input,text).await
                                }.await;
                                let _=tx.send(ResultEvent::Summary(result));
                            });
                        }
                    },
                    Some(Action::StartRunner(id,settings))=>{
                        if runner_active.is_none()&&!update.busy{
                            runner_epoch=runner_epoch.wrapping_add(1);let epoch=runner_epoch;runner_active=Some(id.clone());runner_message="Runner requested".into();runner_control=crate::runner::RunControl::default();let control=runner_control.clone();
                            let root=root.clone();let policy=config.ip.clone();let tx=results_tx.clone();
                            runner_task=Some(tokio::spawn(async move{let result=crate::runner::run_controlled(root,id,settings,policy,control).await;let _=tx.send(ResultEvent::Runner(epoch,result));}));
                        }
                    },
                    Some(Action::PauseRunner(value))=>{if runner_active.is_some(){runner_control.pause(value);runner_message=if value{"Pause requested at the next safe dispatch boundary"}else{"Runner boundary resumed"}.into();}},
                    Some(Action::StopRunner)=>{if let Some(task)=runner_task.take(){task.abort();let _=task.await;}if let Some(id)=runner_active.take(){let _=crate::runner::mark_uncertain(&root,&id);}runner_epoch=runner_epoch.wrapping_add(1);runner_message="Runner stopped; verify uncertain work before restarting".into();},
                    Some(Action::Doctor(id))=>{
                        if doctor_task.is_some()||update.busy{message="Finish the current diagnostic or update first".into();}
                        else if let Some(s)=all.get(&id){
                            doctor_profile=id.clone();doctor_result.clear();doctor_ok=None;
                            if s.profile.tunnel.is_none()||s.profile.mode==LaunchMode::Observe{doctor_result="Doctor requires managed tunnel launch profile".into();doctor_ok=Some(false);doctor_revision=doctor_revision.wrapping_add(1);message=doctor_result.clone();continue;}
                            if s.profile.origin!=discovery::Origin::Local&&s.profile.tunnel.as_ref().is_some_and(|t|t.provider.is_default())&&s.pid().is_none(){message="Start the LAN tunnel before OpenAI doctor; Test MCP checks the LAN origin independently".into();doctor_result=message.clone();doctor_ok=Some(false);doctor_revision=doctor_revision.wrapping_add(1);continue;}
                            let p=s.profile.clone();let tx=results_tx.clone();let root=root.clone();let policy=config.ip.clone();doctor_epoch=doctor_epoch.wrapping_add(1);let epoch=doctor_epoch;
                            message="Running provider diagnostics…".into();
                            doctor_task=Some(tokio::spawn(async move{
                                let gate=policy.check(&HttpsIpProvider::new(policy.lookup_url.clone())).await;
                                let result=if gate.permits_start(){let v=DpapiVault::new(root.join("secrets"));tunnel::doctor(&p,&v).await}else{Err(anyhow::anyhow!("IP guard blocks doctor subprocess"))};
                                let _=tx.send(ResultEvent::Doctor(epoch,result));
                            }));
                        }
                    }
                    Some(Action::CheckClient)=>{if !update.busy{update.busy=true;update.latest_client=None;update.client_message.clear();let tx=results_tx.clone();tokio::spawn(async move{let _=tx.send(ResultEvent::ClientCheck(updates::latest(updates::CLIENT_REPO,None).await.and_then(|r|{updates::verified_asset(&r,updates::CLIENT_REPO)?;Ok(r)})));});}}
                    Some(Action::CheckClientVersion)=>{if !update.busy{update.busy=true;update.version.clear();update.client_message.clear();let tx=results_tx.clone();let path=config.tunnel_client.binary(&portable);tokio::spawn(async move{let r=match path{Ok(p)=>tunnel::version(&p).await,Err(e)=>Err(e)};let _=tx.send(ResultEvent::Version(r));});}}
                    Some(Action::InstallClient)=>{
                        if !update.busy&&client_install_allowed(&config,&all)&&!docker_probe_busy&&runner_active.is_none()&&doctor_task.is_none()&&!handoff_busy{
                            if let Some(release)=update.latest_client.clone(){update.busy=true;update.client_message.clear();let tx=results_tx.clone();let portable=portable.clone();tokio::spawn(async move{let result=updates::install_client(&portable,&release).await.map(|_|release.tag_name);let _=tx.send(ResultEvent::ClientInstall(result));});}else{update.client_message="Check client releases before installation".into();}
                        }else{update.client_message="Stop managed OpenAI tunnels and active diagnostic/runner jobs before installing the client".into();}
                    }
                    Some(Action::CheckApp)=>{if !update.busy{update.busy=true;update.message.clear();staged=None;update.staged=false;update.staged_version.clear();update.latest_app=None;let tx=results_tx.clone();tokio::spawn(async move{
                        let result=updates::latest(updates::APP_REPO,None).await;
                        let _=tx.send(ResultEvent::AppCheck(result));
                    });}}
                    Some(Action::StageApp)=>{if !update.busy{if let Some(release)=update.latest_app.clone(){update.busy=true;staged=None;update.staged=false;update.staged_version.clear();let tx=results_tx.clone();let portable=portable.clone();tokio::spawn(async move{
                        let result=async{let (path,digest)=updates::stage_app(&portable,&release,None).await?;Ok((release.tag_name,path,digest))}.await;
                        let _=tx.send(ResultEvent::AppStage(result));
                    });}}}
                    Some(Action::ApplyStaged)=>{
                        // Do not interrupt a scheduled tool dispatch or active runner. Only owned processes are stopped.
                        if !update.busy&&!crate::replace_app::interrupted(&root)&&!scanning&&!relay_desired&&relay.is_none()&&!docker_probe_busy&&runner_active.is_none()&&!handoff_busy&&doctor_task.is_none(){
                            if let Some((version,path,digest))=&staged{
                                if update.latest_app.as_ref().map(|r|&r.tag_name)!=Some(version){update.message="Stage the current selected release again".into();continue;}
                                let desired=all.values().filter(|s|s.profile.mode!=LaunchMode::Observe&&(s.desired||s.pid().is_some())).map(|s|s.profile.id.clone()).collect::<Vec<_>>();
                                match crate::update_resume::Plan::create(&root,&config,desired.clone(),digest).and_then(|p|{p.save(&root)?;Ok(p)}){
                                    Ok(plan)=>{
                                        update.busy=true;
                                        stop_owned_order(config.start_order().unwrap_or_default().into_iter().rev(),&mut all).await;
                                        match crate::replace_app::spawn_helper(&portable,path,digest,&plan.nonce){
                                            Ok(())=>{update.exit_for_update=true;update.message="Restarting verified update".into();},
                                            Err(e)=>{let _=crate::update_resume::discard(&root);update.busy=false;for id in desired{request_with_dependencies(&id,&mut all);}gate_time=None;gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);update.message=format!("Update cancelled: {e}");}
                                        }
                                    },
                                    Err(e)=>update.message=e.to_string()
                                }
                            }
                        }else{update.message="Stop Relay and finish active runner, inspection or handoff tasks before updating".into();}
                    }
                    Some(Action::ResumeStartup(ids))=>{
                        if !startup_pending||update.exit_for_update||crate::replace_app::interrupted(&root)||crate::replace_app::helper_active(&root){message="Resume request rejected: update is not resolved".into();continue;}
                        startup_pending=false;
                        if config.mcp_checks.on_startup{enqueue_profiles(&mut checks,&config,None,false);}
                        if resume_cancelled{message="Update verified; automatic startup cancelled by user".into();continue;}
                        message=if ids.is_some(){"Update verified; requested profiles will start through the IP gate".into()}else{String::new()};
                        let defaults=ids.is_none();let ids=ids.unwrap_or_else(||config.profiles.iter().filter(|p|p.auto_start).map(|p|p.id.clone()).collect());
                        for id in ids{request_with_dependencies(&id,&mut all);}
                        if defaults{relay_desired=config.relay_enabled;}
                        gate_time=None;gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);
                    }
                    Some(Action::DiscardUpdateIntent)=>{if !update.busy&&!update.exit_for_update{message=match crate::replace_app::acknowledge_interrupted(&root){Ok(())=>{startup_pending=false;"Interrupted update intent cleared; start profiles manually".into()},Err(e)=>e.to_string()};}}

                    Some(Action::ExportDiagnostics)=>{
                        let profiles=all.values().map(|s|crate::event_log::SupportProfile{id:&s.profile.id,state:s.state,pid:s.pid(),restart_count:s.failures,mcp_status:config.profiles.iter().find(|p|p.id==s.profile.id).and_then(|p|checks.record(p)).map(|r|r.status),tunnel_ready:reading(&tunnel_health,&s.profile.id)}).collect::<Vec<_>>();let payload=crate::event_log::support_bundle(&profiles,&events.recent(),relay.is_some(),config.ip.enabled);
                        let path=root.join("diagnostics.json");message=match serde_json::to_vec_pretty(&payload).map_err(anyhow::Error::from).and_then(|bytes|crate::config::atomic_write(&path,&bytes)){Ok(())=>format!("Redacted diagnostics saved: {}",path.display()),Err(e)=>e.to_string()};
                    }
                    Some(Action::Shutdown)|None=>{if let Some(task)=scan_task.take(){task.abort();}if let Some(task)=inspect_task.take(){task.abort();}if let Some(r)=&relay{r.set_authorization(Authorization::Blocked);}if let Some(task)=doctor_task.take(){task.abort();let _=task.await;}if let Some(task)=runner_task.take(){task.abort();let _=task.await;}if let Some(id)=runner_active.take(){let _=crate::runner::mark_uncertain(&root,&id);}if let Some(task)=docker_probe_task.take(){task.abort();let _=task.await;}stop_relay(&mut relay).await;futures_util::future::join_all(all.values_mut().map(|s|s.stop())).await;drain_forwarders(&mut forwards).await;break;}
                    }
            }
            },
            result=results_rx.recv()=>{
                match result{
                    Some(ResultEvent::Gate(value,at,g,e)) if g==generation&&e==gate_epoch=>{gate=value;gate_time=Some(at);running_gate_time=Some(at);gate_pending=false;},
                    Some(ResultEvent::RemoteCheck(epoch,key,status)) if epoch==remote_epoch=>{remote_pending=None;remote_task=None;if remote_records.len()>=200&&!remote_records.contains_key(&key){if let Some(old)=remote_records.iter().min_by_key(|(_,(_,at))|*at).map(|(k,_)|k.clone()){remote_records.remove(&old);}}remote_records.insert(key,(status,std::time::SystemTime::now()));},
                    Some(ResultEvent::McpCheck(epoch,key,status,catalog)) if epoch==check_epoch=>{check_task=None;checks.finish(key.clone(),status);
                        if let (Some(catalog),Some(id),Some(store))=(catalog,crate::refresh_tools::targets(&config).get(&key),&refresh_store){let mut next=store.clone();if next.observe(id,catalog){match next.save(&refresh_path){Ok(())=>{refresh_store=Some(next);refresh_error.clear();},Err(e)=>refresh_error=e.to_string()}}}
                        if status==discovery::ProbeStatus::Reachable{for p in &config.profiles{if let Some(plan)=&p.router{let sources=plan.sources.iter().filter_map(|s|config.profiles.iter().find(|v|v.id==s.selection.profile_id)).collect::<Vec<_>>();if sources.iter().any(|v|ProbeKey::of(v).as_ref()==Some(&key))&&sources.len()==plan.sources.len()&&sources.iter().all(|v|checks.fresh_success(v)){checks.enqueue(p,false,true);}}}}
                    },
                    Some(ResultEvent::Health(h,t,g)) if g==generation=>{for p in &config.profiles{if h.get(&p.id).copied().and_then(Reading::fresh)==Some(false)&&reading(&health,&p.id)==Some(true){if checks.invalidate_origin(p){if let Some(task)=check_task.take(){task.abort();}check_epoch=check_epoch.wrapping_add(1);}}if h.get(&p.id).copied().and_then(Reading::fresh)==Some(true)&&reading(&health,&p.id)!=Some(true){checks.enqueue(p,false,false);}}health=h;tunnel_health=t;health_time=Some(Instant::now());health_pending=false;},
                    Some(ResultEvent::ScanProgress(epoch,done,total,item)) if epoch==scan_epoch&&scanning=>{scan_done=done;scan_total=total;if let Some(item)=item{found.push(item);}},
                    Some(ResultEvent::Scan(epoch,r)) if epoch==scan_epoch=>{scanning=false;scan_task=None;match r{Ok(v)=>{found=v;message=format!("{} verified MCP endpoints; {} candidates checked",found.iter().filter(|f|f.info.is_some()).count(),scan_done);},Err(e)=>message=e.to_string(),}},
                    Some(ResultEvent::Inspect(epoch,url,status,info)) if epoch==inspect_epoch=>{inspect_task=None;inspector_endpoint=url;inspector_status=Some(status);message=if let Some(v)=&info{if v.metadata_complete{"MCP handshake and metadata succeeded; tool execution not tested".into()}else{"MCP handshake succeeded; metadata incomplete or paginated".into()}}else{format!("MCP inspection: {status:?}; no successful initialize")};inspector=info;},
                    Some(ResultEvent::DockerInventory(r))=>{docker_pending=false;match r{Ok(v)=>{docker_status=format!("{} configured profile(s); runtime not verified",v.profiles.len());docker_inventory=Some(v);},Err(e)=>{docker_status=e.to_string();docker_inventory=None;}}},
                    Some(ResultEvent::DockerProbe(epoch,r)) if epoch==docker_probe_epoch=>{docker_probe_busy=false;docker_probe_task=None;match r{Ok(v)=>docker_probe=Some(v),Err(e)=>docker_probe_error=e.to_string()}},
                    Some(ResultEvent::Summary(r))=>{handoff_busy=false;match r{Ok(v)=>handoff_result=Some(v),Err(e)=>handoff_error=e.to_string()}},
                    Some(ResultEvent::Runner(epoch,r)) if epoch==runner_epoch=>{runner_active=None;runner_task=None;runner_message=match r{Ok(s)=>format!("Runner state: {}",s.status),Err(e)=>format!("Runner failed: {e}")};},
                    Some(ResultEvent::Doctor(epoch,r)) if epoch==doctor_epoch=>{doctor_task=None;doctor_ok=Some(r.is_ok());doctor_result=r.unwrap_or_else(|e|format!("Doctor failed: {e}"));doctor_revision=doctor_revision.wrapping_add(1);message=doctor_result.clone();},
                    Some(ResultEvent::ClientCheck(r))=>{update.busy=false;match r{Ok(v)=>{update.client_message=format!("Official client release {}",v.tag_name);update.latest_client=Some(v);},Err(e)=>update.client_message=e.to_string()}},
                    Some(ResultEvent::Version(r))=>{update.busy=false;match r{Ok(v)=>{update.version=v;update.client_message="Client version verified".into();},Err(e)=>{update.version.clear();update.client_message=e.to_string()}}},
                    Some(ResultEvent::ClientInstall(r))=>{update.busy=false;match r{
                        Ok(tag)=>{
                         let mut next=config.clone();next.tunnel_client.mode=tunnel::ClientMode::Managed;next.tunnel_client.managed_version=tag.clone();
                         // Only OpenAI managed tunnel supervisors depend on this client; leave local MCPs and other providers alone.
                         if !client_install_allowed(&config,&all){update.client_message="Stop managed OpenAI tunnels before activating the installed client".into();}
                         else{match save_config(&config,&next,&root){Ok(())=>{
                          if web.as_mut().is_some_and(|s|s.reconcile(&next)){persist_web(&web,&web_path,&mut web_error);}
                          let mut delta=next.clone();delta.profiles.retain(|p|p.mode==LaunchMode::Direct&&p.tunnel.as_ref().is_some_and(|t|t.provider.is_default()));
                          for p in &delta.profiles{if let Some(forward)=forwards.remove(&p.id){forward.close().await;}health.remove(&p.id);tunnel_health.remove(&p.id);}
                          let (new,mut extra)=make_supervisors(&delta,&portable,&root,&vault).await;all.extend(new);forwards.append(&mut extra);
                          config=next;generation=generation.wrapping_add(1);config_revision=config_revision.wrapping_add(1);health_pending=false;gate_pending=false;health_time=None;update.version=tag;update.client_message="Managed client installed; previous versions retained".into();
                         },Err(e)=>update.client_message=e.to_string()}}
                        },
                        Err(e)=>update.client_message=e.to_string()
                    }},
                    Some(ResultEvent::AppCheck(r))=>{update.busy=false;match r{Ok(v)=>{update.message=format!("Application release {}",v.tag_name);update.latest_app=Some(v);},Err(e)=>update.message=format!("Public release check failed: {e}")}},
                    Some(ResultEvent::AppStage(r))=>{update.busy=false;match r{Ok((tag,path,digest))=>{update.staged_version=tag.clone();staged=Some((tag,path,digest));update.staged=true;update.message="Verified replacement staged; apply to restart owned profiles (stop Relay and active jobs first)".into();},Err(e)=>update.message=e.to_string()}},
                    _=>{}
                }
            },
            _=tick.tick()=>{
                let wants_work=relay_desired||relay.is_some()||all.values().any(|s|s.desired||s.pid().is_some());
                if !config.ip.enabled{gate=Gate::Disabled;}
                else if wants_work{
                    if !running_gate_time.is_some_and(|t|t.fresh(Duration::from_secs(8))){gate=Gate::Unavailable;}
                    if !gate_pending&&!gate_time.is_some_and(|t|t.fresh(Duration::from_secs(3))){gate_pending=true;let policy=config.ip.clone();let tx=results_tx.clone();let g=generation;let e=gate_epoch;tokio::spawn(async move{let provider=HttpsIpProvider::new(policy.lookup_url.clone());let value=policy.check(&provider).await;let _=tx.send(ResultEvent::Gate(value,ObservedAt::now(),g,e));});}
                }else{gate=Gate::Unavailable;gate_time=None;running_gate_time=None;if gate_pending{gate_pending=false;gate_epoch=gate_epoch.wrapping_add(1);}}
                let authorization=Authorization::from_gate(config.ip.enabled,&gate,gate_time);
                if let Some(r)=&relay{r.set_authorization(authorization);}
                if relay.is_some()&&config.ip.stop_on_mismatch&&!gate.permits_start(){stop_relay(&mut relay).await;}
                if relay.as_ref().map(|r|!r.alive()).unwrap_or(false){stop_relay(&mut relay).await;relay_desired=false;relay_error="Relay server or worker stopped unexpectedly".into();}
                if relay_desired&&relay.is_none()&&launch_gate(config.ip.enabled,&gate,gate_time).permits_start()&&!update.busy{
                    match RelayRuntime::start_guarded(config.relay.clone(),&db_path,authorization).await{Ok(r)=>{relay=Some(r);relay_error.clear();},Err(_) if !authorization.permits()=>{relay_error="Waiting for fresh IP authorization".into();},Err(e)=>{relay_desired=false;relay_error=format!("{e:#}");}}
                }
                if check_clock.due(&config.mcp_checks){enqueue_profiles(&mut checks,&config,None,false);}
                if (!forwards.is_empty()||web.is_some()||(config.mcp_checks.enabled&&config.mcp_checks.on_network))&&network_at.is_none_or(|at|at.elapsed()>=Duration::from_secs(if forwards.is_empty(){30}else{5})){
                    let hint=mcp_health::route_hint(&config.profiles);network_at=Some(Instant::now());
                    if network_hint.as_ref().is_some_and(|old|old!=&hint){
                       let remote_routers=config.profiles.iter().filter(|p|p.router.as_ref().is_some_and(|plan|plan.sources.iter().any(|s|s.origin!=discovery::Origin::Local))||p.env.contains_key("TUNNELDECK_SSE_ORIGIN")).map(|p|p.id.clone()).collect::<Vec<_>>();
                       for id in remote_routers{for key in dependent_stop_order(&id,&config){if let Some(f)=forwards.get(&key){f.set_enabled(false);}}stop_dependents(&id,&config,&mut all).await;if let Some(s)=all.get_mut(&id){s.detail="Router source network changed; review and explicitly start again".into();}}
                       // A changed source route revokes LAN exposure; a new explicit Start is required.
                       for f in forwards.values(){f.set_enabled(false);}
                       for p in &config.profiles{if p.origin!=discovery::Origin::Local{if checks.invalidate_origin(p){if let Some(task)=check_task.take(){task.abort();}check_epoch=check_epoch.wrapping_add(1);}if let Some(s)=all.get_mut(&p.id){if s.profile.tunnel.is_some()&&(s.desired||s.pid().is_some()){s.stop().await;s.detail="LAN network changed; review the trusted network and start again".into();}}}}
                       if config.mcp_checks.on_network{enqueue_profiles(&mut checks,&config,None,false);}if web.as_mut().is_some_and(|s|s.mark(None,StaleReason::NetworkChanged)){persist_web(&web,&web_path,&mut web_error);}}
                    network_hint=Some(hint);
                }
                if !health_pending&&health_time.map(|t|t.elapsed()>=Duration::from_secs(8)).unwrap_or(true){
                    health_pending=true;let tx=results_tx.clone();let c=config.clone();let g=generation;
                    let needed=all.values().filter(|s|s.desired||s.pid().is_some()||s.profile.browser_watch).flat_map(|s|related(&config,&s.profile.id)).collect();
                    tokio::spawn(async move{let(h,t)=health_batch(c,needed).await;let _=tx.send(ResultEvent::Health(h,t,g));});
                }
                for id in config.start_order().unwrap_or_default(){
                    let Some(s)=all.get(&id)else{continue;};
                    let running=s.pid().is_some();
                    let ready=s.profile.depends_on.iter().all(|dep|all.get(dep).map(|d|{
                        let owned_ready=d.profile.mode==LaunchMode::Observe||d.profile.browser_watch&&d.runtime_pid().is_some()||(d.desired&&d.pid().is_some()&&d.state==State::Running);
                        let endpoint_ready=if d.profile.tunnel.is_some(){if running{reading(&tunnel_health,dep)!=Some(false)}else{reading(&tunnel_health,dep)==Some(true)}}
                        else if d.profile.endpoint.is_empty(){d.state==State::Running}
                        else if running{reading(&health,dep)!=Some(false)}
                        else{config.profiles.iter().find(|p|p.id==*dep).is_some_and(|p|checks.fresh_success(p))};
                        owned_ready&&endpoint_ready
                    }).unwrap_or(false))&&(s.profile.tunnel.is_none()||if running{reading(&health,&id)!=Some(false)}else{config.profiles.iter().find(|p|p.id==id).is_some_and(|p|checks.fresh_success(p))});
                    if s.desired&&!running&&s.profile.tunnel.is_some()&&launch_gate(config.ip.enabled,&gate,gate_time).permits_start(){
                         for p in &config.profiles{if (p.id==id&&p.tunnel.is_some())||s.profile.depends_on.contains(&p.id)&&p.tunnel.is_none(){checks.launch_check(p);}}
                     }
                     let check_conflict=!s.profile.browser_watch&&s.desired&&s.pid().is_none()&&!s.profile.endpoint.is_empty()&&launch_gate(config.ip.enabled,&gate,gate_time).permits_start()&&ready;
                    let collision_endpoint=s.profile.tunnel.as_ref().map(|t|t.health_url()).unwrap_or_else(||s.profile.endpoint.clone());
                    let conflict=if check_conflict{occupied(&collision_endpoint).await}else{false};
                    let s=all.get_mut(&id).expect("known supervisor");let before_pid=s.runtime_pid();if conflict{s.block_conflict();continue;}
                    let reachable=if s.profile.tunnel.is_some(){reading(&tunnel_health,&id)}else{reading(&health,&id)};
                    let start_gate=if s.pid().is_none(){launch_gate(config.ip.enabled,&gate,gate_time)}else if config.ip.enabled&&!running_gate_time.is_some_and(|t|t.fresh(Duration::from_secs(8))){Gate::Unavailable}else{gate.clone()};
                    s.tick(&start_gate,ready,config.ip.stop_on_mismatch,reachable,&vault).await;
                    if before_pid!=s.runtime_pid()&&s.profile.tunnel.is_none(){if let Some(p)=config.profiles.iter().find(|p|p.id==id){if checks.invalidate_origin(p){if let Some(task)=check_task.take(){task.abort();}check_epoch=check_epoch.wrapping_add(1);}if s.desired||s.runtime_pid().is_some(){checks.enqueue(p,false,true);}}}
                    if let Some(f)=forwards.get(&id){f.set_authorization(if s.desired&&s.pid().is_some()&&s.state==State::Running{authorization}else{Authorization::Blocked});}
                }
            }
        }
        if !startup_pending&&!update.exit_for_update&&!update.busy&&check_task.is_none(){
            if let Some((key,profile))=checks.next(){let tx=results_tx.clone();let root=root.clone();let epoch=check_epoch;
                let inventory=crate::refresh_tools::targets(&config).get(&key).and_then(|id|config.profiles.iter().find(|p|&p.id==id)).is_some_and(|p|p.router.as_ref().is_none_or(|r|r.sources.iter().all(|source|config.profiles.iter().find(|v|v.id==source.selection.profile_id).is_some_and(|v|checks.fresh_success(v)))));
                check_task=Some(tokio::spawn(async move{
                let(status,_)=inspect_profile(&profile,&root,false).await;
                let catalog=if inventory&&status==discovery::ProbeStatus::Reachable{crate::refresh_tools::probe(&profile,&root).await.ok()}else{None};
                let _=tx.send(ResultEvent::McpCheck(epoch,key,status,catalog));
            }));}
        }
        sync_forwarders(&forwards,&all,if startup_pending||update.exit_for_update{Authorization::Blocked}else{Authorization::from_gate(config.ip.enabled,&gate,gate_time)});
        // Revoke or refresh Relay leases immediately on accepted gate results and manual start rechecks, not just on the next timer tick.
        if let Some(r)=&relay{r.set_authorization(Authorization::from_gate(config.ip.enabled,&gate,gate_time));}
        let entries:Vec<_>=config.profiles.iter().filter_map(|p|all.get(&p.id).map(|s|(p,s))).map(|(p,s)|Entry{id:s.profile.id.clone(),name:s.profile.name.clone(),endpoint:s.profile.endpoint.clone(),mode:s.profile.mode.clone(),state:s.state,desired:s.desired,pid:s.runtime_pid(),reachable:checks.record(p).filter(|r|r.fresh(config.mcp_checks.stale_after())).and_then(ProbeRecord::available),mcp_status:checks.record(p).filter(|r|r.fresh(config.mcp_checks.stale_after())).map(|r|r.status),tunnel_ready:if s.profile.mode!=LaunchMode::Observe&&s.pid().is_none(){Some(false)}else{reading(&tunnel_health,&s.profile.id)},provider:s.profile.tunnel.as_ref().map(|t|t.provider),detail:s.detail.clone(),failures:s.failures}).collect();
        let mut web_runtime_changed=false;
        for e in &entries{let state=(e.state,e.pid,e.reachable,e.mcp_status,e.tunnel_ready);if previous_states.get(&e.id)!=Some(&state){if previous_states.get(&e.id).is_some_and(|old:&(State,Option<u32>,Option<bool>,Option<discovery::ProbeStatus>,Option<bool>)|old.1!=e.pid||(old.4==Some(true)&&e.tunnel_ready!=Some(true))||(old.3==Some(discovery::ProbeStatus::Reachable)&&e.mcp_status.is_some_and(|status|status!=discovery::ProbeStatus::Reachable))||(old.2==Some(true)&&e.reachable==Some(false))){let affected=web_confirmation::runtime_affected(&config,&e.id);web_runtime_changed|=web.as_mut().is_some_and(|s|s.mark(Some(&affected),StaleReason::RuntimeChanged));}if config.mcp_checks.on_start&&previous_states.get(&e.id).is_some_and(|old|old.1!=e.pid)&&(e.pid.is_some()||e.desired){enqueue_profiles(&mut checks,&config,Some(&related(&config,&e.id)),e.pid.is_some());}previous_states.insert(e.id.clone(),state);let _=events.record(&e.id,&format!("{:?}",e.state),e.pid);}}
        if web_runtime_changed{persist_web(&web,&web_path,&mut web_error);}
        if relay_snapshot_at.is_none_or(|at|at.elapsed()>=Duration::from_secs(1)){
            relay_snapshot_at=Some(Instant::now());
            let result=if let Some(r)=&relay{r.try_snapshot()}else if db_path.exists(){Queue::open_read_only(&db_path).and_then(|q|Ok(Some((q.paused()?,q.list(100)?))))}else{Ok(Some((false,vec![])))};
            match result{Ok(Some(value))=>{relay_snapshot=value;if relay_error=="Unable to read Relay queue; retained last known state"{relay_error.clear();}},Ok(None)=>{},Err(_)=>{if relay_error.is_empty(){relay_error="Unable to read Relay queue; retained last known state".into();}}}
        }
        let(paused,jobs)=relay_snapshot.clone();
        let next_snapshot=Snapshot{refresh_notices:refresh_store.as_ref().map(|s|s.notices()).unwrap_or_default(),refresh_error:refresh_error.clone(),entries,mcp_records:checks.records.clone(),mcp_pending:checks.pending(),remote_records:remote_records.clone(),remote_pending:remote_pending.clone(),web_confirmations:web.clone(),web_confirmation_error:web_error.clone(),gate:gate.clone(),message:message.clone(),relay:RelayView{enabled:config.relay_enabled,desired:relay_desired,alive:relay.as_ref().map(|r|r.alive()).unwrap_or(false),paused,jobs,error:relay_error.clone()},updates:update.clone(),found:found.clone(),scanning,scan_done,scan_total,scan_cancelled,inspector:inspector.clone(),inspector_status,inspector_endpoint:inspector_endpoint.clone(),events:events.recent(),doctor_busy:doctor_task.is_some(),doctor_profile:doctor_profile.clone(),doctor_result:doctor_result.clone(),doctor_ok,doctor_revision,startup_pending,config_revision,apply_id:apply_id.clone(),apply_error:apply_error.clone(),saved_config:Some(config.clone()),docker_status:docker_status.clone(),docker_inventory:docker_inventory.clone(),docker_probe:docker_probe.clone(),docker_probe_busy,docker_probe_error:docker_probe_error.clone(),handoff_busy,handoff_result:handoff_result.clone(),handoff_error:handoff_error.clone(),handoff_owner:handoff_owner.clone(),runner_active:runner_active.clone(),runner_message:runner_message.clone(),runner_pause_requested:runner_active.is_some()&&runner_control.paused()};if let Ok(mut snapshot)=shared.lock(){*snapshot=next_snapshot;}
    }
}

#[cfg(test)]mod startup_tests{use super::*;#[test]fn startup_fence_prevents_process_and_task_launches(){assert!(!safe_while_starting(&Action::StartAll));assert!(!safe_while_starting(&Action::RelayStart));assert!(!safe_while_starting(&Action::Apply(Config::default(),0)));assert!(!safe_while_starting(&Action::ApplyStaged));assert!(safe_while_starting(&Action::Shutdown));assert!(safe_while_starting(&Action::DiscardUpdateIntent));}}

#[cfg(test)]mod dependency_stop_tests{use super::*;#[test]fn stop_cascades_in_reverse_order(){let mut c=Config::default();c.profiles[1].depends_on=vec!["browser-neo".into()];let mut leaf=c.profiles[0].clone();leaf.id="leaf".into();leaf.endpoint.clear();leaf.depends_on=vec!["mobile-mcp".into()];c.profiles.push(leaf);assert_eq!(dependent_stop_order("browser-neo",&c),vec!["leaf","mobile-mcp","browser-neo"]);assert_eq!(dependent_stop_order("leaf",&c),vec!["leaf"]);assert!(dependent_stop_order("unknown",&c).is_empty());}}

#[cfg(test)]mod freshness_tests{use super::*;use std::time::SystemTime;#[test]fn stale_ready_is_unknown(){let mut m=BTreeMap::new();m.insert("a".into(),Reading{ok:true,status:None,at:ObservedAt{monotonic:Instant::now()-Duration::from_secs(61),wall:SystemTime::now()}});assert_eq!(reading(&m,"a"),None);m.insert("a".into(),Reading::now(false));assert_eq!(reading(&m,"a"),Some(false));}}

#[cfg(test)]mod gate_freshness_tests{use super::*;use std::time::SystemTime;
 #[test]fn delayed_or_sleep_aged_observation_never_grants_start(){let g=Gate::Allowed("203.0.113.1".parse().unwrap());let sample=ObservedAt{monotonic:Instant::now(),wall:SystemTime::now()-Duration::from_secs(10)};assert_eq!(launch_gate(true,&g,Some(sample)),Gate::Unavailable);assert_eq!(launch_gate(true,&g,None),Gate::Unavailable);assert_eq!(launch_gate(true,&g,Some(ObservedAt::now())),g);assert_eq!(launch_gate(false,&g,None),Gate::Disabled);}
 #[test]fn backwards_clock_is_not_fresh(){let sample=ObservedAt{monotonic:Instant::now(),wall:SystemTime::now()+Duration::from_secs(30)};assert!(!sample.fresh(Duration::from_secs(4)));assert_eq!((Reading{ok:true,status:None,at:sample}).fresh(),None);}
}

#[cfg(test)]mod display_settings_tests{use super::*;
 #[test]fn display_changes_do_not_rebuild_workloads(){let c=Config::default();let mut next=c.clone();next.locale="ru".into();next.dark=false;next.widget_always_on_top=false;next.close_to_tray=false;next.start_with_windows=true;assert!(display_only(&c,&next));next.profiles[0].endpoint="http://127.0.0.1:7777/mcp".into();assert!(!display_only(&c,&next));next=c.clone();next.ip.enabled=true;assert!(!display_only(&c,&next));}
}

#[cfg(all(test,windows))]mod display_runtime_tests{use super::*;
 #[test]fn changing_language_keeps_owned_process_alive(){
  let temp=tempfile::tempdir().unwrap();let root=temp.path().join("data");let mut config=Config::default();config.profiles=vec![crate::config::Profile{id:"display-fixture".into(),name:"Fixture".into(),mode:LaunchMode::Cmd,shell_command:"ping -n 30 127.0.0.1 > nul".into(),hide_console:true,auto_start:true,..Default::default()}];config.save(&root.join("config.json")).unwrap();
  let controller=Controller::launch(config.clone(),root.clone(),false).unwrap();let start=Instant::now();let pid=loop{if let Ok(s)=controller.snapshot.lock(){if let Some(pid)=s.entries.first().and_then(|e|e.pid){break pid;}}assert!(start.elapsed()<Duration::from_secs(12),"fixture did not start");std::thread::sleep(Duration::from_millis(100));};
  config.locale="ru".into();config.dark=false;controller.tx.send(Action::Apply(config,0)).unwrap();let start=Instant::now();loop{if let Ok(s)=controller.snapshot.lock(){if s.config_revision>0{assert_eq!(s.entries.first().and_then(|e|e.pid),Some(pid));assert_eq!(s.saved_config.as_ref().unwrap().locale,"ru");break;}}assert!(start.elapsed()<Duration::from_secs(8),"display save was not applied");std::thread::sleep(Duration::from_millis(100));}
  controller.tx.send(Action::StopAll).unwrap();drop(controller);
 }
}

#[cfg(test)]#[test]fn authorization_is_not_a_restartable_offline_reading(){use discovery::ProbeStatus;for status in [ProbeStatus::AuthRequired,ProbeStatus::Unsupported,ProbeStatus::Unknown]{let r=Reading::mcp(status);assert_eq!(r.fresh(),None);assert_eq!(r.probe_status(),Some(status));}assert_eq!(Reading::mcp(ProbeStatus::Unreachable).fresh(),Some(false));assert_eq!(Reading::mcp(ProbeStatus::Reachable).fresh(),Some(true));}

#[cfg(test)]#[tokio::test]async fn loopback_conflict_is_detected_without_touching_listener(){let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let endpoint=format!("http://{}/mcp",listener.local_addr().unwrap());assert!(occupied(&endpoint).await);assert!(occupied(&endpoint).await);}

#[cfg(test)]
#[test]fn fallback_storage_rejects_application_swap_before_runtime_side_effects(){
 for action in [Action::StageApp,Action::ApplyStaged,Action::DiscardUpdateIntent]{
  assert!(!permitted_storage_action(false,&Some(action)));
 }
 assert!(permitted_storage_action(true,&Some(Action::ApplyStaged)));
 assert!(permitted_storage_action(false,&Some(Action::CheckApp)));
 assert!(permitted_storage_action(false,&Some(Action::InstallClient)));
 assert!(permitted_storage_action(false,&Some(Action::Shutdown)));
}

#[cfg(test)]mod workflow_delta_tests{
 use super::*;
 #[test]fn new_local_tunnel_and_inactive_profile_change_preserve_other_supervisors(){
  let old=Config::default();let mut next=old.clone();let p=tunnel::new_binding(&next,Some("browser-neo")).unwrap();let id=p.id.clone();next.profiles.push(p);
  assert_eq!(rebuild_ids(&old,&next),BTreeSet::from([id.clone()]));
  next.profiles[1].name="Edited".into();assert_eq!(rebuild_ids(&old,&next),BTreeSet::from([id]));
  assert_eq!(impact_for(&old,&next,|_|true,false),ApplyImpact::default());
  next.ip.enabled=!next.ip.enabled;assert_eq!(impact_for(&old,&next,|_|true,true).ip,true);
 }
 #[test]fn removing_unconfigured_observation_preserves_unrelated_process(){
  let old=Config::default();let mut next=old.clone();next.profiles.retain(|p|p.id!="mobile-mcp");
  assert_eq!(rebuild_ids(&old,&next),BTreeSet::from(["mobile-mcp".to_owned()]));
  assert_eq!(impact_for(&old,&next,|_|true,false),ApplyImpact::default());
  let mut linked=old.clone();linked.profiles.push(tunnel::new_binding(&linked,Some("mobile-mcp")).unwrap());
  let mut invalid=linked.clone();invalid.profiles.retain(|p|p.id!="mobile-mcp");assert!(invalid.validate().is_err());
 }
 #[test]fn installing_client_does_not_require_stopping_local_mcp(){
  let mut c=Config::default();let mut all=c.profiles.iter().map(|p|(p.id.clone(),Supervisor::new(p.clone()))).collect::<BTreeMap<_,_>>();
  all.get_mut("mobile-mcp").unwrap().desired=true;assert!(client_install_allowed(&c,&all));
  let mut p=tunnel::new_binding(&c,Some("mobile-mcp")).unwrap();p.mode=LaunchMode::Direct;let mut s=Supervisor::new(p.clone());s.desired=true;all.insert(p.id.clone(),s);c.profiles.push(p);assert!(!client_install_allowed(&c,&all));
 }
}

#[cfg(test)]#[test]fn stop_pair_is_opt_in_and_tunnel_only_is_independent(){let mut c=Config::default();let p=tunnel::new_binding(&c,Some("mobile-mcp")).unwrap();let id=p.id.clone();c.profiles.push(p);assert_eq!(pair_stop_order(&id,&c),vec![id.clone()]);c.profiles[1].stop_with_tunnel=true;assert_eq!(pair_stop_order(&id,&c),vec![id.clone(),"mobile-mcp".to_owned()]);assert_eq!(dependent_stop_order(&id,&c),vec![id]);}

#[cfg(all(test,windows))]mod incremental_workflow_runtime_tests{
 use super::*;
 fn wait_for(c:&Controller,check:impl Fn(&Snapshot)->bool){let start=Instant::now();loop{if c.snapshot.lock().ok().is_some_and(|s|check(&s)){break;}assert!(start.elapsed()<Duration::from_secs(12),"Runtime did not reach expected state");std::thread::sleep(Duration::from_millis(100));}}
 #[test]fn adding_tunnel_and_selecting_client_keeps_unrelated_process(){
  let temp=tempfile::tempdir().unwrap();let root=temp.path().join("data");let mut cfg=Config::default();
  let p=cfg.profiles.iter_mut().find(|p|p.id=="browser-neo").unwrap();p.endpoint.clear();p.mode=LaunchMode::Cmd;p.shell_command="ping -n 55 127.0.0.1 > nul".into();p.hide_console=true;p.auto_start=true;
  cfg.save(&root.join("config.json")).unwrap();let c=Controller::launch(cfg.clone(),root,false).unwrap();
  wait_for(&c,|s|s.entries.iter().find(|e|e.id=="browser-neo").and_then(|e|e.pid).is_some());
  let pid=c.snapshot.lock().unwrap().entries.iter().find(|e|e.id=="browser-neo").unwrap().pid;
  cfg.profiles.push(tunnel::new_binding(&cfg,Some("mobile-mcp")).unwrap());
  c.tx.send(Action::Apply(cfg.clone(),0)).unwrap();wait_for(&c,|s|s.config_revision==1);
  assert_eq!(c.snapshot.lock().unwrap().entries.iter().find(|e|e.id=="browser-neo").unwrap().pid,pid);
  let mut stale=cfg.clone();stale.dark=!stale.dark;c.tx.send(Action::Apply(stale,0)).unwrap();wait_for(&c,|s|s.message.contains("Configuration changed"));assert_eq!(c.snapshot.lock().unwrap().config_revision,1);
  cfg.tunnel_client.external_exe=temp.path().join("tunnel-client.exe");c.tx.send(Action::Apply(cfg,1)).unwrap();wait_for(&c,|s|s.config_revision==2);
  assert_eq!(c.snapshot.lock().unwrap().entries.iter().find(|e|e.id=="browser-neo").unwrap().pid,pid);
  c.tx.send(Action::StopAll).unwrap();drop(c);
 }
}

#[cfg(test)]mod reviewed_apply_tests{
 use super::*;
 #[test]fn rename_and_policy_changes_do_not_rebuild(){let old=Config::default();let mut next=old.clone();next.profiles[0].name="New label".into();next.profiles[0].restart=true;next.profiles[0].auto_start=true;assert!(rebuild_ids(&old,&next).is_empty());assert_eq!(impact_for(&old,&next,|_|true,true),ApplyImpact::default());}
 #[test]fn tunnel_edit_never_restarts_its_origin(){let mut old=Config::default();let mut p=tunnel::new_binding(&old,Some("browser-neo")).unwrap();p.mode=LaunchMode::Direct;let id=p.id.clone();old.profiles.push(p);let mut next=old.clone();next.profiles.last_mut().unwrap().tunnel.as_mut().unwrap().health_port+=1;assert_eq!(rebuild_ids(&old,&next),BTreeSet::from([id.clone()]));assert_eq!(impact_for(&old,&next,|_|true,false).restart,BTreeSet::from([id]));}
 #[test]fn reset_never_stops_observed_or_external_browser(){let mut old=Config::default();old.profiles[1].mode=LaunchMode::Direct;old.profiles[1].browser_watch=true;let mut next=old.clone();next.profiles.clear();let impact=impact_for(&old,&next,|_|true,false);assert!(impact.stop.is_empty());assert!(impact.restart.is_empty());assert_eq!(impact.monitor,BTreeSet::from(["mobile-mcp".to_owned()]));}
 #[test]fn changed_prerequisite_only_affects_its_dependents(){let mut old=Config::default();old.profiles[0].mode=LaunchMode::Direct;old.profiles[1].mode=LaunchMode::Direct;let mut p=tunnel::new_binding(&old,Some("browser-neo")).unwrap();p.mode=LaunchMode::Direct;let id=p.id.clone();old.profiles.push(p);let mut next=old.clone();next.profiles[0].endpoint="http://127.0.0.1:7777/mcp".into();let impact=impact_for(&old,&next,|_|true,false);assert_eq!(impact.restart,BTreeSet::from(["browser-neo".to_owned(),id]));}
}

#[cfg(all(test,windows))]mod reviewed_apply_runtime_tests{
 use super::*;
 const WORKER_READY:&str="TUNNELDECK_TEST_APPLY_READY";
 const WORKER_ONESHOT:&str="TUNNELDECK_TEST_APPLY_ONESHOT";
 const WORKER_TEST:&str="controller::reviewed_apply_runtime_tests::reviewed_apply_worker";
 // A test-only executable fixture deliberately remains alive; no ICMP, PATH lookup,
 // or assumption that a newly spawned CMD PID means its command actually initialized.
 #[test]fn reviewed_apply_worker(){
  let Some(path)=std::env::var_os(WORKER_READY)else{return;};
  std::fs::write(path,std::process::id().to_string()).unwrap();
  if std::env::var_os(WORKER_ONESHOT).is_none(){std::thread::sleep(Duration::from_secs(120));}
 }
 fn wait(c:&Controller,p:impl Fn(&Snapshot)->bool){let started=Instant::now();loop{let s=c.snapshot.lock().unwrap();if p(&s){break;}assert!(started.elapsed()<Duration::from_secs(20),"reviewed apply did not complete: revision={}, apply_error={}, entries={:?}",s.config_revision,s.apply_error,s.entries);drop(s);std::thread::sleep(Duration::from_millis(100));}}
 fn pid(s:&Snapshot,id:&str)->Option<u32>{s.entries.iter().find(|e|e.id==id).and_then(|e|e.pid)}
 fn assert_pid(s:&Snapshot,id:&str,expected:u32){assert_eq!(pid(s,id),Some(expected),"unexpected runtime state for {id}: {:?}",s.entries);}
 #[test]fn apply_rename_and_selective_restart_preserve_unrelated_pid(){
  let temp=tempfile::tempdir().unwrap();let root=temp.path().join("data");let mut cfg=Config::default();
  use std::os::windows::process::CommandExt;
  let exe=std::env::current_exe().unwrap();let cwd=exe.parent().unwrap().to_path_buf();
  let name=exe.file_name().unwrap().to_str().unwrap();assert!(name.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.')),"unexpected Cargo test executable name");
  let command=format!(r".\{name} --exact {WORKER_TEST} --nocapture");
  let ready_probe=temp.path().join("probe.ready");
  let cmd=crate::supervisor::cmd_executable().unwrap();
  assert!(cmd.is_absolute()&&!cmd.to_string_lossy().contains('/'),"CMD executable must use native Windows separators: {cmd:?}");
  let mut probe=std::process::Command::new(cmd);
  let output=probe.args(["/d","/s","/c"]).raw_arg(format!("\"{command}\"")).current_dir(&cwd).env(WORKER_READY,&ready_probe).env(WORKER_ONESHOT,"1").output().unwrap();
  assert!(output.status.success()&&ready_probe.is_file(),"CMD fixture preflight failed: status={}, stdout={}, stderr={}",output.status,String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));
  let ready_one=temp.path().join("one.ready");let ready_two=temp.path().join("two.ready");let ready_restart=temp.path().join("one-restarted.ready");
  cfg.profiles=[("one",&ready_one),("two",&ready_two)].into_iter().map(|(id,ready)|crate::config::Profile{id:id.into(),name:id.into(),mode:LaunchMode::Cmd,shell_command:command.clone(),cwd:Some(cwd.clone()),env:BTreeMap::from([(WORKER_READY.into(),ready.to_string_lossy().into_owned())]),hide_console:true,auto_start:true,..Default::default()}).collect();
  cfg.save(&root.join("config.json")).unwrap();let c=Controller::launch(cfg.clone(),root,false).unwrap();
  wait(&c,|s|pid(s,"one").is_some()&&pid(s,"two").is_some()&&ready_one.is_file()&&ready_two.is_file());
  let (one,two)={let s=c.snapshot.lock().unwrap();(pid(&s,"one").unwrap(),pid(&s,"two").unwrap())};
  let two_worker=std::fs::read_to_string(&ready_two).unwrap();
  // Cross a real supervisor tick before editing. A transient CMD launch is not a valid fixture.
  std::thread::sleep(Duration::from_millis(1250));{let s=c.snapshot.lock().unwrap();assert_pid(&s,"one",one);assert_pid(&s,"two",two);}
  cfg.profiles[0].name="New label".into();c.tx.send(Action::Apply(cfg.clone(),0)).unwrap();
  wait(&c,|s|s.config_revision==1);{let s=c.snapshot.lock().unwrap();assert_pid(&s,"one",one);assert_pid(&s,"two",two);assert_eq!(s.entries.iter().find(|e|e.id=="one").unwrap().name,"New label");}
  cfg.profiles[0].shell_command=format!("{command} --test-threads=1");cfg.profiles[0].env.insert(WORKER_READY.into(),ready_restart.to_string_lossy().into_owned());
  c.tx.send(Action::ApplyReviewed(cfg.clone(),1,ApplyImpact::default(),"reject".into())).unwrap();
  wait(&c,|s|s.apply_id=="reject");{let s=c.snapshot.lock().unwrap();assert!(!s.apply_error.is_empty());assert_eq!(s.config_revision,1);assert_pid(&s,"one",one);assert_pid(&s,"two",two);}assert!(!ready_restart.exists());
  let approved={let s=c.snapshot.lock().unwrap();preview_apply(s.saved_config.as_ref().unwrap(),&cfg,&s)};
  assert_eq!(approved.restart,BTreeSet::from(["one".to_owned()]));
  c.tx.send(Action::ApplyReviewed(cfg,1,approved,"accepted".into())).unwrap();
  wait(&c,|s|s.config_revision==2&&pid(s,"one").is_some()&&ready_restart.is_file());
  let restarted={let s=c.snapshot.lock().unwrap();let new=pid(&s,"one").unwrap();assert_ne!(new,one);assert_pid(&s,"two",two);assert!(s.apply_error.is_empty());new};
  std::thread::sleep(Duration::from_millis(1250));{let s=c.snapshot.lock().unwrap();assert_pid(&s,"one",restarted);assert_pid(&s,"two",two);}
  assert_eq!(std::fs::read_to_string(&ready_two).unwrap(),two_worker,"unrelated worker must not be relaunched");
  c.tx.send(Action::StopAll).unwrap();drop(c);
 }
}

#[cfg(test)]mod relay_review_revision_tests{use super::*;
 #[test]fn stale_schedule_revision_rejected_before_runtime_lookup(){let temp=tempfile::tempdir().unwrap();let mut cfg=Config::default();cfg.profiles.clear();let c=Controller::launch(cfg,temp.path().join("data"),false).unwrap();let(tx,rx)=tokio::sync::oneshot::channel();c.tx.send(Action::RelaySchedule("probe".into(),"".into(),"review".into(),5,1,tx)).unwrap();let rt=tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();let result=rt.block_on(async{tokio::time::timeout(Duration::from_secs(5),rx).await.unwrap().unwrap()});assert_eq!(result.unwrap_err(),"Configuration changed; review the scheduled task again");}
}

#[cfg(test)]#[test]fn held_startup_replies_to_relay_schedule(){let d=tempfile::tempdir().unwrap();let mut cfg=Config::default();cfg.profiles.clear();let c=Controller::launch(cfg,d.path().join("data"),true).unwrap();let(tx,rx)=tokio::sync::oneshot::channel();c.tx.send(Action::RelaySchedule("probe".into(),"".into(),"held".into(),5,0,tx)).unwrap();let rt=tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();let result=rt.block_on(async{tokio::time::timeout(Duration::from_secs(5),rx).await.unwrap().unwrap()});assert_eq!(result.unwrap_err(),"Runtime is busy");}

#[cfg(test)]#[test]fn hybrid_migration_checks_exact_routes_and_ip_rebuild_is_selective(){
 use crate::{config::Profile,router::{Plan,Selection,BinaryReceipt,TAG}};
 let mut c=Config::default();
 let binary=BinaryReceipt{path:std::env::temp_dir().join("python.exe"),sha256:"a".repeat(64),tag:TAG.into()};
 let plan=Plan::build(&c,"router-test",binary,9045,"router-auth".into(),vec![Selection{profile_id:"browser-neo".into(),namespace:"browser".into(),tools:BTreeSet::from(["echo".into()]),allow_write:false}]).unwrap();
 c.profiles.push(plan.profile("router-test".into(),"Router".into()).unwrap());
 let mut old=tunnel::new_binding(&c,Some("browser-neo")).unwrap();old.id="old-tunnel".into();old.mode=LaunchMode::Direct;c.profiles.push(old);
 let mut new=tunnel::new_binding(&c,Some("router-test")).unwrap();new.id="shared-tunnel".into();new.mode=LaunchMode::Direct;c.profiles.push(new);
 assert!(migration_routes(&c,"old-tunnel","shared-tunnel").is_ok());
 c.profiles.iter_mut().find(|p|p.id=="old-tunnel").unwrap().depends_on=vec!["mobile-mcp".into()];assert!(migration_routes(&c,"old-tunnel","shared-tunnel").is_err());
 c.profiles.iter_mut().find(|p|p.id=="old-tunnel").unwrap().depends_on=vec!["browser-neo".into()];c.profiles.iter_mut().find(|p|p.id=="shared-tunnel").unwrap().endpoint="http://127.0.0.1:9999/".into();assert!(migration_routes(&c,"old-tunnel","shared-tunnel").is_err());
 c.profiles.push(Profile{id:"unrelated".into(),name:"Other".into(),..Default::default()});let mut changed=c.clone();changed.ip.enabled=true;let affected=rebuild_ids(&c,&changed);assert!(affected.contains("router-test")&&affected.contains("shared-tunnel"));assert!(!affected.contains("browser-neo")&&!affected.contains("unrelated"));
}
