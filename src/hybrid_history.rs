//! Bounded local history of previously saved hybrid launch profiles.
//! Restoration reconstructs a draft; it never starts a process or grants tools.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{path::Path,collections::BTreeMap,time::{SystemTime,UNIX_EPOCH}};
use crate::config::{Config,Profile,LaunchMode};
const MAX_PROFILES:usize=100;
const PER_PROFILE:usize=5;
const MAX_BYTES:u64=4*1024*1024;
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry{pub digest:String,pub at:u64,pub profile:Profile}
type History=BTreeMap<String,Vec<Entry>>;
fn hybrid(p:&Profile)->bool{p.router.is_some()||p.id.starts_with("source-")&&p.mode==LaunchMode::Direct&&p.args.len()==2&&p.args[0]=="--bridge"}
fn digest(p:&Profile)->Result<String>{Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(p)?)))}
fn read(root:&Path)->Result<History>{
 let path=root.join("hybrid-history.json");
 match std::fs::symlink_metadata(&path){Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(History::new()),Err(e)=>return Err(e.into()),Ok(_)=>{}}
 anyhow::ensure!(crate::sessions::plain_file(&path)&&std::fs::metadata(&path)?.len()<=MAX_BYTES,"Invalid hybrid history");
 let h:History=serde_json::from_slice(&std::fs::read(path)?)?;
 anyhow::ensure!(h.len()<=MAX_PROFILES,"Hybrid history limit exceeded");
 for(id,rows)in &h{anyhow::ensure!(rows.len()<=PER_PROFILE,"Hybrid history entry limit exceeded");for row in rows{anyhow::ensure!(&row.profile.id==id&&hybrid(&row.profile)&&digest(&row.profile)?==row.digest,"Hybrid history integrity mismatch");row.profile.validate()?;}}
 Ok(h)
}
pub fn list(root:&Path,current:&Profile)->Result<Vec<Entry>>{
 anyhow::ensure!(hybrid(current),"Not a managed hybrid profile");
 let key=digest(current)?;
 Ok(read(root)?.remove(&current.id).unwrap_or_default().into_iter().filter(|row|row.digest!=key).collect())
}
pub(crate) fn record(previous:&Config,next:&Config,root:&Path)->Result<()>{
 let mut changes=Vec::new();
 for p in &previous.profiles{
  if !hybrid(p){continue;}
  // Display/autostart edits alone need no launch rollback entry.
  if let Some(n)=next.profiles.iter().find(|n|n.id==p.id){
   if p.router==n.router&&p.args==n.args&&p.endpoint==n.endpoint&&p.probe_auth_secret==n.probe_auth_secret&&p.executable==n.executable&&p.env==n.env&&p.secret_env==n.secret_env{continue;}
  }else{continue;} // Removal is a separate reviewed action; do not retain deleted profile authority.
  changes.push(p);
 }
 if changes.is_empty(){return Ok(());}
 let mut h=read(root)?;
 let at=SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
 for p in changes{
  let key=digest(p)?;let rows=h.entry(p.id.clone()).or_default();
  rows.retain(|row|row.digest!=key);rows.insert(0,Entry{digest:key,at,profile:p.clone()});rows.truncate(PER_PROFILE);
 }
 h.retain(|id,_|next.profiles.iter().any(|p|&p.id==id&&hybrid(p)));
 let bytes=serde_json::to_vec(&h)?;anyhow::ensure!(bytes.len() as u64<=MAX_BYTES,"Hybrid history storage limit reached");
 crate::config::atomic_write(&root.join("hybrid-history.json"),&bytes).context("Unable to preserve previous hybrid configuration")
}
#[cfg(test)]mod tests{
 use super::*;
 fn source()->Profile{Profile{id:"source-fixture".into(),name:"Fixture".into(),mode:LaunchMode::Direct,endpoint:"http://127.0.0.1:9050/mcp".into(),executable:"fixture.exe".into(),args:vec!["--bridge".into(),"old.json".into()],..Default::default()}}
 #[test]fn history_keeps_only_previous_launch_identity_and_bounds(){
  let d=tempfile::tempdir().unwrap();let mut old=Config::default();old.profiles=vec![source()];let mut next=old.clone();next.profiles[0].name="Renamed".into();record(&old,&next,d.path()).unwrap();assert!(list(d.path(),&next.profiles[0]).unwrap().is_empty());
  for i in 0..8{let mut n=next.clone();n.profiles[0].args[1]=format!("{i}.json");record(&next,&n,d.path()).unwrap();next=n;}
  let rows=list(d.path(),&next.profiles[0]).unwrap();assert_eq!(rows.len(),5);assert_eq!(rows[0].profile.args[1],"6.json");assert!(rows.iter().all(|r|r.profile.id=="source-fixture"));
 }
}

pub(crate) fn retained_profiles(root:&Path,config:&Config)->Result<Vec<Profile>>{
 Ok(read(root)?.into_iter().filter(|(id,_)|config.profiles.iter().any(|p|&p.id==id&&hybrid(p))).flat_map(|(_,rows)|rows.into_iter().map(|r|r.profile)).collect())
}
