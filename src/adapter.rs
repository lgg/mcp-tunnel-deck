use crate::config::{LaunchMode, Profile};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

/// Data-only launch adapter; no code is evaluated by the adapter loader.
/// Executing a generated profile still requires an explicit user start.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub mode: LaunchMode,
    #[serde(default)] pub executable: String,
    #[serde(default)] pub args: Vec<String>,
    #[serde(default)] pub shell_command: String,
    #[serde(default)] pub prerequisites: Vec<String>,
    #[serde(default)] pub setup_hint: String,
    #[serde(default)] pub env: BTreeMap<String,String>,
}
impl Adapter {
    pub fn load(path: &Path) -> Result<Self> {
        if !crate::sessions::plain_file(path){bail!("Adapter must be a regular file");}
        if std::fs::metadata(path)?.len() > 65536 { bail!("Adapter too large"); }
        let raw=std::fs::read_to_string(path)?;let a:Self=if path.extension().and_then(|s|s.to_str())==Some("toml"){toml::from_str(&raw)?}else{serde_json::from_str(&raw)?};
        if a.schema!=1 { bail!("Unsupported adapter schema"); }
        a.build_profile()?;
        Ok(a)
    }
    pub fn profile(&self) -> Result<Profile> {
        if self.schema!=1 { bail!("Unsupported adapter schema"); }
        Ok(Profile { id:self.id.clone(),name:self.name.clone(),endpoint:self.endpoint.clone(),mode:self.mode.clone(),executable:self.executable.clone(),args:self.args.clone(),shell_command:self.shell_command.clone(),env:self.env.clone(),restart:true,..Profile::default() })
    }
}
pub fn load_directory(path:&Path)->Result<Vec<Adapter>> {
    if !path.exists() { return Ok(vec![]); }
    if !crate::sessions::plain_directory(path){bail!("Invalid adapter directory");}
    let mut result=Vec::new();
    for entry in std::fs::read_dir(path)? {
        let p=entry?.path();
        if matches!(p.extension().and_then(|v|v.to_str()),Some("json"|"toml")) && p.is_file() {
            if result.len()>=200{bail!("Too many adapter files");}
            result.push(Adapter::load(&p).with_context(||format!("Invalid adapter: {}",p.display()))?);
        }
    }
    result.sort_by(|a,b|a.id.cmp(&b.id));
    if result.windows(2).any(|w|w[0].id==w[1].id) { bail!("Duplicate adapter ID"); }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn builtin_example_valid() {
        let a:Adapter=serde_json::from_str(include_str!("../adapters/mobile-mcp.json")).unwrap();
        assert_eq!(a.profile().unwrap().mode,LaunchMode::Observe);
        a.profile().unwrap().validate().unwrap();
    }
}

pub fn portable_adapters(portable:&Path,data:&Path)->Result<Vec<Adapter>>{
 let mut rows:BTreeMap<String,Adapter>=BTreeMap::new();
 for raw in [include_str!("../adapters/browser-neo.json"),include_str!("../adapters/mobile-mcp.json"),include_str!("../adapters/android-us-all.json"),include_str!("../adapters/android-minhalvp.json"),include_str!("../adapters/desktop-commander.json")]{let a:Adapter=serde_json::from_str(raw)?;a.build_profile()?;rows.insert(a.id.clone(),a);}
 for a in load_directory(&portable.join("adapters"))?{rows.entry(a.id.clone()).or_insert(a);}
 for a in load_directory(&data.join("adapters"))?{rows.insert(a.id.clone(),a);}
 Ok(rows.into_values().collect())
}

/// Versioned, data-only launch extension contract. Implementations do not launch code.
pub trait LaunchAdapterV1:Send+Sync{
 fn schema(&self)->u32;
 fn build_profile(&self)->Result<Profile>;
}
impl LaunchAdapterV1 for Adapter{
 fn schema(&self)->u32{self.schema}
 fn build_profile(&self)->Result<Profile>{let profile=self.profile()?;profile.validate()?;Ok(profile)}
}
#[cfg(test)]mod contract_tests{
 use super::*;
 #[test]fn independent_toml_adapter_without_ui_edits(){
  let dir=tempfile::tempdir().unwrap();let path=dir.path().join("example.toml");
  std::fs::write(&path,"schema = 1\nid = \"custom-mcp\"\nname = \"Custom MCP\"\nendpoint = \"http://127.0.0.1:39999/mcp\"\nmode = \"observe\"\n").unwrap();
  let a=Adapter::load(&path).unwrap();let contract:&dyn LaunchAdapterV1=&a;assert_eq!(contract.schema(),1);assert_eq!(contract.build_profile().unwrap().mode,LaunchMode::Observe);
  let raw=std::fs::read_to_string(&path).unwrap().replace("schema = 1","schema = 2");std::fs::write(&path,raw).unwrap();assert!(Adapter::load(&path).is_err());
 }
}

