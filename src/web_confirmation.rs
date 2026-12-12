//! Manual user evidence, never inferred from protocol or provider probes.
use crate::config::{Config,Profile};
use anyhow::{bail,Result};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},path::Path,time::{SystemTime,UNIX_EPOCH}};

#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Consumer { ChatGpt, Gemini, Claude }
impl Consumer {
    pub const ALL:[Self;3]=[Self::ChatGpt,Self::Gemini,Self::Claude];
    pub fn label(self)->&'static str{match self{Self::ChatGpt=>"ChatGPT web",Self::Gemini=>"Gemini web",Self::Claude=>"Claude web"}}
    pub fn docs(self)->&'static str{match self{
        Self::ChatGpt=>"https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt",
        Self::Gemini=>"https://support.google.com/gemini/answer/17209137",
        Self::Claude=>"https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp",
    }}
    pub fn guidance(self)->&'static str{match self{Self::ChatGpt=>"web_chatgpt_hint",Self::Gemini=>"web_gemini_hint",Self::Claude=>"web_claude_hint"}}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum StaleReason{AppRestart,RuntimeChanged,ConfigChanged,SecretChanged,NetworkChanged}
impl StaleReason{
    pub fn key(self)->&'static str{match self{Self::AppRestart=>"web_stale_app",Self::RuntimeChanged=>"web_stale_runtime",Self::ConfigChanged=>"web_stale_config",Self::SecretChanged=>"web_stale_secret",Self::NetworkChanged=>"web_stale_network"}}
}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmation{
    pub confirmed_at:u64,
    pub fingerprint:String,
    pub stale:Option<StaleReason>,
}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Store{rows:BTreeMap<String,BTreeMap<Consumer,Confirmation>>}
fn fingerprint(config:&Config,p:&Profile)->String{
    // Exclude appearance, names and autostart preferences. Keep connection identity,
    // route, provider and launch configuration. No plaintext credential values stored.
    let mut profile=p.clone();
    if let Ok(url)=p.endpoint_url(){profile.endpoint=url.to_string();}
    profile.name.clear();profile.auto_start=false;profile.restart=false;profile.hide_console=false;
    let client=if profile.tunnel.as_ref().is_some_and(|t|t.provider.is_default()){Some(&config.tunnel_client)}else{None};
    // A shared router schema change invalidates the linked tunnel's manual
    // confirmation even when the tunnel's own endpoint and provider stay fixed.
    let router_plans=config.profiles.iter().filter(|r|profile.depends_on.contains(&r.id)).filter_map(|r|r.router.as_ref()).collect::<Vec<_>>();
    let serialized=if router_plans.is_empty(){serde_json::to_vec(&(profile,client))}else{serde_json::to_vec(&(profile,client,router_plans))}.expect("serializable profile");
    format!("{:x}",Sha256::digest(serialized))
}
impl Store{
    pub fn load(path:&Path)->Result<Self>{
        if !path.exists(){return Ok(Self::default());}
        if !crate::sessions::plain_file(path)||std::fs::metadata(path)?.len()>1024*1024{bail!("Invalid web confirmation store");}
        let result:Self=serde_json::from_slice(&std::fs::read(path)?)?;
        if result.rows.len()>500||result.rows.iter().any(|(id,rows)|id.is_empty()||id.len()>80||!id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))||rows.values().any(|v|v.fingerprint.len()!=64||!v.fingerprint.bytes().all(|b|b.is_ascii_hexdigit()))){bail!("Invalid web confirmation record");}
        Ok(result)
    }
    pub fn save(&self,path:&Path)->Result<()>{crate::config::atomic_write(path,&serde_json::to_vec_pretty(self)?)}
    pub fn get(&self,id:&str,consumer:Consumer)->Option<&Confirmation>{self.rows.get(id)?.get(&consumer)}
    pub fn set(&mut self,config:&Config,id:&str,consumer:Consumer,confirmed:bool)->Result<()>{
        let p=config.profiles.iter().find(|p|p.id==id).ok_or_else(||anyhow::anyhow!("Profile no longer exists"))?;
        if !confirmed{
            if let Some(rows)=self.rows.get_mut(id){rows.remove(&consumer);if rows.is_empty(){self.rows.remove(id);}}
            return Ok(());
        }
        p.endpoint_url()?;
        if self.rows.len()>=500&&!self.rows.contains_key(id){bail!("Web confirmation store is full");}
        let confirmed_at=SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        self.rows.entry(id.into()).or_default().insert(consumer,Confirmation{confirmed_at,fingerprint:fingerprint(config,p),stale:None});
        Ok(())
    }
    pub fn mark(&mut self,ids:Option<&BTreeSet<String>>,reason:StaleReason)->bool{
        let mut changed=false;
        for (id,rows) in &mut self.rows{
            if ids.is_some_and(|ids|!ids.contains(id)){continue;}
            for value in rows.values_mut(){if value.stale.is_none(){value.stale=Some(reason);changed=true;}}
        }
        changed
    }
    pub fn reconcile(&mut self,config:&Config)->bool{
        let mut changed=false;
        for (id,rows) in &mut self.rows{
            let current=config.profiles.iter().find(|p|p.id==*id).map(|p|fingerprint(config,p));
            for value in rows.values_mut(){
                if current.as_ref()!=Some(&value.fingerprint)&&value.stale!=Some(StaleReason::ConfigChanged){value.stale=Some(StaleReason::ConfigChanged);changed=true;}
            }
        }
        changed
    }
}
/// An owned process restart affects dependent tunnels and connections to the same origin.
pub fn runtime_affected(config:&Config,id:&str)->BTreeSet<String>{
    let mut affected=BTreeSet::from([id.to_owned()]);
    if let Some(p)=config.profiles.iter().find(|p|p.id==id){
        if let Ok(endpoint)=p.endpoint_url(){
            affected.extend(config.profiles.iter().filter(|v|v.origin==p.origin&&v.endpoint_url().ok().as_ref()==Some(&endpoint)).map(|v|v.id.clone()));
        }
    }
    expand_affected(config,affected)
}
fn expand_affected(config:&Config,mut affected:BTreeSet<String>)->BTreeSet<String>{
    loop{let count=affected.len();for p in &config.profiles{if p.depends_on.iter().any(|d|affected.contains(d))||p.router.as_ref().is_some_and(|r|r.sources.iter().any(|s|affected.contains(&s.selection.profile_id))){affected.insert(p.id.clone());}}if affected.len()==count{return affected;}}
}
pub fn secret_affected(config:&Config,secret:&str)->BTreeSet<String>{
    expand_affected(config,config.profiles.iter().filter(|p|p.probe_auth_secret.eq_ignore_ascii_case(secret)||p.secret_env.values().any(|id|id.eq_ignore_ascii_case(secret))||p.tunnel.as_ref().is_some_and(|t|[t.provider_secret.as_str(),t.tunnel_id_secret.as_str(),t.api_key_secret.as_str(),t.lan_forward_secret.as_str(),t.remote_probe_secret.as_str()].iter().any(|id|id.eq_ignore_ascii_case(secret)))).map(|p|p.id.clone()).collect())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn persisted_manual_confirmation_is_per_consumer_and_stale_survives(){
        let c=Config::default();let id=&c.profiles[0].id;let dir=tempfile::tempdir().unwrap();let path=dir.path().join("confirmations.json");
        let mut s=Store::default();s.set(&c,id,Consumer::ChatGpt,true).unwrap();assert!(s.get(id,Consumer::Gemini).is_none());
        let mark=s.get(id,Consumer::ChatGpt).unwrap().clone();
        assert!(s.mark(None,StaleReason::RuntimeChanged));s.save(&path).unwrap();
        let mut s=Store::load(&path).unwrap();let stale=s.get(id,Consumer::ChatGpt).unwrap();assert_eq!(stale.confirmed_at,mark.confirmed_at);assert_eq!(stale.stale,Some(StaleReason::RuntimeChanged));
        s.set(&c,id,Consumer::ChatGpt,true).unwrap();assert!(s.get(id,Consumer::ChatGpt).unwrap().stale.is_none());
        s.set(&c,id,Consumer::Gemini,true).unwrap();s.set(&c,id,Consumer::ChatGpt,false).unwrap();assert!(s.get(id,Consumer::ChatGpt).is_none());assert!(s.get(id,Consumer::Gemini).is_some());
    }
    #[test]fn configuration_changes_preserve_historical_check(){
        let mut c=Config::default();let id=c.profiles[0].id.clone();let mut s=Store::default();s.set(&c,&id,Consumer::Claude,true).unwrap();
        c.dark=!c.dark;c.locale="ru".into();c.profiles[0].name="Renamed".into();assert!(!s.reconcile(&c));
        c.profiles[0].endpoint="http://127.0.0.1:9988/mcp".into();assert!(s.reconcile(&c));assert_eq!(s.get(&id,Consumer::Claude).unwrap().stale,Some(StaleReason::ConfigChanged));
    }
    #[test]fn secret_aliases_are_case_insensitive(){let mut c=Config::default();c.profiles[0].probe_auth_secret="Token-A".into();assert!(secret_affected(&c,"token-a").contains(&c.profiles[0].id));}
    #[test]fn shared_origin_restart_affects_all_connections(){
        let mut c=Config::default();let mut p=c.profiles[0].clone();p.id="tunnel".into();p.tunnel=Some(Default::default());c.profiles.push(p);
        let affected=runtime_affected(&c,"browser-neo");assert!(affected.contains("tunnel"));assert!(!affected.contains("mobile-mcp"));
    }
}
