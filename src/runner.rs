//! Explicit local runner protocol. Never automatically starts a browser session or rotates accounts.
use anyhow::{bail,Context,Result};
use serde::{Deserialize,Serialize};
use std::{path::{Path,PathBuf},time::Duration,process::Stdio};
use crate::{checkpoint::Outcome,gate::{IpPolicy,HttpsIpProvider},sessions::SessionStore};
use crate::owned_process::OwnedChild;
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Settings{pub executable:PathBuf,pub args:Vec<String>,pub cwd:PathBuf,pub timeout_seconds:u64,pub retry_limit:u32,pub heartbeat_seconds:u64}
impl Default for Settings{fn default()->Self{Self{executable:PathBuf::new(),args:vec![],cwd:PathBuf::new(),timeout_seconds:3600,retry_limit:0,heartbeat_seconds:0}}}
impl Settings{
 pub fn load(root:&Path,id:&str)->Result<Self>{
  let path=SessionStore::new(root).directory(id)?.join("runner-settings.json");
  if !path.exists(){return Ok(Self::default());}
  if !crate::sessions::plain_file(&path)||std::fs::metadata(&path)?.len()>512*1024{bail!("Invalid runner settings file");}
  Ok(serde_json::from_slice(&std::fs::read(path)?)?)
 }
 pub fn save(&self,root:&Path,id:&str)->Result<()>{
  self.validate()?;let path=SessionStore::new(root).directory(id)?.join("runner-settings.json");
  if path.exists()&&!crate::sessions::plain_file(&path){bail!("Invalid runner settings file");}
  crate::config::atomic_write(&path,&serde_json::to_vec_pretty(self)?)
 }
 pub fn validate(&self)->Result<()>{
  if !self.executable.is_absolute()||!self.executable.is_file()||!self.cwd.is_absolute()||!self.cwd.is_dir(){bail!("Select an absolute executable and working directory");}
  if !(5..=86400).contains(&self.timeout_seconds)||self.retry_limit>5||(self.heartbeat_seconds!=0&&!(10..=300).contains(&self.heartbeat_seconds))||self.args.len()>100||self.args.iter().any(|a|a.len()>4096||a.contains('\0')){bail!("Invalid runner bounds");}
  #[cfg(windows)]if !self.executable.extension().and_then(|s|s.to_str()).map(|s|s.eq_ignore_ascii_case("exe")).unwrap_or(false){bail!("Choose an EXE; invoke scripts explicitly through a trusted interpreter");}
  Ok(())
 }
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunState{pub session_id:String,pub attempt_id:String,pub attempt:u32,pub status:String,pub at:i64}
impl RunState{
 fn new(id:&str,attempt_id:&str,attempt:u32,status:&str)->Self{Self{session_id:id.into(),attempt_id:attempt_id.into(),attempt,status:status.into(),at:crate::relay::now()}}
 pub fn uncertain(&self)->bool{matches!(self.status.as_str(),"running"|"waiting_ip"|"retry_wait"|"paused"|"uncertain"|"stale_heartbeat"|"interrupted")}
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResultReport{schema:u32,session_id:String,attempt_id:String,outcome:Outcome,retry_safe:bool}
fn state_path(root:&Path,id:&str)->Result<PathBuf>{Ok(SessionStore::new(root).directory(id)?.join("runner-state.json"))}
pub fn state(root:&Path,id:&str)->Result<Option<RunState>>{
 let path=state_path(root,id)?;if !path.exists(){return Ok(None);}
 if !crate::sessions::plain_file(&path)||std::fs::metadata(&path)?.len()>4096{bail!("Runner state too large");}
 let s:RunState=serde_json::from_slice(&std::fs::read(path)?)?;
 if s.session_id!=id||uuid::Uuid::parse_str(&s.attempt_id).map(|v|v.simple().to_string()!=s.attempt_id).unwrap_or(true)||s.attempt>5||!valid_status(&s.status){bail!("Runner state session mismatch, invalid attempt or unknown status");}Ok(Some(s))
}
fn valid_status(s:&str)->bool{matches!(s,"running"|"waiting_ip"|"retry_wait"|"uncertain"|"quota_limited"|"approval_required"|"context_full"|"completed"|"stopped"|"transient_failure"|"acknowledged"|"blocked_ip"|"budget_exhausted"|"launch_failed"|"paused"|"stale_heartbeat"|"interrupted")}
const HISTORY_LIMIT:usize=200;
pub fn history(root:&Path,id:&str)->Result<Vec<RunState>>{
 let path=SessionStore::new(root).directory(id)?.join("runner-history.json");
 if !path.exists(){return Ok(vec![]);}
 if !crate::sessions::plain_file(&path)||std::fs::metadata(&path)?.len()>256*1024{bail!("Invalid runner history");}
 let rows:Vec<RunState>=serde_json::from_slice(&std::fs::read(path)?)?;
 if rows.len()>HISTORY_LIMIT||rows.iter().any(|s|s.session_id!=id||!valid_status(&s.status)||s.attempt>5||uuid::Uuid::parse_str(&s.attempt_id).map(|v|v.simple().to_string()!=s.attempt_id).unwrap_or(true)){bail!("Invalid runner history records");}
 Ok(rows)
}
fn save(root:&Path,s:&RunState)->Result<()>{
 let path=state_path(root,&s.session_id)?;
 crate::config::atomic_write(&path,&serde_json::to_vec_pretty(s)?)?;
 if !valid_status(&s.status){bail!("Invalid runner status");}
 let mut rows=history(root,&s.session_id)?;
 if rows.last().is_none_or(|last|last.attempt_id!=s.attempt_id||last.status!=s.status){
  rows.push(s.clone());let mut expired=Vec::new();if rows.len()>HISTORY_LIMIT{let excess=rows.len()-HISTORY_LIMIT;expired.extend(rows.drain(..excess).map(|row|row.attempt_id));}
  let history_path=path.parent().context("Missing runner directory")?.join("runner-history.json");
  crate::config::atomic_write(&history_path,&serde_json::to_vec_pretty(&rows)?)?;
  for nonce in expired{if !rows.iter().any(|row|row.attempt_id==nonce){for kind in ["result","heartbeat"]{let file=path.parent().unwrap().join(format!("runner-{kind}-{nonce}.json"));if crate::sessions::plain_file(&file){let _=std::fs::remove_file(file);}}}}
 }
 Ok(())
}
/// A crashed app or machine must not leave a persisted active state eligible for replay.
pub fn reconcile(root:&Path)->Result<usize>{
 let mut count=0;let mut ids=SessionStore::new(root).list()?.into_iter().map(|(id,_)|id).collect::<Vec<_>>();
 if !ids.iter().any(|id|id==crate::sessions::LEGACY){ids.push(crate::sessions::LEGACY.into());}
 for id in ids{
  if let Some(mut s)=state(root,&id)?{
   if matches!(s.status.as_str(),"running"|"waiting_ip"|"retry_wait"|"paused"){
    s.status="interrupted".into();s.at=crate::relay::now();save(root,&s)?;count+=1;
   }
  }
 }
 Ok(count)
}
pub fn mark_uncertain(root:&Path,id:&str)->Result<()>{
 if let Some(mut s)=state(root,id)?{if s.uncertain(){s.status="uncertain".into();s.at=crate::relay::now();save(root,&s)?;}}Ok(())
}
pub fn acknowledge(root:&Path,id:&str)->Result<()>{
 let mut s=state(root,id)?.context("No runner state")?;if !s.uncertain()&&!matches!(s.status.as_str(),"quota_limited"|"approval_required"|"context_full"|"completed"|"stopped"|"transient_failure"){bail!("No terminal or uncertain state to acknowledge");}
 s.status="acknowledged".into();s.at=crate::relay::now();save(root,&s)
}
fn disposition(report:Option<ResultReport>,id:&str,attempt_id:&str,exit_success:bool)->(&'static str,bool){
 let Some(r)=report else{return("uncertain",false);};
 if r.schema!=1||r.session_id!=id||r.attempt_id!=attempt_id{return("uncertain",false);}
 match r.outcome{
  Outcome::Completed if exit_success=>("completed",false),
  Outcome::TransientFailure if !exit_success&&r.retry_safe=>("transient_failure",true),
  Outcome::QuotaLimited=>("quota_limited",false),Outcome::ContextFull=>("context_full",false),
  Outcome::ApprovalRequired=>("approval_required",false),Outcome::Stopped=>("stopped",false),
  _=>("uncertain",false),
 }
}
async fn watch_ip(policy:&IpPolicy){
 loop{tokio::time::sleep(Duration::from_secs(3)).await;if !policy.check(&HttpsIpProvider::new(policy.lookup_url.clone())).await.permits_start(){return;}}
}
pub fn dry_run(root:&Path,id:&str,settings:&Settings)->Result<()> {
 settings.validate()?;let store=SessionStore::new(root);let cp=store.load(id)?;
 if matches!(cp.outcome,Outcome::QuotaLimited|Outcome::ApprovalRequired|Outcome::Uncertain|Outcome::Completed|Outcome::Stopped|Outcome::ContextFull|Outcome::Running){bail!("Checkpoint requires manual review before a new runner start");}
 if state(root,id)?.map(|s|s.uncertain()||matches!(s.status.as_str(),"quota_limited"|"approval_required"|"context_full"|"completed"|"stopped"|"transient_failure")).unwrap_or(false){bail!("Existing runner state requires review; do not blindly restart");}
 if settings.retry_limit>cp.retry_limit.saturating_sub(cp.retry_count){bail!("Runner retries exceed the checkpoint retry budget");}
 let _=history(root,id)?;Ok(())
}
#[derive(Clone,Default)]
pub struct RunControl(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl RunControl{
 pub fn pause(&self,value:bool){self.0.store(value,std::sync::atomic::Ordering::Release);}
 pub fn paused(&self)->bool{self.0.load(std::sync::atomic::Ordering::Acquire)}
}
async fn boundary(control:&RunControl,deadline:tokio::time::Instant,root:&Path,current:&mut RunState)->Result<bool>{
 if control.paused(){
  current.status="paused".into();current.at=crate::relay::now();save(root,current)?;
  while control.paused()&&tokio::time::Instant::now()<deadline{tokio::time::sleep_until((tokio::time::Instant::now()+Duration::from_millis(250)).min(deadline)).await;}
 }
 if tokio::time::Instant::now()>=deadline{current.status="budget_exhausted".into();current.at=crate::relay::now();save(root,current)?;return Ok(false);}
 Ok(true)
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heartbeat{pub schema:u32,pub session_id:String,pub attempt_id:String,pub sequence:u64,pub timestamp:i64}
impl Heartbeat{
 fn validate(&self,id:&str,nonce:&str,now:i64,timeout:u64)->bool{
  self.schema==1&&self.session_id==id&&self.attempt_id==nonce&&self.sequence>0&&self.timestamp<=now.saturating_add(5)&&self.timestamp>=now.saturating_sub(timeout as i64)
 }
}
async fn watch_heartbeat(path:&Path,id:&str,nonce:&str,timeout:u64){
 let mut last=tokio::time::Instant::now();let mut sequence=0;let mut timestamp=0;
 loop{
  tokio::time::sleep(Duration::from_secs(1)).await;
  if let Ok(meta)=std::fs::metadata(path){
   if crate::sessions::plain_file(path)&&meta.len()<=4096{
    if let Some(h)=std::fs::read(path).ok().and_then(|b|serde_json::from_slice::<Heartbeat>(&b).ok()){
     if h.validate(id,nonce,crate::relay::now(),timeout)&&h.sequence>sequence&&h.timestamp>=timestamp{sequence=h.sequence;timestamp=h.timestamp;last=tokio::time::Instant::now();}
    }
   }
  }
  if last.elapsed()>=Duration::from_secs(timeout){return;}
 }
}
pub async fn run(root:PathBuf,id:String,settings:Settings,policy:IpPolicy)->Result<RunState>{
 run_controlled(root,id,settings,policy,RunControl::default()).await
}
pub async fn run_controlled(root:PathBuf,id:String,settings:Settings,policy:IpPolicy,control:RunControl)->Result<RunState>{
 dry_run(&root,&id,&settings)?;let store=SessionStore::new(&root);
 let dir=store.directory(&id)?;
 // The total budget includes network waits, subprocesses and retry delays.
 let deadline=tokio::time::Instant::now()+Duration::from_secs(settings.timeout_seconds);
 let mut attempt=0_u32;
 loop{
  let nonce=uuid::Uuid::new_v4().simple().to_string();
  let mut current=RunState::new(&id,&nonce,attempt,"waiting_ip");save(&root,&current)?;
  let authorized_at=loop{
   if !boundary(&control,deadline,&root,&mut current).await?{return Ok(current);}
   current.status="waiting_ip".into();current.at=crate::relay::now();save(&root,&current)?;
   let gate=match tokio::time::timeout_at(deadline,policy.check(&HttpsIpProvider::new(policy.lookup_url.clone()))).await{Ok(g)=>g,Err(_)=>{current.status="blocked_ip".into();save(&root,&current)?;return Ok(current);}};
   if gate.permits_start()&&!control.paused(){break crate::gate::ObservedAt::now();}
   if tokio::time::Instant::now()>=deadline{current.status="blocked_ip".into();current.at=crate::relay::now();save(&root,&current)?;return Ok(current);}
   tokio::time::sleep_until((tokio::time::Instant::now()+Duration::from_secs(3)).min(deadline)).await;
  };
  let remaining=deadline.saturating_duration_since(tokio::time::Instant::now());
  if remaining.is_zero(){current.status="budget_exhausted".into();save(&root,&current)?;return Ok(current);}
  let result_path=dir.join(format!("runner-result-{nonce}.json"));
  let heartbeat_path=dir.join(format!("runner-heartbeat-{nonce}.json"));
  if result_path.exists()||heartbeat_path.exists(){bail!("Unexpected existing runner protocol file");}
  let mut cmd=tokio::process::Command::new(&settings.executable);
  cmd.args(&settings.args).current_dir(&settings.cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
   .env("TUNNELDECK_SESSION_ID",&id).env("TUNNELDECK_ATTEMPT_ID",&nonce)
   .env("TUNNELDECK_CHECKPOINT",dir.join("checkpoint.json")).env("TUNNELDECK_RESULT",&result_path).env("TUNNELDECK_HEARTBEAT",&heartbeat_path).kill_on_drop(true);
  let mut wrapped=crate::owned_process::command(cmd,true);
  if control.paused()||!authorized_at.fresh(Duration::from_secs(4)){continue;}
  current.status="running".into();current.at=crate::relay::now();save(&root,&current)?;
  if control.paused()||!authorized_at.fresh(Duration::from_secs(4))||tokio::time::Instant::now()>=deadline{current.status="waiting_ip".into();save(&root,&current)?;continue;}
  let mut child=match OwnedChild::spawn(&mut wrapped){Ok(c)=>c,Err(_)=>{current.status="launch_failed".into();save(&root,&current)?;return Ok(current);}};
  // A running task is subject to the same opt-in stop-on-mismatch policy.
  // Cancellation or route change may leave external side effects uncertain.
  let (exit,heartbeat_stale)=tokio::select!{
   result=tokio::time::timeout_at(deadline,child.wait_root())=>(Some(result),false),
   _=watch_ip(&policy),if policy.enabled&&policy.stop_on_mismatch=>(None,false),
   _=watch_heartbeat(&heartbeat_path,&id,&nonce,settings.heartbeat_seconds),if settings.heartbeat_seconds>0=>(None,true),
  };
  let success=match exit{Some(Ok(Ok(s)))=>s.success(),_=>{let _=child.terminate();let _=tokio::time::timeout(Duration::from_secs(5),child.wait_root()).await;current.status=if heartbeat_stale{"stale_heartbeat"}else{"uncertain"}.into();current.at=crate::relay::now();save(&root,&current)?;return Ok(current);}};
  // A root exit is not proof that descendants have stopped. If termination
  // cannot be confirmed, the attempt must remain uncertain and cannot retry.
  #[cfg(windows)]if child.terminate().is_err(){current.status="uncertain".into();current.at=crate::relay::now();save(&root,&current)?;return Ok(current);}
  drop(child);
  let report=std::fs::metadata(&result_path).ok().filter(|m|crate::sessions::plain_file(&result_path)&&m.len()<=4096).and_then(|_|std::fs::read(&result_path).ok()).and_then(|bytes|serde_json::from_slice::<ResultReport>(&bytes).ok());
  let (status,retry)=disposition(report,&id,&nonce,success);current.status=status.into();current.at=crate::relay::now();save(&root,&current)?;
  if !retry||attempt>=settings.retry_limit{return Ok(current);}
  let delay=Duration::from_secs(30_u64.saturating_mul(1_u64<<attempt.min(5)));
  if tokio::time::Instant::now()+delay>=deadline{return Ok(current);}
  current.status="retry_wait".into();save(&root,&current)?;let retry_at=tokio::time::Instant::now()+delay;while tokio::time::Instant::now()<retry_at{if control.paused()&&!boundary(&control,deadline,&root,&mut current).await?{return Ok(current);}tokio::time::sleep_until((tokio::time::Instant::now()+Duration::from_millis(250)).min(retry_at)).await;}if !boundary(&control,deadline,&root,&mut current).await?{return Ok(current);}attempt+=1;
 }
}
#[cfg(test)]mod tests{
 use super::*;
 fn report(outcome:Outcome,retry_safe:bool)->ResultReport{ResultReport{schema:1,session_id:"s".into(),attempt_id:"a".into(),outcome,retry_safe}}
 #[test]fn no_quota_or_uncertain_retry(){assert_eq!(disposition(Some(report(Outcome::QuotaLimited,true)),"s","a",false),("quota_limited",false));assert_eq!(disposition(None,"s","a",false),("uncertain",false));assert_eq!(disposition(Some(report(Outcome::TransientFailure,true)),"s","wrong",false),("uncertain",false));}
 #[test]fn retry_only_explicit_non_success(){assert_eq!(disposition(Some(report(Outcome::TransientFailure,true)),"s","a",false),("transient_failure",true));assert_eq!(disposition(Some(report(Outcome::TransientFailure,false)),"s","a",false),("uncertain",false));assert_eq!(disposition(Some(report(Outcome::TransientFailure,true)),"s","a",true),("uncertain",false));}
}

#[cfg(test)]
mod persistence_tests{
 use super::*;
 #[test]fn settings_are_isolated_by_session(){
  let d=tempfile::tempdir().unwrap();
  let exe=d.path().join("mock.exe");std::fs::write(&exe,b"not executed").unwrap();
  let settings=Settings{executable:exe,args:vec!["--example".into()],cwd:d.path().into(),timeout_seconds:300,retry_limit:1,heartbeat_seconds:0};
  let a=uuid::Uuid::new_v4().simple().to_string();let b=uuid::Uuid::new_v4().simple().to_string();
  settings.save(d.path(),&a).unwrap();
  assert_eq!(Settings::load(d.path(),&a).unwrap().args,vec!["--example"]);
  assert!(Settings::load(d.path(),&b).unwrap().args.is_empty());
 }
}

#[cfg(test)]
#[test]
fn unrecognized_persisted_runner_state_fails_closed(){
 let dir=tempfile::tempdir().unwrap();let id=crate::sessions::LEGACY;
 let state=RunState::new(id,&uuid::Uuid::new_v4().simple().to_string(),0,"unexpected");
 crate::config::atomic_write(&state_path(dir.path(),id).unwrap(),&serde_json::to_vec_pretty(&state).unwrap()).unwrap();assert!(self::state(dir.path(),id).is_err());
}

#[cfg(test)]mod continuity_tests{
 use super::*;
 #[test]fn restart_reconciles_and_preserves_history(){
 let d=tempfile::tempdir().unwrap();let id=crate::sessions::LEGACY;let nonce=uuid::Uuid::new_v4().simple().to_string();
 let s=RunState::new(id,&nonce,0,"running");save(d.path(),&s).unwrap();
 assert_eq!(reconcile(d.path()).unwrap(),1);let state=super::state(d.path(),id).unwrap().unwrap();assert_eq!(state.status,"interrupted");assert!(state.uncertain());
 let h=history(d.path(),id).unwrap();assert_eq!(h.iter().map(|s|s.status.as_str()).collect::<Vec<_>>(),vec!["running","interrupted"]);assert_eq!(reconcile(d.path()).unwrap(),0);
 }
 #[test]fn heartbeat_identity_sequence_and_time(){
 let mut h=Heartbeat{schema:1,session_id:"s".into(),attempt_id:"a".into(),sequence:1,timestamp:100};
 assert!(h.validate("s","a",101,10));assert!(!h.validate("s","b",101,10));assert!(!h.validate("s","a",111,10));h.sequence=0;assert!(!h.validate("s","a",101,10));
 }
 #[tokio::test]async fn pause_budget_does_not_dispatch(){
 let d=tempfile::tempdir().unwrap();let mut s=RunState::new(crate::sessions::LEGACY,&uuid::Uuid::new_v4().simple().to_string(),0,"waiting_ip");
 let control=RunControl::default();control.pause(true);
 assert!(!boundary(&control,tokio::time::Instant::now()+Duration::from_millis(20),d.path(),&mut s).await.unwrap());assert_eq!(s.status,"budget_exhausted");
 assert_eq!(history(d.path(),crate::sessions::LEGACY).unwrap()[0].status,"paused");
 }
}