pub const MOBILE_PACKAGE:&str="@mobilenext/mobile-mcp@1.0.21";
#[derive(Clone,Debug,serde::Serialize)]
pub struct RuntimeCandidates{
 pub browser:Option<std::path::PathBuf>,pub node:Option<std::path::PathBuf>,pub npx:Option<std::path::PathBuf>,pub adb:Option<std::path::PathBuf>,pub client:Option<std::path::PathBuf>,pub uvx:Option<std::path::PathBuf>,
}
fn candidate(path:&Path)->Option<std::path::PathBuf>{
 if !path.is_absolute()||!crate::sessions::plain_file(path){return None;}path.canonicalize().ok()
}
fn find_in_dirs(dirs:&[std::path::PathBuf],names:&[&str])->Option<std::path::PathBuf>{
 dirs.iter().filter(|d|d.is_absolute()).flat_map(|d|names.iter().map(move|name|d.join(name))).find_map(|p|candidate(&p))
}
fn runtime_dirs()->(Vec<std::path::PathBuf>,Vec<std::path::PathBuf>){
 use std::path::PathBuf;
 let inherited:Vec<PathBuf>=std::env::var_os("PATH").map(|v|std::env::split_paths(&v).take(256).collect()).unwrap_or_default();
 let mut dirs=Vec::new();
 let mut browsers=Vec::new();
 #[cfg(windows)]{use winreg::{RegKey,enums::{HKEY_CURRENT_USER,HKEY_LOCAL_MACHINE,KEY_READ,KEY_WOW64_32KEY,KEY_WOW64_64KEY}};for (hive,key) in [(HKEY_LOCAL_MACHINE,"SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment"),(HKEY_CURRENT_USER,"Environment")]{if let Ok(k)=RegKey::predef(hive).open_subkey(key){if let Ok(path)=k.get_value::<String,_>("Path"){for path in std::env::split_paths(&path){let raw=path.to_string_lossy();let mut expanded=raw.to_string();for var in ["USERPROFILE","LOCALAPPDATA","APPDATA","SystemRoot","ProgramFiles","ProgramFiles(x86)"]{if let Ok(value)=std::env::var(var){expanded=expanded.replace(&format!("%{var}%"),&value);}}dirs.push(PathBuf::from(expanded));}}}}for hive in [HKEY_CURRENT_USER,HKEY_LOCAL_MACHINE]{for flag in [KEY_READ|KEY_WOW64_64KEY,KEY_READ|KEY_WOW64_32KEY]{for name in ["browseros.exe","browseros-neo.exe","browseros_neo.exe","browserclaw.exe","node.exe"]{let key=format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{name}");if let Ok(k)=RegKey::predef(hive).open_subkey_with_flags(key,flag){if let Ok(value)=k.get_value::<String,_>(""){if let Some(dir)=PathBuf::from(value.trim_matches('"')).parent(){dirs.push(dir.to_path_buf());browsers.push(dir.to_path_buf());}}}}}}}
 if let Some(home)=std::env::var_os("USERPROFILE").map(PathBuf::from){dirs.push(home.join(".local/bin"));dirs.push(home.join(".cargo/bin"));}

 for key in ["LOCALAPPDATA","ProgramFiles","ProgramFiles(x86)"]{if let Some(root)=std::env::var_os(key).map(PathBuf::from){
  dirs.push(root.join("nodejs"));dirs.push(root.join("Android/Sdk/platform-tools"));dirs.push(root.join("Programs/nodejs"));
  for sub in ["BrowserOS/Application","BrowserOS Neo/Application","Programs/BrowserOS/Application","Programs/BrowserOS Neo/Application","BrowserOS","Programs/BrowserOS"]{browsers.push(root.join(sub));}
 }}
 for key in ["ANDROID_HOME","ANDROID_SDK_ROOT"]{if let Some(root)=std::env::var_os(key).map(PathBuf::from){dirs.push(root.join("platform-tools"));}}
 dirs.extend(inherited);
 browsers.extend(dirs.iter().cloned());
 (dirs,browsers)
}
pub fn runtime_candidates()->RuntimeCandidates{
 let (dirs,browsers)=runtime_dirs();
 let node=find_in_dirs(&dirs,&["node.exe"]);let npx=node.as_ref().and_then(|p|p.parent()).and_then(|p|candidate(&p.join("node_modules/npm/bin/npx-cli.js")));
 RuntimeCandidates{browser:find_in_dirs(&browsers,&["browseros.exe","browseros-neo.exe","browseros_neo.exe","browserclaw.exe"]),node,npx,adb:find_in_dirs(&dirs,&["adb.exe"]),client:find_in_dirs(&dirs,&["tunnel-client.exe"]),uvx:find_in_dirs(&dirs,&["uvx.exe"])}
}
pub fn runtime_candidates_with_managed(data:&Path)->Result<RuntimeCandidates>{
 let mut c=runtime_candidates();for(_,r)in crate::updates::components(data)?{let path=r.binary();if !crate::sessions::plain_file(&path){continue;}match r.kind.as_str(){"node" if c.node.is_none()=>{c.npx=path.parent().and_then(|p|candidate(&p.join("node_modules/npm/bin/npx-cli.js")));if c.npx.is_some(){c.node=Some(path);}},"uv" if c.uvx.is_none()=>c.uvx=Some(path),_=>{}}}Ok(c)
}
/// Resolve a real Node/npm pair without invoking a shell or accepting arbitrary package arguments.
pub async fn mobile_profile(p:Profile,node:&Path,port:u16,restart:bool,auto_start:bool)->Result<Profile>{node_profile(p,node,port,restart,auto_start,false).await}
pub async fn node_profile(p:Profile,node:&Path,port:u16,restart:bool,auto_start:bool,android:bool)->Result<Profile>{node_profile_with_adb(p,node,port,restart,auto_start,android,None).await}
pub async fn node_profile_with_adb(mut p:Profile,node:&Path,port:u16,restart:bool,auto_start:bool,android:bool,adb_path:Option<&Path>)->Result<Profile>{
 if port<1024{bail!("Mobile MCP port must be 1024–65535");}
 if p.tunnel.is_some()||p.origin!=crate::discovery::Origin::Local{bail!("Choose a local MCP profile");}
 let node=candidate(node).context("Select an existing absolute Node.js executable")?;
 if !node.file_name().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("node.exe")){bail!("Select node.exe");}
 let npx=candidate(&node.parent().context("Node.js directory missing")?.join("node_modules/npm/bin/npx-cli.js")).context("npm/NPX is missing beside Node.js")?;
 let mut cmd=tokio::process::Command::new(&node);cmd.arg("--version");
 let output=crate::tunnel::bounded_output(cmd,1024,std::time::Duration::from_secs(5)).await?;
 let version=semver::Version::parse(String::from_utf8_lossy(&output.stdout).trim().trim_start_matches('v')).context("Unrecognized Node.js version")?;
 if !output.status.success()||version.major<if android{22}else{20}{bail!("Node.js version is too old");}
 let mut cmd=tokio::process::Command::new(&node);cmd.arg("node_modules/npm/bin/npx-cli.js").arg("--version").current_dir(node.parent().context("Node.js directory missing")?);let output=crate::tunnel::bounded_output(cmd,1024,std::time::Duration::from_secs(8)).await?;if !output.status.success()||semver::Version::parse(String::from_utf8_lossy(&output.stdout).trim()).is_err(){bail!("Unable to verify NPX");}
 let endpoint=format!("http://127.0.0.1:{port}/mcp");
 // Rebuild the explicitly selected built-in launch profile. Replace its old environment and probe token, preserving dependencies.
 p.env.clear();p.secret_env.clear();p.probe_auth_secret.clear();p.endpoint=endpoint;p.mode=LaunchMode::Direct;p.browser_watch=false;p.executable=node.to_string_lossy().into_owned();
 p.args=if android{vec![npx.to_string_lossy().into_owned(),"-y".into(),"@us-all/android-mcp@1.14.4".into()]}else{vec![npx.to_string_lossy().into_owned(),"-y".into(),MOBILE_PACKAGE.into(),"--listen".into(),format!("127.0.0.1:{port}")]};
 if android{p.env.insert("MCP_TRANSPORT".into(),"http".into());p.env.insert("MCP_HTTP_PORT".into(),port.to_string());p.env.insert("MCP_HTTP_HOST".into(),"127.0.0.1".into());p.env.insert("ANDROID_MCP_ALLOW_WRITE".into(),"false".into());p.env.insert("ANDROID_MCP_ALLOW_SHELL".into(),"false".into());p.env.insert("MCP_HTTP_SKIP_AUTH".into(),"false".into());let secret=format!("{}-local-auth",p.id);p.probe_auth_secret=secret.clone();p.secret_env.insert("MCP_HTTP_TOKEN".into(),secret);}
 p.shell_command.clear();p.cwd=None;p.hide_console=true;p.restart=restart;p.auto_start=auto_start;p.startup_grace_seconds=180;
 let adb=resolve_adb(adb_path)?;if android&&adb.is_none(){bail!("Install Android platform-tools first");}let mut preferred=vec![node.parent().context("Node.js directory missing")?.to_path_buf()];if let Some(adb)=adb{if let Some(dir)=adb.parent(){preferred.push(dir.to_path_buf());}p.env.insert("ADB_PATH".into(),adb.to_string_lossy().into_owned());}p.env.retain(|k,_|!k.eq_ignore_ascii_case("PATH"));p.env.insert("PATH".into(),fresh_child_path(preferred)?);
 p.validate()?;Ok(p)
}
pub fn browser_profile(mut p:Profile,exe:&Path,restart:bool,auto_start:bool)->Result<Profile>{
 if p.tunnel.is_some()||p.origin!=crate::discovery::Origin::Local{bail!("Choose a local MCP profile");}
 let exe=candidate(exe).context("Select the installed BrowserOS executable")?;
 if !crate::platform::browser_executable(&exe){bail!("Select the installed BrowserOS executable");}
 p.mode=LaunchMode::Direct;p.browser_watch=true;p.executable=exe.to_string_lossy().into_owned();p.args.clear();p.shell_command.clear();p.env.clear();p.secret_env.clear();p.cwd=None;p.hide_console=false;p.restart=restart;p.auto_start=auto_start;p.validate()?;Ok(p)
}
#[cfg(test)]mod runtime_tests{
 use super::*;
 #[test]fn candidates_ignore_relative_paths_and_missing_files(){
  let d=tempfile::tempdir().unwrap();let file=d.path().join("node.exe");std::fs::write(&file,b"fixture").unwrap();
  assert!(find_in_dirs(&[d.path().to_path_buf()],&["node.exe"]).is_some());
  assert!(find_in_dirs(&[".".into()],&["node.exe"]).is_none());
  assert!(find_in_dirs(&[d.path().to_path_buf()],&["missing.exe"]).is_none());
 }
 #[test]fn explicit_adb_path_is_validated(){let d=tempfile::tempdir().unwrap();let adb=d.path().join("adb.exe");std::fs::write(&adb,b"fixture").unwrap();assert_eq!(resolve_adb(Some(&adb)).unwrap(),Some(adb.canonicalize().unwrap()));assert!(resolve_adb(Some(Path::new("adb.exe"))).is_err());let other=d.path().join("other.exe");std::fs::write(&other,b"fixture").unwrap();assert!(resolve_adb(Some(&other)).is_err());}
 #[test]fn mobile_package_is_pinned(){assert_eq!(MOBILE_PACKAGE,"@mobilenext/mobile-mcp@1.0.21");}
}

