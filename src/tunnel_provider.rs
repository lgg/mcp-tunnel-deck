//! Provider contract. The supervisor owns processes; adapters only validate, prepare and probe.
use anyhow::{bail,Context,Result};
use serde::{Deserialize,Serialize};
use std::{future::Future,pin::Pin,path::Path,time::Duration};
use crate::{config::{LaunchMode,Profile},tunnel::{Binding,ClientSettings},vault::SecretProvider};

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Kind{#[default]OpenAi,Cloudflare,Ngrok,Custom}
impl Kind{
 pub const ALL:[Self;4]=[Self::OpenAi,Self::Cloudflare,Self::Ngrok,Self::Custom];
 pub fn is_default(&self)->bool{*self==Self::OpenAi}
 pub fn label(self)->&'static str{match self{Self::OpenAi=>"OpenAI Secure MCP Tunnel",Self::Cloudflare=>"Cloudflare Tunnel",Self::Ngrok=>"ngrok",Self::Custom=>"Custom"}}
 pub fn docs(self)->&'static str{match self{Self::OpenAi=>"https://github.com/openai/tunnel-client",Self::Cloudflare=>"https://developers.cloudflare.com/tunnel/",Self::Ngrok=>"https://ngrok.com/docs/gateway/agent/",Self::Custom=>"https://github.com/lgg/mcp-tunnel-deck/blob/master/docs/tunnel-providers.md"}}
 pub fn adapter(self)->&'static dyn TunnelProvider{match self{Self::OpenAi=>&OpenAi,Self::Cloudflare=>&Cloudflare,Self::Ngrok=>&Ngrok,Self::Custom=>&Custom}}
}
pub type Probe<'a>=Pin<Box<dyn Future<Output=Result<bool>>+Send+'a>>;
pub type Diagnose<'a>=Pin<Box<dyn Future<Output=Result<String>>+Send+'a>>;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum UpdatePolicy{ManagedOpenAi,External}
pub trait TunnelProvider:Send+Sync{
 fn schema_version(&self)->u32{1}
 fn update_policy(&self)->UpdatePolicy{UpdatePolicy::External}
 fn validate(&self,b:&Binding,mode:&LaunchMode)->Result<()>;
 fn prepare(&self,p:&Profile,settings:&ClientSettings,portable:&Path)->Result<Profile>;
 fn health<'a>(&'a self,b:&'a Binding)->Probe<'a>;
 fn doctor<'a>(&'a self,p:&'a Profile,vault:&'a dyn SecretProvider)->Diagnose<'a>;
}
struct OpenAi;struct Cloudflare;struct Ngrok;struct Custom;
impl TunnelProvider for OpenAi{
 fn update_policy(&self)->UpdatePolicy{UpdatePolicy::ManagedOpenAi}
 fn validate(&self,b:&Binding,mode:&LaunchMode)->Result<()>{b.validate_openai(mode)}
 fn prepare(&self,p:&Profile,s:&ClientSettings,root:&Path)->Result<Profile>{crate::tunnel::prepare_openai(p,s,root)}
 fn health<'a>(&'a self,b:&'a Binding)->Probe<'a>{Box::pin(crate::tunnel::health_openai(b))}
 fn doctor<'a>(&'a self,p:&'a Profile,v:&'a dyn SecretProvider)->Diagnose<'a>{Box::pin(crate::tunnel::doctor_openai(p,v))}
}
fn valid_ref(s:&str)->bool{!s.is_empty()&&s.len()<=100&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn valid_name(s:&str)->bool{!s.is_empty()&&s.len()<=100&&!s.starts_with('-')&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b'.'))}
fn valid_path(s:&str)->bool{s.starts_with('/')&&!s.starts_with("//")&&s.len()<=200&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'/'|b'-'|b'_'|b'.'))&&!s.split('/').any(|p|matches!(p,"."|".."))}
fn validate_external(b:&Binding,mode:&LaunchMode)->Result<()>{
 if *mode==LaunchMode::Direct&&!b.external_route_ack{bail!("Review the provider route and remote authentication before enabling launch");}
 if !b.provider_secret.is_empty()&&!valid_ref(&b.provider_secret){bail!("Invalid provider vault reference");}
 if !b.tunnel_id_secret.is_empty()||!b.api_key_secret.is_empty(){bail!("Remove unused OpenAI credential references from this provider profile");}
 Ok(())
}
fn base(p:&Profile)->Result<Profile>{
 let mut p=p.clone();
 if p.mode==LaunchMode::Observe{return Ok(p);}
 let exe=Path::new(&p.executable);
 if !exe.is_absolute()||!exe.is_file(){bail!("Select the existing provider executable by absolute path");}
 #[cfg(windows)]if !exe.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("exe")){bail!("Use a native EXE; scripts require an explicit interpreter");}
 p.hide_console=true;Ok(p)
}
fn set_secret(p:&mut Profile,key:&str,id:&str){
 p.env.retain(|k,_|!k.eq_ignore_ascii_case(key));p.secret_env.retain(|k,_|!k.eq_ignore_ascii_case(key));if !id.is_empty(){p.secret_env.insert(key.into(),id.into());}
}
fn http()->Result<reqwest::Client>{Ok(reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(3)).build()?)}
async fn status(b:&Binding,path:&str)->Result<bool>{if !valid_path(path){bail!("Invalid loopback health path");}Ok(http()?.get(format!("{}{path}",b.health_url())).send().await?.status().is_success())}
async fn diagnose_external(p:&Profile)->Result<String>{
 let b=p.tunnel.as_ref().context("Missing tunnel binding")?;
 let endpoint=if p.probe_auth_secret.is_empty(){Some(crate::discovery::probe_origin(&p.endpoint,p.origin,p.lan_authorized,false,None).await.0==crate::discovery::ProbeStatus::Reachable)}else{None};
 let ready=b.provider.adapter().health(b).await.unwrap_or(false);
 Ok(format!("MCP origin: {} · provider local readiness: {} · remote routing/authentication not verified",match endpoint{Some(true)=>"ready",Some(false)=>"unavailable",None=>"authenticated probe is shown in Inspector"},if ready{"ready"}else{"unavailable"}))
}
impl TunnelProvider for Cloudflare{
 fn validate(&self,b:&Binding,m:&LaunchMode)->Result<()>{
  validate_external(b,m)?;if b.profile_file.is_some(){bail!("Cloudflare adapter uses a remotely managed named tunnel, not an OpenAI YAML file");}
  if *m==LaunchMode::Direct&&!valid_ref(&b.provider_secret){bail!("Cloudflare requires TUNNEL_TOKEN vault reference");}Ok(())
 }
 fn prepare(&self,p:&Profile,_:&ClientSettings,_:&Path)->Result<Profile>{
  let mut p=base(p)?;if p.mode==LaunchMode::Observe{return Ok(p);}
  let b=p.tunnel.clone().context("Missing Cloudflare binding")?;self.validate(&b,&p.mode)?;
  p.args=vec!["tunnel".into(),"--no-autoupdate".into(),"--metrics".into(),format!("127.0.0.1:{}",b.health_port),"run".into()];
  set_secret(&mut p,"TUNNEL_TOKEN",&b.provider_secret);Ok(p)
 }
 fn health<'a>(&'a self,b:&'a Binding)->Probe<'a>{Box::pin(status(b,"/ready"))}
 fn doctor<'a>(&'a self,p:&'a Profile,_:&'a dyn SecretProvider)->Diagnose<'a>{Box::pin(diagnose_external(p))}
}
fn ngrok_config(b:&Binding)->Result<()>{ngrok_config_route(b,None)}
fn ngrok_config_route(b:&Binding,lan_port:Option<u16>)->Result<()>{
 let path=b.profile_file.as_ref().context("Select a preconfigured ngrok YAML file")?;
 if !path.is_absolute()||!path.is_file()||std::fs::metadata(path)?.len()>1024*1024{bail!("Invalid ngrok config path");}
 let raw=std::fs::read(path)?;let v:serde_yaml::Value=serde_yaml::from_slice(&raw).map_err(|_|anyhow::anyhow!("Invalid ngrok YAML"))?;
 let addr=v.get("agent").and_then(|a|a.get("web_addr")).and_then(|x|x.as_str()).or_else(||v.get("web_addr").and_then(|x|x.as_str()));
 if addr!=Some(format!("127.0.0.1:{}",b.health_port).as_str()){bail!("ngrok web_addr must match the configured loopback health port");}
 let named=v.get("tunnels").and_then(|x|x.get(b.provider_name.as_str())).is_some()||v.get("endpoints").and_then(|x|x.as_sequence()).map(|a|a.iter().any(|e|e.get("name").and_then(|x|x.as_str())==Some(b.provider_name.as_str()))).unwrap_or(false);
 if !named{bail!("Named endpoint is not present in the selected ngrok config");}
 if let Some(port)=lan_port{
    let v2=v.get("tunnels").and_then(|x|x.get(b.provider_name.as_str())).and_then(|x|x.get("addr")).and_then(|x|x.as_str());
    let v3=v.get("endpoints").and_then(|x|x.as_sequence()).and_then(|a|a.iter().find(|e|e.get("name").and_then(|x|x.as_str())==Some(b.provider_name.as_str()))).and_then(|e|e.get("upstream")).and_then(|e|e.get("url")).and_then(|e|e.as_str());
    let target=v2.or(v3).and_then(|u|reqwest::Url::parse(u).ok());
    if !target.is_some_and(|u|u.scheme()=="http"&&u.host_str()==Some("127.0.0.1")&&u.port_or_known_default()==Some(port)&&u.path()=="/"&&u.query().is_none()&&u.fragment().is_none()&&u.username().is_empty()&&u.password().is_none()){bail!("Named ngrok endpoint must map to the exact guarded loopback LAN relay port");}
 }Ok(())
}
async fn ngrok_ready(b:&Binding)->Result<bool>{
 if !valid_name(&b.provider_name){return Ok(false);}
 let mut response=http()?.get(format!("{}/api/tunnels",b.health_url())).send().await?.error_for_status()?;
 let mut bytes=Vec::new();while let Some(chunk)=response.chunk().await?{if bytes.len()+chunk.len()>512*1024{bail!("ngrok response too large");}bytes.extend_from_slice(&chunk);}
 let v:serde_json::Value=serde_json::from_slice(&bytes).map_err(|_|anyhow::anyhow!("Invalid ngrok local API response"))?;
 Ok(v.get("tunnels").and_then(|x|x.as_array()).map(|a|a.iter().any(|t|t.get("name").and_then(|x|x.as_str())==Some(b.provider_name.as_str())&&t.get("public_url").and_then(|x|x.as_str()).and_then(|s|reqwest::Url::parse(s).ok()).is_some_and(|u|u.scheme()=="https"&&u.host_str().is_some()&&u.username().is_empty()&&u.password().is_none()))).unwrap_or(false))
}
impl TunnelProvider for Ngrok{
 fn validate(&self,b:&Binding,m:&LaunchMode)->Result<()>{
  validate_external(b,m)?;if !valid_name(&b.provider_name){bail!("Enter the exact named ngrok endpoint");}
  if *m==LaunchMode::Direct&&!b.profile_file.as_ref().is_some_and(|p|p.is_absolute()){bail!("Select the absolute ngrok config path");}Ok(())
 }
 fn prepare(&self,p:&Profile,_:&ClientSettings,_:&Path)->Result<Profile>{
  let mut p=base(p)?;if p.mode==LaunchMode::Observe{return Ok(p);}
  let b=p.tunnel.clone().context("Missing ngrok binding")?;self.validate(&b,&p.mode)?;if p.origin!=crate::discovery::Origin::Local{ngrok_config_route(&b,b.lan_forward_port)?;}else{ngrok_config(&b)?;}
  p.args=vec!["start".into(),b.provider_name.clone(),"--config".into(),b.profile_file.as_ref().context("Missing config")?.to_string_lossy().into_owned()];
  if !b.provider_secret.is_empty(){set_secret(&mut p,"NGROK_AUTHTOKEN",&b.provider_secret);}Ok(p)
 }
 fn health<'a>(&'a self,b:&'a Binding)->Probe<'a>{Box::pin(ngrok_ready(b))}
 fn doctor<'a>(&'a self,p:&'a Profile,_:&'a dyn SecretProvider)->Diagnose<'a>{Box::pin(diagnose_external(p))}
}
impl TunnelProvider for Custom{
 fn validate(&self,b:&Binding,m:&LaunchMode)->Result<()>{validate_external(b,m)?;if !valid_path(&b.ready_path){bail!("Custom provider requires a valid local HTTP readiness path");}if !b.provider_secret.is_empty()||b.profile_file.is_some(){bail!("Use the standard secret environment and argument fields for custom providers");}Ok(())}
 fn prepare(&self,p:&Profile,_:&ClientSettings,_:&Path)->Result<Profile>{
  let mut p=base(p)?;if p.mode==LaunchMode::Observe{return Ok(p);}
  let b=p.tunnel.as_ref().context("Missing custom binding")?;self.validate(b,&p.mode)?;
  if p.args.len()>100||p.args.iter().any(|a|a.len()>4096||a.contains('\0')){bail!("Invalid custom argv");}
  // Only exact documented tokens, no evaluation or shell expansion.
  p.args=p.args.iter().map(|a|match a.as_str(){"{endpoint}"=>p.endpoint.clone(),"{health_address}"=>format!("127.0.0.1:{}",b.health_port),_=>a.clone()}).collect();Ok(p)
 }
 fn health<'a>(&'a self,b:&'a Binding)->Probe<'a>{Box::pin(status(b,&b.ready_path))}
 fn doctor<'a>(&'a self,p:&'a Profile,_:&'a dyn SecretProvider)->Diagnose<'a>{Box::pin(diagnose_external(p))}
}
/// Export a local consumer config without modifying Gemini CLI settings or exporting credentials.
pub fn gemini_config(p:&Profile)->Result<String>{
 if p.tunnel.is_some(){bail!("Select the underlying local MCP, not a tunnel profile");}
 if !p.probe_auth_secret.is_empty(){bail!("Configure authentication separately in Gemini CLI; no token export");}
 let url=crate::discovery::validate_endpoint(&p.endpoint)?;
 if url.query().is_some(){bail!("MCP URLs with query strings are not exported");}
 let key=if url.path().trim_end_matches('/').ends_with("/sse"){"url"}else{"httpUrl"};
 let mut item=serde_json::Map::new();item.insert(key.into(),serde_json::Value::String(p.endpoint.clone()));
 let mut servers=serde_json::Map::new();servers.insert(p.id.clone(),serde_json::Value::Object(item));
 Ok(serde_json::to_string_pretty(&serde_json::json!({"mcpServers":servers}))?)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn custom_validation_rejects_bad_path_and_unreviewed_launch(){
  let mut b=Binding{provider:Kind::Custom,ready_path:"//remote".into(),..Default::default()};assert!(b.validate(&LaunchMode::Observe).is_err());b.ready_path="/ready".into();assert!(b.validate(&LaunchMode::Direct).is_err());b.external_route_ack=true;assert!(b.validate(&LaunchMode::Direct).is_ok());
 }
 #[test]fn legacy_config_roundtrip(){let b:Binding=serde_json::from_str(r#"{"health_port":8081,"tunnel_id_secret":"id","api_key_secret":"key"}"#).unwrap();assert_eq!(b.provider,Kind::OpenAi);assert!(b.validate(&LaunchMode::Direct).is_ok());let value=serde_json::to_value(b).unwrap();assert!(value.get("provider").is_none());}
 #[test]fn cloudflare_launch_is_secret_env_only(){
  let d=tempfile::tempdir().unwrap();let exe=d.path().join("cloudflared.exe");std::fs::write(&exe,b"fixture").unwrap();
  let p=Profile{mode:LaunchMode::Direct,executable:exe.to_string_lossy().into_owned(),endpoint:"http://127.0.0.1:9010/mcp".into(),tunnel:Some(Binding{provider:Kind::Cloudflare,provider_secret:"cf-token".into(),external_route_ack:true,..Default::default()}),..Default::default()};
  let prepared=Cloudflare.prepare(&p,&Default::default(),d.path()).unwrap();assert_eq!(prepared.secret_env.get("TUNNEL_TOKEN").unwrap(),"cf-token");assert!(!prepared.args.iter().any(|x|x.contains("cf-token")));assert!(prepared.args.contains(&"--no-autoupdate".into()));
 }
 #[test]fn gemini_export_never_exports_secret(){let mut p=Profile{id:"neo".into(),endpoint:"http://127.0.0.1:9010/mcp".into(),..Default::default()};assert!(gemini_config(&p).unwrap().contains("httpUrl"));p.probe_auth_secret="ref".into();assert!(gemini_config(&p).is_err());}
}

