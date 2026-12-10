//! UI-independent runtime and safe state snapshots.
use crate::{config::{Config,LaunchMode}, discovery, gate::{Gate,HttpsIpProvider}, supervisor::{State,Supervisor}, vault::DpapiVault};
use std::{collections::BTreeMap,path::PathBuf,sync::{Arc,Mutex},time::Duration};
use tokio::sync::mpsc;

#[derive(Clone,Debug)]
pub struct Entry {
    pub id:String,pub name:String,pub endpoint:String,pub mode:LaunchMode,
    pub state:State,pub desired:bool,pub pid:Option<u32>,pub reachable:Option<bool>,pub detail:String,
}
#[derive(Clone,Debug)]
pub struct Snapshot { pub entries:Vec<Entry>,pub gate:Gate,pub message:String }
impl Default for Snapshot {
    fn default()->Self { Self {entries:vec![],gate:Gate::Disabled,message:String::new()} }
}
pub enum Action { Start(String),Stop(String),StartAll,StopAll,Apply(Config),Shutdown }
pub struct Controller { pub tx:mpsc::UnboundedSender<Action>,pub snapshot:Arc<Mutex<Snapshot>>, thread:Option<std::thread::JoinHandle<()>> }
impl Controller {
    pub fn launch(config:Config, root:PathBuf)->anyhow::Result<Self> {
        let runtime=tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        let (tx,rx)=mpsc::unbounded_channel();
        let snapshot=Arc::new(Mutex::new(Snapshot::default()));
        let target=snapshot.clone();
        let thread=std::thread::Builder::new().name("tunneldeck-runtime".into()).spawn(move||runtime.block_on(run(config,root,rx,target)))?;
        Ok(Self {tx,snapshot,thread:Some(thread)})
    }
}
impl Drop for Controller {
    fn drop(&mut self) { let _=self.tx.send(Action::Shutdown); if let Some(t)=self.thread.take() { let _=t.join(); } }
}
fn make_supervisors(config:&Config)->BTreeMap<String,Supervisor> {
    config.profiles.iter().cloned().map(|p|(p.id.clone(),Supervisor::new(p))).collect()
}
fn request_with_dependencies(id:&str,all:&mut BTreeMap<String,Supervisor>) {
    let Some(s)=all.get(id) else {return;};
    let dependencies=s.profile.depends_on.clone();
    for dep in dependencies { request_with_dependencies(&dep,all); }
    if let Some(s)=all.get_mut(id) { if !s.desired {s.request_start();} }
}
async fn occupied(endpoint:&str)->bool {
    let Ok(url)=discovery::validate_endpoint(endpoint) else {return false;};
    let Some(host)=url.host_str() else {return false;};
    let Some(port)=url.port_or_known_default() else {return false;};
    let address=(host.trim_matches(['[',']']),port);
    matches!(tokio::time::timeout(Duration::from_millis(300),tokio::net::TcpStream::connect(address)).await,Ok(Ok(_)))
}
async fn run(mut config:Config,root:PathBuf,mut rx:mpsc::UnboundedReceiver<Action>,shared:Arc<Mutex<Snapshot>>) {
    let vault=DpapiVault::new(root.join("secrets"));
    let mut all=make_supervisors(&config);
    let initial:Vec<_>=config.profiles.iter().filter(|p|p.auto_start).map(|p|p.id.clone()).collect();
    for id in initial {request_with_dependencies(&id,&mut all);}
    let mut tick=tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut health:BTreeMap<String,bool>=BTreeMap::new();
    let mut message=String::new();
    let mut gate=if config.ip.enabled {Gate::Unavailable}else{Gate::Disabled};
    loop {
        tokio::select! {
            biased;
            action=rx.recv()=>{
                match action {
                    Some(Action::Start(id))=>request_with_dependencies(&id,&mut all),
                    Some(Action::StartAll)=>{let ids:Vec<_>=all.keys().cloned().collect();for id in ids {request_with_dependencies(&id,&mut all);}},
                    Some(Action::Stop(id))=>{if let Some(s)=all.get_mut(&id){s.stop().await;}},
                    Some(Action::StopAll)=>{for s in all.values_mut(){s.stop().await;}},
                    Some(Action::Apply(next))=>{
                        if all.values().any(|s|s.desired||s.pid().is_some()) {message="Stop managed profiles before changing configuration".into();}
                        else { match next.save(&root.join("config.json")) {
                            Ok(())=>{config=next;all=make_supervisors(&config);health.clear();gate=if config.ip.enabled{Gate::Unavailable}else{Gate::Disabled};message="Configuration saved".into();}
                            Err(e)=>message=format!("Configuration not saved: {e}"),
                        }}
                    }
                    Some(Action::Shutdown)|None=>{for s in all.values_mut(){s.stop().await;}break;}
                }
            },
            _=tick.tick()=>{
                if config.ip.enabled && all.values().any(|s|s.desired||s.pid().is_some()) {
                    gate=config.ip.check(&HttpsIpProvider::new(config.ip.lookup_url.clone())).await;
                } else if !config.ip.enabled {gate=Gate::Disabled;}
                // Network probes run concurrently and never on the GUI thread.
                let mut tasks=tokio::task::JoinSet::new();
                for s in all.values() {
                    let endpoint=s.profile.endpoint.clone();let id=s.profile.id.clone();
                    if !endpoint.is_empty() {tasks.spawn(async move{(id,discovery::probe(&endpoint).await.is_ok())});}
                }
                while let Some(Ok((id,ok)))=tasks.join_next().await {health.insert(id,ok);}
                for id in config.start_order().unwrap_or_default() {
                    let Some(s)=all.get(&id) else {continue;};
                    let ready=s.profile.depends_on.iter().all(|dep|all.get(dep).map(|d|{
                        if d.profile.endpoint.is_empty(){d.state==State::Running}else{health.get(dep)==Some(&true)}
                    }).unwrap_or(false));
                    let check_conflict=s.desired&&s.pid().is_none()&&!s.profile.endpoint.is_empty()&&gate.permits_start()&&ready;
                    let conflict=if check_conflict {occupied(&s.profile.endpoint).await}else{false};
                    let s=all.get_mut(&id).expect("known supervisor");
                    if conflict {s.block_conflict();continue;}
                    s.tick(&gate,ready,config.ip.stop_on_mismatch,&vault).await;
                }
            }
        }
        let entries=config.profiles.iter().filter_map(|p|all.get(&p.id)).map(|s|Entry {
            id:s.profile.id.clone(),name:s.profile.name.clone(),endpoint:s.profile.endpoint.clone(),mode:s.profile.mode.clone(),state:s.state,desired:s.desired,pid:s.pid(),reachable:health.get(&s.profile.id).copied(),detail:s.detail.clone()
        }).collect();
        if let Ok(mut snapshot)=shared.lock(){*snapshot=Snapshot{entries,gate:gate.clone(),message:message.clone()};}
    }
}
