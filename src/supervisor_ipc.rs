//! Authenticated loopback IPC between the desktop and an independent per-user
//! Supervisor. Endpoint descriptor is protected by the app data ACL.
use anyhow::{bail,Context,Result};
use serde::{Deserialize,Serialize,de::DeserializeOwned};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,fs::{self,File,OpenOptions},io::{Read,Write},net::{TcpListener,TcpStream,SocketAddr},path::{Path,PathBuf},sync::{Arc,Mutex,atomic::{AtomicBool,AtomicUsize,Ordering}},thread,time::{Duration,Instant}};
use crate::{config::Config,controller::{Action,Controller,Snapshot},relay::Job,web_confirmation::Consumer};
const MAX_FRAME:usize=16*1024*1024;
const VERSION:u32=1;
const TIMEOUT:Duration=Duration::from_secs(3);

pub(crate) mod map_entries {
 use super::*;
 pub fn serialize<K:Serialize+Ord,V:Serialize,S:serde::Serializer>(map:&BTreeMap<K,V>,s:S)->std::result::Result<S::Ok,S::Error>{s.collect_seq(map.iter())}
 pub fn deserialize<'de,K:Deserialize<'de>+Ord,V:Deserialize<'de>,D:serde::Deserializer<'de>>(d:D)->std::result::Result<BTreeMap<K,V>,D::Error>{let entries=Vec::<(K,V)>::deserialize(d)?;let mut map=BTreeMap::new();for(k,v)in entries{if map.insert(k,v).is_some(){return Err(serde::de::Error::custom("Duplicate snapshot key"));}}Ok(map)}
}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {protocol:u32,version:String,port:u16,capability:String,pid:u32}
impl Endpoint {
 fn path(root:&Path)->PathBuf{root.join("supervisor-endpoint.json")}
 fn load(root:&Path)->Result<Self>{
  let path=Self::path(root);anyhow::ensure!(crate::sessions::plain_file(&path)&&fs::metadata(&path)?.len()<=2048,"Supervisor endpoint unavailable");
  let value:Self=serde_json::from_slice(&fs::read(path)?)?;
  anyhow::ensure!(value.protocol==VERSION&&value.version==env!("CARGO_PKG_VERSION")&&value.port!=0&&value.pid!=0&&value.capability.len()==64&&value.capability.bytes().all(|b|b.is_ascii_hexdigit()),"Supervisor protocol or version mismatch");Ok(value)
 }
}
#[derive(Serialize,Deserialize)]
enum Request {Snapshot,Action(Action),Retire{direct:String,shared:String,consumer:Consumer,revision:u64},Schedule{kind:String,target:String,key:String,delay:i64,revision:u64}}
#[derive(Serialize,Deserialize)]
enum Response {Snapshot(Box<Snapshot>),Accepted,Retired(std::result::Result<(),String>),Scheduled(std::result::Result<Job,String>),Error(String)}
fn lock_file(root:&Path,name:&str)->Result<File>{
 let path=root.join(name);if path.exists(){anyhow::ensure!(crate::sessions::plain_file(&path),"Unsafe Supervisor lock");}
 Ok(OpenOptions::new().create(true).read(true).write(true).truncate(false).open(path)?)
}
fn locked(root:&Path,name:&str)->Result<bool>{
 let file=lock_file(root,name)?;
 match fs2::FileExt::try_lock_exclusive(&file){
  Ok(())=>{fs2::FileExt::unlock(&file)?;Ok(false)},
  Err(e) if e.kind()==std::io::ErrorKind::WouldBlock||e.raw_os_error()==Some(33)=>Ok(true),
  Err(e)=>Err(e.into()),
 }
}
pub fn running(root:&Path)->Result<bool>{locked(root,"supervisor.lock")}
pub fn wait_stopped(root:&Path,timeout:Duration)->Result<()>{let start=Instant::now();while running(root)?{anyhow::ensure!(start.elapsed()<timeout,"Supervisor did not stop");thread::sleep(Duration::from_millis(100));}Ok(())}

