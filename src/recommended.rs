//! Bundled, data-only recommendations. Discovery never installs packages or exposes a tunnel.
use anyhow::{bail,Result};
use serde::{Deserialize,Serialize};
use std::{collections::BTreeSet,path::PathBuf};
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recommendation{
 pub id:String,pub name:String,pub category:String,pub source:String,pub install:String,pub releases:String,
 pub windows:String,#[serde(default)]pub windows_download:String,pub macos:String,pub linux:String,pub prerequisites:Vec<String>,pub endpoint:String,pub transport:String,pub command:String,pub hint:String,
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct CatalogManifest{schema:u32,entries:Vec<Recommendation>}
fn parse_manifest(raw:&str)->Result<Vec<Recommendation>>{let manifest:CatalogManifest=serde_json::from_str(raw)?;if manifest.schema!=1||manifest.entries.len()>200{bail!("Unsupported catalog schema or size");}validate_rows(&manifest.entries)?;Ok(manifest.entries)}
pub fn bundled()->Result<Vec<Recommendation>>{parse_manifest(include_str!("../catalog/recommended.json"))}
fn validate_rows(rows:&[Recommendation])->Result<()>{
 let mut ids=BTreeSet::new();
 for r in rows{
  if !ids.insert(&r.id)||!safe_identifier(&r.id)||r.name.trim().is_empty()||r.name.len()>128{bail!("Invalid catalog identity");}
  for link in [&r.source,&r.install,&r.releases]{let u=reqwest::Url::parse(link)?;if u.scheme()!="https"||!u.username().is_empty()||u.password().is_some()||u.host_str().is_none(){bail!("Invalid catalog link");}}
  if !r.windows_download.is_empty(){let u=reqwest::Url::parse(&r.windows_download)?;if u.scheme()!="https"||u.host_str()!=Some("cdn.browseros.com")||!u.username().is_empty()||u.password().is_some(){bail!("Untrusted direct installer link");}}
  if !r.endpoint.is_empty(){crate::discovery::validate_endpoint(&r.endpoint)?;}
  if !matches!(r.transport.as_str(),"http"|"sse"|"stdio"|"gateway"){bail!("Unknown transport");}
  if !matches!(r.transport.as_str(),"http"|"sse")&&!r.endpoint.is_empty(){bail!("Do not infer HTTP for stdio");}
  if r.prerequisites.iter().any(|s|s.is_empty()||!s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')){bail!("Invalid prerequisite");}
 }
 Ok(())
}
/// Local user-authored files extend the bundled catalog without replacing built-in entries.
pub fn load_extensions(directory:&std::path::Path)->Result<Vec<Recommendation>>{
 let mut rows=bundled()?;
 if !directory.exists(){return Ok(rows);}
 let mut files=std::fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
 files.sort_by_key(|e|e.file_name());
 if files.len()>200{bail!("Too many catalog extensions");}
 for entry in files{
  let path=entry.path();
  if path.extension().and_then(|s|s.to_str())!=Some("json"){continue;}
  if !crate::sessions::plain_file(&path)||std::fs::metadata(&path)?.len()>65536{bail!("Invalid catalog extension file");}
  let value:serde_json::Value=serde_json::from_slice(&std::fs::read(path)?)?;
  #[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Extension{schema:u32,entry:Recommendation}
  let row:Recommendation=if value.get("schema").is_some(){let ext:Extension=serde_json::from_value(value)?;if ext.schema!=1{bail!("Unsupported catalog extension schema");}ext.entry}else{serde_json::from_value(value)?};
  // Custom recommendations can link to instructions, never advertise a verified direct installer.
  if !row.windows_download.is_empty(){bail!("Direct installer links are reserved for bundled entries");}
  rows.push(row);
 }
 validate_rows(&rows)?;Ok(rows)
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

#[derive(Clone,Debug,Default,serde::Serialize,serde::Deserialize)]
pub struct DockerInventory{pub profiles:Vec<DockerProfile>}
#[derive(Clone,Debug,serde::Serialize,serde::Deserialize)]
pub struct DockerProfile{pub id:String,pub servers:Vec<DockerServer>}
#[derive(Clone,Debug,serde::Serialize,serde::Deserialize)]
pub struct DockerServer{pub name:Option<String>,pub kind:String}
impl DockerInventory{
 pub fn parse(bytes:&[u8])->Result<Self>{
  let value:serde_json::Value=serde_json::from_slice(bytes).map_err(|_|anyhow::anyhow!("Unsupported Docker profile JSON"))?;
  let items=value.as_array().or_else(||value.get("profiles").and_then(|v|v.as_array())).ok_or_else(||anyhow::anyhow!("Unknown Docker profile format"))?;
  if items.len()>256{bail!("Too many Docker profiles");}
  let mut profiles=Vec::new();let mut seen=BTreeSet::new();
  for p in items{
   let id=p.get("id").and_then(|v|v.as_str()).filter(|s|safe_identifier(s)).ok_or_else(||anyhow::anyhow!("Invalid Docker profile ID"))?.to_owned();
   if !seen.insert(id.clone()){bail!("Duplicate Docker profile ID");}
   let rows=p.get("servers").and_then(|v|v.as_array()).ok_or_else(||anyhow::anyhow!("Docker profile does not include server inventory"))?;
   if rows.len()>512{bail!("Too many servers in profile");}
   let servers=rows.iter().map(|s|{
    let name=s.pointer("/snapshot/server/name").and_then(|v|v.as_str()).filter(|s|safe_identifier(s)).map(str::to_owned);
    let kind=match s.get("type").and_then(|v|v.as_str()){Some("image")=>"image",Some("registry")=>"registry",Some("remote")=>"remote",_=>"unknown"}.to_owned();
    DockerServer{name,kind}
   }).collect();
   profiles.push(DockerProfile{id,servers});
  }
  Ok(Self{profiles})
 }
 pub fn contains(&self,server:&str)->bool{self.profiles.iter().any(|p|p.servers.iter().any(|s|s.name.as_deref()==Some(server)))}
}
pub(crate) fn safe_identifier(s:&str)->bool{!s.is_empty()&&!s.starts_with('-')&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b'.'))}
pub(crate) fn docker_binary()->Result<PathBuf>{
 use anyhow::Context;
 let filename=if cfg!(windows){"docker.exe"}else{"docker"};
 let mut candidates=Vec::new();
 if let Some(path)=std::env::var_os("PATH"){candidates.extend(std::env::split_paths(&path).filter(|p|p.is_absolute()).map(|p|p.join(filename)));}
 #[cfg(windows)]if let Some(root)=std::env::var_os("ProgramFiles"){candidates.push(PathBuf::from(root).join("Docker").join("Docker").join("resources").join("bin").join(filename));}
 candidates.into_iter().find(|p|crate::sessions::plain_file(p)).context("Docker CLI not detected")
}
pub async fn docker_inventory()->Result<DockerInventory>{let exe=docker_binary()?;let context=crate::source_setup::docker_context(&exe).await?;docker_inventory_for(&exe,&context).await}
pub(crate) async fn docker_inventory_for(exe:&std::path::Path,context:&str)->Result<DockerInventory>{
 use tokio::io::AsyncReadExt;
 use anyhow::Context;
 let mut cmd=tokio::process::Command::new(exe);
 crate::source_setup::docker_environment(&mut cmd);
 cmd.args(["--context",context,"mcp","profile","list","--format","json"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true);
 #[cfg(windows)]cmd.creation_flags(0x08000000);
 let mut wrapped=crate::owned_process::command(cmd,true);
 let mut child=crate::owned_process::OwnedChild::spawn(&mut wrapped).context("Cannot start Docker CLI")?;
 let mut out=child.stdout().take().context("Docker output unavailable")?.take(256*1024+1);
 let (status,bytes)=tokio::time::timeout(std::time::Duration::from_secs(8),async{
  let mut bytes=Vec::new();out.read_to_end(&mut bytes).await?;if bytes.len()>256*1024{bail!("Docker profile inventory too large");}let status=child.wait_root().await?;Ok::<_,anyhow::Error>((status,bytes))
 }).await??;
 if !status.success(){bail!("Docker MCP Toolkit unavailable or profile list failed");}
 // Retain only validated IDs, server names and kinds. Do not retain config, secrets, URLs or policy payload.
 DockerInventory::parse(&bytes)
}
#[cfg(test)]mod docker_tests{
 use super::*;
 #[test]fn inventory_ignores_secret_fields(){
  let input=br#"[{"id":"dev-tools","name":"Secret","secrets":{"token":"secret"},"servers":[{"type":"image","snapshot":{"server":{"name":"dockerhub"}},"config":{"key":"secret"}},{"type":"remote","endpoint":"https://private.example/?key=secret"}]}]"#;
  let result=DockerInventory::parse(input).unwrap();assert!(result.contains("dockerhub"));assert_eq!(result.profiles[0].servers[1].name,None);assert!(!format!("{result:?}").contains("secret"));assert!(!format!("{result:?}").contains("private.example"));
 }
 #[test]fn malformed_is_not_empty_success(){assert!(DockerInventory::parse(br#"{"unexpected":[]}"#).is_err());assert!(DockerInventory::parse(br#"[{"id":"dev","servers":null}]"#).is_err());}
}

