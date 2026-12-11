//! Script-first checkpoint format. No browser submission, model calls, or command execution.
use anyhow::{bail,Result};
use serde::{Deserialize,Serialize};
use std::path::Path;
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Outcome{#[default]Ready,Running,TransientFailure,ContextFull,QuotaLimited,ApprovalRequired,Uncertain,Completed,Stopped}
impl Outcome{
 pub const ALL:[Self;9]=[Self::Ready,Self::Running,Self::TransientFailure,Self::ContextFull,Self::QuotaLimited,Self::ApprovalRequired,Self::Uncertain,Self::Completed,Self::Stopped];
 pub fn key(self)->&'static str{match self{Self::Ready=>"session_ready",Self::Running=>"session_running",Self::TransientFailure=>"session_transient",Self::ContextFull=>"session_context",Self::QuotaLimited=>"session_quota",Self::ApprovalRequired=>"session_approval",Self::Uncertain=>"session_uncertain",Self::Completed=>"session_completed",Self::Stopped=>"session_stopped"}}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Decision{ManualResume,Observe,RetryAfter(u64),PrepareHandoff,WaitForCapacity,RequireApproval,Inspect,Done,Stop}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Checkpoint{
 pub schema:u32,pub project:String,pub branch:String,pub commit:String,pub goal:String,pub constraints:String,pub completed:String,pub remaining:String,pub verification:String,pub next_action:String,pub outcome:Outcome,pub retry_count:u32,pub retry_limit:u32,
}
impl Default for Checkpoint{
 fn default()->Self{Self{schema:1,project:String::new(),branch:String::new(),commit:String::new(),goal:String::new(),constraints:String::new(),completed:String::new(),remaining:String::new(),verification:String::new(),next_action:String::new(),outcome:Outcome::Ready,retry_count:0,retry_limit:3}}
}
impl Checkpoint{
 pub fn validate(&self)->Result<()>{
  if self.schema!=1||self.retry_limit>5||self.retry_count>self.retry_limit||self.project.trim().is_empty()||self.goal.trim().is_empty(){bail!("Invalid checkpoint schema, retry budget, project or goal");}
  if !self.commit.is_empty()&&(!matches!(self.commit.len(),40|64)||!self.commit.bytes().all(|b|b.is_ascii_hexdigit())){bail!("Commit must be a full Git object ID or empty");}
  for value in [&self.project,&self.branch,&self.commit,&self.goal,&self.constraints,&self.completed,&self.remaining,&self.verification,&self.next_action]{if value.len()>16384||value.contains('\0'){bail!("Invalid checkpoint field");}}
  Ok(())
 }
 pub fn decision(&self)->Decision{match self.outcome{
  Outcome::Ready=>Decision::ManualResume,Outcome::Running=>Decision::Observe,
  Outcome::TransientFailure if self.retry_count<self.retry_limit=>Decision::RetryAfter(30_u64.saturating_mul(1_u64<<self.retry_count.min(5))),
  Outcome::TransientFailure=>Decision::Inspect,Outcome::ContextFull=>Decision::PrepareHandoff,
  Outcome::QuotaLimited=>Decision::WaitForCapacity,Outcome::ApprovalRequired=>Decision::RequireApproval,
  Outcome::Uncertain=>Decision::Inspect,Outcome::Completed=>Decision::Done,Outcome::Stopped=>Decision::Stop,
 }}
 pub fn save(&self,path:&Path)->Result<()>{self.validate()?;crate::config::atomic_write(path,&serde_json::to_vec_pretty(self)?)}
 pub fn load(path:&Path)->Result<Self>{if std::fs::metadata(path)?.len()>200000{bail!("Checkpoint too large");}let s:Self=serde_json::from_slice(&std::fs::read(path)?)?;s.validate()?;Ok(s)}
 pub fn handoff(&self)->Result<String>{self.validate()?;Ok(format!("# Development handoff\n\nProject: {}\nBranch: {}\nCommit: {}\n\n## Goal\n{}\n\n## Constraints\n{}\n\n## Completed\n{}\n\n## Remaining\n{}\n\n## Verification (reported; independently verify)\n{}\n\n## Next proposed action\n{}\n\nCurrent status: {:?}. Recheck repository state, permissions and service availability. Do not retry an uncertain side effect or evade usage limits.\n",self.project,self.branch,self.commit,self.goal,self.constraints,self.completed,self.remaining,self.verification,self.next_action,self.outcome))}
}
#[cfg(test)]mod tests{use super::*;#[test]fn terminal_and_quota_never_retry(){let mut c=Checkpoint::default();for (status,decision) in [(Outcome::QuotaLimited,Decision::WaitForCapacity),(Outcome::Uncertain,Decision::Inspect),(Outcome::ContextFull,Decision::PrepareHandoff),(Outcome::Completed,Decision::Done)]{c.outcome=status;assert_eq!(c.decision(),decision);}}#[test]fn transient_budget(){let mut c=Checkpoint{outcome:Outcome::TransientFailure,..Default::default()};assert_eq!(c.decision(),Decision::RetryAfter(30));c.retry_count=3;assert_eq!(c.decision(),Decision::Inspect);}#[test]fn persistence(){let d=tempfile::tempdir().unwrap();let p=d.path().join("checkpoint.json");let c=Checkpoint{project:"owner/repo".into(),goal:"Test goal".into(),..Default::default()};c.save(&p).unwrap();assert_eq!(Checkpoint::load(&p).unwrap().project,c.project);assert!(c.handoff().unwrap().contains("Test goal"));}}
