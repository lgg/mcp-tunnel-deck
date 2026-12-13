use anyhow::{bail,Context,Result};
use serde::{Deserialize,Serialize};
use serde_yaml::Value;
use std::{path::{Path,PathBuf},time::Duration};
use crate::{config::{LaunchMode,Profile},vault::SecretProvider};

#[derive(Clone,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum ClientMode{#[default]External,Managed}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct ClientSettings{pub mode:ClientMode,pub external_exe:PathBuf,pub managed_version:String}
impl ClientSettings{
    pub fn validate(&self)->Result<()>{if !self.managed_version.is_empty(){crate::updates::parse_tag(&self.managed_version)?;}Ok(())}
    pub fn binary(&self,portable:&Path)->Result<PathBuf>{
        let path=match self.mode{
            ClientMode::External=>self.external_exe.clone(),
            ClientMode::Managed=>{crate::updates::parse_tag(&self.managed_version)?;find_binary(&portable.join("bin/tunnel-client").join(&self.managed_version),"tunnel-client.exe")?}
        };
        if !path.is_absolute()||!crate::sessions::plain_file(&path){bail!("Select a valid tunnel-client executable or install the managed client");}
        Ok(path)
    }
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Binding{
 pub profile_file:Option<PathBuf>,pub health_port:u16,pub tunnel_id_secret:String,pub api_key_secret:String,
 #[serde(skip_serializing_if="crate::tunnel_provider::Kind::is_default")]pub provider:crate::tunnel_provider::Kind,
 #[serde(skip_serializing_if="String::is_empty")]pub provider_name:String,
 #[serde(skip_serializing_if="String::is_empty")]pub provider_secret:String,
 #[serde(skip_serializing_if="String::is_empty")]pub ready_path:String,
 #[serde(skip_serializing_if="is_false")]pub external_route_ack:bool,
 #[serde(skip_serializing_if="Option::is_none")]pub lan_forward_port:Option<u16>,
 #[serde(skip_serializing_if="String::is_empty")]pub lan_forward_secret:String,
 #[serde(skip_serializing_if="is_false")]pub lan_forward_auth:bool,
 #[serde(skip_serializing_if="String::is_empty")]pub remote_url:String,
 #[serde(skip_serializing_if="String::is_empty")]pub remote_probe_secret:String,
}
fn is_false(v:&bool)->bool{!*v}
impl Default for Binding{fn default()->Self{Self{profile_file:None,health_port:8080,tunnel_id_secret:String::new(),api_key_secret:String::new(),provider:Default::default(),provider_name:String::new(),provider_secret:String::new(),ready_path:String::new(),external_route_ack:false,lan_forward_port:None,lan_forward_secret:String::new(),lan_forward_auth:false,remote_url:String::new(),remote_probe_secret:String::new()}}}
impl Binding{
    pub fn validate(&self,mode:&LaunchMode)->Result<()>{
        if self.health_port<1024{bail!("Tunnel health port must be 1024–65535");}
        if !matches!(mode,LaunchMode::Observe|LaunchMode::Direct){bail!("Tunnel supports observe or direct launch mode only");}
        if !self.remote_url.is_empty(){if self.provider.is_default(){bail!("OpenAI private tunnels do not provide a public MCP URL");}crate::discovery::validate_remote(&self.remote_url)?;}
        if self.remote_probe_secret.len()>100||!self.remote_probe_secret.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){bail!("Invalid remote probe secret reference");}
        self.provider.adapter().validate(self,mode)
    }
    pub(crate) fn validate_openai(&self,mode:&LaunchMode)->Result<()>{
        if *mode==LaunchMode::Direct&&self.profile_file.is_none()&&(self.tunnel_id_secret.is_empty()||self.api_key_secret.is_empty()){bail!("New tunnel requires tunnel ID and API key secret references");}
        if let Some(path)=&self.profile_file{if !path.is_absolute(){bail!("Imported profile path must be absolute");}}
        Ok(())
    }
    pub fn health_url(&self)->String{format!("http://127.0.0.1:{}",self.health_port)}
}
pub fn prepare(profile:&Profile,settings:&ClientSettings,portable:&Path)->Result<Profile>{match &profile.tunnel{Some(b)=>b.provider.adapter().prepare(profile,settings,portable),None=>Ok(profile.clone())}}
pub(crate) fn prepare_openai(profile:&Profile,settings:&ClientSettings,portable:&Path)->Result<Profile>{
    prepare_openai_route(profile,settings,portable,None)
}
pub(crate) fn prepare_openai_route(profile:&Profile,settings:&ClientSettings,portable:&Path,forward:Option<&str>)->Result<Profile>{
    let mut p=profile.clone();
    let Some(t)=&profile.tunnel else{return Ok(p);};
    if profile.mode==LaunchMode::Observe{return Ok(p);}
    p.executable=settings.binary(portable)?.to_string_lossy().to_string();
    p.args=vec!["run".into()];
    if let Some(path)=&t.profile_file{
        if p.origin!=crate::discovery::Origin::Local{bail!("Imported OpenAI YAML is loopback-only; create a dedicated LAN binding");}
        if !crate::sessions::plain_file(path){bail!("Imported tunnel profile not found or redirected");}
        p.args.extend(["--profile-file".into(),path.to_string_lossy().to_string(),"--health.listen-addr".into(),format!("127.0.0.1:{}",t.health_port)]);
        if !crate::sessions::plain_file(path)||std::fs::metadata(path)?.len()>1024*1024{bail!("Invalid tunnel profile file");}
        let raw=std::fs::read(path)?;
        if raw.len()>1024*1024{bail!("Imported profile too large");}
        let target=OpenAiYamlParser.parse(&raw)?;
        if target.endpoint.as_deref()!=Some(p.endpoint.as_str()){bail!("Imported profile MCP endpoint does not match the configured endpoint");}
    }else{
        let endpoint=if p.origin!=crate::discovery::Origin::Local{p.endpoint_url()?;forward.context("LAN OpenAI route requires the guarded local relay")?.to_owned()}else{crate::discovery::validate_endpoint(&p.endpoint)?;p.endpoint.clone()};
        crate::discovery::validate_endpoint(&endpoint)?;
        p.args.extend(["--mcp.server-url".into(),endpoint,"--health.listen-addr".into(),format!("127.0.0.1:{}",t.health_port)]);
    }
    // Only the child receives credentials. No secret values in argv or generated files.
    for(key,id)in [("CONTROL_PLANE_TUNNEL_ID",&t.tunnel_id_secret),("CONTROL_PLANE_API_KEY",&t.api_key_secret)]{
        if !id.is_empty(){p.env.retain(|name,_|!name.eq_ignore_ascii_case(key));p.secret_env.retain(|name,_|!name.eq_ignore_ascii_case(key));p.secret_env.insert(key.into(),id.clone());}
    }
    if (p.origin==crate::discovery::Origin::Local||p.origin==crate::discovery::Origin::Remote&&t.lan_forward_auth)&&!p.probe_auth_secret.is_empty()&&t.profile_file.is_none(){p.env.retain(|key,_|!key.eq_ignore_ascii_case("TUNNELDECK_MCP_AUTH_HEADER"));p.secret_env.retain(|key,_|!key.eq_ignore_ascii_case("TUNNELDECK_MCP_AUTH_HEADER"));p.args.extend(["--mcp.extra-headers".into(),"Authorization: env:TUNNELDECK_MCP_AUTH_HEADER".into(),"--mcp.oauth-discovery=disabled".into()]);p.secret_env.insert("TUNNELDECK_MCP_AUTH_HEADER".into(),p.probe_auth_secret.clone());}
    p.hide_console=true;Ok(p)
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct ImportedTarget{pub health_address:Option<String>,pub endpoint:Option<String>}
pub trait TunnelProfileParserV1:Send+Sync{fn schema_version(&self)->u32{1}fn parse(&self,raw:&[u8])->Result<ImportedTarget>;}
pub struct OpenAiYamlParser;
impl TunnelProfileParserV1 for OpenAiYamlParser{
 fn parse(&self,raw:&[u8])->Result<ImportedTarget>{
  if raw.len()>1024*1024{bail!("Imported profile too large");}
  let v:Value=serde_yaml::from_slice(raw)?;
  if !v.is_mapping(){bail!("Imported profile must be a mapping");}
  if v.get("health").and_then(|x|x.get("unix_socket")).and_then(Value::as_str).is_some_and(|s|!s.is_empty()){bail!("Imported profile uses a Unix health socket");}
  let health_address=v.get("health").and_then(|x|x.get("listen_addr")).and_then(Value::as_str).map(str::to_owned);
  let mut main=v.get("mcp").and_then(|x|x.get("server_urls")).and_then(Value::as_sequence).into_iter().flatten().filter(|item|item.get("channel").and_then(Value::as_str)==Some("main"));
  let multi=main.next().map(|item|item.get("url").and_then(Value::as_str).context("Main channel URL missing")).transpose()?;
  if main.next().is_some(){bail!("Ambiguous main channel");}
  let single=v.get("mcp").and_then(|x|x.get("server_url")).and_then(Value::as_str);
  if multi.is_some()&&single.is_some()&&multi!=single{bail!("Conflicting main channel URLs");}
  let endpoint=multi.or(single).filter(|u|crate::discovery::validate_endpoint(u).is_ok()).map(str::to_owned);
  Ok(ImportedTarget{health_address,endpoint})
 }
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct ImportedProfile{pub name:String,pub path:PathBuf,pub health_address:Option<String>,pub endpoint:Option<String>}
pub fn inventory(directory:&Path)->Result<Vec<ImportedProfile>>{
    let mut out=Vec::new();if !directory.exists(){return Ok(out);}
    for entry in std::fs::read_dir(directory)?{
        let path=entry?.path();
        if !matches!(path.extension().and_then(|x|x.to_str()),Some("yaml"|"yml"))||!crate::sessions::plain_file(&path)||std::fs::metadata(&path)?.len()>1024*1024{continue;}
        let Some(name)=path.file_stem().and_then(|s|s.to_str()).map(str::to_owned)else{continue;};
        if !valid_profile_name(&name){continue;}
        let raw=std::fs::read(&path)?;
        let target=match OpenAiYamlParser.parse(&raw){Ok(v)=>v,Err(_)=>continue};
        out.push(ImportedProfile{name,path,health_address:target.health_address,endpoint:target.endpoint});
    }
    out.sort_by(|a,b|a.name.cmp(&b.name));Ok(out)
}
impl ImportedProfile{
    pub fn observed(&self)->Result<Profile>{
        let addr=self.health_address.as_deref().context("Imported profile has no fixed health listener")?;
        let port=addr.strip_prefix("127.0.0.1:").context("Use a fixed 127.0.0.1 health listener")?.parse::<u16>()?;
        let endpoint=self.endpoint.clone().context("Unsupported or non-loopback MCP target")?;
        let profile=Profile{id:format!("tunnel-{}",self.name),name:self.name.clone(),endpoint,mode:LaunchMode::Observe,tunnel:Some(Binding{profile_file:Some(self.path.clone()),health_port:port,..Binding::default()}),restart:true,..Profile::default()};
        profile.validate()?;Ok(profile)
    }
}
pub fn add_observed(config:&mut crate::config::Config,imported:&ImportedProfile)->Result<bool>{
 let mut p=imported.observed()?;
 let path=imported.path.canonicalize()?;
 if config.profiles.iter().any(|v|v.tunnel.as_ref().and_then(|b|b.profile_file.as_ref()).and_then(|p|p.canonicalize().ok()).as_ref()==Some(&path)){return Ok(false);}
 // Existing local MCP profiles can supply a saved bearer-probe reference and readiness dependency.
 if let Some(local)=config.profiles.iter().find(|v|v.tunnel.is_none()&&v.endpoint==p.endpoint){
  p.probe_auth_secret=local.probe_auth_secret.clone();p.depends_on=vec![local.id.clone()];
 }
 if config.profiles.iter().any(|v|v.id==p.id){p.id=format!("tunnel-{}",uuid::Uuid::new_v4().simple());}
 let mut next=config.clone();next.profiles.push(p);next.validate()?;*config=next;Ok(true)
}
pub fn new_binding(config:&crate::config::Config,local_id:Option<&str>)->Result<Profile>{
 let mut used=std::collections::BTreeSet::new();
 used.insert(config.relay.port);
 for p in &config.profiles{
  if let Some(t)=&p.tunnel{used.insert(t.health_port);if let Some(port)=t.lan_forward_port{used.insert(port);}}
  if !p.endpoint.is_empty(){if p.origin==crate::discovery::Origin::Local{if let Ok(u)=p.endpoint_url(){if let Some(port)=u.port_or_known_default(){used.insert(port);}}}}
 }
 let health_port=(8080..=65535).find(|port|!used.contains(port)).context("No unused configured health port")?;
 let local=local_id.map(|id|config.profiles.iter().find(|p|p.id==id&&p.tunnel.is_none()&&!p.endpoint.is_empty()).context("Choose a local MCP profile")).transpose()?;
 Ok(Profile{origin:local.map(|p|p.origin).unwrap_or_default(),lan_authorized:local.is_some_and(|p|p.lan_authorized),id:format!("tunnel-{}",uuid::Uuid::new_v4().simple()),name:local.map(|p|format!("{} tunnel",p.name)).unwrap_or_else(||"Tunnel".into()),endpoint:local.map(|p|p.endpoint.clone()).unwrap_or_else(||"http://127.0.0.1:9010/mcp".into()),probe_auth_secret:local.map(|p|p.probe_auth_secret.clone()).unwrap_or_default(),depends_on:local.map(|p|vec![p.id.clone()]).unwrap_or_default(),mode:LaunchMode::Observe,tunnel:Some(Binding{health_port,provider:Default::default(),..Default::default()}),restart:true,..Default::default()})
}
pub fn valid_profile_name(s:&str)->bool{!s.is_empty()&&s.len()<=65&&s.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'||c==b'_')}
pub fn default_inventory()->Result<Vec<ImportedProfile>>{let Some(root)=std::env::var_os("APPDATA")else{return Ok(vec![]);};inventory(&PathBuf::from(root).join("tunnel-client"))}
pub async fn health(binding:&Binding)->Result<bool>{binding.provider.adapter().health(binding).await}
pub(crate) async fn health_openai(binding:&Binding)->Result<bool>{
    let url=binding.health_url();
    let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(2)).build()?;
    let live=client.get(format!("{url}/healthz")).send().await?.status().is_success();
    let ready=client.get(format!("{url}/readyz")).send().await?.status().is_success();
    Ok(live&&ready)
}
/// Collect a bounded amount of output concurrently. The child is owned by this
/// future and killed on timeout, cancellation or excessive output.
pub(crate) async fn bounded_output(mut cmd:tokio::process::Command,limit:usize,timeout:Duration)->Result<std::process::Output>{
    use tokio::io::AsyncReadExt;
    use std::process::Stdio;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut wrapped=crate::owned_process::command(cmd,true);
    let mut child=crate::owned_process::OwnedChild::spawn(&mut wrapped).context("Diagnostic process failed to start")?;
    let out=child.stdout().take().context("Missing stdout pipe")?;let err=child.stderr().take().context("Missing stderr pipe")?;
    async fn read_cap(reader:impl tokio::io::AsyncRead+Unpin,limit:usize)->Result<Vec<u8>>{
        let mut bytes=Vec::new();reader.take((limit+1) as u64).read_to_end(&mut bytes).await?;
        if bytes.len()>limit{bail!("Diagnostic output exceeds size limit");}Ok(bytes)
    }
    tokio::time::timeout(timeout,async{
        let (stdout,stderr,status)=tokio::try_join!(read_cap(out,limit),read_cap(err,limit),async{let status=child.wait_root().await?;#[cfg(windows)]child.terminate()?;Ok::<_,anyhow::Error>(status)})?;
        Ok(std::process::Output{status,stdout,stderr})
    }).await?
}
pub async fn version(binary:&Path)->Result<String>{
    let mut cmd=tokio::process::Command::new(binary);cmd.arg("--version").kill_on_drop(true);
    #[cfg(windows)]cmd.creation_flags(0x08000000);
    let output=bounded_output(cmd,1024,Duration::from_secs(5)).await?;
    if !output.status.success()||output.stdout.len()>1024{bail!("Unable to query tunnel-client version");}
    let s=String::from_utf8_lossy(&output.stdout);
    let version=s.split_whitespace().find_map(|s|semver::Version::parse(s.trim_start_matches('v')).ok()).context("Unrecognized tunnel-client version")?;
    Ok(version.to_string())
}
pub async fn doctor(profile:&Profile,vault:&dyn SecretProvider)->Result<String>{let b=profile.tunnel.as_ref().context("Missing tunnel binding")?;b.provider.adapter().doctor(profile,vault).await}
pub(crate) async fn doctor_openai(profile:&Profile,vault:&dyn SecretProvider)->Result<String>{
    let mut p=profile.clone();
    if p.tunnel.is_none()||p.mode!=LaunchMode::Direct{bail!("Doctor requires a managed tunnel launch profile");}
    if p.args.first().map(String::as_str)!=Some("run"){bail!("Invalid tunnel command");}
    p.args[0]="doctor".into();p.args.push("--explain".into());
    let mut cmd=tokio::process::Command::new(&p.executable);cmd.args(&p.args).envs(&p.env).kill_on_drop(true);
    for(key,id)in &p.secret_env{let secret=vault.get(id)?;cmd.env(key,std::str::from_utf8(&secret)?);}
    #[cfg(windows)]cmd.creation_flags(0x08000000);
    // Doctor is read-only. Only fixed diagnostic classifications leave the process.
    let output=bounded_output(cmd,256*1024,Duration::from_secs(30)).await?;
    if output.status.success(){return Ok("Tunnel doctor passed".into());}
    let combined=format!("{} {}",String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr)).to_ascii_lowercase();
    Ok(format!("Tunnel doctor failed: {} · {}",output.status,crate::supervisor::classify_output(&combined).unwrap_or("Check profile, credentials, permissions and endpoint")))
}
pub fn find_binary(root:&Path,name:&str)->Result<PathBuf>{
    if !crate::sessions::plain_directory(root){bail!("Invalid managed binary directory");}
    let mut found=Vec::new();let mut stack=vec![(root.to_path_buf(),0)];let mut count=0usize;
    while let Some((dir,depth))=stack.pop(){
        if depth>4{continue;}
        for entry in std::fs::read_dir(dir)?{let entry=entry?;count+=1;if count>16000{bail!("Managed binary directory too large");}let path=entry.path();if crate::sessions::plain_directory(&path){stack.push((path,depth+1));}else if crate::sessions::plain_file(&path)&&entry.file_name()==name{found.push(path);}}
    }
    if found.len()!=1{bail!("Expected exactly one {name}");}Ok(found.remove(0))
}
#[cfg(test)]mod tests{
    use super::*;
    #[tokio::test]
    async fn health_checks_distinguish_ready(){
        use axum::{Router,routing::get,http::StatusCode};
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port=listener.local_addr().unwrap().port();
        let task=tokio::spawn(async move{let _=axum::serve(listener,Router::new().route("/healthz",get(||async{StatusCode::OK})).route("/readyz",get(||async{StatusCode::SERVICE_UNAVAILABLE}))).await;});
        assert!(!health(&Binding{health_port:port,..Default::default()}).await.unwrap());task.abort();
    }
    #[test]fn inventory_read_only(){
        let d=tempfile::tempdir().unwrap();let path=d.path().join("mobile-mcp.yaml");let body="health:\n  listen_addr: '127.0.0.1:8081'\nmcp:\n  server_urls:\n  - channel: main\n    url: 'http://127.0.0.1:9020/mcp'\n";
        std::fs::write(&path,body).unwrap();let profiles=inventory(d.path()).unwrap();assert_eq!(profiles[0].observed().unwrap().tunnel.unwrap().health_port,8081);assert_eq!(std::fs::read_to_string(path).unwrap(),body);
    }
}

#[cfg(test)]mod migration_tests{
 use super::*;
 #[test]fn new_tunnel_uses_free_configured_port_and_local_dependency(){
  let mut c=crate::config::Config::default();c.profiles[0].endpoint="http://127.0.0.1:8080/mcp".into();c.profiles[0].probe_auth_secret="neo-auth".into();
  let p=new_binding(&c,Some("browser-neo")).unwrap();assert_ne!(p.tunnel.as_ref().unwrap().health_port,8080);assert_eq!(p.depends_on,vec!["browser-neo"]);assert_eq!(p.probe_auth_secret,"neo-auth");assert_eq!(p.mode,LaunchMode::Observe);c.profiles.push(p);assert!(c.validate().is_ok());
 }
 #[test]fn imports_preserve_existing_profiles_and_do_not_launch(){
  let d=tempfile::tempdir().unwrap();let path=d.path().join("neo.yaml");std::fs::write(&path,"health:\n  listen_addr: 127.0.0.1:8080\nmcp:\n  server_url: http://127.0.0.1:9010/mcp\n").unwrap();
  let imported=inventory(d.path()).unwrap().remove(0);let mut c=crate::config::Config::default();assert!(add_observed(&mut c,&imported).unwrap());assert!(!add_observed(&mut c,&imported).unwrap());assert_eq!(c.profiles.len(),3);assert_eq!(c.profiles[2].mode,LaunchMode::Observe);assert_eq!(c.profiles[2].depends_on,vec!["browser-neo"]);
  let bad=ImportedProfile{name:"other".into(),path:d.path().join("other.yaml"),health_address:Some("127.0.0.1:8080".into()),endpoint:Some("http://127.0.0.1:9020/mcp".into())};std::fs::write(&bad.path,"fixture").unwrap();assert!(add_observed(&mut c,&bad).is_err());assert_eq!(c.profiles.len(),3);
 }
}

