//! Generic explicitly reviewed source setup. Reuses the existing STDIO bridge
//! and the existing owned supervisor; Docker retains ownership of its containers.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},path::{Path,PathBuf},time::Duration};
use crate::{bridge::Settings,config::{Config,Profile,LaunchMode},vault::SecretProvider,gate::IpPolicy};
pub fn valid_id(s:&str)->bool{!s.is_empty()&&s.len()<=80&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))}
fn env_key(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')}
fn sensitive(s:&str)->bool{let s=s.to_ascii_uppercase();["TOKEN","SECRET","PASSWORD","API_KEY","AUTHORIZATION","CREDENTIAL","PRIVATE_KEY"].iter().any(|p|s.contains(*p))}
pub fn executable_digest(path:&Path)->Result<String>{anyhow::ensure!(crate::sessions::plain_file(path)&&std::fs::metadata(path)?.len()<=512*1024*1024,"Invalid or oversized source executable");crate::updates::digest_file(path)}
pub fn validate_environment(env:&BTreeMap<String,String>,secrets:&BTreeMap<String,String>)->Result<()>{
 anyhow::ensure!(env.len()+secrets.len()<=64,"Too many environment entries");let mut seen=BTreeSet::new();
 for key in env.keys().chain(secrets.keys()){anyhow::ensure!(env_key(key)&&seen.insert(key.to_ascii_uppercase()),"Invalid or duplicate environment name");}
 for(key,value)in env{anyhow::ensure!(!sensitive(key)&&value.len()<=32768&&!value.contains('\0'),"Use a vault reference for sensitive environment values");}
 for reference in secrets.values(){anyhow::ensure!(!reference.is_empty()&&reference.len()<=100&&reference.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')),"Invalid vault reference");}Ok(())
}
pub fn management_tool(name:&str)->bool{
 let n=name.to_ascii_lowercase().replace('-',"_");
 n.starts_with("admin_")||n.starts_with("proxy_")||matches!(n.as_str(),"add_backend"|"remove_backend"|"reload_config"|"search_tools"|"get_tool"|"call_tool"|"install_server"|"uninstall_server"|"enable_server"|"disable_server"|"manage_credentials"|"set_secret"|"get_secret"|"mcp_add"|"mcp_remove"|"mcp_find"|"mcp_config_set"|"mcp_config_get"|"mcp_exec"|"mcp_call"|"mcp_enable"|"mcp_disable"|"mcp_install"|"mcp_uninstall")
}
fn sensitive_argument(value:&str)->bool{let key=value.split('=').next().unwrap_or("").to_ascii_lowercase();matches!(key.as_str(),"--token"|"--api-key"|"--api_key"|"--password"|"--secret"|"--authorization"|"--credential"|"--access-token")||reqwest::Url::parse(value).is_ok_and(|u|matches!(u.scheme(),"http"|"https")&&(!u.username().is_empty()||u.password().is_some()||u.query().is_some()))}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum SourceKind{
 Native{executable:PathBuf,cwd:PathBuf,args:Vec<String>,#[serde(default)]env:BTreeMap<String,String>,#[serde(default)]secret_env:BTreeMap<String,String>},
 Docker{profile:String},
 Sse{endpoint:String,origin:crate::discovery::Origin,authorized:bool,#[serde(default)]secret_ref:String},
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft{pub id:String,pub name:String,pub port:u16,pub source:SourceKind,#[serde(default)]pub auto_start:bool}
impl Draft{
 pub fn validate(&self)->Result<()>{
  anyhow::ensure!(valid_id(&self.id)&&self.id.starts_with("source-")&&self.name.trim().len()>0&&self.name.len()<=128&&!self.name.chars().any(char::is_control)&&self.port>=1024,"Invalid source identity or port");
  match &self.source{
   SourceKind::Native{executable,cwd,args,env,secret_env}=>{
    anyhow::ensure!(executable.is_absolute()&&crate::sessions::plain_file(executable)&&cwd.is_absolute()&&crate::sessions::plain_directory(cwd),"Select an existing executable and working directory");
    #[cfg(windows)]anyhow::ensure!(executable.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("exe")),"Select an EXE or explicit interpreter");
    anyhow::ensure!(args.len()<=100&&args.iter().all(|s|s.len()<=4096&&!s.contains('\0')&&!sensitive_argument(s)),"Invalid argument list; credentials belong in the vault");validate_environment(env,secret_env)?;
   },SourceKind::Docker{profile}=>anyhow::ensure!(crate::recommended::safe_identifier(profile),"Invalid Docker profile ID"),
   SourceKind::Sse{endpoint,origin,authorized,secret_ref}=>{let net=crate::bridge::NetworkSource{endpoint:endpoint.clone(),origin:*origin,authorized:*authorized,secret_ref:secret_ref.clone()};let u=net.validate()?;anyhow::ensure!(*origin!=crate::discovery::Origin::Local||u.port_or_known_default()!=Some(self.port),"SSE bridge cannot target itself");}
  }Ok(())
 }
 pub fn validate_links(&self,cfg:&Config)->Result<()>{
  self.validate()?;anyhow::ensure!(self.port!=cfg.relay.port,"Source port conflicts with Relay");
  for p in &cfg.profiles{
   if p.id==self.id{
    anyhow::ensure!(p.tunnel.is_none()&&p.router.is_none()&&p.mode==LaunchMode::Direct&&p.args.len()==2&&p.args[0]=="--bridge"&&p.id.starts_with("source-"),"Source identity belongs to another profile");
    if p.endpoint_url()?.port_or_known_default()!=Some(self.port){anyhow::ensure!(!cfg.profiles.iter().any(|r|r.depends_on.contains(&p.id)||r.router.as_ref().is_some_and(|r|r.sources.iter().any(|s|s.selection.profile_id==p.id))),"Detach reviewed routes before changing this source port");}
    continue;
   }
   if let Some(t)=&p.tunnel{anyhow::ensure!(t.health_port!=self.port&&t.lan_forward_port!=Some(self.port),"Source port conflicts with a tunnel");}
   else if p.origin==crate::discovery::Origin::Local&&!p.endpoint.is_empty(){anyhow::ensure!(p.endpoint_url()?.port_or_known_default()!=Some(self.port),"Source port already configured");}
   if let SourceKind::Docker{profile}=&self.source{anyhow::ensure!(p.env.get("TUNNELDECK_DOCKER_PROFILE")!=Some(profile),"This Docker profile already has a managed source");}
  }Ok(())
 }
 pub fn digest(&self,revision:u64,settings:&Settings,tools:&BTreeSet<String>)->Result<String>{Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(&(self,revision,settings,tools))?)))}
 pub async fn settings(&self,root:&Path,ip:IpPolicy,tools:BTreeSet<String>)->Result<Settings>{
  self.validate()?;
  if let SourceKind::Sse{endpoint,origin,authorized,secret_ref}=&self.source{
   let s=Settings{executable:PathBuf::new(),cwd:PathBuf::new(),args:vec![],env:BTreeMap::new(),secret_env:BTreeMap::new(),port:self.port,allowed_tools:tools,token_secret_ref:format!("{}-auth",self.id),allow_unauthenticated_local:false,ip,managed_config:true,owner_profile:Some(self.id.clone()),executable_sha256:None,docker:None,tool_digests:BTreeMap::new(),network:Some(crate::bridge::NetworkSource{endpoint:endpoint.clone(),origin:*origin,authorized:*authorized,secret_ref:secret_ref.clone()})};s.validate()?;return Ok(s);
  }
  let mut docker=None;
  let (executable,cwd,args,env,secret_env)=match &self.source{
   SourceKind::Native{executable,cwd,args,env,secret_env}=>(executable.clone(),cwd.clone(),args.clone(),env.clone(),secret_env.clone()),
   SourceKind::Docker{profile}=>{
    let exe=crate::recommended::docker_binary()?;let context=docker_context(&exe).await?;
    let fingerprint=docker_profile_digest(&exe,&context,profile).await?;
    let binding=DockerBinding{context:context.clone(),profile:profile.clone(),fingerprint};
    let args=binding.args();docker=Some(binding);
    (exe,root.to_owned(),args,BTreeMap::from([("DOCKER_CONTEXT".into(),context)]),BTreeMap::new())
   },SourceKind::Sse{..}=>unreachable!("SSE handled above")
  };
  let path=executable.clone();let data=root.to_owned();let executable_sha256=Some(tokio::task::spawn_blocking(move||{crate::updates::verify_managed_binary(&data,&path)?;executable_digest(&path)}).await??);
  let s=Settings{executable,args,cwd,port:self.port,env,secret_env,allowed_tools:tools,token_secret_ref:format!("{}-auth",self.id),allow_unauthenticated_local:false,ip,managed_config:true,owner_profile:Some(self.id.clone()),executable_sha256,network:None,docker,tool_digests:BTreeMap::new()};s.validate()?;Ok(s)
 }
 pub fn from_profile(p:&Profile,root:&Path)->Result<Self>{
  anyhow::ensure!(p.id.starts_with("source-")&&p.mode==LaunchMode::Direct&&p.tunnel.is_none()&&p.router.is_none()&&p.args.len()==2&&p.args[0]=="--bridge","Not a managed generic source");
  let file=Path::new(&p.args[1]);let expected_dir=root.join("bridge-config").canonicalize()?;let actual=file.canonicalize()?;
  anyhow::ensure!(actual.parent()==Some(expected_dir.as_path())&&crate::sessions::plain_file(file),"Invalid managed source settings location");
  let hash=crate::updates::digest_file(file)?;anyhow::ensure!(file.file_name().and_then(|v|v.to_str())==Some(format!("{hash}.json").as_str()),"Managed source settings changed");
  let settings=Settings::read_review(file)?;anyhow::ensure!(settings.owner_profile.as_deref()==Some(p.id.as_str())&&settings.token_secret_ref==p.probe_auth_secret&&p.endpoint==format!("http://127.0.0.1:{}/mcp",settings.port),"Managed source settings do not match profile");
  let source=if let Some(net)=settings.network{SourceKind::Sse{endpoint:net.endpoint,origin:net.origin,authorized:net.authorized,secret_ref:net.secret_ref}}else if let Some(binding)=settings.docker{SourceKind::Docker{profile:binding.profile}}else{SourceKind::Native{executable:settings.executable,cwd:settings.cwd,args:settings.args,env:settings.env,secret_env:settings.secret_env}};
  Ok(Self{id:p.id.clone(),name:p.name.clone(),port:settings.port,source,auto_start:p.auto_start})
 }
 pub fn stage(&self,settings:&Settings,root:&Path,vault:&dyn SecretProvider)->Result<Profile>{
  anyhow::ensure!(settings.network.is_some()||settings.executable_sha256.as_ref().is_some_and(|expected|executable_digest(&settings.executable).is_ok_and(|actual|actual.eq_ignore_ascii_case(expected))),"Source executable changed; review again");
  self.validate()?;settings.validate()?;anyhow::ensure!(settings.owner_profile.as_deref()==Some(self.id.as_str()),"Source review mismatch");
  let directory=root.join("bridge-config");crate::platform::secure_private_directory(&directory)?;
  let raw=serde_json::to_vec_pretty(settings)?;let hash=format!("{:x}",Sha256::digest(&raw));let file=directory.join(format!("{hash}.json"));
  if file.exists(){anyhow::ensure!(crate::sessions::plain_file(&file)&&std::fs::metadata(&file)?.len()==raw.len() as u64&&std::fs::read(&file)?==raw,"Managed source settings changed");}
  else{crate::config::atomic_write(&file,&raw)?;}
  let token=zeroize::Zeroizing::new(format!("{}{}",uuid::Uuid::new_v4().simple(),uuid::Uuid::new_v4().simple()));
  if vault.get(&settings.token_secret_ref).is_err(){vault.put(&settings.token_secret_ref,token.as_bytes())?;}
  let mut env=BTreeMap::from([("TUNNELDECK_ADAPTER_RUNTIME".into(),settings.executable.to_string_lossy().into_owned())]);
  if let SourceKind::Docker{profile}=&self.source{env.insert("TUNNELDECK_DOCKER_PROFILE".into(),profile.clone());}
  let mut secret_env=settings.secret_env.clone();if let Some(net)=&settings.network{env.insert("TUNNELDECK_SSE_ORIGIN".into(),net.endpoint.clone());if !net.secret_ref.is_empty(){secret_env.insert("TUNNELDECK_UPSTREAM_TOKEN".into(),net.secret_ref.clone());}}
  let p=Profile{id:self.id.clone(),name:self.name.clone(),endpoint:format!("http://127.0.0.1:{}/mcp",self.port),probe_auth_secret:settings.token_secret_ref.clone(),mode:LaunchMode::Direct,executable:std::env::current_exe()?.to_string_lossy().into_owned(),args:vec!["--bridge".into(),file.to_string_lossy().into_owned()],env,secret_env,auto_start:self.auto_start,restart:true,hide_console:true,startup_grace_seconds:180,..Profile::default()};p.validate()?;Ok(p)
 }
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockerBinding{pub context:String,pub profile:String,pub fingerprint:String}
impl DockerBinding{
 pub fn args(&self)->Vec<String>{vec!["--context".into(),self.context.clone(),"mcp".into(),"gateway".into(),"run".into(),"--profile".into(),self.profile.clone(),"--watch=false".into(),"--log-calls=false".into(),"--block-secrets=true".into()]}
 pub fn validate(&self)->Result<()>{anyhow::ensure!(crate::recommended::safe_identifier(&self.context)&&crate::recommended::safe_identifier(&self.profile)&&self.fingerprint.len()==64&&self.fingerprint.bytes().all(|b|b.is_ascii_hexdigit()),"Invalid reviewed Docker binding");Ok(())}
 pub async fn verify(&self,exe:&Path)->Result<()>{self.validate()?;validate_docker_context(exe,&self.context).await?;let digest=docker_profile_digest(exe,&self.context,&self.profile).await?;anyhow::ensure!(digest==self.fingerprint,"Docker profile changed; inspect and review its tools again");Ok(())}
}
fn blocked_docker_server(id:&str)->bool{matches!(id.to_ascii_lowercase().as_str(),"docker"|"docker-mcp"|"docker-gateway"|"mcp-gateway")}
fn forbidden_docker_payload(v:&serde_json::Value)->bool{
 match v{
  serde_json::Value::String(s)=>{let s=s.to_ascii_lowercase().replace('\\',"/");s.contains("docker.sock")||s.contains("/pipe/docker_engine")||s.contains("/pipe/dockerdesktoplinuxengine")||s.contains("/pipe/dockerdesktopwindowsengine")},
  serde_json::Value::Array(a)=>a.iter().any(forbidden_docker_payload),
  serde_json::Value::Object(o)=>o.values().any(forbidden_docker_payload),
  _=>false,
 }
}
pub(crate) fn profile_digest(raw:&[u8],id:&str)->Result<String>{
 let inventory=crate::recommended::DockerInventory::parse(raw)?;
 anyhow::ensure!(inventory.profiles.iter().any(|p|p.id==id&&!p.servers.is_empty()),"Choose an existing nonempty Docker MCP profile");
 let value:serde_json::Value=serde_json::from_slice(raw)?;
 let rows=value.as_array().or_else(||value.get("profiles").and_then(|v|v.as_array())).context("Unsupported Docker profile format")?;
 let row=rows.iter().find(|p|p.get("id").and_then(|v|v.as_str())==Some(id)).context("Docker profile unavailable")?;
 let profile=inventory.profiles.iter().find(|p|p.id==id).context("Docker profile unavailable")?;
 anyhow::ensure!(profile.servers.iter().all(|v|v.name.as_deref().is_some_and(|n|!blocked_docker_server(n))&&v.kind!="unknown")&&!forbidden_docker_payload(row),"Docker engine socket or unreviewed server type is not allowed in a managed gateway");
 // Hash only the selected profile, never publish its configuration payload.
 Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(row)?)))
}
pub(crate) async fn docker_profile_digest(exe:&Path,context:&str,id:&str)->Result<String>{
 let raw=cli(exe,&["--context",context,"mcp","profile","list","--format","json"],256*1024,8).await?;
 profile_digest(&raw,id)
}
pub(crate) fn docker_environment(cmd:&mut tokio::process::Command){
 cmd.env_clear();
 for key in ["SystemRoot","WINDIR","TEMP","TMP","PATH","PATHEXT","USERPROFILE","HOME","APPDATA","LOCALAPPDATA","ProgramFiles","ProgramFiles(x86)","ProgramData","COMSPEC","HOMEDRIVE","HOMEPATH"]{if let Some(value)=std::env::var_os(key){cmd.env(key,value);}}
}
async fn cli(exe:&Path,args:&[&str],limit:usize,seconds:u64)->Result<Vec<u8>>{
 let mut cmd=tokio::process::Command::new(exe);docker_environment(&mut cmd);cmd.args(args);
 let output=crate::tunnel::bounded_output(cmd,limit,Duration::from_secs(seconds)).await?;
 anyhow::ensure!(output.status.success(),"Docker CLI command failed; review Docker Desktop, context and Toolkit status");Ok(output.stdout)
}
fn local_docker_host(s:&str)->bool{matches!(s,"npipe:////./pipe/docker_engine"|"npipe:////./pipe/dockerDesktopLinuxEngine"|"npipe:////./pipe/dockerDesktopWindowsEngine"|"unix:///var/run/docker.sock")}
pub(crate) async fn docker_context(exe:&Path)->Result<String>{
 if let Some(host)=std::env::var_os("DOCKER_HOST"){anyhow::ensure!(host.to_str().is_some_and(local_docker_host),"Remote Docker daemon is not supported by managed sources");}
 let raw=cli(exe,&["context","show"],1024,5).await?;let context=std::str::from_utf8(&raw)?.trim().to_owned();
 anyhow::ensure!(crate::recommended::safe_identifier(&context),"Invalid Docker context");
 validate_docker_context(exe,&context).await?;Ok(context)
}
async fn validate_docker_context(exe:&Path,context:&str)->Result<()>{
 anyhow::ensure!(crate::recommended::safe_identifier(context),"Invalid Docker context");
 let raw=cli(exe,&["context","inspect",context,"--format","{{json .Endpoints.docker.Host}}"],4096,5).await?;let host:String=serde_json::from_slice(&raw)?;
 anyhow::ensure!(local_docker_host(&host),"Select a local Docker Desktop/Engine context");Ok(())
}
#[derive(Serialize)]pub struct DockerStatus{pub state:String,pub context:Option<String>,pub engine_version:Option<String>,pub engine_platform:Option<String>,pub toolkit:bool,pub gateway:bool}
pub async fn docker_status()->DockerStatus{
 let mut s=DockerStatus{state:"missing".into(),context:None,engine_version:None,engine_platform:None,toolkit:false,gateway:false};
 let Ok(exe)=crate::recommended::docker_binary()else{return s;};s.state="installed".into();
 let Ok(context)=docker_context(&exe).await else{s.state="context_unavailable".into();return s;};s.context=Some(context.clone());
 if let Ok(raw)=cli(&exe,&["--context",&context,"version","--format","{{json .Server}}"],64*1024,8).await{
  if let Ok(v)=serde_json::from_slice::<serde_json::Value>(&raw){s.engine_version=v.get("Version").and_then(|v|v.as_str()).filter(|v|v.len()<=128).map(str::to_owned);s.engine_platform=v.get("Os").and_then(|v|v.as_str()).filter(|v|v.len()<=32).map(str::to_owned);}
 }
 s.toolkit=cli(&exe,&["mcp","version"],4096,8).await.is_ok();
 s.gateway=s.toolkit&&cli(&exe,&["mcp","gateway","run","--help"],64*1024,8).await.is_ok();
 s.state=if s.engine_version.is_none(){"daemon_unavailable"}else if !s.toolkit{"engine_ready"}else if !s.gateway{"toolkit_available"}else{"gateway_cli_available"}.into();s
}
const CATALOG:&str="mcp/docker-mcp-catalog:latest";
#[derive(Serialize,Debug,PartialEq,Eq)]pub struct CatalogServer{pub id:String,pub kind:String}
fn catalog_names(raw:&[u8])->Result<Vec<CatalogServer>>{
 let v:serde_json::Value=serde_json::from_slice(raw)?;let rows=v.get("servers").and_then(|v|v.as_array()).context("Unsupported catalog JSON")?;
 anyhow::ensure!(rows.len()<=5000,"Catalog exceeds entry limit");let mut seen=BTreeSet::new();let mut result=Vec::new();
 for row in rows{let Some(name)=row.pointer("/snapshot/server/name").and_then(|v|v.as_str()).filter(|s|crate::recommended::safe_identifier(s))else{continue;};if !seen.insert(name){continue;}let kind=match row.get("type").and_then(|v|v.as_str()){Some("image")=>"image",Some("registry")=>"registry",Some("remote")=>"remote",_=>"unknown"};result.push(CatalogServer{id:name.into(),kind:kind.into()});}
 result.sort_by(|a,b|a.id.cmp(&b.id));Ok(result)
}
pub async fn docker_catalog()->Result<Vec<CatalogServer>>{let exe=crate::recommended::docker_binary()?;let context=docker_context(&exe).await?;let raw=cli(&exe,&["--context",&context,"mcp","catalog","server","ls",CATALOG,"--format","json"],16*1024*1024,20).await?;catalog_names(&raw)}
#[derive(Clone,Copy,Deserialize)]#[serde(rename_all="snake_case")]pub enum DockerOperation{Create,Add,Remove}
pub async fn docker_change(op:DockerOperation,id:&str,server:&str)->Result<crate::recommended::DockerInventory>{
 anyhow::ensure!(crate::recommended::safe_identifier(id)&&crate::recommended::safe_identifier(server),"Invalid Docker profile or catalog ID");
 let exe=crate::recommended::docker_binary()?;let context=docker_context(&exe).await?;let inventory=crate::recommended::docker_inventory_for(&exe,&context).await?;
 let profile=inventory.profiles.iter().find(|p|p.id==id);let member=profile.is_some_and(|p|p.servers.iter().any(|s|s.name.as_deref()==Some(server)));
 let reference=format!("catalog://{CATALOG}/{server}");
 let args=match op{
  DockerOperation::Create=>{anyhow::ensure!(profile.is_none(),"Profile already exists");vec!["--context",&context,"mcp","profile","create","--name",id,"--id",id,"--server",&reference]},
  DockerOperation::Add=>{anyhow::ensure!(profile.is_some()&&!member,"Choose an existing profile and new server");vec!["--context",&context,"mcp","profile","server","add",id,"--server",&reference]},
  DockerOperation::Remove=>{anyhow::ensure!(member,"Server is not in this profile");vec!["--context",&context,"mcp","profile","server","remove",id,"--name",server]}
 };
 if !matches!(op,DockerOperation::Remove){anyhow::ensure!(!blocked_docker_server(server)&&docker_catalog().await?.iter().any(|v|v.id==server&&v.kind!="unknown"),"Server is absent from the configured catalog or requires separate privileged setup");}
 let _=cli(&exe,&args,256*1024,60).await?;let inventory=crate::recommended::docker_inventory_for(&exe,&context).await?;let exists=inventory.profiles.iter().any(|p|p.id==id&&p.servers.iter().any(|s|s.name.as_deref()==Some(server)));anyhow::ensure!(exists!=matches!(op,DockerOperation::Remove),"Docker profile membership did not match the requested change");Ok(inventory)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn environment_rejects_plaintext_and_case_collisions(){assert!(validate_environment(&BTreeMap::from([("API_TOKEN".into(),"x".into())]),&BTreeMap::new()).is_err());assert!(validate_environment(&BTreeMap::from([("Name".into(),"x".into())]),&BTreeMap::from([("NAME".into(),"ref".into())])).is_err());assert!(validate_environment(&BTreeMap::new(),&BTreeMap::from([("API_TOKEN".into(),"safe-ref".into())])).is_ok());}
 #[test]fn catalog_metadata_does_not_export_configuration(){let raw=br#"{"servers":[{"type":"image","snapshot":{"server":{"name":"github-official","secret":"not-public"}}},{"type":"remote","snapshot":{"server":{"name":"--bad"}}}]}"#;let c=catalog_names(raw).unwrap();assert_eq!(c,vec![CatalogServer{id:"github-official".into(),kind:"image".into()}]);assert!(catalog_names(b"{}").is_err());}
 #[test]fn remote_docker_context_rejected(){assert!(local_docker_host("npipe:////./pipe/dockerDesktopLinuxEngine"));for v in ["tcp://127.0.0.1:2375","ssh://remote","npipe:////remote/pipe/docker_engine"]{assert!(!local_docker_host(v));}}
}

#[cfg(test)]#[test]fn docker_review_tracks_selected_profile_changes_only(){let a=br#"[{"id":"a","servers":[{"type":"image","snapshot":{"server":{"name":"one"}}}]},{"id":"b","servers":[]}]"#;let b=br#"[{"id":"a","servers":[{"type":"image","snapshot":{"server":{"name":"one"}}}]},{"id":"b","servers":[],"name":"different"}]"#;let c=br#"[{"id":"a","servers":[{"type":"image","snapshot":{"server":{"name":"one"}},"config":{"mount":"changed"}}]}]"#;assert_eq!(profile_digest(a,"a").unwrap(),profile_digest(b,"a").unwrap());assert_ne!(profile_digest(a,"a").unwrap(),profile_digest(c,"a").unwrap());assert!(profile_digest(a,"b").is_err());}

#[derive(Clone,Copy,Debug,Deserialize,Serialize)]
#[serde(rename_all="snake_case")]
pub enum Recipe{Windows,Screenshot,Screencast,ChromeDevtools,Playwright}
fn windows_mcp_args()->Vec<String>{
 ["--no-config","--python","3.14","windows-mcp==0.9.1","serve","--transport","stdio","--control","--language","en"].into_iter().map(str::to_owned).collect()
}
fn windows_mcp_environment(directory:&Path)->BTreeMap<String,String>{
 BTreeMap::from([
 ("ANONYMIZED_TELEMETRY".into(),"false".into()),
 ("UV_CACHE_DIR".into(),directory.join(".tunneldeck-uv-cache").to_string_lossy().into_owned()),
 ("UV_PYTHON_INSTALL_DIR".into(),directory.join(".tunneldeck-python").to_string_lossy().into_owned()),
 ("UV_NO_PROGRESS".into(),"1".into()),
 ("UV_PYTHON_DOWNLOADS".into(),"automatic".into()),
 ("PYTHONUTF8".into(),"1".into())
 ])
}
#[cfg(test)]#[test]fn windows_recipe_is_pinned_and_forces_stdio(){
 let args=windows_mcp_args();assert!(args.windows(2).any(|a|a[0]=="--transport"&&a[1]=="stdio"));assert!(args.contains(&"windows-mcp==0.9.1".into()));assert!(args.contains(&"--control".into()));assert!(!args.iter().any(|a|a=="install"||a=="--allow-insecure-remote"));
 let path=Path::new("workspace");let env=windows_mcp_environment(path);assert_eq!(env["UV_PYTHON_INSTALL_DIR"],path.join(".tunneldeck-python").to_string_lossy().into_owned());assert_eq!(env["UV_CACHE_DIR"],path.join(".tunneldeck-uv-cache").to_string_lossy().into_owned());
}
impl Recipe{
 pub fn name(self)->&'static str{match self{Self::Windows=>"Windows MCP",Self::Screenshot=>"Screenshot MCP",Self::Screencast=>"Screencast MCP",Self::ChromeDevtools=>"Chrome DevTools MCP",Self::Playwright=>"Playwright MCP"}}
 fn node_package(self)->Option<&'static str>{match self{Self::Screencast=>Some("@tmhs/screencast-mcp@0.71.1"),Self::ChromeDevtools=>Some("chrome-devtools-mcp@1.16.0"),Self::Playwright=>Some("@playwright/mcp@0.0.87"),_=>None}}
 pub async fn prepare(self,selected:Option<&Path>,directory:&Path,root:&Path,id:String,port:u16)->Result<Draft>{
  anyhow::ensure!(directory.is_absolute()&&crate::sessions::plain_directory(directory),"Choose an existing working directory");
  let candidates=crate::adapter::runtime_candidates_with_managed(root)?;
  let mut env=BTreeMap::new();
  let (executable,args)=match self{
   Self::Screenshot=>{
    let exe=if let Some(path)=selected{anyhow::ensure!(crate::sessions::plain_file(path)&&path.is_absolute()&&path.file_name().and_then(|v|v.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("screenshot-mcp.exe")),"Choose screenshot-mcp.exe");path.to_owned()}else{crate::updates::install_screenshot(directory,root).await?};
    (exe,vec!["mcp".into()])
   },
   Self::Windows=>{
    let exe=match selected.map(Path::to_owned).or(candidates.uvx){Some(exe)=>exe,None=>crate::updates::install_uv(directory,root).await?};
    crate::updates::verify_managed_binary(root,&exe)?;
    anyhow::ensure!(exe.is_absolute()&&crate::sessions::plain_file(&exe)&&exe.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("uvx.exe")),"Select uvx.exe");
    let mut cmd=tokio::process::Command::new(&exe);cmd.arg("--version");let output=crate::tunnel::bounded_output(cmd,1024,Duration::from_secs(8)).await?;anyhow::ensure!(output.status.success()&&{let version=String::from_utf8_lossy(&output.stdout);version.starts_with("uv ")||version.starts_with("uvx ")},"Unable to verify uvx");
    env=windows_mcp_environment(directory);
    let args=windows_mcp_args();
    // Resolve/download Python and dependencies explicitly before the short MCP
    // startup gate. --help exits before serving or calling any desktop tool.
    let mut warm=tokio::process::Command::new(&exe);warm.args(&args).arg("--help").current_dir(directory);
    warm.env_clear();for key in ["SystemRoot","WINDIR","TEMP","TMP","PATH","PATHEXT","USERPROFILE","HOME","APPDATA","LOCALAPPDATA","ProgramFiles","ProgramFiles(x86)","ProgramData","COMSPEC","HOMEDRIVE","HOMEPATH"]{if let Some(value)=std::env::var_os(key){warm.env(key,value);}}
    warm.envs(&env);
    let prepared=crate::tunnel::bounded_output(warm,1024*1024,Duration::from_secs(600)).await.context("Windows MCP dependency preparation failed or timed out; check connection, disk space and runtime")?;
    anyhow::ensure!(prepared.status.success(),"Windows MCP package preparation failed; check Python 3.14 support, network and disk space, then retry");
    (exe,args)
   },
   other=>{
    let exe=selected.map(Path::to_owned).or(candidates.node).context("Install Node.js and select node.exe")?;crate::updates::verify_managed_binary(root,&exe)?;
    anyhow::ensure!(exe.is_absolute()&&crate::sessions::plain_file(&exe)&&exe.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("node.exe")),"Select node.exe");
    let npx=exe.parent().context("Missing Node.js directory")?.join("node_modules").join("npm").join("bin").join("npx-cli.js");anyhow::ensure!(crate::sessions::plain_file(&npx),"npm/NPX missing beside Node.js");
    let mut cmd=tokio::process::Command::new(&exe);cmd.arg("--version");let output=crate::tunnel::bounded_output(cmd,1024,Duration::from_secs(8)).await?;
    anyhow::ensure!(output.status.success(),"Node version check failed");let version=semver::Version::parse(String::from_utf8_lossy(&output.stdout).trim().trim_start_matches('v'))?;
    let compatible=match other{Self::ChromeDevtools=>version.major==20&&version.minor>=19||version.major==22&&version.minor>=12||version.major>=23,Self::Screencast=>version.major>=22,Self::Playwright=>version.major>=20,_=>false};anyhow::ensure!(compatible,"Node.js version does not meet the reviewed package requirement");
    let mut cmd=tokio::process::Command::new(&exe);cmd.arg(&npx).arg("--version");let out=crate::tunnel::bounded_output(cmd,1024,Duration::from_secs(8)).await?;anyhow::ensure!(out.status.success()&&semver::Version::parse(String::from_utf8_lossy(&out.stdout).trim()).is_ok(),"NPX version check failed");
    env.insert("npm_config_cache".into(),directory.join(".tunneldeck-npm-cache").to_string_lossy().into_owned());
    let mut args=vec![npx.to_string_lossy().into_owned(),"-y".into(),other.node_package().context("Unknown package recipe")?.into()];
    match other{Self::ChromeDevtools=>args.extend(["--no-usage-statistics".into(),"--isolated".into()]),Self::Playwright=>args.push("--isolated".into()),Self::Screencast=>{env.insert("SCREENCAST_HOME".into(),directory.join("captures").to_string_lossy().into_owned());},_=>{}}
    (exe,args)
   }
  };
  let draft=Draft{id,name:self.name().into(),port,source:SourceKind::Native{executable,cwd:directory.to_owned(),args,env,secret_env:BTreeMap::new()},auto_start:false};draft.validate()?;Ok(draft)
 }
}