// Standard HMAC-SHA256, fixed 64-byte random ASCII key. Fresh challenges and
// direction tags prevent replay/reflection; authenticate server before sending data.
fn tag(key:&str,challenge:&[u8;32],direction:u8,body:&[u8])->[u8;32]{
 let mut inner=[0x36u8;64];let mut outer=[0x5cu8;64];
 for(i,b)in key.as_bytes().iter().take(64).enumerate(){inner[i]^=*b;outer[i]^=*b;}
 let mut h=Sha256::new();h.update(inner);h.update(challenge);h.update([direction]);h.update(body);let digest=h.finalize();
 let mut h=Sha256::new();h.update(outer);h.update(digest);h.finalize().into()
}
fn verify_tag(a:&[u8;32],b:[u8;32])->bool{a.iter().zip(b).fold(0u8,|acc,(a,b)|acc|(*a^b))==0}
fn nonce()->[u8;32]{let mut result=[0u8;32];result.copy_from_slice(uuid::Uuid::new_v4().simple().to_string().as_bytes());result}
fn send<T:Serialize>(stream:&mut TcpStream,key:&str,challenge:&[u8;32],direction:u8,value:&T)->Result<()>{
 let body=serde_json::to_vec(value)?;anyhow::ensure!(body.len()<=MAX_FRAME,"Supervisor frame too large");
 stream.write_all(&(body.len() as u32).to_be_bytes())?;stream.write_all(&tag(key,challenge,direction,&body))?;stream.write_all(&body)?;stream.flush()?;Ok(())
}
fn receive<T:DeserializeOwned>(stream:&mut TcpStream,key:&str,challenge:&[u8;32],direction:u8)->Result<T>{
 let mut len=[0u8;4];stream.read_exact(&mut len)?;let len=u32::from_be_bytes(len) as usize;anyhow::ensure!(len<=MAX_FRAME,"Supervisor frame too large");
 let mut mac=[0u8;32];stream.read_exact(&mut mac)?;let mut body=vec![0;len];stream.read_exact(&mut body)?;
 anyhow::ensure!(verify_tag(&mac,tag(key,challenge,direction,&body)),"Supervisor authentication failed");Ok(serde_json::from_slice(&body)?)
}
fn exchange(endpoint:&Endpoint,request:Request)->Result<Response>{
 let addr=SocketAddr::from(([127,0,0,1],endpoint.port));let mut stream=TcpStream::connect_timeout(&addr,TIMEOUT).context("Supervisor unavailable")?;
 stream.set_read_timeout(Some(if matches!(&request,Request::Retire{..}|Request::Schedule{..}){Duration::from_secs(14)}else{TIMEOUT}))?;
 stream.set_write_timeout(Some(TIMEOUT))?;stream.set_nodelay(true)?;
 let client_nonce=nonce();stream.write_all(&client_nonce)?;let mut challenge=[0u8;32];stream.read_exact(&mut challenge)?;let mut proof=[0u8;32];stream.read_exact(&mut proof)?;
 anyhow::ensure!(verify_tag(&proof,tag(&endpoint.capability,&client_nonce,2,&challenge)),"Supervisor identity could not be authenticated");
 send(&mut stream,&endpoint.capability,&challenge,0,&request)?;receive(&mut stream,&endpoint.capability,&challenge,1)
}
fn snapshot(endpoint:&Endpoint)->Result<Snapshot>{match exchange(endpoint,Request::Snapshot)?{Response::Snapshot(s)=>Ok(*s),Response::Error(e)=>bail!("{e}"),_=>bail!("Unexpected Supervisor snapshot response")}}
fn ack(endpoint:&Endpoint,a:Action)->Result<()>{match exchange(endpoint,Request::Action(a))?{Response::Accepted=>Ok(()),Response::Error(e)=>bail!("{e}"),_=>bail!("Unexpected Supervisor action response")}}
fn receive_reply<T>(rx:tokio::sync::oneshot::Receiver<std::result::Result<T,String>>)->std::result::Result<T,String>{
 let runtime=tokio::runtime::Builder::new_current_thread().enable_time().build().map_err(|e|e.to_string())?;
 runtime.block_on(async{tokio::time::timeout(Duration::from_secs(10),rx).await.map_err(|_|"Supervisor acknowledgement timed out; inspect state before retry".to_owned())?.map_err(|_|"Supervisor reply unavailable".to_owned())?})
}