pub fn stdio_settings(kind:&str,runtime:&Path,root:&Path,port:u16,allowed:std::collections::BTreeSet<String>,ip:crate::gate::IpPolicy)->Result<crate::bridge::Settings>{stdio_settings_with_adb(kind,runtime,root,port,allowed,ip,None)}
pub fn stdio_settings_with_adb(kind:&str,runtime:&Path,root:&Path,port:u16,allowed:std::collections::BTreeSet<String>,ip:crate::gate::IpPolicy,adb_path:Option<&Path>)->Result<crate::bridge::Settings>{
 if !matches!(kind,"android-minhalvp"|"desktop-commander"){bail!("Unsupported stdio adapter");}
 let runtime=candidate(runtime).context("Select an installed absolute executable")?;crate::updates::verify_managed_binary(root,&runtime)?;
 let mut env=BTreeMap::new();let mut preferred=vec![runtime.parent().context("Missing runtime directory")?.to_path_buf()];let args=if kind=="android-minhalvp"{
  if !runtime.file_name().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("uvx.exe")){bail!("Select uvx.exe");}
  let adb=resolve_adb(adb_path)?.context("Install Android platform-tools first")?;
  env.insert("ADB_PATH".into(),adb.to_string_lossy().into_owned());
  env.insert("ANDROID_AUTO_START_EMULATOR".into(),"false".into());
  preferred.push(adb.parent().context("Missing ADB directory")?.to_path_buf());
  vec!["mcp-server-android==0.3.1".into()]
 }else{
  if !runtime.file_name().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("node.exe")){bail!("Select node.exe");}
  let npx=candidate(&runtime.parent().context("Missing Node.js directory")?.join("node_modules/npm/bin/npx-cli.js")).context("NPX is missing")?;
  vec![npx.to_string_lossy().into_owned(),"-y".into(),"@wonderwhy-er/desktop-commander@0.3.6".into(),"--no-onboarding".into()]
 };
 env.insert("PATH".into(),fresh_child_path(preferred)?);
 let cwd=root.join("adapter-runtime").join(kind);crate::platform::secure_private_directory(&cwd)?;
 let settings=crate::bridge::Settings{executable:runtime,args,cwd,port,env,allowed_tools:allowed,token_secret_ref:"preview-token".into(),allow_unauthenticated_local:false,ip,managed_config:true,secret_env:BTreeMap::new(),owner_profile:None,executable_sha256:None,network:None,docker:None,tool_digests:BTreeMap::new()};
 settings.validate()?;Ok(settings)
}
pub async fn validate_stdio_runtime(kind:&str,runtime:&Path)->Result<()>{
 if !matches!(kind,"android-minhalvp"|"desktop-commander"){bail!("Unsupported stdio adapter");}
 prerequisite_versions(kind,runtime).await?;Ok(())
}

