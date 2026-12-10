//! UI-independent runtime and safe state snapshots.
use crate::{config::{Config,LaunchMode},discovery,gate::{Gate,HttpsIpProvider},supervisor::{State,Supervisor},vault::DpapiVault,relay::{Job,Queue},relay_service::RelayRuntime,tunnel};
use std::{collections::BTreeMap,path::PathBuf,sync::{Arc,Mutex},time::Duration};
use tokio::sync::mpsc;
#[derive(Clone,Debug)]
pub struct Entry{pub id:String,pub name:String,pub endpoint:String,pub mode:LaunchMode,pub state:State,pub desired:bool,pub pid:Option<u32>,pub reachable:Option<bool>,pub tunnel_ready:Option<bool>,pub detail:String}
#[derive(Clone,Debug,Default)]
pub struct RelayView{pub enabled:bool,pub desired:bool,pub alive:bool,pub paused:bool,pub jobs:Vec<Job>,pub error:String}
#[derive(Clone,Debug)]
pub struct Snapshot{pub entries:Vec<Entry>,pub gate:Gate,pub message:String,pub relay:RelayView}
impl Default for Snapshot{fn default()->Self{Self{entries:vec![],gate:Gate::Disabled,message:String::new(),relay:RelayView::default()}}}
pub enum Action{Start(String),Stop(String),StartAll,StopAll,Apply(Config),RelayStart,RelayStop,RelayPause(bool),RelayCancel(String),RelayResolve(String),Shutdown}
pub struct Controller{pub tx:mpsc::UnboundedSender<Action>,pub snapshot:Arc<Mutex<Snapshot>>,thread:Option<std::thread::JoinHandle<()>>}
impl Controller{
    pub fn launch(config:Config,root:PathBuf)->anyhow::Result<Self>{
        let runtime=tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        let(tx,rx)=mpsc::unbounded_channel();let snapshot=Arc::new(Mutex::new(Snapshot::default()));let target=snapshot.clone();
        let thread=std::thread::Builder::new().name("tunneldeck-runtime".into()).spawn(move||runtime.block_on(run(config,root,rx,target)))?;
        Ok(Self{tx,snapshot,thread:Some(thread)})
    }
}
impl Drop for Controller{fn drop(&mut self){let _=self.tx.send(Action::Shutdown);if let Some(t)=self.thread.take(){let _=t.join();}}}
fn make_supervisors(config:&Config,portable:&std::path::Path)->BTreeMap<String,Supervisor>{config.profiles.iter().map(|p|{let s=match tunnel::prepare(p,&config.tunnel_client,portable){Ok(p)=>Supervisor::new(p),Err(e)=>{let mut s=Supervisor::new(p.clone());s.detail=format!("{e:#}");s.state=State::Failed;s}};(p.id.clone(),s)}).collect()}
fn request_with_dependencies(id:&str,all:&mut BTreeMap<String,Supervisor>){
    let Some(s)=all.get(id)else{return;};let dependencies=s.profile.depends_on.clone();
    for dep in dependencies{request_with_dependencies(&dep,all);}
    if let Some(s)=all.get_mut(id){if !s.desired{s.request_start();}}
}
async fn occupied(endpoint:&str)->bool{
    let Ok(url)=discovery::validate_endpoint(endpoint)else{return false;};let Some(host)=url.host_str()else{return false;};let Some(port)=url.port_or_known_default()else{return false;};
    matches!(tokio::time::timeout(Duration::from_millis(300),tokio::net::TcpStream::connect((host.trim_matches(['[',']']),port))).await,Ok(Ok(_)))
}
async fn stop_relay(relay:&mut Option<RelayRuntime>){if let Some(runtime)=relay.take(){runtime.stop().await;}}
async fn run(mut config:Config,root:PathBuf,mut rx:mpsc::UnboundedReceiver<Action>,shared:Arc<Mutex<Snapshot>>){
    let portable=root.parent().unwrap_or(&root).to_path_buf();
    let vault=DpapiVault::new(root.join("secrets"));let mut all=make_supervisors(&config,&portable);
    let initial:Vec<_>=config.profiles.iter().filter(|p|p.auto_start).map(|p|p.id.clone()).collect();for id in initial{request_with_dependencies(&id,&mut all);}
    let db_path=root.join("relay.sqlite3");
    let mut relay:Option<RelayRuntime>=None;let mut relay_desired=config.relay_enabled;let mut relay_error=String::new();
    let mut tick=tokio::time::interval(Duration::from_secs(3));tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut health:BTreeMap<String,bool>=BTreeMap::new();let mut tunnel_health:BTreeMap<String,bool>=BTreeMap::new();let mut message=String::new();let mut gate=if config.ip.enabled{Gate::Unavailable}else{Gate::Disabled};
    loop{
        tokio::select!{biased;
            action=rx.recv()=>{
                match action{
                    Some(Action::Start(id))=>request_with_dependencies(&id,&mut all),
                    Some(Action::StartAll)=>{let ids:Vec<_>=all.keys().cloned().collect();for id in ids{request_with_dependencies(&id,&mut all);}relay_desired=config.relay_enabled;relay_error.clear();}
                    Some(Action::Stop(id))=>{if let Some(s)=all.get_mut(&id){s.stop().await;}},
                    Some(Action::StopAll)=>{relay_desired=false;stop_relay(&mut relay).await;for s in all.values_mut(){s.stop().await;}},
                    Some(Action::RelayStart)=>{if config.relay_enabled{relay_desired=true;relay_error.clear();}},
                    Some(Action::RelayStop)=>{relay_desired=false;stop_relay(&mut relay).await;},
                    Some(Action::RelayPause(value))=>{let result=if let Some(r)=&relay{r.pause(value)}else{Queue::open(&db_path).and_then(|q|q.set_paused(value))};if let Err(e)=result{relay_error=e.to_string();}},
                    Some(Action::RelayCancel(id))=>{let result=if let Some(r)=&relay{r.cancel(&id)}else{Queue::open(&db_path).and_then(|q|q.cancel(&id))};if let Err(e)=result{relay_error=e.to_string();}},
                    Some(Action::RelayResolve(id))=>{let result=if let Some(r)=&relay{r.resolve(&id)}else{Queue::open(&db_path).and_then(|q|q.resolve(&id))};if let Err(e)=result{relay_error=e.to_string();}},
                    Some(Action::Apply(next))=>{
                        if relay_desired||relay.is_some()||all.values().any(|s|s.desired||s.pid().is_some()){message="Stop managed profiles and Relay before changing configuration".into();}
                        else{match next.save(&root.join("config.json")){
                            Ok(())=>{config=next;all=make_supervisors(&config,&portable);health.clear();tunnel_health.clear();gate=if config.ip.enabled{Gate::Unavailable}else{Gate::Disabled};relay_desired=config.relay_enabled;relay_error.clear();message="Configuration saved".into();}
                            Err(e)=>message=format!("Configuration not saved: {e}"),
                        }}
                    }
                    Some(Action::Shutdown)|None=>{stop_relay(&mut relay).await;for s in all.values_mut(){s.stop().await;}break;}
                }
            },
            _=tick.tick()=>{
                if config.ip.enabled&&(relay_desired||relay.is_some()||all.values().any(|s|s.desired||s.pid().is_some())){
                    gate=config.ip.check(&HttpsIpProvider::new(config.ip.lookup_url.clone())).await;
                }else if !config.ip.enabled{gate=Gate::Disabled;}
                if let Some(r)=&relay{r.set_allowed(gate.permits_start());}
                if relay.is_some()&&config.ip.stop_on_mismatch&&!gate.permits_start(){stop_relay(&mut relay).await;}
                if relay.as_ref().map(|r|!r.alive()).unwrap_or(false){stop_relay(&mut relay).await;relay_desired=false;relay_error="Relay server or worker stopped unexpectedly".into();}
                if relay_desired&&relay.is_none()&&gate.permits_start(){
                    match RelayRuntime::start(config.relay.clone(),&db_path,true).await{Ok(r)=>{relay=Some(r);relay_error.clear();},Err(e)=>{relay_desired=false;relay_error=format!("{e:#}");}}
                }
                let mut tasks=tokio::task::JoinSet::new();
                for s in all.values(){let endpoint=s.profile.endpoint.clone();let id=s.profile.id.clone();let binding=s.profile.tunnel.clone();if !endpoint.is_empty(){tasks.spawn(async move{let mcp=discovery::probe(&endpoint).await.is_ok();let ready=match binding{Some(t)=>Some(tunnel::health(&t).await.unwrap_or(false)),None=>None};(id,mcp,ready)});}}
                while let Some(Ok((id,ok,ready)))=tasks.join_next().await{health.insert(id.clone(),ok);if let Some(v)=ready{tunnel_health.insert(id,v);}}
                for id in config.start_order().unwrap_or_default(){
                    let Some(s)=all.get(&id)else{continue;};
                    let ready=s.profile.depends_on.iter().all(|dep|all.get(dep).map(|d|if d.profile.tunnel.is_some(){tunnel_health.get(dep)==Some(&true)}else if d.profile.endpoint.is_empty(){d.state==State::Running}else{health.get(dep)==Some(&true)}).unwrap_or(false)) && (s.profile.tunnel.is_none()||health.get(&id)==Some(&true));
                    let check_conflict=s.desired&&s.pid().is_none()&&!s.profile.endpoint.is_empty()&&gate.permits_start()&&ready;
                    let collision_endpoint=s.profile.tunnel.as_ref().map(|t|t.health_url()).unwrap_or_else(||s.profile.endpoint.clone());
                    let conflict=if check_conflict{occupied(&collision_endpoint).await}else{false};
                    let s=all.get_mut(&id).expect("known supervisor");if conflict{s.block_conflict();continue;}
                    let reachable=if s.profile.tunnel.is_some(){tunnel_health.get(&id).copied()}else{health.get(&id).copied()};
                    s.tick(&gate,ready,config.ip.stop_on_mismatch,reachable,&vault).await;
                }
            }
        }
        let entries=config.profiles.iter().filter_map(|p|all.get(&p.id)).map(|s|Entry{id:s.profile.id.clone(),name:s.profile.name.clone(),endpoint:s.profile.endpoint.clone(),mode:s.profile.mode.clone(),state:s.state,desired:s.desired,pid:s.pid(),reachable:health.get(&s.profile.id).copied(),tunnel_ready:tunnel_health.get(&s.profile.id).copied(),detail:s.detail.clone()}).collect();
        let(paused,jobs)=if let Some(r)=&relay{(r.paused().unwrap_or(false),r.jobs().unwrap_or_default())}else if db_path.exists(){Queue::open(&db_path).map(|q|(q.paused().unwrap_or(false),q.list(100).unwrap_or_default())).unwrap_or_default()}else{(false,vec![])};
        if let Ok(mut snapshot)=shared.lock(){*snapshot=Snapshot{entries,gate:gate.clone(),message:message.clone(),relay:RelayView{enabled:config.relay_enabled,desired:relay_desired,alive:relay.as_ref().map(|r|r.alive()).unwrap_or(false),paused,jobs,error:relay_error.clone()}};}
    }
}