#[cfg(all(test,windows))]mod bounded_output_tests{use super::*;
 #[test]fn diagnostic_child_fixture(){println!("DIAGNOSTIC_FIXTURE_OK");}
 #[test]fn diagnostic_child_timeout_fixture(){if std::env::var_os("TUNNELDECK_TEST_DIAGNOSTIC_SLEEP").is_some(){std::thread::sleep(Duration::from_secs(10));}}
 #[tokio::test]async fn diagnostic_output_and_timeout_are_bounded(){
  let exe=std::env::current_exe().unwrap();
  let child=|test:&str|{let mut cmd=tokio::process::Command::new(&exe);cmd.args(["--exact",test,"--nocapture"]);cmd};
  let name="tunnel::bounded_output_tests::diagnostic_child_fixture";
  assert!(bounded_output(child(name),4,Duration::from_secs(5)).await.is_err());
  let out=bounded_output(child(name),4096,Duration::from_secs(5)).await.unwrap();assert!(out.status.success());assert!(String::from_utf8_lossy(&out.stdout).contains("DIAGNOSTIC_FIXTURE_OK"));
  let mut slow=child("tunnel::bounded_output_tests::diagnostic_child_timeout_fixture");slow.env("TUNNELDECK_TEST_DIAGNOSTIC_SLEEP","1");assert!(bounded_output(slow,4096,Duration::from_millis(250)).await.is_err());
 }
}

#[cfg(test)]#[test]fn imported_parser_rejects_ambiguous_routes(){let parser:&dyn TunnelProfileParserV1=&OpenAiYamlParser;assert_eq!(parser.schema_version(),1);assert!(parser.parse(b"mcp:\n  server_url: http://127.0.0.1:9010/mcp\n  server_urls:\n  - channel: main\n    url: http://127.0.0.1:9020/mcp\n").is_err());assert!(parser.parse(b"mcp:\n  server_url: https://example.com/mcp\n").unwrap().endpoint.is_none());}
