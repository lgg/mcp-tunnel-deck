//! Bounded diagnostic log. Never persist raw child output, environment, URLs, credentials or message bodies.
use anyhow::Result;
use serde::Serialize;
use std::{collections::VecDeque,fs,io::Write,path::{Path,PathBuf}};
#[derive(Clone,Debug,Serialize)]pub struct Event{pub at:i64,pub profile:String,pub state:String,pub pid:Option<u32>}
pub struct EventLog{root:PathBuf,events:VecDeque<Event>}
impl EventLog{
    pub fn new(root:&Path)->Self{Self{root:root.to_path_buf(),events:VecDeque::new()}}
    pub fn record(&mut self,profile:&str,state:&str,pid:Option<u32>)->Result<()>{
        let event=Event{at:crate::relay::now(),profile:profile.into(),state:state.into(),pid};
        if self.events.len()>=200{self.events.pop_front();}self.events.push_back(event.clone());
        fs::create_dir_all(&self.root)?;let path=self.root.join("events.jsonl");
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