#[cfg(test)]mod mixed_tests{
 use super::*;
 #[test]fn different_providers_share_endpoint_not_health_port(){
  let mut c=crate::config::Config::default();
  for (id,kind,port) in [("cf",Kind::Cloudflare,8080),("custom",Kind::Custom,8081)]{
   c.profiles.push(Profile{id:id.into(),name:id.into(),endpoint:"http://127.0.0.1:9010/mcp".into(),tunnel:Some(Binding{provider:kind,health_port:port,ready_path:if kind==Kind::Custom{"/ready".into()}else{String::new()},..Default::default()}),..Default::default()});
  }
  assert!(c.validate().is_ok());let data=serde_json::to_string(&c).unwrap();let next:crate::config::Config=serde_json::from_str(&data).unwrap();assert_eq!(next.profiles[2].tunnel.as_ref().unwrap().provider,Kind::Cloudflare);
  c.profiles[3].tunnel.as_mut().unwrap().health_port=8080;assert!(c.validate().is_err());
 }
 #[tokio::test]async fn external_health_is_provider_specific(){
  use axum::{Router,routing::get,http::StatusCode};
  let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let port=listener.local_addr().unwrap().port();
  let router=Router::new().route("/ready",get(||async{StatusCode::OK})).route("/custom",get(||async{StatusCode::SERVICE_UNAVAILABLE}));
  let task=tokio::spawn(async move{let _=axum::serve(listener,router).await;});
  let b=Binding{provider:Kind::Cloudflare,health_port:port,..Default::default()};assert!(crate::tunnel::health(&b).await.unwrap());
  let b=Binding{provider:Kind::Custom,health_port:port,ready_path:"/custom".into(),..Default::default()};assert!(!crate::tunnel::health(&b).await.unwrap());task.abort();
 }
}
