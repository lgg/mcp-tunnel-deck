//! Bundled, data-only recommendations. Discovery never installs packages or exposes a tunnel.
use anyhow::{bail,Result};
use serde::Deserialize;
use std::{collections::BTreeSet,path::PathBuf};
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recommendation{
 pub id:String,pub name:String,pub category:String,pub source:String,pub install:String,pub releases:String,
 pub windows:String,#[serde(default)]pub windows_download:String,pub macos:String,pub linux:String,pub prerequisites:Vec<String>,pub endpoint:String,pub transport:String,pub command:String,pub hint:String,
}
pub fn bundled()->Result<Vec<Recommendation>>{
 let rows:Vec<Recommendation>=serde_json::from_str(include_str!("../catalog/recommended.json"))?;
 let mut ids=BTreeSet::new();
 for r in &rows{
  if !ids.insert(&r.id)||r.id.is_empty()||r.name.is_empty(){bail!("Invalid catalog identity");}
  for link in [&r.source,&r.install,&r.releases]{let u=reqwest::Url::parse(link)?;if u.scheme()!="https"||!u.username().is_empty()||u.password().is_some()||u.host_str().is_none(){bail!("Invalid catalog link");}}
  if !r.windows_download.is_empty(){let u=reqwest::Url::parse(&r.windows_download)?;if u.scheme()!="https"||u.host_str()!=Some("cdn.browseros.com")||!u.username().is_empty()||u.password().is_some(){bail!("Untrusted direct installer link");}}
  if !r.endpoint.is_empty(){crate::discovery::validate_endpoint(&r.endpoint)?;}
  if !matches!(r.transport.as_str(),"http"|"stdio"|"gateway"){bail!("Unknown transport");}
  if r.transport!="http"&&!r.endpoint.is_empty(){bail!("Do not infer HTTP for stdio");}
  if r.prerequisites.iter().any(|s|s.is_empty()||!s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')){bail!("Invalid prerequisite");}
 }
 Ok(rows)
}
impl Recommendation{
 pub fn platform_hint(&self)->&str{if cfg!(windows){&self.windows}else if cfg!(target_os="macos"){&self.macos}else{&self.linux}}
}
/// PATH evidence is not an installation or protocol validation. Never execute a discovered binary.
pub fn prerequisite_on_path(name:&str)->bool{
 if name.is_empty()||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'){return false;}
 let Some(path)=std::env::var_os("PATH")else{return false;};
 let suffixes:&[&str]=if cfg!(windows){&[".exe",".cmd",".bat"]}else{&[""]};
 std::env::split_paths(&path).filter(|p|p.is_absolute()).any(|p:PathBuf|suffixes.iter().any(|s|p.join(format!("{name}{s}")).is_file()))
}
#[cfg(test)]mod tests{use super::*;#[test]fn catalog_valid(){let c=bundled().unwrap();assert!(c.len()>=8);assert!(c.iter().any(|r|r.id=="docker-hub"&&r.endpoint.is_empty()));}#[test]fn rejects_paths(){assert!(!prerequisite_on_path("../bad"));}}

pub async fn docker_inventory()->Result<String>{
 use tokio::io::AsyncReadExt;
 use anyhow::Context;
 let path=std::env::var_os("PATH").context("PATH unavailable")?;
 let exe=std::env::split_paths(&path).filter(|p|p.is_absolute()).map(|p|p.join(if cfg!(windows){"docker.exe"}else{"docker"})).find(|p|p.is_file()).context("Docker CLI not detected on PATH")?;
 let mut cmd=tokio::process::Command::new(exe);
 cmd.args(["mcp","profile","list","--format","json"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true);
 #[cfg(windows)]cmd.creation_flags(0x08000000);
 let mut child=cmd.spawn().context("Cannot start Docker CLI")?;
 let mut out=child.stdout.take().context("Docker output unavailable")?.take(256*1024+1);
 let (status,bytes)=tokio::time::timeout(std::time::Duration::from_secs(8),async{
  let mut bytes=Vec::new();out.read_to_end(&mut bytes).await?;if bytes.len()>256*1024{bail!("Docker profile inventory too large");}let status=child.wait().await?;Ok::<_,anyhow::Error>((status,bytes))
 }).await??;
 if !status.success(){bail!("Docker MCP Toolkit unavailable or profile list failed");}
 let value:serde_json::Value=serde_json::from_slice(&bytes).context("Unsupported Docker MCP profile output")?;
 // Never expose raw profile configuration: it may contain private settings.
 let count=value.as_array().map(|a|a.len()).or_else(||value.get("profiles").and_then(|v|v.as_array()).map(|a|a.len()));
 Ok(match count{Some(n)=>format!("Docker MCP Toolkit responds; {n} profile(s) reported. Verify the selected server and its MCP endpoint separately."),None=>"Docker MCP Toolkit responds; profile count unavailable. Verify selected server and endpoint separately.".into()})
}