#[derive(Clone,Debug,serde::Serialize,serde::Deserialize)]
pub struct DockerProbe{pub profile:String,pub server:String,pub tools:Vec<String>}
/// Explicit opt-in local STDIO session. It may start Docker containers belonging to the selected profile.
/// No tunnel, no arbitrary tool call, no automatic retry.
pub async fn probe_docker_profile(id:&str)->Result<DockerProbe>{
 use anyhow::Context;
 use rmcp::{ServiceExt,model::ClientInfo,transport::TokioChildProcess};
 use process_wrap::tokio::{TokioCommandWrap,KillOnDrop};
 if !safe_identifier(id)||id.starts_with('-'){bail!("Invalid Docker profile ID");}
 let exe=docker_binary()?;let context=crate::source_setup::docker_context(&exe).await?;
 let _=crate::source_setup::docker_profile_digest(&exe,&context,id).await?;
 let mut cmd=tokio::process::Command::new(exe);crate::source_setup::docker_environment(&mut cmd);
 cmd.args(["--context",&context,"mcp","gateway","run","--profile",id,"--watch=false","--log-calls=false","--block-secrets=true"]).kill_on_drop(true);
 let mut wrapped=TokioCommandWrap::from(cmd);wrapped.wrap(KillOnDrop);
 #[cfg(windows)]{use process_wrap::tokio::{CreationFlags,JobObject};wrapped.wrap(CreationFlags(windows::Win32::System::Threading::CREATE_NO_WINDOW));wrapped.wrap(JobObject);}
 #[cfg(unix)]{wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());}
 let id=id.to_owned();
 tokio::time::timeout(std::time::Duration::from_secs(30),async{
   let (transport,_)=TokioChildProcess::builder(wrapped).stderr(std::process::Stdio::null()).spawn().context("Could not launch local Docker Gateway")?;
   let client=ClientInfo::default().serve(transport).await.map_err(|_|anyhow::anyhow!("Docker Gateway MCP initialize failed"))?;
   let name=client.peer_info().map(|p|p.server_info.name.chars().take(128).collect::<String>()).unwrap_or_default();
   let result=client.list_tools(Default::default()).await.map_err(|_|anyhow::anyhow!("Docker Gateway tools/list failed"));
   let _=tokio::time::timeout(std::time::Duration::from_secs(5),client.cancel()).await;
   let tools=result?.tools.iter().take(200).map(|t|t.name.chars().take(128).collect()).collect();
   Ok(DockerProbe{profile:id,server:name,tools})
 }).await.map_err(|_|anyhow::anyhow!("Docker Gateway did not respond within 30 seconds; inspect Docker Desktop and authentication"))?
}

