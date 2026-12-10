//! One-shot, configuration-bound resume intent. No credentials or commands are stored.
use anyhow::{bail,Context,Result};
use serde::{Deserialize,Serialize};
use std::{collections::BTreeSet,path::Path};
use crate::config::{Config,LaunchMode};
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan{pub schema:u32,pub nonce:String,pub config_digest:String,pub target_digest:String,pub created:i64,pub profiles:Vec<String>}
pub fn valid_nonce(v:&str)->bool{v.len()==32&&v.bytes().all(|b|b.is_ascii_hexdigit())}
fn file(root:&Path)->std::path::PathBuf{root.join("update-resume.json")}
impl Plan{
 pub fn create(root:&Path,config:&Config,profiles:Vec<String>,target_digest:&str)->Result<Self>{
  let disk=Config::load(&root.join("config.json"))?;
  if serde_json::to_value(&disk)?!=serde_json::to_value(config)?{bail!("Saved configuration differs from the active configuration; reload before updating");}
  let p=Self{schema:1,nonce:uuid::Uuid::new_v4().simple().to_string(),config_digest:crate::updates::digest_file(&root.join("config.json"))?,target_digest:target_digest.to_owned(),created:chrono::Utc::now().timestamp(),profiles};p.validate(root,config)?;Ok(p)
 }
 fn validate(&self,root:&Path,config:&Config)->Result<()>{
  let age=chrono::Utc::now().timestamp().saturating_sub(self.created);
  if self.schema!=1||self.target_digest.len()!=64||!self.target_digest.bytes().all(|b|b.is_ascii_hexdigit())||!valid_nonce(&self.nonce)||!(0..=1800).contains(&age)||self.profiles.len()>100{bail!("Invalid or expired update resume intent");}
  if !crate::sessions::plain_file(&root.join("config.json"))||self.config_digest!=crate::updates::digest_file(&root.join("config.json"))?{bail!("Configuration changed since update was approved");}
  let mut seen=BTreeSet::new();
  for id in &self.profiles{if !seen.insert(id)||!config.profiles.iter().any(|p|p.id==*id&&p.mode!=LaunchMode::Observe){bail!("Invalid managed profile in update resume intent");}}
  Ok(())
 }
 pub fn save(&self,root:&Path)->Result<()>{if file(root).exists(){bail!("Previous update intent exists; inspect it first");}crate::config::atomic_write(&file(root),&serde_json::to_vec_pretty(self)?)}
 pub fn read(root:&Path,config:&Config,nonce:&str)->Result<Option<Self>>{
  let path=file(root);if !path.exists(){return Ok(None);}
  if !crate::sessions::plain_file(&path)||std::fs::metadata(&path)?.len()>32*1024{bail!("Invalid update resume file");}
  let p:Self=serde_json::from_slice(&std::fs::read(&path)?)?;
  if p.nonce!=nonce{bail!("Update resume nonce mismatch");}p.validate(root,config)?;
  Ok(Some(p))
 }
 pub fn take(root:&Path,config:&Config,nonce:&str)->Result<Option<Self>>{
  let Some(p)=Self::read(root,config,nonce)?else{return Ok(None);};
  let exe=root.parent().context("Missing portable root")?.join("TunnelDeck.exe");
  if crate::updates::digest_file(&exe)?!=p.target_digest{bail!("Running executable does not match approved update");}
  std::fs::remove_file(file(root)).context("Cannot consume update resume intent")?;Ok(Some(p))
 }
}
pub fn exists(root:&Path)->bool{file(root).exists()}
pub fn discard(root:&Path)->Result<()>{let p=file(root);if p.exists(){if !crate::sessions::plain_file(&p){bail!("Invalid update intent path");}std::fs::remove_file(p)?;}Ok(())}
#[cfg(test)]mod tests{use super::*;
 #[test]fn intent_is_single_use_and_bound_to_configuration(){let d=tempfile::tempdir().unwrap();let root=d.path().join("data");let exe=d.path().join("TunnelDeck.exe");std::fs::write(&exe,b"fixture").unwrap();let digest=crate::updates::digest_file(&exe).unwrap();let mut c=Config::default();c.profiles[0].mode=LaunchMode::Direct;c.profiles[0].executable="example.exe".into();c.save(&root.join("config.json")).unwrap();let p=Plan::create(&root,&c,vec!["browser-neo".into()],&digest).unwrap();p.save(&root).unwrap();assert!(Plan::take(&root,&c,"wrong").is_err());std::fs::write(&exe,b"wrong").unwrap();assert!(Plan::take(&root,&c,&p.nonce).is_err());std::fs::write(&exe,b"fixture").unwrap();assert!(Plan::take(&root,&c,&p.nonce).unwrap().is_some());assert!(Plan::take(&root,&c,&p.nonce).unwrap().is_none());}
 #[test]fn changed_saved_configuration_blocks_resume(){let d=tempfile::tempdir().unwrap();let mut c=Config::default();c.save(&d.path().join("config.json")).unwrap();let p=Plan::create(d.path(),&c,vec![],&"a".repeat(64)).unwrap();p.save(d.path()).unwrap();c.dark=!c.dark;c.save(&d.path().join("config.json")).unwrap();assert!(Plan::read(d.path(),&c,&p.nonce).is_err());assert!(exists(d.path()));}
 #[test]fn observe_profiles_never_resume(){let d=tempfile::tempdir().unwrap();let c=Config::default();c.save(&d.path().join("config.json")).unwrap();assert!(Plan::create(d.path(),&c,vec!["browser-neo".into()],&"a".repeat(64)).is_err());}
}
