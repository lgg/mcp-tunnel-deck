use anyhow::{bail, Context, Result};
use serde::{Deserialize,Serialize};
use std::collections::{BTreeMap,BTreeSet};
use sha2::{Digest,Sha256};
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct RelayConfig { pub port:u16,pub neo_url:String,pub chat_enabled:bool,pub targets:BTreeMap<String,Target> }
impl Default for RelayConfig {
    fn default()->Self {Self{port:9030,neo_url:"http://127.0.0.1:9010/mcp".into(),chat_enabled:false,targets:BTreeMap::new()}}
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Target {pub url:String,pub message:String,pub max_per_day:u32,pub dry_run:bool}
impl Default for Target {
    fn default()->Self{Self{url:String::new(),message:String::new(),max_per_day:5,dry_run:true}}
}
impl Target {
    pub fn fingerprint(&self)->Result<String>{Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(self)?)))}
    pub fn validate(&self)->Result<()> {
        let id=self.url.strip_prefix("https://chatgpt.com/c/").context("Target must be an exact existing ChatGPT chat URL")?;
        if uuid::Uuid::parse_str(id).map(|u|u.to_string()!=id).unwrap_or(true){bail!("Invalid chat UUID");}
        if self.message.trim().is_empty()||self.message.trim()!=self.message||self.message.chars().count()>2000||self.message.contains(['\0','\r']){bail!("Message must be trimmed, 1–2000 characters, LF line endings");}
        if !(1..=20).contains(&self.max_per_day){bail!("Daily budget must be 1–20");}
        Ok(())
    }
}
impl RelayConfig {
    pub fn validate(&self)->Result<()> {
        if self.port<1024{bail!("Invalid Relay port");}
        let url=crate::discovery::validate_endpoint(&self.neo_url)?;
        let port=url.port().context("Neo requires an explicit port")?;
        if url.scheme()!="http"||url.host_str()!=Some("127.0.0.1")||url.path()!="/mcp"||url.query().is_some()||port==self.port||self.neo_url!=format!("http://127.0.0.1:{port}/mcp"){bail!("Neo must use a separate literal loopback MCP endpoint");}
        if self.targets.len()>20{bail!("Maximum 20 targets");}
        let mut urls=BTreeSet::new();
        for(alias,target)in &self.targets {
            if alias.is_empty()||alias.len()>48||!alias.as_bytes()[0].is_ascii_alphanumeric()||!alias.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){bail!("Invalid target alias");}
            target.validate()?;
            if !urls.insert(&target.url){bail!("Duplicate chat URL");}
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn defaults_safe(){let c=RelayConfig::default();assert!(!c.chat_enabled);c.validate().unwrap();}
    #[test]fn exact_target_and_fingerprint(){let mut t=Target{url:"https://chatgpt.com/c/00000000-0000-0000-0000-000000000001".into(),message:"Test".into(),..Target::default()};t.validate().unwrap();let f=t.fingerprint().unwrap();t.dry_run=false;assert_ne!(f,t.fingerprint().unwrap());t.url.push_str("?x=1");assert!(t.validate().is_err());}
}
