//! Bounded diagnostic log. Never persist raw child output, environment, URLs, credentials or message bodies.
use anyhow::Result;
use serde::Serialize;
use std::{collections::VecDeque,fs,io::Write,path::{Path,PathBuf}};
#[derive(Clone,Debug,Serialize)]pub struct Event{pub at:i64,pub profile:String,pub state:String,pub pid:Option<u32>}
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