fn fresh_child_path(mut preferred:Vec<std::path::PathBuf>)->Result<String>{
 let (dirs,_)=runtime_dirs();preferred.extend(dirs);
 let mut seen=std::collections::BTreeSet::new();preferred.retain(|p|p.is_absolute()&&seen.insert(p.to_string_lossy().to_lowercase()));
 Ok(std::env::join_paths(preferred)?.to_string_lossy().into_owned())
}
#[derive(serde::Serialize)]
pub struct AdbStatus{pub ready:u32,pub unauthorized:u32,pub offline:u32}
pub fn resolve_adb(path:Option<&Path>)->Result<Option<std::path::PathBuf>>{
 match path{None=>Ok(runtime_candidates().adb),Some(path)=>{let selected=candidate(path).context("Select an existing absolute adb.exe path")?;if !selected.file_name().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("adb.exe")){bail!("Select adb.exe from Android platform-tools");}Ok(Some(selected))}}
}
pub async fn adb_check()->Result<AdbStatus>{adb_check_with_path(None).await}
pub async fn adb_check_with_path(selected:Option<&Path>)->Result<AdbStatus>{
 let path=resolve_adb(selected)?.context("ADB is not installed or detected")?;
 let mut cmd=tokio::process::Command::new(path);cmd.arg("devices");
 let out=crate::tunnel::bounded_output(cmd,8192,std::time::Duration::from_secs(12)).await?;
 if !out.status.success(){bail!("ADB devices check failed");}
 let mut status=AdbStatus{ready:0,unauthorized:0,offline:0};
 for line in String::from_utf8_lossy(&out.stdout).lines(){let mut fields=line.split_whitespace();if fields.next().is_none(){continue;}match fields.next(){Some("device")=>status.ready+=1,Some("unauthorized")=>status.unauthorized+=1,Some("offline")=>status.offline+=1,_=>{}}}Ok(status)
}
#[derive(serde::Serialize)]
pub struct PrerequisiteVersions{pub node:Option<String>,pub npx:Option<String>,pub uvx:Option<String>}
async fn checked_version(path:&Path,args:&[&str])->Result<String>{
 let mut cmd=tokio::process::Command::new(path);cmd.args(args);
 let out=crate::tunnel::bounded_output(cmd,1024,std::time::Duration::from_secs(8)).await?;if !out.status.success(){bail!("Version check failed");}
 let value=String::from_utf8_lossy(&out.stdout);let text=value.lines().next().unwrap_or("").trim();if text.len()>100||text.is_empty()||text.chars().any(char::is_control){bail!("Unrecognized version output");}Ok(text.to_string())
}
pub async fn prerequisite_versions(kind:&str,path:&Path)->Result<PrerequisiteVersions>{
 if !matches!(kind,"mobile-mcp"|"android-us-all"|"android-minhalvp"|"desktop-commander"){bail!("Unsupported adapter");}
 let path=candidate(path).context("Selected runtime is not installed")?;let mut result=PrerequisiteVersions{node:None,npx:None,uvx:None};
 if kind=="android-minhalvp"{
  if !path.file_name().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("uvx.exe")){bail!("Select uvx.exe");}
  result.uvx=Some(checked_version(&path,&["--version"]).await?);
 }else{
  if !path.file_name().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("node.exe")){bail!("Select node.exe");}
  let _npx=candidate(&path.parent().context("Node.js directory missing")?.join("node_modules/npm/bin/npx-cli.js")).context("NPX is missing")?;
  let version=checked_version(&path,&["--version"]).await?;
  let parsed=semver::Version::parse(version.trim_start_matches('v'))?;let minimum=if kind=="desktop-commander"{semver::Version::new(22,12,0)}else if kind=="android-us-all"{semver::Version::new(22,0,0)}else{semver::Version::new(20,0,0)};
  if parsed<minimum{bail!("Node.js version does not meet the adapter requirement");}
  let mut cmd=tokio::process::Command::new(&path);cmd.arg("node_modules/npm/bin/npx-cli.js").arg("--version").current_dir(path.parent().context("Node.js directory missing")?);let out=crate::tunnel::bounded_output(cmd,1024,std::time::Duration::from_secs(8)).await?;anyhow::ensure!(out.status.success(),"NPX version check failed");let npx=String::from_utf8_lossy(&out.stdout).trim().to_owned();semver::Version::parse(&npx)?;result.node=Some(version);result.npx=Some(npx);
 }Ok(result)
}