#[cfg(test)]#[test]fn docker_socket_is_not_an_ordinary_catalog_grant(){assert!(blocked_docker_server("docker"));let raw=br#"[{"id":"a","servers":[{"type":"image","snapshot":{"server":{"name":"other","run":{"volumes":["/var/run/docker.sock:/var/run/docker.sock"]}}}}]}]"#;assert!(profile_digest(raw,"a").is_err());}

#[derive(Clone,Copy,Debug,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum PackageRuntime{Npm,Uv}
fn exact_package(runtime:PackageRuntime,spec:&str)->Result<()>{
 anyhow::ensure!(spec.len()<=256&&spec.is_ascii()&&!spec.starts_with('-'),"Enter an exact package and version");
 let safe_name=|s:&str|!s.is_empty()&&s.as_bytes()[0].is_ascii_alphanumeric()&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'));
 match runtime{
  PackageRuntime::Npm=>{let(name,version)=spec.rsplit_once('@').context("Use package@version or @scope/package@version")?;let valid=if let Some(scoped)=name.strip_prefix('@'){scoped.split_once('/').is_some_and(|(scope,name)|safe_name(scope)&&safe_name(name))}else{safe_name(name)};anyhow::ensure!(valid&&semver::Version::parse(version).is_ok(),"Use an exact npm version, not a URL, tag or range");}
  PackageRuntime::Uv=>{let(name,version)=spec.split_once("==").context("Use package==version")?;anyhow::ensure!(safe_name(name)&&!version.is_empty()&&version.as_bytes()[0].is_ascii_digit()&&version.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'-'|b'_'|b'+')),"Use an exact Python package version, not a URL or range");}
 }Ok(())
}
impl PackageRuntime{
 pub async fn prepare(self,selected:Option<&Path>,directory:&Path,id:String,port:u16,spec:&str)->Result<Draft>{
  exact_package(self,spec)?;
  anyhow::ensure!(directory.is_absolute()&&crate::sessions::plain_directory(directory),"Choose an existing working directory");
  let candidates=crate::adapter::runtime_candidates();let mut env=BTreeMap::new();
  let (executable,args)=match self{
   Self::Npm=>{
    let exe=selected.map(Path::to_owned).or(candidates.node).context("Install Node.js and select node.exe")?;
    anyhow::ensure!(exe.is_absolute()&&crate::sessions::plain_file(&exe)&&exe.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("node.exe")),"Select node.exe");
    let npx=exe.parent().context("Missing Node.js directory")?.join("node_modules/npm/bin/npx-cli.js");anyhow::ensure!(crate::sessions::plain_file(&npx),"npm/NPX missing beside Node.js");
    let mut cmd=tokio::process::Command::new(&exe);cmd.arg(&npx).arg("--version");let out=crate::tunnel::bounded_output(cmd,1024,Duration::from_secs(8)).await?;anyhow::ensure!(out.status.success()&&semver::Version::parse(String::from_utf8_lossy(&out.stdout).trim()).is_ok(),"NPX version check failed");
    env.insert("npm_config_cache".into(),directory.join(".tunneldeck-npm-cache").to_string_lossy().into_owned());
    (exe,vec![npx.to_string_lossy().into_owned(),"-y".into(),spec.into()])
   }
   Self::Uv=>{
    let exe=selected.map(Path::to_owned).or(candidates.uvx).context("Install uv/uvx and select uvx.exe")?;
    anyhow::ensure!(exe.is_absolute()&&crate::sessions::plain_file(&exe)&&exe.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("uvx.exe")),"Select uvx.exe");
    let mut cmd=tokio::process::Command::new(&exe);cmd.arg("--version");let out=crate::tunnel::bounded_output(cmd,1024,Duration::from_secs(8)).await?;anyhow::ensure!(out.status.success()&&{let v=String::from_utf8_lossy(&out.stdout);v.starts_with("uv ")||v.starts_with("uvx ")},"Unable to verify uvx");
    env.insert("UV_CACHE_DIR".into(),directory.join(".tunneldeck-uv-cache").to_string_lossy().into_owned());
    (exe,vec![spec.into()])
   }
  };
  let draft=Draft{id,name:spec.into(),port,source:SourceKind::Native{executable,cwd:directory.to_owned(),args,env,secret_env:BTreeMap::new()},auto_start:false};draft.validate()?;Ok(draft)
 }
}
#[cfg(test)]#[test]fn generic_package_rejects_urls_tags_ranges_and_option_injection(){
 for spec in ["@scope/server@1.2.3","server@2.0.0-beta.1"]{assert!(exact_package(PackageRuntime::Npm,spec).is_ok());}
 for spec in ["server@latest","server@^1.0.0","--package=foo@1.0.0","https://example.com/a@1.0.0","server@1.0.0 && whoami"]{assert!(exact_package(PackageRuntime::Npm,spec).is_err());}
 assert!(exact_package(PackageRuntime::Uv,"mcp-server==1.2.3").is_ok());for spec in ["server>=1.2","server","--from=foo==1","https://example.com/foo==1","server==1;cmd"]{assert!(exact_package(PackageRuntime::Uv,spec).is_err());}
}
