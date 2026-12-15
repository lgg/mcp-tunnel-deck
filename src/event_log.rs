//! Bounded diagnostic log. Never persist raw child output, environment, URLs, credentials or message bodies.
use anyhow::Result;
use serde::Serialize;
use std::{collections::VecDeque,fs,io::Write,path::{Path,PathBuf}};
#[derive(Clone,Debug,Serialize,serde::Deserialize)]pub struct Event{pub at:i64,pub profile:String,pub state:String,pub pid:Option<u32>}
pub struct EventLog{root:PathBuf,events:VecDeque<Event>}
impl EventLog{
    pub fn new(root:&Path)->Self{Self{root:root.to_path_buf(),events:VecDeque::new()}}
    pub fn record(&mut self,profile:&str,state:&str,pid:Option<u32>)->Result<()>{
        let safe_profile=if !profile.is_empty()&&profile.len()<=80&&profile.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){profile}else{"redacted"};
        let safe_state=if matches!(state,"Observed"|"Stopped"|"WaitingForIp"|"WaitingForDependency"|"Running"|"Backoff"|"Failed"){state}else{"Unknown"};
        let event=Event{at:crate::relay::now(),profile:safe_profile.into(),state:safe_state.into(),pid};
        if self.events.len()>=200{self.events.pop_front();}self.events.push_back(event.clone());
        fs::create_dir_all(&self.root)?;if !crate::sessions::plain_directory(&self.root){anyhow::bail!("Invalid log directory");}let path=self.root.join("events.jsonl");
        for p in std::iter::once(path.clone()).chain((1..=3).map(|i|self.root.join(format!("events.{i}.jsonl")))){if p.exists()&&!crate::sessions::plain_file(&p){anyhow::bail!("Invalid log file");}}
        if fs::metadata(&path).map(|m|m.len()>=1024*1024).unwrap_or(false){
            let _=fs::remove_file(self.root.join("events.3.jsonl"));
            for i in (1..=2).rev(){let from=self.root.join(format!("events.{i}.jsonl"));if from.exists(){fs::rename(from,self.root.join(format!("events.{}.jsonl",i+1)))?;}}
            fs::rename(&path,self.root.join("events.1.jsonl"))?;
        }
        let mut file=fs::OpenOptions::new().create(true).append(true).open(path)?;
        serde_json::to_writer(&mut file,&event)?;file.write_all(b"\n")?;Ok(())
    }
    pub fn recent(&self)->Vec<Event>{self.events.iter().cloned().collect()}
}

#[cfg(test)]mod tests{
 use super::*;
 #[test]fn rotation_and_export_are_bounded_and_redacted(){
  let d=tempfile::tempdir().unwrap();let mut log=EventLog::new(d.path());
  for i in 0..5{fs::write(d.path().join("events.jsonl"),vec![b'x';1024*1024]).unwrap();log.record("profile","Running",Some(i)).unwrap();}
  assert!(d.path().join("events.3.jsonl").exists());assert!(!d.path().join("events.4.jsonl").exists());
  for _ in 0..220{log.record("TOKEN=private-value","https://example.com/private-value",None).unwrap();}
  assert_eq!(log.recent().len(),200);let out=serde_json::to_string(&log.recent()).unwrap();assert!(!out.contains("private-value"));assert!(out.contains("redacted"));assert!(!fs::read_to_string(d.path().join("events.jsonl")).unwrap().contains("private-value"));
 }
}

pub struct SupportProfile<'a>{pub id:&'a str,pub state:crate::supervisor::State,pub pid:Option<u32>,pub restart_count:u32,pub mcp_status:Option<crate::discovery::ProbeStatus>,pub tunnel_ready:Option<bool>}
pub fn support_bundle(profiles:&[SupportProfile<'_>],events:&[Event],relay_running:bool,ip_guard_enabled:bool)->serde_json::Value{
 let rows=profiles.iter().map(|p|serde_json::json!({"id":if !p.id.is_empty()&&p.id.len()<=80&&p.id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){p.id}else{"redacted"},"state":format!("{:?}",p.state),"pid":p.pid,"restart_count":p.restart_count,"mcp_status":p.mcp_status.map(|s|format!("{s:?}")),"tunnel_ready":p.tunnel_ready})).collect::<Vec<_>>();
 let events=events.iter().rev().take(200).rev().map(|e|Event{at:e.at,profile:if !e.profile.is_empty()&&e.profile.len()<=80&&e.profile.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){e.profile.clone()}else{"redacted".into()},state:if matches!(e.state.as_str(),"Observed"|"Stopped"|"WaitingForIp"|"WaitingForDependency"|"Running"|"Backoff"|"Failed"){e.state.clone()}else{"Unknown".into()},pid:e.pid}).collect::<Vec<_>>();
 serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"events":events,"profiles":rows,"relay_running":relay_running,"ip_guard_enabled":ip_guard_enabled})
}
#[cfg(test)]#[test]fn support_bundle_never_contains_arbitrary_profile_text(){
 let p=SupportProfile{id:"secret=credential",state:crate::supervisor::State::Failed,pid:None,restart_count:1,mcp_status:Some(crate::discovery::ProbeStatus::AuthRequired),tunnel_ready:None};
 let out=support_bundle(&[p],&[],false,true).to_string();assert!(!out.contains("credential"));assert!(out.contains("AuthRequired"));assert!(out.contains("redacted"));
}
