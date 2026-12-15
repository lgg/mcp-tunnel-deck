//! Typed configuration for the managed FastMCP router. Never copy secrets or
//! arbitrary upstream configuration into a generated proxy file.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use std::{collections::{BTreeMap,BTreeSet},path::{Path,PathBuf},time::Duration};
use sha2::{Digest,Sha256};
use crate::{config::{Config,Profile,LaunchMode},discovery::{self,Origin},vault::SecretProvider};

pub const TAG:&str="4.2.9";
pub const PYTHON_VERSION:&str="3.12.13";
pub const PYTHON_RELATIVE:&str="runtime/cpython-3.12.13-windows-x86_64-none/python.exe";
const GATEWAY:&str=include_str!("../router/fastmcp_gateway.py");
pub const INGRESS_ENV:&str="TUNNELDECK_ROUTER_INGRESS_TOKEN";
const SEPARATOR:&str="__";
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct BinaryReceipt{pub path:PathBuf,pub sha256:String,pub tag:String}
impl BinaryReceipt{
 pub fn validate(&self)->Result<()>{anyhow::ensure!(self.tag==TAG&&self.path.is_absolute()&&self.path.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case("python.exe"))&&self.sha256.len()==64&&self.sha256.bytes().all(|b|b.is_ascii_hexdigit()),"Invalid pinned router receipt");Ok(())}
 pub fn register(&self,root:&Path)->Result<()>{self.verify()?;let dir=root.join("router-installations");crate::platform::secure_private_directory(&dir)?;crate::config::atomic_write(&dir.join(self.receipt_name()?),&serde_json::to_vec_pretty(self)?)?;Ok(())}
 fn receipt_name(&self)->Result<String>{Ok(format!("{:x}.json",Sha256::digest(serde_json::to_vec(self)?)))}
 pub fn verify_registered(&self,root:&Path)->Result<()>{self.verify()?;crate::updates::verify_managed_binary(root,&self.path)?;let file=root.join("router-installations").join(self.receipt_name()?);anyhow::ensure!(crate::sessions::plain_file(&file)&&std::fs::metadata(&file)?.len()<=65536,"Verified router installation receipt is missing");let receipt:Self=serde_json::from_slice(&std::fs::read(file)?)?;anyhow::ensure!(&receipt==self,"Router installation receipt mismatch");Ok(())}
 pub fn verify(&self)->Result<()>{self.validate()?;anyhow::ensure!(crate::sessions::plain_file(&self.path)&&std::fs::metadata(&self.path)?.len()<=100*1024*1024&&crate::updates::digest_file(&self.path)?.eq_ignore_ascii_case(&self.sha256),"Pinned router executable changed or is unavailable; repair its installation");Ok(())}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Selection{pub profile_id:String,pub namespace:String,pub tools:BTreeSet<String>,#[serde(default)]pub allow_write:bool}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Source{pub selection:Selection,pub endpoint:String,pub secret_ref:String,#[serde(default)]pub origin:Origin,#[serde(default)]pub authorized:bool}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Plan{pub binary:BinaryReceipt,pub port:u16,pub ingress_secret:String,pub sources:Vec<Source>}
fn secret_ref(s:&str)->bool{!s.is_empty()&&s.len()<=100&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))}
fn namespace(s:&str)->bool{!s.is_empty()&&s.len()<=20&&s.as_bytes()[0].is_ascii_lowercase()&&s.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit())&&!matches!(s,"proxy"|"admin"|"router"|"ingress")}
fn safe_tool(s:&str)->bool{
 if s.is_empty()||s.len()>62||!s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-')){return false;}
 !crate::source_setup::management_tool(s)
}
fn endpoint(value:&str,port:u16,origin:Origin,authorized:bool)->Result<reqwest::Url>{
 let u=discovery::validate_origin(value,origin,authorized)?;
 // Explicitly authorized LAN/HTTPS and literal local Streamable HTTP sources.
 anyhow::ensure!((origin!=Origin::Local||(u.scheme()=="http"&&u.port_or_known_default()!=Some(port)))&&!u.path().trim_end_matches('/').ends_with("/sse")&&!value.contains(['$','{','}'])&&value.len()<=2048,"Router source must be a nonrecursive authorized Streamable HTTP endpoint");
 Ok(u)
}
impl Plan{
 pub fn endpoint(&self)->String{format!("http://127.0.0.1:{}/",self.port)}
 pub fn build(config:&Config,id:&str,binary:BinaryReceipt,port:u16,ingress_secret:String,selections:Vec<Selection>)->Result<Self>{
  let mut sources=Vec::new();
  for selection in selections{
   let p=config.profiles.iter().find(|p|p.id==selection.profile_id).context("Router source profile no longer exists")?;
   anyhow::ensure!(p.id!=id&&p.tunnel.is_none()&&p.router.is_none(),"Router source must be a standalone profile");
   endpoint(&p.endpoint,port,p.origin,p.lan_authorized)?;
   sources.push(Source{selection,endpoint:p.endpoint.clone(),secret_ref:p.probe_auth_secret.clone(),origin:p.origin,authorized:p.lan_authorized});
  }
  let plan=Self{binary,port,ingress_secret,sources};plan.validate()?;Ok(plan)
 }
 pub fn validate(&self)->Result<()>{
  self.binary.validate()?;
  anyhow::ensure!(self.port>=1024&&secret_ref(&self.ingress_secret)&&!self.sources.is_empty()&&self.sources.len()<=30,"Invalid router port, ingress reference or source count");
  let(mut ids,mut names,mut endpoints)=(BTreeSet::new(),BTreeSet::new(),BTreeSet::new());let mut total=0usize;
  for source in &self.sources{
   let s=&source.selection;let url=endpoint(&source.endpoint,self.port,source.origin,source.authorized)?;
   anyhow::ensure!(!s.profile_id.is_empty()&&s.profile_id.len()<=80&&ids.insert(&s.profile_id)&&namespace(&s.namespace)&&names.insert(&s.namespace)&&endpoints.insert(url.to_string()),"Duplicate or invalid router source identity");
   anyhow::ensure!(source.secret_ref.is_empty()||(secret_ref(&source.secret_ref)&&!source.secret_ref.eq_ignore_ascii_case(&self.ingress_secret)),"Use distinct ingress and upstream credentials");
   anyhow::ensure!(!s.tools.is_empty()&&s.tools.len()<=100&&s.tools.iter().all(|t|safe_tool(t)&&s.namespace.len()+SEPARATOR.len()+t.len()<=64),"Review exact, client-compatible tool names; wildcard or management tools are not permitted");
   total+=s.tools.len();
  }
  anyhow::ensure!(total<=1000,"Maximum 1000 reviewed tools");Ok(())
 }
 pub fn validate_links(&self,config:&Config,owner:&str)->Result<()>{
  self.validate()?;
  anyhow::ensure!(self.port!=config.relay.port,"Router port conflicts with Relay");
  for p in &config.profiles{
   if p.id==owner{continue;}
   if let Some(t)=&p.tunnel{anyhow::ensure!(t.health_port!=self.port&&t.lan_forward_port!=Some(self.port),"Router port conflicts with a tunnel listener");}
   else if p.origin==Origin::Local&&!p.endpoint.is_empty(){anyhow::ensure!(p.endpoint_url()?.port_or_known_default()!=Some(self.port),"Router port conflicts with another local source");}
  }
  for s in &self.sources{
   let p=config.profiles.iter().find(|p|p.id==s.selection.profile_id).context("Router source removed; review its routes first")?;
   anyhow::ensure!(p.id!=owner&&p.origin==s.origin&&p.lan_authorized==s.authorized&&p.tunnel.is_none()&&p.router.is_none()&&endpoint(&p.endpoint,self.port,p.origin,p.lan_authorized)?==endpoint(&s.endpoint,self.port,s.origin,s.authorized)?&&p.probe_auth_secret==s.secret_ref,"Router source changed; review and save its route together");
  }
  Ok(())
 }
 pub fn secret_env(&self)->BTreeMap<String,String>{
  let mut result=BTreeMap::from([(INGRESS_ENV.into(),self.ingress_secret.clone())]);
  for s in &self.sources{if !s.secret_ref.is_empty(){result.insert(env_key(&s.selection.namespace),s.secret_ref.clone());}}
  result
 }
 pub fn profile(self,id:String,name:String)->Result<Profile>{
  self.validate()?;let endpoint=self.endpoint();let probe_auth_secret=self.ingress_secret.clone();let executable=self.binary.path.to_string_lossy().into_owned();let secret_env=self.secret_env();
  let p=Profile{id,name,endpoint,probe_auth_secret,mode:LaunchMode::Direct,executable,secret_env,router:Some(self),hide_console:true,restart:true,startup_grace_seconds:120,..Profile::default()};p.validate()?;Ok(p)
 }
 pub fn validate_profile(&self,p:&Profile)->Result<()>{
  self.validate()?;
  anyhow::ensure!(p.origin==Origin::Local&&p.mode==LaunchMode::Direct&&p.tunnel.is_none()&&!p.browser_watch&&p.endpoint==self.endpoint()&&p.probe_auth_secret==self.ingress_secret&&Path::new(&p.executable)==self.binary.path&&p.args.is_empty()&&p.shell_command.is_empty()&&p.cwd.is_none()&&p.env.is_empty()&&p.secret_env==self.secret_env()&&p.depends_on.is_empty()&&p.hide_console,"Router profile has unsupported custom process overrides");
  Ok(())
 }
 pub fn review_digest(&self,id:&str,revision:u64)->Result<String>{Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(&(id,revision,self))?)))}
 pub fn render(&self)->Result<String>{self.render_routes(None,self.port)}
 fn render_routes(&self,routes:Option<&BTreeMap<String,String>>,listen_port:u16)->Result<String>{
  self.validate()?;
  // TOML values are serialized, not interpolated into a command or shell.
  // Stable namespace ordering also makes the generated file content-addressed.
  let mut sources=self.sources.iter().collect::<Vec<_>>();sources.sort_by(|a,b|a.selection.namespace.cmp(&b.selection.namespace));
  let mut backends=Vec::new();let mut approved=Vec::new();
  for s in sources{
   let sel=&s.selection;
   approved.extend(sel.tools.iter().map(|name|format!("{}{}{}",sel.namespace,SEPARATOR,name)));
   backends.push(Backend{name:&sel.namespace,transport:"http",url:routes.and_then(|m|m.get(&sel.namespace)).map(String::as_str).unwrap_or(&s.endpoint),bearer_token:Some(placeholder(&env_key(&sel.namespace))),expose_tools:&sel.tools,hide_resources:["*"],hide_prompts:["*"],read_only_only:!sel.allow_write,hide_destructive:!sel.allow_write,timeout:Timeout{seconds:30},concurrency:Concurrency{max_concurrent:4},forward_auth:false});
  }
  let document=Document{proxy:Proxy{name:"TunnelDeck Router",separator:SEPARATOR,tool_exposure:"direct",tool_discovery:false,hot_reload:false,listen:Listen{host:"127.0.0.1",port:listen_port},shutdown_timeout_seconds:5},backends,auth:Auth{kind:"bearer",scoped_tokens:[ScopedToken{token:placeholder(INGRESS_ENV),allow_tools:approved}]},security:Security{max_argument_size:1048576},observability:Observability{audit:false,log_level:"warn"}};
  Ok(toml::to_string_pretty(&document)?)
 }
}
fn env_key(ns:&str)->String{format!("TUNNELDECK_ROUTER_{}_TOKEN",ns.to_ascii_uppercase())}
fn placeholder(key:&str)->String{format!("${{{key}}}")}
#[derive(Serialize)]struct Document<'a>{proxy:Proxy<'a>,backends:Vec<Backend<'a>>,auth:Auth,security:Security,observability:Observability<'a>}
#[derive(Serialize)]struct Proxy<'a>{name:&'a str,separator:&'a str,tool_exposure:&'a str,tool_discovery:bool,hot_reload:bool,shutdown_timeout_seconds:u64,listen:Listen<'a>}
#[derive(Serialize)]struct Listen<'a>{host:&'a str,port:u16}
#[derive(Serialize)]struct Backend<'a>{name:&'a str,transport:&'a str,url:&'a str,#[serde(skip_serializing_if="Option::is_none")]bearer_token:Option<String>,expose_tools:&'a BTreeSet<String>,hide_resources:[&'a str;1],hide_prompts:[&'a str;1],read_only_only:bool,hide_destructive:bool,forward_auth:bool,timeout:Timeout,concurrency:Concurrency}
#[derive(Serialize)]struct Timeout{seconds:u64}
#[derive(Serialize)]struct Concurrency{max_concurrent:usize}
#[derive(Serialize)]struct Auth{#[serde(rename="type")]kind:&'static str,scoped_tokens:[ScopedToken;1]}
#[derive(Serialize)]struct ScopedToken{token:String,allow_tools:Vec<String>}
#[derive(Serialize)]struct Security{max_argument_size:usize}
#[derive(Serialize)]struct Observability<'a>{audit:bool,log_level:&'a str}
fn write_immutable(root:&Path,extension:&str,bytes:&[u8])->Result<PathBuf>{
 let hash=format!("{:x}",Sha256::digest(bytes));let dir=root.join("router-config");crate::platform::secure_private_directory(&dir)?;let path=dir.join(format!("{hash}.{extension}"));
 if path.exists(){anyhow::ensure!(crate::sessions::plain_file(&path)&&std::fs::metadata(&path)?.len()==bytes.len() as u64&&std::fs::read(&path)?==bytes,"Router configuration file has changed");}else{crate::config::atomic_write(&path,bytes)?;}Ok(path)
}
fn read_token(vault:&dyn SecretProvider,reference:&str)->Result<zeroize::Zeroizing<String>>{
 let raw=vault.get(reference)?;let value=std::str::from_utf8(&raw)?;anyhow::ensure!(!value.is_empty()&&value.len()<=4096&&value.bytes().all(|b|b.is_ascii_graphic()),"Invalid router credential");Ok(zeroize::Zeroizing::new(value.to_owned()))
}
pub(crate) fn python_command(python:&Path,code:&str)->Result<tokio::process::Command>{
 let root=python.parent().and_then(Path::parent).and_then(Path::parent).context("Invalid FastMCP runtime layout")?;
 let mut cmd=tokio::process::Command::new(python);cmd.args(["-I","-B","-c",code]).arg(root.join("packages")).env_clear();for name in ["SystemRoot","WINDIR","TEMP","TMP","USERPROFILE","LOCALAPPDATA","APPDATA"]{if let Some(value)=std::env::var_os(name){cmd.env(name,value);}}cmd.env("FASTMCP_CHECK_FOR_UPDATES","off");Ok(cmd)
}
fn command(plan:&Plan,file:&Path,script:&Path)->Result<tokio::process::Command>{
 let mut cmd=python_command(&plan.binary.path,"import site,sys,runpy; site.addsitedir(sys.argv.pop(1)); runpy.run_path(sys.argv.pop(1),run_name='__main__')")?;cmd.arg(script).arg("--config").arg(file);Ok(cmd)
}
pub async fn prepare(profile:&Profile,root:&Path,vault:&dyn SecretProvider)->Result<Profile>{
 let plan=profile.router.as_ref().context("Missing router plan")?;plan.validate_profile(profile)?;plan.binary.verify_registered(root)?;
 let scratch=tempfile::tempdir_in(root)?;let file=scratch.path().join("check.toml");crate::config::atomic_write(&file,plan.render()?.as_bytes())?;
 let script=write_immutable(root,"py",GATEWAY.as_bytes())?;let mut cmd=command(plan,&file,&script)?;cmd.arg("--check").env(INGRESS_ENV,read_token(vault,&plan.ingress_secret)?.as_str());
 for source in &plan.sources{if !source.secret_ref.is_empty(){let _=read_token(vault,&source.secret_ref)?;}cmd.env(env_key(&source.selection.namespace),crate::lan_forwarder::new_capability());}
 let output=crate::tunnel::bounded_output(cmd,32768,Duration::from_secs(30)).await?;
 anyhow::ensure!(output.status.success()&&String::from_utf8_lossy(&output.stdout).contains("Config OK"),"Pinned router rejected the generated configuration");
 let file=write_immutable(root,"json",&serde_json::to_vec_pretty(plan)?)?;
 let mut prepared=profile.clone();prepared.executable=std::env::current_exe()?.to_string_lossy().into_owned();prepared.args=vec!["--router".into(),file.to_string_lossy().into_owned()];prepared.secret_env.clear();Ok(prepared)
}
/// The existing supervisor owns this wrapper. Its job/process group owns the
/// managed FastMCP child; upstream source processes are never owned by the router.
pub async fn run(path:&Path,root:&Path)->Result<()>{
 anyhow::ensure!(path.is_absolute()&&crate::sessions::plain_file(path)&&std::fs::metadata(path)?.len()<=1024*1024,"Invalid router plan file");
 let bytes=std::fs::read(path)?;let hash=format!("{:x}.json",Sha256::digest(&bytes));anyhow::ensure!(path.file_name().and_then(|v|v.to_str())==Some(hash.as_str()),"Router plan integrity mismatch");
 let plan:Plan=serde_json::from_slice(&bytes)?;let config=Config::load(&root.join("config.json"))?;
 anyhow::ensure!(config.profiles.iter().any(|p|p.router.as_ref()==Some(&plan)),"Router plan is not part of the current saved configuration");plan.binary.verify_registered(root)?;
 let vault=crate::vault::DpapiVault::new(root.join("secrets"));let ingress=read_token(&vault,&plan.ingress_secret)?;
 let policy=config.ip.clone();let provider=crate::gate::HttpsIpProvider::new(policy.lookup_url.clone());
 let gate=policy.check(&provider).await;
 let initial=crate::gate::Authorization::from_gate(policy.enabled,&gate,Some(crate::gate::ObservedAt::now()));
 anyhow::ensure!(initial.permits(),"IP guard blocks router startup");
 // Expose only the exact MCP route. Upstream admin/health paths and the
 // internal token are inaccessible through the user's tunnel endpoint.
 let private=std::net::TcpListener::bind(("127.0.0.1",0))?;let internal_port=private.local_addr()?.port();
 let internal=zeroize::Zeroizing::new(crate::lan_forwarder::new_capability());
 let ingress_guard=crate::lan_forwarder::Forwarder::start_router_ingress(reqwest::Url::parse(&format!("http://127.0.0.1:{internal_port}/"))?,plan.port,ingress.as_str(),internal.as_str()).await?;
 // Keep the private port reserved while building every upstream guard.
 let mut guards=Vec::new();let mut routes=BTreeMap::new();let mut caps=BTreeMap::new();
 for source in &plan.sources{
  let target=endpoint(&source.endpoint,plan.port,source.origin,source.authorized)?;
  let http=discovery::router_client(&target,source.origin).await?;
  let token=zeroize::Zeroizing::new(crate::lan_forwarder::new_capability());
  let upstream=if source.secret_ref.is_empty(){None}else{Some(read_token(&vault,&source.secret_ref)?)};
  let guard=crate::lan_forwarder::Forwarder::start_router(target,http,token.as_str(),upstream.as_ref().map(|v|v.as_str())).await?;guard.set_authorization(initial);
  routes.insert(source.selection.namespace.clone(),guard.url().to_owned());caps.insert(env_key(&source.selection.namespace),token);guards.push(guard);
 }
 let scratch=tempfile::tempdir_in(root)?;let file=scratch.path().join("proxy.toml");crate::config::atomic_write(&file,plan.render_routes(Some(&routes),internal_port)?.as_bytes())?;
 let script=write_immutable(root,"py",GATEWAY.as_bytes())?;let mut cmd=command(&plan,&file,&script)?;cmd.env(INGRESS_ENV,internal.as_str()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
 for(key,token)in &caps{cmd.env(key,token.as_str());}
 let mut wrapped=crate::owned_process::command(cmd,true);drop(private);let mut child=crate::owned_process::OwnedChild::spawn(&mut wrapped).context("Unable to launch pinned MCP router")?;
 let ready=std::sync::atomic::AtomicBool::new(false);
 let lease=std::sync::Mutex::new(initial);
 let status={
  let monitor=async{
   if !policy.enabled{std::future::pending::<()>().await;}
   loop{
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let gate=policy.check(&provider).await;
    let next=crate::gate::Authorization::from_gate(true,&gate,Some(crate::gate::ObservedAt::now()));
    if let Ok(mut current)=lease.lock(){*current=next;for guard in &guards{guard.set_authorization(next);}if ready.load(std::sync::atomic::Ordering::Acquire){ingress_guard.set_authorization(next);}}
   }
  };
  let serve=async{
   wait_owned_listener(&mut child,internal_port).await?;
   {let current=lease.lock().map_err(|_|anyhow::anyhow!("Router authorization unavailable"))?;ready.store(true,std::sync::atomic::Ordering::Release);ingress_guard.set_authorization(*current);}
   Ok::<_,anyhow::Error>(child.wait_root().await?)
  };
  tokio::select!{result=serve=>result?,_=monitor=>unreachable!()}
 };
 ingress_guard.close().await;for guard in guards{guard.close().await;}anyhow::ensure!(status.success(),"Pinned MCP router exited: {status}");Ok(())
}
async fn wait_owned_listener(child:&mut crate::owned_process::OwnedChild,port:u16)->Result<()>{
 #[cfg(windows)]{
  let pid=child.id().context("Pinned router has no process ID")?;
  let deadline=tokio::time::Instant::now()+std::time::Duration::from_secs(110);
  loop{
   anyhow::ensure!(child.try_wait_root()?.is_none(),"Pinned router exited before opening its listener");
   if discovery::owns_loopback_listener(port,pid).await?{return Ok(());}
   anyhow::ensure!(tokio::time::Instant::now()<deadline,"Pinned router did not open its owned loopback listener");
   tokio::time::sleep(std::time::Duration::from_millis(150)).await;
  }
 }
 #[cfg(not(windows))]{let _=(child,port);anyhow::bail!("Router listener ownership verification requires Windows");}
}
#[cfg(test)]mod tests{
 use super::*;
 fn binary()->BinaryReceipt{BinaryReceipt{path:std::env::temp_dir().join("python.exe"),sha256:"a".repeat(64),tag:TAG.into()}}
 fn selection()->Selection{Selection{profile_id:"browser-neo".into(),namespace:"browser".into(),tools:BTreeSet::from(["read_page".into()]),allow_write:false}}
 fn plan()->Plan{Plan::build(&Config::default(),"router-one",binary(),9045,"router-ingress".into(),vec![selection()]).unwrap()}
 #[test]fn render_is_exact_and_fail_closed(){let p=plan();let text=p.render().unwrap();let parsed:toml::Value=toml::from_str(&text).unwrap();assert_eq!(parsed["proxy"]["listen"]["host"].as_str(),Some("127.0.0.1"));assert_eq!(parsed["proxy"]["separator"].as_str(),Some("__"));assert_eq!(parsed["auth"]["scoped_tokens"][0]["allow_tools"][0].as_str(),Some("browser__read_page"));assert_eq!(parsed["auth"]["scoped_tokens"][0]["token"].as_str(),Some("${TUNNELDECK_ROUTER_INGRESS_TOKEN}"));assert!(parsed["security"].get("admin_token").is_none());assert_eq!(parsed["backends"][0]["read_only_only"].as_bool(),Some(true));assert!(!text.contains("router-ingress"));assert!(parsed["backends"][0].get("retry").is_none());}
 #[test]fn thirty_sources_have_stable_exact_names_and_bounded_inventory(){
 let mut p=plan();let template=p.sources[0].clone();p.sources=(0..30).map(|i|{let mut s=template.clone();s.selection.profile_id=format!("source-{i}");s.selection.namespace=format!("s{i:02}");s.endpoint=format!("http://127.0.0.1:{}/mcp",10000+i);s.selection.tools=(0..30).map(|j|format!("tool_{j:02}")).collect();s}).collect();
 let first=p.render().unwrap();p.sources.reverse();assert_eq!(p.render().unwrap(),first);let doc:toml::Value=toml::from_str(&first).unwrap();let grants=doc["auth"]["scoped_tokens"][0]["allow_tools"].as_array().unwrap();assert_eq!(grants.len(),900);assert_eq!(grants.iter().map(|g|g.as_str().unwrap()).collect::<BTreeSet<_>>().len(),900);
 for s in &mut p.sources{s.selection.tools=(0..34).map(|j|format!("tool_{j:02}")).collect();}assert!(p.validate().is_err());p.sources[0].selection.tools=BTreeSet::from(["echo".into()]);p.sources.truncate(29);let mut extra=template;extra.selection.profile_id="extra".into();extra.selection.namespace="extra".into();extra.endpoint="http://127.0.0.1:19000/mcp".into();p.sources.push(extra.clone());extra.selection.profile_id="extra2".into();extra.selection.namespace="extra2".into();extra.endpoint="http://127.0.0.1:19001/mcp".into();p.sources.push(extra);assert!(p.validate().is_err());
 }
 #[test]fn ingress_environment_cannot_be_shadowed(){let mut p=plan();p.sources[0].selection.namespace="ingress".into();assert!(p.validate().is_err());}
 #[test]fn reject_wildcard_empty_and_admin(){for name in ["*","read*","re:.*","admin_add","call_tool","install_server","mcp-add","mcp_config_set","mcp-exec"]{let mut p=plan();p.sources[0].selection.tools=BTreeSet::from([name.into()]);assert!(p.render().is_err(),"{name}");}let mut p=plan();p.sources[0].selection.tools.clear();assert!(p.render().is_err());}
 #[test]fn reject_cycles_stale_profiles_and_ports(){let mut c=Config::default();let p=plan().profile("router-one".into(),"Router".into()).unwrap();c.profiles.push(p);c.validate().unwrap();c.profiles[0].endpoint="http://127.0.0.1:9999/mcp".into();assert!(c.validate().is_err());c.profiles[0].endpoint="http://127.0.0.1:9010/mcp".into();let mut bad=plan();bad.sources[0].endpoint="http://127.0.0.1:9045/other".into();assert!(bad.validate().is_err());let mut bad=plan();bad.sources[0].secret_ref=bad.ingress_secret.clone();assert!(bad.validate().is_err());c.profiles.push(Profile{id:"other".into(),name:"Other".into(),endpoint:"http://127.0.0.1:9045/other".into(),..Default::default()});assert!(c.validate().is_err());}
 #[test]fn default_config_migrates_without_router(){let mut v=serde_json::to_value(Config::default()).unwrap();for p in v["profiles"].as_array_mut().unwrap(){p.as_object_mut().unwrap().remove("router");}let c:Config=serde_json::from_value(v).unwrap();assert!(c.profiles.iter().all(|p|p.router.is_none()));c.validate().unwrap();}
}

#[cfg(test)]#[test]fn lan_router_source_requires_explicit_authorization(){assert!(endpoint("http://192.168.10.2:9020/mcp",9045,Origin::Lan,false).is_err());assert!(endpoint("http://192.168.10.2:9020/mcp",9045,Origin::Lan,true).is_ok());assert!(endpoint("http://169.254.169.254:80/mcp",9045,Origin::Lan,true).is_err());assert!(endpoint("http://127.0.0.1:9045/",9045,Origin::Local,false).is_err());}

#[cfg(test)]#[test]fn remote_router_source_boundary(){assert!(endpoint("https://mcp.example.com/mcp",9045,Origin::Remote,false).is_err());assert!(endpoint("https://mcp.example.com/mcp",9045,Origin::Remote,true).is_ok());for url in ["https://127.0.0.1/mcp","https://mcp.local/mcp","https://user@a.example.com/mcp","https://a.example.com/mcp?token=secret"]{assert!(endpoint(url,9045,Origin::Remote,true).is_err(),"{url}");}}
