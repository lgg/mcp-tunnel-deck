//! Explicit opt-in local tools-only STDIO to Streamable HTTP adapter.
use anyhow::{bail,Context,Result};
use serde::Deserialize;
use std::{collections::BTreeSet,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering}},time::Duration};
use axum::{Router,extract::{Request,State},http::StatusCode,middleware::{self,Next},response::{IntoResponse,Response}};
use rmcp::{ServiceExt,ServerHandler,Peer,RoleClient,RoleServer,ErrorData as McpError,service::RequestContext,model::*,transport::{TokioChildProcess,streamable_http_server::{StreamableHttpService,session::local::LocalSessionManager}}};
use process_wrap::tokio::{TokioCommandWrap,KillOnDrop};
use crate::{gate::{IpPolicy,HttpsIpProvider},vault::{DpapiVault,SecretProvider}};
use sha2::{Digest,Sha256};
#[derive(Clone,Deserialize,serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkSource{pub endpoint:String,pub origin:crate::discovery::Origin,pub authorized:bool,#[serde(default)]pub secret_ref:String}
impl NetworkSource{
 pub fn validate(&self)->Result<reqwest::Url>{
  let u=crate::discovery::validate_origin(&self.endpoint,self.origin,self.authorized)?;
  anyhow::ensure!(self.endpoint.len()<=2048&&u.path().trim_end_matches('/').ends_with("/sse"),"Choose an explicit legacy SSE endpoint ending in /sse");
  anyhow::ensure!(self.secret_ref.is_empty()||(self.secret_ref.len()<=100&&self.secret_ref.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))),"Invalid upstream vault reference");Ok(u)
 }
}
#[derive(Clone,Deserialize,serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings{
 pub executable:PathBuf,pub args:Vec<String>,pub cwd:PathBuf,pub port:u16,
 #[serde(default)]pub env:std::collections::BTreeMap<String,String>,
 pub allowed_tools:BTreeSet<String>,#[serde(default)]pub token_secret_ref:String,
 #[serde(default)]pub allow_unauthenticated_local:bool,
 #[serde(default)]pub ip:IpPolicy,
 #[serde(default)]pub managed_config:bool,
 #[serde(default)]pub secret_env:std::collections::BTreeMap<String,String>,
 #[serde(default)]pub owner_profile:Option<String>,
 #[serde(default)]pub executable_sha256:Option<String>,
 #[serde(default)]pub network:Option<NetworkSource>,
 #[serde(default)]pub docker:Option<crate::source_setup::DockerBinding>,
 #[serde(default)]pub tool_digests:std::collections::BTreeMap<String,String>,
}
impl Settings{
 pub fn validate(&self)->Result<()>{
  if let Some(network)=&self.network{
   network.validate()?;anyhow::ensure!(self.owner_profile.is_some()&&self.managed_config&&self.args.is_empty()&&self.env.is_empty()&&self.secret_env.is_empty()&&self.executable_sha256.is_none()&&!self.allow_unauthenticated_local&&!network.secret_ref.eq_ignore_ascii_case(&self.token_secret_ref),"Invalid managed SSE bridge configuration");
  }else{
   if !self.executable.is_absolute()||!self.executable.is_file()||!self.cwd.is_absolute()||!self.cwd.is_dir(){bail!("Bridge requires an existing absolute executable and working directory");}
   #[cfg(windows)]if !self.executable.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("exe")){bail!("Choose an EXE; invoke scripts via an explicitly selected interpreter");}
  }
  if self.port<1024||self.args.len()>100||self.args.iter().any(|a|a.len()>4096||a.contains('\0'))||self.allowed_tools.is_empty()||self.allowed_tools.len()>100||self.allowed_tools.iter().any(|t|t.is_empty()||t.len()>128||t.chars().any(char::is_control)){bail!("Invalid bridge port, arguments or explicit tool allowlist");}
  if self.allow_unauthenticated_local==!self.token_secret_ref.is_empty(){bail!("Choose exactly one authentication policy: vault token or explicit local unauthenticated access");}
  if self.env.len()>32||self.env.iter().any(|(k,v)|k.is_empty()||k.contains(['=','\0'])||v.len()>32768||v.contains('\0')){bail!("Invalid bridge environment");}
  if self.owner_profile.is_some(){crate::source_setup::validate_environment(&self.env,&self.secret_env)?;}else if !self.secret_env.is_empty(){bail!("Legacy bridge may not carry generic secret references");}
  if let Some(id)=&self.owner_profile{anyhow::ensure!(self.managed_config&&crate::source_setup::valid_id(id)&&(self.network.is_some()||self.executable_sha256.as_ref().is_some_and(|s|s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit()))),"Invalid managed bridge owner or executable digest");}
  if let Some(binding)=&self.docker{binding.validate()?;anyhow::ensure!(self.owner_profile.is_some()&&self.network.is_none()&&self.args==binding.args()&&self.env.len()==1&&self.env.get("DOCKER_CONTEXT")==Some(&binding.context)&&self.secret_env.is_empty(),"Docker settings differ from reviewed binding");}
  anyhow::ensure!(self.tool_digests.is_empty()||self.owner_profile.is_some()&&self.tool_digests.keys().cloned().collect::<BTreeSet<_>>()==self.allowed_tools&&self.tool_digests.values().all(|v|v.len()==64&&v.bytes().all(|b|b.is_ascii_hexdigit())),"Invalid reviewed tool schema digest set");
  self.ip.validate()
 }
 // Reading an immutable prior review is deliberately separate from authorizing
 // execution: repair must work even when its executable or cwd disappeared.
 pub(crate) fn read_review(path:&Path)->Result<Self>{if !crate::sessions::plain_file(path)||std::fs::metadata(path)?.len()>128*1024{bail!("Bridge settings too large");}Ok(serde_json::from_slice(&std::fs::read(path)?)?)}
 pub fn load(path:&Path)->Result<Self>{let s=Self::read_review(path)?;s.validate()?;Ok(s)}
}
#[derive(Clone)]
struct Bridge{config_path:Option<PathBuf>,peer:Peer<RoleClient>,tools:Arc<Vec<Tool>>,allowed:Arc<BTreeSet<String>>,serial:Arc<tokio::sync::Mutex<()>>,uncertain:Arc<AtomicBool>,marker:PathBuf,ip:IpPolicy}
impl ServerHandler for Bridge{
 fn get_info(&self)->ServerInfo{ServerInfo{capabilities:ServerCapabilities::builder().enable_tools().build(),..Default::default()}}
 async fn list_tools(&self,_request:Option<PaginatedRequestParam>,_ctx:RequestContext<RoleServer>)->std::result::Result<ListToolsResult,McpError>{
  let mut result=ListToolsResult::default();result.tools=self.tools.as_ref().clone();Ok(result)
 }
 async fn call_tool(&self,request:CallToolRequestParam,ctx:RequestContext<RoleServer>)->std::result::Result<CallToolResult,McpError>{
  if !self.allowed.contains(request.name.as_ref()){return Err(McpError::invalid_params("Tool not explicitly allowed",None));}
  if serde_json::to_vec(&request).map(|v|v.len()>256*1024).unwrap_or(true){return Err(McpError::invalid_params("Tool request too large",None));}
  let _serial=self.serial.try_lock().map_err(|_|McpError::internal_error("Bridge busy; inspect prior result before retry",None))?;
  let policy=if let Some(path)=&self.config_path{if !crate::sessions::plain_file(path){return Err(McpError::internal_error("Managed bridge configuration unavailable",None));}crate::config::Config::load(path).map_err(|_|McpError::internal_error("Managed bridge configuration unavailable",None))?.ip}else{self.ip.clone()};
  if !policy.check(&HttpsIpProvider::new(policy.lookup_url.clone())).await.permits_start(){return Err(McpError::internal_error("IP guard blocked tool forwarding",None));}
  if self.uncertain.load(Ordering::Acquire){return Err(McpError::internal_error("Previous upstream result uncertain; inspect and explicitly restart bridge",None));}
  // Set before dispatch. Dropping this future on cancellation must not permit replay.
  if begin_dispatch(&self.marker).is_err(){return Err(McpError::internal_error("Cannot persist dispatch state; inspect bridge marker",None));}
  self.uncertain.store(true,Ordering::Release);
  let result=tokio::select!{
    _=ctx.ct.cancelled()=>Err(McpError::internal_error("Caller cancelled; upstream side effect may be uncertain",None)),
    res=tokio::time::timeout(Duration::from_secs(60),self.peer.call_tool(request))=>match res{Ok(Ok(v))=>Ok(v),_=>Err(McpError::internal_error("Upstream failed or timed out; inspect outcome, do not blindly retry",None))}
  }?;
  if serde_json::to_vec(&result).map(|v|v.len()>4*1024*1024).unwrap_or(true){return Err(McpError::internal_error("Upstream result too large; operation may already have executed",None));}
  if std::fs::remove_file(&self.marker).is_err(){return Err(McpError::internal_error("Cannot clear dispatch marker; inspect upstream outcome",None));}
  self.uncertain.store(false,Ordering::Release);
  Ok(result)
 }
}
#[derive(Clone)]
struct Auth{port:u16,token_hash:Option<[u8;32]>}
async fn local_request(State(auth):State<Auth>,req:Request,next:Next)->Response{
 if req.headers().contains_key("origin"){return StatusCode::FORBIDDEN.into_response();}
 let expected=format!("127.0.0.1:{}",auth.port);
 let host=req.headers().get("host").and_then(|v|v.to_str().ok()).or_else(||req.uri().authority().map(|a|a.as_str()));
 if host!=Some(expected.as_str()){return StatusCode::FORBIDDEN.into_response();}
 if let Some(expected)=auth.token_hash{
  let Some(token)=req.headers().get("authorization").and_then(|v|v.to_str().ok()).and_then(|v|v.strip_prefix("Bearer "))else{return StatusCode::UNAUTHORIZED.into_response();};
  let actual:[u8;32]=Sha256::digest(token.as_bytes()).into();
  if actual.iter().zip(expected).fold(0u8,|a,(x,y)|a|(*x^y))!=0{return StatusCode::UNAUTHORIZED.into_response();}
 }
 next.run(req).await
}
fn tool_subset(tools:Vec<Tool>,allowed:&BTreeSet<String>)->Result<Vec<Tool>>{
 let mut seen=BTreeSet::new();let out:Vec<_>=tools.into_iter().filter(|t|allowed.contains(t.name.as_ref())).collect();
 for t in &out{if !seen.insert(t.name.to_string()){bail!("Duplicate upstream tool");}}
 if &seen!=allowed{bail!("An explicitly allowed tool is missing upstream");}Ok(out)
}
fn begin_dispatch(marker:&Path)->Result<()>{
 use std::io::Write;
 let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(marker)?;
 f.write_all(b"An upstream dispatch may have occurred. Inspect before clearing.\n")?;
 f.sync_all()?;Ok(())
}
fn configure_child(cmd:&mut tokio::process::Command,settings:&Settings,vault:Option<&dyn SecretProvider>)->Result<()>{
 if let Some(expected)=&settings.executable_sha256{anyhow::ensure!(crate::source_setup::executable_digest(&settings.executable)?.eq_ignore_ascii_case(expected),"Managed source executable changed; inspect and review again");}
 if settings.owner_profile.is_some(){
  cmd.env_clear();
  for key in ["SystemRoot","WINDIR","TEMP","TMP","PATH","PATHEXT","USERPROFILE","HOME","APPDATA","LOCALAPPDATA","ProgramFiles","ProgramFiles(x86)","ProgramData","COMSPEC","HOMEDRIVE","HOMEPATH"]{if let Some(value)=std::env::var_os(key){cmd.env(key,value);}}
  cmd.envs(&settings.env);
 }
 for (key,reference) in &settings.secret_env{let value=vault.context("Select a local credential vault")?.get(reference)?;let value=std::str::from_utf8(&value)?;anyhow::ensure!(!value.contains('\0'),"Invalid credential value");cmd.env(key,value);}
 Ok(())
}
async fn open_client(settings:&Settings,vault:Option<&dyn SecretProvider>)->Result<rmcp::service::RunningService<RoleClient,ClientInfo>>{
 if let Some(network)=&settings.network{
  let u=network.validate()?;let http=crate::discovery::router_client(&u,network.origin).await?;
  let token=if network.secret_ref.is_empty(){None}else{Some(vault.context("Select a local credential vault")?.get(&network.secret_ref)?)};
  let token=token.as_ref().map(|t|std::str::from_utf8(t)).transpose()?;
  return tokio::time::timeout(Duration::from_secs(15),crate::discovery::open_legacy_sse(u,http,token)).await?;
 }
 let mut cmd=tokio::process::Command::new(&settings.executable);cmd.args(&settings.args).current_dir(&settings.cwd).envs(&settings.env).kill_on_drop(true);
 configure_child(&mut cmd,settings,vault)?;
 if let Some(binding)=&settings.docker{binding.verify(&settings.executable).await?;}
 let mut wrapped=TokioCommandWrap::from(cmd);wrapped.wrap(KillOnDrop);
 #[cfg(windows)]{use process_wrap::tokio::{CreationFlags,JobObject};wrapped.wrap(CreationFlags(windows::Win32::System::Threading::CREATE_NO_WINDOW));wrapped.wrap(JobObject);}
 #[cfg(unix)]{wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());}
 let (transport,_)=TokioChildProcess::builder(wrapped).stderr(std::process::Stdio::null()).spawn().context("Bridge child launch failed")?;
 let client=tokio::time::timeout(Duration::from_secs(150),ClientInfo::default().serve(transport)).await?.map_err(|_|anyhow::anyhow!("Bridge child MCP initialize failed"))?;
 Ok(client)
}
/// Metadata-only preview of an explicitly approved source. No call_tool requests.
pub async fn preview(settings:&Settings)->Result<Vec<String>>{preview_with_vault(settings,None).await}
pub async fn preview_with_vault(settings:&Settings,vault:Option<&dyn SecretProvider>)->Result<Vec<String>>{
 Ok(preview_catalog(settings,vault).await?.into_iter().map(|t|t.name).collect())
}
#[derive(Clone,serde::Serialize)]
pub struct ReviewedTool{pub name:String,pub digest:String,pub description:String,pub read_only:bool}
fn review_tool(tool:&Tool)->Result<ReviewedTool>{
 let value=serde_json::to_value(tool)?;
 let bytes=serde_json::to_vec(&value)?;anyhow::ensure!(bytes.len()<=256*1024,"Upstream tool schema exceeds review limit");
 let name=tool.name.to_string();anyhow::ensure!(!name.is_empty()&&name.len()<=128&&!name.chars().any(char::is_control),"Invalid upstream tool name");
 Ok(ReviewedTool{name,digest:format!("{:x}",Sha256::digest(bytes)),description:value.get("description").and_then(|v|v.as_str()).unwrap_or("").chars().take(500).collect(),read_only:value.pointer("/annotations/readOnlyHint").and_then(|v|v.as_bool())==Some(true)})
}
pub async fn preview_catalog(settings:&Settings,vault:Option<&dyn SecretProvider>)->Result<Vec<ReviewedTool>>{
 settings.validate()?;if !settings.ip.check(&HttpsIpProvider::new(settings.ip.lookup_url.clone())).await.permits_start(){bail!("IP guard blocks preview");}
 let client=open_client(settings,vault).await?;
 let tools=tokio::time::timeout(Duration::from_secs(15),async{
  let mut tools=Vec::new();let mut cursor=None;let mut seen=BTreeSet::new();
  for _ in 0..10{
   let page=client.list_tools(cursor.take().map(|cursor|PaginatedRequestParam{cursor:Some(cursor)})).await.map_err(|_|anyhow::anyhow!("Bridge upstream tools/list failed"))?;
   if tools.len()+page.tools.len()>1000{bail!("Too many upstream tools");}tools.extend(page.tools);
   match page.next_cursor{None=>return Ok(tools),Some(next) if seen.insert(next.clone())=>cursor=Some(next),_=>bail!("Repeated upstream page cursor")}
  }bail!("Upstream tool list exceeds page limit")
 }).await??;
 let reviewed=tools.iter().map(review_tool).collect::<Result<Vec<_>>>();tokio::time::timeout(Duration::from_secs(5),client.cancel()).await?.map_err(|_|anyhow::anyhow!("Bridge preview cleanup failed"))?;reviewed
}
pub async fn run(settings:Settings,vault_root:&Path)->Result<()>{
 #[cfg(windows)]{crate::platform::secure_private_directory(vault_root.parent().context("Missing portable data directory")?)?;if vault_root.exists(){crate::platform::secure_private_tree(vault_root)?;}}
 settings.validate()?;
 let startup_policy=if settings.managed_config{let path=vault_root.parent().context("Missing data directory")?.join("config.json");if !crate::sessions::plain_file(&path){bail!("Managed bridge configuration unavailable");}crate::config::Config::load(&path)?.ip}else{settings.ip.clone()};
 if !startup_policy.check(&HttpsIpProvider::new(startup_policy.lookup_url.clone())).await.permits_start(){bail!("IP guard blocks bridge startup");}
 let token_hash=if settings.allow_unauthenticated_local{None}else{
  let value=DpapiVault::new(vault_root).get(&settings.token_secret_ref)?;
  let text=std::str::from_utf8(&value)?;
  if text.len()<32||text.len()>512||!text.bytes().all(|b|b.is_ascii_graphic()){bail!("Bridge token must be 32–512 printable ASCII characters without spaces");}
  Some(Sha256::digest(text.as_bytes()).into())
 };
 let listener=tokio::net::TcpListener::bind(("127.0.0.1",settings.port)).await.context("Bridge port unavailable")?;
 let state_root=vault_root.parent().context("Missing portable data directory")?.join("bridge-state");
 std::fs::create_dir_all(&state_root)?;
 let marker=state_root.join(format!("{}.pending",settings.port));
 // The listener has already been bound; a second instance cannot own this port.
 match std::fs::symlink_metadata(&marker){
  Ok(_)=>bail!("Bridge dispatch marker exists; manually inspect prior outcome before clearing it"),
  Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
  Err(e)=>return Err(e.into()),
 }
 if settings.network.is_none()&&settings.owner_profile.is_some(){let data=vault_root.parent().context("Missing data directory")?.to_owned();let path=settings.executable.clone();tokio::task::spawn_blocking(move||crate::updates::verify_managed_binary(&data,&path)).await??;}
 let vault=DpapiVault::new(vault_root);let client=open_client(&settings,Some(&vault)).await?;
 let tools=tokio::time::timeout(Duration::from_secs(15),async{
  let mut tools=Vec::new();let mut cursor=None;let mut seen=BTreeSet::new();
  for _ in 0..10{
   let page=client.list_tools(cursor.take().map(|cursor|PaginatedRequestParam{cursor:Some(cursor)})).await.map_err(|_|anyhow::anyhow!("Bridge upstream tools/list failed"))?;
   if tools.len()+page.tools.len()>1000{bail!("Too many upstream tools");}tools.extend(page.tools);
   match page.next_cursor{None=>return Ok(tools),Some(next) if seen.insert(next.clone())=>cursor=Some(next),_=>bail!("Repeated upstream page cursor")}
  }bail!("Upstream tool list exceeds page limit")
 }).await??;
 let tools=tool_subset(tools,&settings.allowed_tools)?;
 if settings.owner_profile.is_some(){
  anyhow::ensure!(!settings.tool_digests.is_empty(),"Managed source requires reviewed tool schemas");
  for tool in &tools{let review=review_tool(tool)?;anyhow::ensure!(settings.tool_digests.get(&review.name)==Some(&review.digest),"Upstream tool schema changed; review source again");}
 }
 let bridge=Bridge{config_path:settings.managed_config.then(||vault_root.parent().expect("checked data directory").join("config.json")),peer:client.peer().clone(),tools:Arc::new(tools),allowed:Arc::new(settings.allowed_tools),serial:Arc::new(tokio::sync::Mutex::new(())),uncertain:Arc::new(AtomicBool::new(false)),marker,ip:settings.ip};
 let service=StreamableHttpService::new(move||Ok(bridge.clone()),LocalSessionManager::default().into(),Default::default());
 let router=Router::new().nest_service("/mcp",service).layer(middleware::from_fn_with_state(Auth{port:settings.port,token_hash},local_request));
 tokio::select!{
  result=async{axum::serve(listener,router).await}=>{result?;Ok(())},
  _=client.waiting()=>bail!("Bridge upstream session ended")
 }
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn marker_survives_restart_and_refuses_duplicate_dispatch(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("9040.pending");
  begin_dispatch(&p).unwrap();assert!(begin_dispatch(&p).is_err());
  std::fs::remove_file(&p).unwrap();begin_dispatch(&p).unwrap();
 }
 #[test]fn allowlist_requires_existing_tool(){let allowed=BTreeSet::from(["example".into()]);assert!(tool_subset(vec![],&allowed).is_err());}
}