fn handle(mut stream:TcpStream,key:&str,tx:&tokio::sync::mpsc::UnboundedSender<Action>,state:&Mutex<Snapshot>)->Result<()>{
 // On Windows accept may inherit nonblocking mode from its listener.
 stream.set_nonblocking(false)?;stream.set_read_timeout(Some(TIMEOUT))?;stream.set_write_timeout(Some(TIMEOUT))?;stream.set_nodelay(true)?;
 let mut client_nonce=[0u8;32];stream.read_exact(&mut client_nonce)?;let challenge=nonce();
 stream.write_all(&challenge)?;stream.write_all(&tag(key,&client_nonce,2,&challenge))?;
 let request:Request=receive(&mut stream,key,&challenge,0)?;
 let response=match request{
  Request::Snapshot=>match state.lock(){Ok(s)=>Response::Snapshot(Box::new(s.clone())),Err(_)=>Response::Error("Runtime snapshot unavailable".into())},
  Request::Action(a)=>match tx.send(a){Ok(())=>Response::Accepted,Err(_)=>Response::Error("Supervisor is stopping".into())},
  Request::Retire{direct,shared,consumer,revision}=>{let(reply,rx)=tokio::sync::oneshot::channel();if tx.send(Action::RetireDirect{direct,shared,consumer,revision,reply}).is_err(){Response::Error("Supervisor is stopping".into())}else{Response::Retired(receive_reply(rx))}},
  Request::Schedule{kind,target,key,delay,revision}=>{let(reply,rx)=tokio::sync::oneshot::channel();if tx.send(Action::RelaySchedule(kind,target,key,delay,revision,reply)).is_err(){Response::Error("Supervisor is stopping".into())}else{Response::Scheduled(receive_reply(rx))}},
 };
 send(&mut stream,key,&challenge,1,&response)
}
struct Descriptor(PathBuf);
impl Drop for Descriptor{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
pub fn serve(root:PathBuf,defer_start:bool,app_updates:bool)->Result<()>{
 let lock=lock_file(&root,"supervisor.lock")?;fs2::FileExt::try_lock_exclusive(&lock).context("Another Supervisor is already running")?;
 let config=Config::load(&root.join("config.json"))?;
 if !root.join("config.json").exists(){config.save(&root.join("config.json"))?;}
 let listener=TcpListener::bind(("127.0.0.1",0))?;listener.set_nonblocking(true)?;
 let endpoint=Endpoint{protocol:VERSION,version:env!("CARGO_PKG_VERSION").into(),port:listener.local_addr()?.port(),capability:format!("{}{}",uuid::Uuid::new_v4().simple(),uuid::Uuid::new_v4().simple()),pid:std::process::id()};
 let controller=Controller::launch_with_storage(config,root.clone(),defer_start,app_updates)?;
 let path=Endpoint::path(&root);crate::config::atomic_write(&path,&serde_json::to_vec(&endpoint)?)?;let _descriptor=Descriptor(path);
 let active=Arc::new(AtomicUsize::new(0));let started=Instant::now();
 while !controller.stopped.load(Ordering::Acquire){
  // If the desktop fails before deferred startup, do not lock the replacement executable.
  if defer_start&&started.elapsed()>Duration::from_secs(5)&&controller.snapshot.lock().map(|s|s.startup_pending).unwrap_or(true)&&!locked(&root,"instance.lock")?{let _=controller.tx.send(Action::Shutdown);}
  match listener.accept(){
   Ok((stream,_))=>{
    if active.load(Ordering::Acquire)>=8{drop(stream);continue;}
    active.fetch_add(1,Ordering::AcqRel);
    let active=active.clone();let key=endpoint.capability.clone();let tx=controller.tx.clone();let state=controller.snapshot.clone();
    thread::spawn(move||{let _=handle(stream,&key,&tx,&state);active.fetch_sub(1,Ordering::AcqRel);});
   },
   Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(25)),
   Err(e)=>return Err(e.into()),
  }
 }
 let drain=Instant::now();while active.load(Ordering::Acquire)>0&&drain.elapsed()<Duration::from_secs(2){thread::sleep(Duration::from_millis(25));}
 drop(controller);Ok(())
}
pub struct Client{endpoint:Endpoint,root:PathBuf,pub snapshot:Arc<Mutex<Snapshot>>,pub stopped:Arc<AtomicBool>,online:Arc<AtomicBool>,detached:Arc<AtomicBool>}
impl Client{
 pub fn connect_or_launch(root:PathBuf)->Result<Self>{
  if !running(&root)?{
   let exe=std::env::current_exe()?;let mut cmd=std::process::Command::new(exe);
   cmd.args(["--supervisor","--deferred"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
   #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000|0x01000000);}
   #[cfg(windows)]let _child={use std::os::windows::process::CommandExt;match cmd.spawn(){Err(e) if e.raw_os_error()==Some(5)=>{cmd.creation_flags(0x08000000);cmd.spawn()},other=>other}.context("Start background Supervisor")?};
   #[cfg(not(windows))]let _child=cmd.spawn().context("Start background Supervisor")?;
  }
  let start=Instant::now();
  let (endpoint,initial)=loop{
   if running(&root)?{if let Ok(endpoint)=Endpoint::load(&root){if let Ok(initial)=snapshot(&endpoint){break(endpoint,initial);}}}
   anyhow::ensure!(start.elapsed()<Duration::from_secs(30),"Background Supervisor did not respond; inspect supervisor-error.txt");
   thread::sleep(Duration::from_millis(100));
  };
  let state=Arc::new(Mutex::new(initial));let online=Arc::new(AtomicBool::new(true));let detached=Arc::new(AtomicBool::new(false));let stopped=Arc::new(AtomicBool::new(false));
  let (s,o,d,e)=(state.clone(),online.clone(),detached.clone(),endpoint.clone());
  thread::Builder::new().name("supervisor-ipc".into()).spawn(move||{
   while !d.load(Ordering::Acquire){
    match snapshot(&e){Ok(next)=>{if let Ok(mut guard)=s.lock(){*guard=next;}o.store(true,Ordering::Release);},Err(_)=>o.store(false,Ordering::Release)}
    thread::sleep(Duration::from_millis(250));
   }
  })?;
  Ok(Self{endpoint,root,snapshot:state,stopped,online,detached})
 }
 pub fn online(&self)->bool{self.online.load(Ordering::Acquire)}
 pub fn send(&self,action:Action)->Result<()>{
  match action{
   Action::RetireDirect{direct,shared,consumer,revision,reply}=>{
    let e=self.endpoint.clone();thread::spawn(move||{let result=match exchange(&e,Request::Retire{direct,shared,consumer,revision}){Ok(Response::Retired(value))=>value,Ok(Response::Error(e))=>Err(e),Ok(_)=>Err("Invalid Supervisor reply".into()),Err(e)=>Err(e.to_string())};let _=reply.send(result);});Ok(())
   },
   Action::RelaySchedule(kind,target,key,delay,revision,reply)=>{
    let e=self.endpoint.clone();thread::spawn(move||{let result=match exchange(&e,Request::Schedule{kind,target,key,delay,revision}){Ok(Response::Scheduled(value))=>value,Ok(Response::Error(e))=>Err(e),Ok(_)=>Err("Invalid Supervisor reply".into()),Err(e)=>Err(e.to_string())};let _=reply.send(result);});Ok(())
   },
   a=>ack(&self.endpoint,a),
  }
 }
 pub fn stop(&self)->Result<()>{if running(&self.root)?{self.send(Action::Shutdown)?;}wait_stopped(&self.root,Duration::from_secs(30))?;self.detach();Ok(())}
 pub fn detach(&self){self.detached.store(true,Ordering::Release);self.stopped.store(true,Ordering::Release);}
}
impl Drop for Client{fn drop(&mut self){self.detach();}}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn snapshot_roundtrip_with_nonstring_keys(){
  let mut state=Snapshot::default();state.remote_records.insert(("url".into(),"ref".into()),(crate::discovery::ProbeStatus::Reachable,std::time::SystemTime::now()));
  let bytes=serde_json::to_vec(&state).unwrap();let restored:Snapshot=serde_json::from_slice(&bytes).unwrap();assert_eq!(restored.remote_records.len(),1);
 }
 #[test]fn auth_binds_direction_challenge_and_body(){
  let key="a".repeat(64);let ch=[1;32];let expected=tag(&key,&ch,0,b"start");
  assert_ne!(expected,tag(&key,&ch,1,b"start"));assert_ne!(expected,tag(&key,&[2;32],0,b"start"));assert_ne!(expected,tag(&key,&ch,0,b"stop"));assert_ne!(expected,tag(&"b".repeat(64),&ch,0,b"start"));
 }
}