#[cfg(test)]mod extension_tests{use super::*;#[test]fn extensions_are_data_only_and_reject_duplicates(){let dir=tempfile::tempdir().unwrap();let value:serde_json::Value=serde_json::from_str(include_str!("../catalog/recommended.json")).unwrap();let mut item=value["entries"].as_array().unwrap().iter().find(|r|r.get("id").and_then(|v|v.as_str())==Some("playwright")).unwrap().clone();item["id"]=serde_json::json!("custom-example");item["windows_download"]=serde_json::json!("");let path=dir.path().join("custom.json");std::fs::write(&path,serde_json::to_vec(&item).unwrap()).unwrap();assert!(load_extensions(dir.path()).unwrap().iter().any(|r|r.id=="custom-example"));item["id"]=serde_json::json!("playwright");std::fs::write(path,serde_json::to_vec(&item).unwrap()).unwrap();assert!(load_extensions(dir.path()).is_err());}}

/// Resolve only a curated repository, not a user-provided URL or executable.
pub fn asset_repo(id:&str)->Option<&'static str>{match id{"browser-neo"=>Some("browseros-ai/BrowserOS"),"github"=>Some("github/github-mcp-server"),"docker-gateway"=>Some("docker/mcp-gateway"),_=>None}}
#[derive(Deserialize)]struct AssetRelease{draft:bool,prerelease:bool,tag_name:String,assets:Vec<ReleaseAsset>}
#[derive(Deserialize)]struct ReleaseAsset{name:String,browser_download_url:String,size:u64}
fn browser_asset_version(name:&str)->Option<[u32;4]>{let version=name.strip_prefix("browseros_neo_v")?.split_once('_')?.0;let parts:Vec<u32>=version.split('.').map(str::parse::<u32>).collect::<std::result::Result<_,_>>().ok()?;if !(3..=4).contains(&parts.len()){return None;}let mut out=[0;4];out[..parts.len()].copy_from_slice(&parts);Some(out)}
fn select_asset(repo:&str,release:&AssetRelease,arch:&str)->Result<Option<String>>{
 if release.draft||release.prerelease||release.tag_name.is_empty(){bail!("Not a stable release");}
 let markers:&[&str]=match arch{"x86_64"=>&["x64","amd64","x86_64"],"aarch64"=>&["arm64","aarch64"],_=>return Ok(None)};
 let other:&[&str]=if arch=="x86_64"{&["arm64","aarch64","i686","x86-32"]}else{&["x64","amd64","x86_64","i686"]};
 let mut candidates=Vec::new();
 for a in &release.assets{
  let n=a.name.to_ascii_lowercase();
  if a.size==0||a.size>1024*1024*1024||!n.ends_with(".exe")||!(n.contains("win")||(repo=="browseros-ai/BrowserOS"&&n.starts_with("browseros_neo_")&&n.ends_with("_installer.exe")))||!markers.iter().any(|m|n.contains(m))||other.iter().any(|m|n.contains(m))||n.contains("debug"){continue;}
  let url=reqwest::Url::parse(&a.browser_download_url)?;
  if !release.tag_name.split('/').all(|segment|safe_identifier(segment)&&segment!="."&&segment!="..")||!safe_identifier(&a.name){continue;}
  let expected=format!("/{repo}/releases/download/{}/{}",release.tag_name,a.name);
  if url.scheme()!="https"||url.host_str()!=Some("github.com")||!url.username().is_empty()||url.password().is_some()||url.query().is_some()||url.fragment().is_some()||url.port_or_known_default()!=Some(443)||url.path()!=expected{continue;}
  candidates.push((url.to_string(),browser_asset_version(&n)));
 }
 if candidates.len()>1{if repo!="browseros-ai/BrowserOS"||candidates.iter().any(|(_,v)|v.is_none()){return Ok(None);}candidates.sort_by_key(|(_,v)|*v);if candidates[candidates.len()-1].1==candidates[candidates.len()-2].1{return Ok(None);}}
 Ok(candidates.pop().map(|(url,_)|url))
}
pub async fn resolve_windows_asset(id:&str)->Result<Option<String>>{
 let repo=asset_repo(id).ok_or_else(||anyhow::anyhow!("No curated native release repository"))?;
 let client=reqwest::Client::builder().user_agent("TunnelDeck").redirect(reqwest::redirect::Policy::none()).timeout(std::time::Duration::from_secs(12)).build()?;
 let mut res=client.get(format!("https://api.github.com/repos/{repo}/releases/latest")).send().await.map_err(|_|anyhow::anyhow!("Release lookup failed"))?.error_for_status().map_err(|e|anyhow::anyhow!("Release lookup HTTP {}",e.status().map(|s|s.as_u16()).unwrap_or(0)))?;
 let mut bytes=Vec::new();while let Some(chunk)=res.chunk().await?{if bytes.len()+chunk.len()>2*1024*1024{bail!("Release metadata too large");}bytes.extend_from_slice(&chunk);}
 select_asset(repo,&serde_json::from_slice(&bytes)?,std::env::consts::ARCH)
}
#[cfg(test)]mod asset_tests{
 use super::*;
 #[test]fn browser_asset_names_and_namespaced_tags(){
 let mut release:AssetRelease=serde_json::from_value(serde_json::json!({"draft":false,"prerelease":false,"tag_name":"browserclaw/v0.52.0","assets":[{"name":"BrowserOS_neo_v0.52.1.1_x64_installer.exe","browser_download_url":"https://github.com/browseros-ai/BrowserOS/releases/download/browserclaw/v0.52.0/BrowserOS_neo_v0.52.1.1_x64_installer.exe","size":10}]})).unwrap();
 assert!(select_asset("browseros-ai/BrowserOS",&release,"x86_64").unwrap().is_some());
 release.assets.push(ReleaseAsset{name:"BrowserOS_neo_v0.52.1_x64_installer.exe".into(),browser_download_url:"https://github.com/browseros-ai/BrowserOS/releases/download/browserclaw/v0.52.0/BrowserOS_neo_v0.52.1_x64_installer.exe".into(),size:10});assert!(select_asset("browseros-ai/BrowserOS",&release,"x86_64").unwrap().unwrap().ends_with("v0.52.1.1_x64_installer.exe"));assert_eq!(browser_asset_version("browseros_neo_v1.2.3_x64_installer.exe"),Some([1,2,3,0]));
 }
 #[test]fn architecture_and_origin_must_match(){
 let mut release:AssetRelease=serde_json::from_value(serde_json::json!({"draft":false,"prerelease":false,"tag_name":"v1","assets":[{"name":"app-windows-x64.exe","browser_download_url":"https://github.com/github/github-mcp-server/releases/download/v1/app-windows-x64.exe","size":10},{"name":"app-windows-arm64.exe","browser_download_url":"https://github.com/github/github-mcp-server/releases/download/v1/app-windows-arm64.exe","size":10}]})).unwrap();
 assert!(select_asset("github/github-mcp-server",&release,"x86_64").unwrap().unwrap().ends_with("x64.exe"));
 release.assets[0].browser_download_url="https://github.com/github/github-mcp-server/releases/download/wrong/app-windows-x64.exe".into();assert!(select_asset("github/github-mcp-server",&release,"x86_64").unwrap().is_none());release.assets[0].browser_download_url="https://example.com/app-windows-x64.exe".into();assert!(select_asset("github/github-mcp-server",&release,"x86_64").unwrap().is_none());
 }
}

pub fn executable_evidence(value:&str)->bool{let path=std::path::Path::new(value);if path.is_absolute(){return crate::sessions::plain_file(path);}if path.components().count()!=1{return false;}let name=path.file_stem().and_then(|s|s.to_str()).unwrap_or("");prerequisite_on_path(name)}
#[cfg(test)]#[test]fn versioned_manifest_rejects_unknown_schema(){assert!(parse_manifest(r#"{"schema":2,"entries":[]}"#).is_err());assert!(parse_manifest(r#"{"schema":1,"entries":[]}"#).is_ok());}

#[cfg(test)]
mod frontend_contract_tests {
 use super::*;
 #[test]
 fn recommendation_catalog_roundtrips_over_desktop_ipc() {
  let original=bundled().unwrap();
  let payload=serde_json::to_value(&original).unwrap();
  let decoded:Vec<Recommendation>=serde_json::from_value(payload.clone()).unwrap();
  assert_eq!(decoded.len(),original.len());
  validate_rows(&decoded).unwrap();
  assert_eq!(serde_json::to_value(decoded).unwrap(),payload);
  assert!(payload.as_array().unwrap().iter().any(|r|r["id"]=="docker-hub" && r["endpoint"]==""));
 }
}
