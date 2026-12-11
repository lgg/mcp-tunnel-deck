//! Opt-in Codex CLI turn adapter for the existing bounded local runner.
use anyhow::{bail,Context,Result};
use serde::{Serialize,Deserialize};
use serde_json::Value;
use std::{path::{Path,PathBuf},process::Stdio};
use tokio::io::{AsyncReadExt,AsyncWriteExt};
use crate::checkpoint::{Checkpoint,Outcome};

#[derive(Default)]
struct Events{thread:Option<String>,started:bool,completed:bool,failed:bool,invalid:bool}
impl Events{
 fn line(&mut self,bytes:&[u8]){
  if bytes.iter().all(u8::is_ascii_whitespace){return;}
  let Ok(v)=serde_json::from_slice::<Value>(bytes)else{self.invalid=true;return;};
  match v.get("type").and_then(Value::as_str){
   Some("thread.started")=>{
    let id=v.get("thread_id").and_then(Value::as_str).and_then(|s|uuid::Uuid::parse_str(s).ok()).map(|id|id.to_string());
    if id.is_none()||self.thread.is_some(){self.invalid=true;}else{self.thread=id;}
   },
   Some("turn.started")=>{if self.started||self.completed{self.invalid=true;}self.started=true;},
   Some("turn.completed")=>{if !self.started||self.completed||self.failed{self.invalid=true;}self.completed=true;},
   Some("turn.failed"|"error")=>self.failed=true,
   Some("item.started"|"item.updated"|"item.completed")=>{},
   Some(_)=>{}, // New informational event types do not confer completion.
   None=>self.invalid=true,
  }
 }
 fn outcome(&self,success:bool,expected:Option<&str>)->Outcome{
  let same=self.thread.as_deref().is_some_and(|id|expected.map(|e|e==id).unwrap_or(true));
  if success&&same&&self.started&&self.completed&&!self.failed&&!self.invalid{Outcome::Completed}else{Outcome::Uncertain}
 }
}
#[derive(Serialize)]
struct Report<'a>{schema:u32,session_id:&'a str,attempt_id:&'a str,outcome:Outcome,retry_safe:bool}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct ThreadRecord{schema:u32,thread_id:String,outcome:Outcome}
fn save_thread(dir:&Path,id:&str,outcome:Outcome)->Result<()>{
 let path=dir.join("codex-thread.json");
 if path.exists()&&!crate::sessions::plain_file(&path){bail!("Invalid Codex thread record");}
 crate::config::atomic_write(&path,&serde_json::to_vec_pretty(&ThreadRecord{schema:1,thread_id:id.to_owned(),outcome})?)
}
pub fn load_thread(root:&Path,session:&str)->Result<Option<String>>{
 let path=crate::sessions::SessionStore::new(root).directory(session)?.join("codex-thread.json");
 if !path.exists(){return Ok(None);}
 if !crate::sessions::plain_file(&path)||std::fs::metadata(&path)?.len()>4096{bail!("Invalid Codex thread record");}
 let record:ThreadRecord=serde_json::from_slice(&std::fs::read(path)?)?;
 if record.schema!=1||uuid::Uuid::parse_str(&record.thread_id).map(|id|id.to_string()!=record.thread_id).unwrap_or(true){bail!("Invalid Codex thread record");}
 Ok(Some(record.thread_id))
}
pub async fn run(exe:&Path,mode:&str)->Result<()>{
 if !exe.is_absolute()||!exe.is_file(){bail!("Select the installed Codex executable by absolute path");}
 #[cfg(windows)]if !exe.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("exe")){bail!("Codex adapter requires a native EXE");}
 let expected=if mode=="new"{None}else{Some(uuid::Uuid::parse_str(mode).context("Use a specific Codex session UUID or explicit new")?.to_string())};
 let session=std::env::var("TUNNELDECK_SESSION_ID").context("Run this adapter through the local session runner")?;
 let attempt=std::env::var("TUNNELDECK_ATTEMPT_ID")?;
 if session!="legacy"&&uuid::Uuid::parse_str(&session).map(|id|id.simple().to_string()!=session).unwrap_or(true){bail!("Invalid runner session");}
 if uuid::Uuid::parse_str(&attempt).map(|id|id.simple().to_string()!=attempt).unwrap_or(true){bail!("Invalid runner attempt");}
 let checkpoint=PathBuf::from(std::env::var_os("TUNNELDECK_CHECKPOINT").context("Missing runner checkpoint")?);
 let result=PathBuf::from(std::env::var_os("TUNNELDECK_RESULT").context("Missing runner result path")?);
 if !checkpoint.is_absolute()||checkpoint.file_name().and_then(|s|s.to_str())!=Some("checkpoint.json")||checkpoint.parent()!=result.parent()||result.file_name().and_then(|s|s.to_str())!=Some(format!("runner-result-{attempt}.json").as_str())||!crate::sessions::plain_file(&checkpoint)||result.exists(){bail!("Invalid runner protocol paths");}
 let dir=checkpoint.parent().context("Missing checkpoint directory")?;
 let heartbeat=std::env::var_os("TUNNELDECK_HEARTBEAT").map(PathBuf::from);
 let _heartbeat_guard=if let Some(path)=heartbeat{if path.parent()!=Some(dir)||path.file_name().and_then(|s|s.to_str())!=Some(format!("runner-heartbeat-{attempt}.json").as_str())||path.exists(){bail!("Invalid runner heartbeat path");}Some(start_heartbeat(path,session.clone(),attempt.clone()))}else{None};
 let prompt=Checkpoint::load(&checkpoint)?.handoff()?;
 crate::handoff_backend::validate_input(&prompt)?;
 let mut cmd=tokio::process::Command::new(exe);
 cmd.args(["exec","--json","--sandbox","workspace-write"]);
 if let Some(id)=&expected{cmd.args(["resume",id]);}
 cmd.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
 // Never pass writable result paths or session-control variables to the agent.
 for k in ["TUNNELDECK_SESSION_ID","TUNNELDECK_ATTEMPT_ID","TUNNELDECK_CHECKPOINT","TUNNELDECK_RESULT","TUNNELDECK_HEARTBEAT"]{cmd.env_remove(k);}
 let mut wrapped=crate::owned_process::command(cmd,true);
 let mut child=crate::owned_process::OwnedChild::spawn(&mut wrapped).context("Codex CLI launch failed")?;
 let mut stdin=child.stdin().take().context("Codex stdin unavailable")?;
 let input=tokio::spawn(async move{stdin.write_all(prompt.as_bytes()).await?;stdin.shutdown().await});
 let mut output=child.stdout().take().context("Codex stdout unavailable")?;
 let mut events=Events::default();let mut buf=[0u8;8192];let mut line=Vec::new();let mut too_long=false;let mut recorded=false;
 loop{
  let n=output.read(&mut buf).await?;if n==0{break;}
  for &byte in &buf[..n]{
   if byte==b'\n'{
    if too_long{events.invalid=true;}else{events.line(&line);}
    if !recorded&&!events.invalid{if let Some(id)=events.thread.as_ref().filter(|id|expected.as_ref().map(|e|e==*id).unwrap_or(true)){save_thread(dir,id,Outcome::Uncertain)?;recorded=true;}}
    line.clear();too_long=false;
   }else if !too_long{
    if line.len()>=1024*1024{line.clear();too_long=true;}else{line.push(byte);}
   }
  }
 }
 if too_long{events.invalid=true;}else if !line.is_empty(){events.line(&line);}
 let success=child.wait_root().await?.success()&&matches!(input.await,Ok(Ok(())));drop(child);
 // Report only a completed CLI turn, not completion of the repository objective.
 // No automatic retries: errors can follow tool side effects or usage exhaustion.
 let outcome=events.outcome(success,expected.as_deref());
 if let Some(id)=events.thread.as_ref().filter(|id|expected.as_ref().map(|e|e==*id).unwrap_or(true)){save_thread(dir,id,outcome)?;}
 crate::config::atomic_write(&result,&serde_json::to_vec_pretty(&Report{schema:1,session_id:&session,attempt_id:&attempt,outcome,retry_safe:false})?)?;
 if outcome!=Outcome::Completed{bail!("Codex turn not confirmed; inspect provider status and workspace before continuing");}
 Ok(())
}
#[cfg(test)]mod tests{
 use super::*;
 const ID:&str="12345678-1234-1234-1234-123456789abc";
 fn events()->Events{let mut e=Events::default();e.line(format!(r#"{{"type":"thread.started","thread_id":"{ID}"}}"#).as_bytes());e.line(br#"{"type":"turn.started"}"#);e.line(br#"{"type":"turn.completed","usage":{}}"#);e}
 #[test]fn completed_requires_matching_thread_and_exit(){let e=events();assert_eq!(e.outcome(true,Some(ID)),Outcome::Completed);assert_eq!(e.outcome(false,Some(ID)),Outcome::Uncertain);assert_eq!(e.outcome(true,Some("wrong")),Outcome::Uncertain);}
 #[test]fn errors_and_truncated_stream_never_confirm(){let mut e=events();e.line(br#"{"type":"error","message":"quota"}"#);assert_eq!(e.outcome(true,None),Outcome::Uncertain);let mut e=events();e.line(b"{invalid");assert_eq!(e.outcome(true,None),Outcome::Uncertain);assert_eq!(Events::default().outcome(true,None),Outcome::Uncertain);}
}

struct HeartbeatGuard(tokio::task::JoinHandle<()>);
impl Drop for HeartbeatGuard{fn drop(&mut self){self.0.abort();}}
fn start_heartbeat(path:PathBuf,session:String,attempt:String)->HeartbeatGuard{
 HeartbeatGuard(tokio::spawn(async move{
  let mut sequence=0u64;loop{sequence=sequence.saturating_add(1);let h=crate::runner::Heartbeat{schema:1,session_id:session.clone(),attempt_id:attempt.clone(),sequence,timestamp:crate::relay::now()};
   if let Ok(bytes)=serde_json::to_vec(&h){if crate::config::atomic_write(&path,&bytes).is_err(){return;}}
   tokio::time::sleep(std::time::Duration::from_secs(5)).await;
  }
 }))
}
