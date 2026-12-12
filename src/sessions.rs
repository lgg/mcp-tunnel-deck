//! Isolated, versioned development checkpoints and explicit external runner reports.
use anyhow::{bail,Context,Result};
use serde::{Deserialize,Serialize};
use std::path::{Path,PathBuf};
use crate::checkpoint::{Checkpoint,Outcome,Decision};
pub const LEGACY:&str="legacy";
fn valid_id(id:&str)->bool{id==LEGACY||uuid::Uuid::parse_str(id).map(|v|v.simple().to_string()==id).unwrap_or(false)}
#[derive(Clone,Debug)]
pub struct SessionStore{root:PathBuf}
impl SessionStore{
 pub fn new(root:&Path)->Self{Self{root:root.to_owned()}}
 pub(crate) fn directory(&self,id:&str)->Result<PathBuf>{
  if !valid_id(id){bail!("Invalid session ID");}
  if id==LEGACY{return Ok(self.root.clone());}
  let parent=self.root.join("sessions");
  if parent.exists()&&!plain_directory(&parent){bail!("Session directory is not a plain directory");}
  let path=parent.join(id);
  if path.exists()&&!plain_directory(&path){bail!("Session path is not a plain directory");}
  Ok(path)
 }
 pub fn list(&self)->Result<Vec<(String,String)>>{
  let mut result=Vec::new();
  if self.root.join("checkpoint.json").is_file(){result.push((LEGACY.to_owned(),self.load(LEGACY).map(|c|c.project).unwrap_or_else(|_|"Invalid legacy checkpoint".into())));}
  let dir=self.root.join("sessions");
  if dir.exists(){
   if !plain_directory(&dir){bail!("Invalid sessions directory");}
   for entry in std::fs::read_dir(dir)?{
    let entry=entry?;let id=entry.file_name().to_string_lossy().to_string();
    if id!=LEGACY&&valid_id(&id)&&plain_directory(&entry.path())&&entry.path().join("checkpoint.json").is_file(){
     result.push((id.clone(),self.load(&id).map(|c|c.project).unwrap_or_else(|_|"Invalid checkpoint".into())));
    }
    if result.len()>100{bail!("Maximum 100 saved sessions");}
   }
  }
  result.sort_by(|a,b|a.0.cmp(&b.0));Ok(result)
 }
 pub fn load(&self,id:&str)->Result<Checkpoint>{let path=self.directory(id)?.join("checkpoint.json");if !plain_file(&path){bail!("Checkpoint is not a regular file");}Checkpoint::load(&path)}
 pub fn save(&self,id:&str,cp:&Checkpoint)->Result<()>{
  let dir=self.directory(id)?;let path=dir.join("checkpoint.json");
  if !path.exists()&&self.list()?.len()>=100{bail!("Session limit reached");}
  if path.exists()&&!plain_file(&path){bail!("Checkpoint is not a regular file");}
  cp.save(&path)
 }
 pub fn handoff(&self,id:&str,cp:&Checkpoint)->Result<PathBuf>{
  let path=self.directory(id)?.join("handoff.md");
  if path.exists()&&!plain_file(&path){bail!("Handoff path is not a regular file");}
  crate::config::atomic_write(&path,cp.handoff()?.as_bytes())?;Ok(path)
 }
 pub fn report(&self,id:&str)->Result<RunnerReport>{
  let path=self.directory(id)?.join("runner-status.json");
  if !plain_file(&path)||std::fs::metadata(&path)?.len()>4096{bail!("Runner report missing or invalid");}
  let report:RunnerReport=serde_json::from_slice(&std::fs::read(path)?).context("Invalid runner report")?;
  report.validate(id,crate::relay::now())?;
  let cursor=self.directory(id)?.join("runner-report-cursor.json");
  if cursor.exists(){if !plain_file(&cursor)||std::fs::metadata(&cursor)?.len()>4096{bail!("Invalid runner report cursor");}let last:RunnerReport=serde_json::from_slice(&std::fs::read(&cursor)?)?;if last.schema!=1||last.session_id!=id||report.sequence<last.sequence||report.timestamp<last.timestamp||(report.sequence==last.sequence&&report!=last){bail!("Stale or conflicting runner report sequence");}if report==last{return Ok(report);}}
  crate::config::atomic_write(&cursor,&serde_json::to_vec_pretty(&report)?)?;Ok(report)
 }
}
pub fn plain_file_for_ui(path:&Path)->bool{plain_file(path)}
pub fn plain_directory_for_ui(path:&Path)->bool{plain_directory(path)}
pub(crate) fn plain_file(path:&Path)->bool{std::fs::symlink_metadata(path).map(|m|m.file_type().is_file()&&!m.file_type().is_symlink()&&!reparse(&m)).unwrap_or(false)}
pub(crate) fn plain_directory(path:&Path)->bool{std::fs::symlink_metadata(path).map(|m|m.file_type().is_dir()&&!m.file_type().is_symlink()&&!reparse(&m)).unwrap_or(false)}
#[cfg(windows)]fn reparse(m:&std::fs::Metadata)->bool{use std::os::windows::fs::MetadataExt;m.file_attributes()&0x400!=0}
#[cfg(not(windows))]fn reparse(_:&std::fs::Metadata)->bool{false}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnerReport{pub schema:u32,pub session_id:String,pub sequence:u64,pub timestamp:i64,pub outcome:Outcome,pub retry_count:u32}
impl RunnerReport{
 pub fn validate(&self,id:&str,now:i64)->Result<()>{
  if self.schema!=1||!valid_id(id)||self.session_id!=id||self.sequence==0||self.retry_count>5||self.timestamp>now.saturating_add(30)||self.timestamp<now.saturating_sub(300){bail!("Stale or mismatched runner report");}
  Ok(())
 }
 pub fn proposed_decision(&self,checkpoint:&Checkpoint)->Decision{
  if self.retry_count>checkpoint.retry_limit{return Decision::Inspect;}
  let mut next=checkpoint.clone();next.outcome=self.outcome;next.retry_count=self.retry_count;next.decision()
 }
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn isolated_checkpoints(){let d=tempfile::tempdir().unwrap();let s=SessionStore::new(d.path());let id=uuid::Uuid::new_v4().simple().to_string();let cp=Checkpoint{project:"repo".into(),goal:"goal".into(),..Default::default()};s.save(&id,&cp).unwrap();assert_eq!(s.list().unwrap().len(),1);assert_eq!(s.load(&id).unwrap().project,"repo");assert!(s.load("../secret").is_err());assert!(s.handoff(&id,&cp).unwrap().is_file());}
 #[test]fn stale_and_quota(){let mut r=RunnerReport{schema:1,session_id:LEGACY.into(),sequence:1,timestamp:1000,outcome:Outcome::QuotaLimited,retry_count:0};assert!(r.validate(LEGACY,1001).is_ok());assert_eq!(r.proposed_decision(&Checkpoint::default()),Decision::WaitForCapacity);assert!(r.validate(LEGACY,1400).is_err());r.session_id="different".into();assert!(r.validate(LEGACY,1001).is_err());}
}

#[cfg(test)]#[test]fn external_report_sequence_cannot_regress_or_change(){
 let d=tempfile::tempdir().unwrap();let s=SessionStore::new(d.path());let path=d.path().join("runner-status.json");
 let mut report=RunnerReport{schema:1,session_id:LEGACY.into(),sequence:2,timestamp:crate::relay::now(),outcome:Outcome::Running,retry_count:0};
 let write=|r:&RunnerReport|crate::config::atomic_write(&path,&serde_json::to_vec(r).unwrap()).unwrap();
 write(&report);assert_eq!(s.report(LEGACY).unwrap(),report);assert!(s.report(LEGACY).is_ok());
 report.outcome=Outcome::Completed;write(&report);assert!(s.report(LEGACY).is_err());report.sequence=1;write(&report);assert!(s.report(LEGACY).is_err());report.sequence=3;write(&report);assert!(s.report(LEGACY).is_ok());
}
