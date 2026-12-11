//! Explicit local runner protocol. Never automatically starts a browser session or rotates accounts.
use anyhow::{bail,Context,Result};
use serde::{Deserialize,Serialize};
use std::{path::{Path,PathBuf},time::Duration,process::Stdio};
use crate::{checkpoint::Outcome,gate::{IpPolicy,HttpsIpProvider},sessions::SessionStore};
use process_wrap::tokio::{TokioCommandWrap,KillOnDrop};
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Settings{pub executable:PathBuf,pub args:Vec<String>,pub cwd:PathBuf,pub timeout_seconds:u64,pub retry_limit:u32}
impl Default for Settings{fn default()->Self{Self{executable:PathBuf::new(),args:vec![],cwd:PathBuf::new(),timeout_seconds:3600,retry_limit:0}}}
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
  if !(5..=86400).contains(&self.timeout_seconds)||self.retry_limit>5||self.args.len()>100||self.args.iter().any(|a|a.len()>4096||a.contains('\0')){bail!("Invalid runner bounds");}
  #[cfg(windows)]if !self.executable.extension().and_then(|s|s.to_str()).map(|s|s.eq_ignore_ascii_case("exe")).unwrap_or(false){bail!("Choose an EXE; invoke scripts explicitly through a trusted interpreter");}
  Ok(())
 }
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunState{pub session_id:String,pub attempt_id:String,pub attempt:u32,pub status:String,pub at:i64}
impl RunState{
 fn new(id:&str,attempt_id:&str,attempt:u32,status:&str)->Self{Self{session_id:id.into(),attempt_id:attempt_id.into(),attempt,status:status.into(),at:crate::relay::now()}}
 pub fn uncertain(&self)->bool{matches!(self.status.as_str(),"running"|"waiting_ip"|"retry_wait"|"uncertain")}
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
fn valid_status(s:&str)->bool{matches!(s,"running"|"waiting_ip"|"retry_wait"|"uncertain"|"quota_limited"|"approval_required"|"context_full"|"completed"|"stopped"|"transient_failure"|"acknowledged"|"blocked_ip"|"budget_exhausted"|"launch_failed")}
fn save(root:&Path,s:&RunState)->Result<()>{crate::config::atomic_write(&state_path(root,&s.session_id)?,&serde_json::to_vec_pretty(s)?)}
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
pub async fn run(root:PathBuf,id:String,settings:Settings,policy:IpPolicy)->Result<RunState>{
 settings.validate()?;let store=SessionStore::new(&root);let cp=store.load(&id)?;
 if matches!(cp.outcome,Outcome::QuotaLimited|Outcome::ApprovalRequired|Outcome::Uncertain|Outcome::Completed|Outcome::Stopped|Outcome::ContextFull|Outcome::Running){bail!("Checkpoint requires manual review before a new runner start");}
 if state(&root,&id)?.map(|s|s.uncertain()||matches!(s.status.as_str(),"quota_limited"|"approval_required"|"context_full"|"completed"|"stopped"|"transient_failure")).unwrap_or(false){bail!("Existing runner state requires review; do not blindly restart");}
 let dir=store.directory(&id)?;
 // The total budget includes network waits, subprocesses and retry delays.
 let deadline=tokio::time::Instant::now()+Duration::from_secs(settings.timeout_seconds);
 let mut attempt=0_u32;
 loop{
  let nonce=uuid::Uuid::new_v4().simple().to_string();
  let mut current=RunState::new(&id,&nonce,attempt,"waiting_ip");save(&root,&current)?;
  loop{
   let gate=match tokio::time::timeout_at(deadline,policy.check(&HttpsIpProvider::new(policy.lookup_url.clone()))).await{Ok(g)=>g,Err(_)=>{current.status="blocked_ip".into();save(&root,&current)?;return Ok(current);}};
   if gate.permits_start(){break;}
   if tokio::time::Instant::now()>=deadline{current.status="blocked_ip".into();current.at=crate::relay::now();save(&root,&current)?;return Ok(current);}
   tokio::time::sleep_until((tokio::time::Instant::now()+Duration::from_secs(3)).min(deadline)).await;
  }
  let remaining=deadline.saturating_duration_since(tokio::time::Instant::now());
  if remaining.is_zero(){current.status="budget_exhausted".into();save(&root,&current)?;return Ok(current);}
  let result_path=dir.join(format!("runner-result-{nonce}.json"));
  if result_path.exists(){bail!("Unexpected existing runner result file");}
  let mut cmd=tokio::process::Command::new(&settings.executable);
  cmd.args(&settings.args).current_dir(&settings.cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
   .env("TUNNELDECK_SESSION_ID",&id).env("TUNNELDECK_ATTEMPT_ID",&nonce)
   .env("TUNNELDECK_CHECKPOINT",dir.join("checkpoint.json")).env("TUNNELDECK_RESULT",&result_path).kill_on_drop(true);
  let mut wrapped=TokioCommandWrap::from(cmd);wrapped.wrap(KillOnDrop);
  #[cfg(windows)]{use process_wrap::tokio::{CreationFlags,JobObject};wrapped.wrap(CreationFlags(windows::Win32::System::Threading::CREATE_NO_WINDOW));wrapped.wrap(JobObject);}
  #[cfg(unix)]{wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());}
  current.status="running".into();current.at=crate::relay::now();save(&root,&current)?;
  let mut child=match wrapped.spawn(){Ok(c)=>c,Err(_)=>{current.status="launch_failed".into();save(&root,&current)?;return Ok(current);}};
  // A running task is subject to the same opt-in stop-on-mismatch policy.
  // Cancellation or route change may leave external side effects uncertain.
  let exit=tokio::select!{
   result=tokio::time::timeout(remaining,Box::into_pin(child.wait()))=>Some(result),
   _=watch_ip(&policy),if policy.enabled&&policy.stop_on_mismatch=>None,
  };
  let success=match exit{Some(Ok(Ok(s)))=>s.success(),_=>{let _=child.start_kill();let _=tokio::time::timeout(Duration::from_secs(5),Box::into_pin(child.wait())).await;current.status="uncertain".into();save(&root,&current)?;return Ok(current);}};
  drop(child);
  let report=std::fs::metadata(&result_path).ok().filter(|m|crate::sessions::plain_file(&result_path)&&m.len()<=4096).and_then(|_|std::fs::read(&result_path).ok()).and_then(|bytes|serde_json::from_slice::<ResultReport>(&bytes).ok());
  let (status,retry)=disposition(report,&id,&nonce,success);current.status=status.into();current.at=crate::relay::now();save(&root,&current)?;
  if !retry||attempt>=settings.retry_limit{return Ok(current);}
  let delay=Duration::from_secs(30_u64.saturating_mul(1_u64<<attempt.min(5)));
  if tokio::time::Instant::now()+delay>=deadline{return Ok(current);}
  current.status="retry_wait".into();save(&root,&current)?;tokio::time::sleep(delay).await;attempt+=1;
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
  let settings=Settings{executable:exe,args:vec!["--example".into()],cwd:d.path().into(),timeout_seconds:300,retry_limit:1};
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
 save(dir.path(),&state).unwrap();assert!(self::state(dir.path(),id).is_err());
}