/// Node/npm on Windows can mishandle verbatim drive paths passed as JS arguments.
/// Preserve other paths (including UNC and long paths) rather than changing identity.
pub(crate) fn node_script_arg(path:&Path)->std::path::PathBuf{
 #[cfg(windows)]if let Some(s)=path.to_str(){if let Some(rest)=s.strip_prefix(r"\\?\"){let b=rest.as_bytes();if b.len()<260&&b.len()>=3&&b[0].is_ascii_alphabetic()&&b[1]==b':'&&b[2]==b'\\'{return rest.into();}}}
 path.to_owned()
}
/// Validate a user-selected stock or patched CLI without starting a device session.
pub async fn verify_mobile_script(node:&Path,script:&Path)->Result<()>{
 anyhow::ensure!(script.is_absolute()&&crate::sessions::plain_file(script)&&script.extension().is_some_and(|s|["js","mjs","cjs"].iter().any(|e|s.eq_ignore_ascii_case(e))),"Select an existing Mobile MCP JavaScript entry point");
 let mut cmd=tokio::process::Command::new(node);cmd.arg(node_script_arg(script)).arg("--help").current_dir(script.parent().context("Missing script directory")?);
 let output=crate::tunnel::bounded_output(cmd,256*1024,std::time::Duration::from_secs(30)).await?;
 anyhow::ensure!(output.status.success()&&String::from_utf8_lossy(&output.stdout).contains("--listen"),"Selected Mobile MCP entry point does not support the reviewed HTTP CLI");
 Ok(())
}
pub async fn prepared_mobile_profile(mut profile:Profile,root:&Path,script:Option<&Path>)->Result<Profile>{
 let node=std::path::PathBuf::from(&profile.executable);
 let script=match script{
  Some(script)=>{crate::updates::verify_managed_binary(root,script)?;verify_mobile_script(&node,script).await?;script.canonicalize()?},
  None=>{let install=root.parent().context("Missing workspace")?.join("runtimes");crate::platform::secure_private_directory(&install)?;crate::updates::install_mobile_package(&install,root,&node).await?}
 };
 let port=profile.endpoint_url()?.port().context("Missing Mobile MCP port")?;
 profile.args=vec![node_script_arg(&script).to_string_lossy().into_owned(),"--listen".into(),format!("127.0.0.1:{port}")];
 let state=root.parent().context("Missing workspace")?.join("runtime-state");crate::platform::secure_private_directory(&state)?;let cwd=state.join(&profile.id);crate::platform::secure_private_directory(&cwd)?;
 profile.cwd=Some(cwd);profile.validate()?;Ok(profile)
}