#[cfg(test)]
mod auth_tests{
 use super::*;
 #[tokio::test]
 async fn local_http_auth_rejects_browser_origin_and_missing_token(){
  let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let addr=listener.local_addr().unwrap();
  let token="test-token-not-a-real-credential-123456";
  let hash:[u8;32]=Sha256::digest(token.as_bytes()).into();
  let router=Router::new().route("/mcp",axum::routing::get(||async{StatusCode::OK})).layer(middleware::from_fn_with_state(Auth{port:addr.port(),token_hash:Some(hash)},local_request));
  let task=tokio::spawn(async move{let _=axum::serve(listener,router).await;});
  let http=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build().unwrap();
  let url=format!("http://{addr}/mcp");
  assert_eq!(http.get(&url).send().await.unwrap().status(),StatusCode::UNAUTHORIZED);
  assert_eq!(http.get(&url).bearer_auth("wrong").send().await.unwrap().status(),StatusCode::UNAUTHORIZED);
  assert_eq!(http.get(&url).bearer_auth(token).header("Origin","https://example.com").send().await.unwrap().status(),StatusCode::FORBIDDEN);
  assert_eq!(http.get(&url).bearer_auth(token).header("Host","example.com").send().await.unwrap().status(),StatusCode::FORBIDDEN);
  assert_eq!(http.get(&url).bearer_auth(token).send().await.unwrap().status(),StatusCode::OK);
  task.abort();let _=task.await;
 }
}
