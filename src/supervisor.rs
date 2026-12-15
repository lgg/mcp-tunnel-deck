use crate::{config::{LaunchMode,Profile},gate::Gate,vault::SecretProvider};
use anyhow::{bail,Context,Result};
use std::{process::Stdio,sync::{Arc,Mutex},time::{Duration,Instant}};
use tokio::{io::{AsyncRead,AsyncReadExt},process::Command};
use process_wrap::tokio::TokioCommandWrap;
use crate::owned_process::OwnedChild;

#[derive(Clone,Copy,Debug,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
pub enum State{Observed,Stopped,WaitingForIp,WaitingForDependency,Running,Backoff,Failed}
pub struct Supervisor{
    pub profile:Profile,pub state:State,pub desired:bool,pub failures:u32,pub detail:String,
    child:Option<OwnedChild>,started:Option<Instant>,retry_at:Instant,
    hint:Arc<Mutex<Option<&'static str>>>,unhealthy_since:Option<Instant>,preflight_error:Option<String>,browser_pid:Option<u32>,browser_checked:Option<Instant>,browser_started:bool,
}
impl Supervisor{
    pub fn new(profile:Profile)->Self{
        let state=if profile.mode==LaunchMode::Observe{State::Observed}else{State::Stopped};
        Self{profile,state,desired:false,failures:0,detail:String::new(),child:None,started:None,retry_at:Instant::now(),hint:Arc::new(Mutex::new(None)),unhealthy_since:None,preflight_error:None,browser_pid:None,browser_checked:None,browser_started:false}
    }
    pub fn invalid(profile:Profile,reason:String)->Self{let mut s=Self::new(profile);s.state=State::Failed;s.detail=reason.clone();s.preflight_error=Some(reason);s}
    pub fn request_start(&mut self){
        if let Some(reason)=&self.preflight_error{self.state=State::Failed;self.detail=reason.clone();return;}
        if self.profile.mode==LaunchMode::Observe{return;}
        self.desired=true;self.failures=0;self.retry_at=Instant::now();self.browser_started=false;self.browser_checked=None;
        if self.child.is_none(){self.state=State::Stopped;self.detail.clear();}
    }
    async fn kill_owned(&mut self){
        if let Some(mut child)=self.child.take(){
            let _=child.terminate();let _=tokio::time::timeout(Duration::from_secs(5),child.wait_root()).await;
        }
        self.started=None;self.unhealthy_since=None;
    }
    pub(crate) fn begin_stop(&mut self)->Option<OwnedChild>{self.desired=false;self.browser_started=false;self.started=None;self.unhealthy_since=None;self.state=if self.profile.mode==LaunchMode::Observe{State::Observed}else{State::Stopped};let mut child=self.child.take();if let Some(child)=&mut child{let _=child.terminate();}child}
    pub async fn stop(&mut self){if let Some(mut child)=self.begin_stop(){let _=tokio::time::timeout(Duration::from_secs(5),child.wait_root()).await;}}
    pub fn block_conflict(&mut self){self.desired=false;self.state=State::Failed;self.detail="Endpoint already occupied; use observe mode or stop the existing process".into();}
    pub fn pid(&self)->Option<u32>{self.child.as_ref().and_then(|c|c.id())}
    pub fn runtime_pid(&self)->Option<u32>{self.pid().or(self.browser_pid)}
    pub async fn explicit_browser_stop(&mut self)->Result<()>{if !self.profile.browser_watch{self.stop().await;return Ok(());}self.stop().await;let path=std::path::PathBuf::from(&self.profile.executable);tokio::task::spawn_blocking(move||crate::platform::stop_browser(&path)).await??;self.browser_pid=None;self.browser_checked=None;Ok(())}
    async fn tick_browser(&mut self,gate:&Gate,reachable:Option<bool>){
        if self.browser_checked.is_some_and(|t|t.elapsed()<Duration::from_secs(3)){return;}self.browser_checked=Some(Instant::now());let path=std::path::PathBuf::from(&self.profile.executable);let selected=path.clone();let result=tokio::task::spawn_blocking(move||crate::platform::browser_pids(&selected)).await;
        let pids=match result{Ok(Ok(v))=>v,_=>{self.browser_pid=None;self.state=State::Failed;self.detail="Cannot verify installed BrowserOS process; check executable path".into();return;}};
        self.browser_pid=pids.iter().min().copied();if self.browser_pid.is_some(){self.browser_started=true;self.failures=0;self.state=State::Running;self.detail.clear();return;}
        if !self.desired{self.state=State::Stopped;return;}if !gate.permits_start(){self.state=State::WaitingForIp;return;}if self.browser_started&&!self.profile.restart{self.desired=false;self.state=State::Stopped;return;}
        if reachable==Some(true){self.state=State::WaitingForDependency;self.detail="MCP endpoint already responds; no matching BrowserOS process found. Verify executable and endpoint".into();return;}
        if Instant::now()<self.retry_at{self.state=State::Backoff;return;}if self.failures>=8{self.desired=false;self.state=State::Failed;return;}
        match tokio::task::spawn_blocking(move||crate::platform::launch_browser(&path)).await{Ok(Ok(()))=>{self.browser_started=true;self.failures=self.failures.saturating_add(1);self.retry_at=Instant::now()+Duration::from_secs(15);self.state=State::Backoff;self.detail="BrowserOS launched; waiting for its process and MCP endpoint".into();},_=>{self.detail="Unable to launch BrowserOS; check installation and permissions".into();self.schedule_retry();}}
    }
    pub async fn tick(&mut self,gate:&Gate,dependency_ready:bool,stop_on_mismatch:bool,reachable:Option<bool>,vault:&dyn SecretProvider){
        if self.profile.mode==LaunchMode::Observe{return;}
        if self.profile.browser_watch{self.tick_browser(gate,reachable).await;return;}
        if let Some(child)=self.child.as_mut(){
            match child.try_wait_root(){
                Ok(Some(status))=>{
                    // Preserve the stable-runtime reset before cleanup clears the start time.
                    let stable=self.started.is_some_and(|t|t.elapsed()>=Duration::from_secs(60));
                    // The root has exited; terminate any surviving owned descendants before retry.
                    self.kill_owned().await;
                    if stable{self.failures=0;}
                    let hint=self.hint.lock().ok().and_then(|h|*h);
                    self.detail=format!("Process exited: {status}{}",hint.map(|h|format!(" · {h}")).unwrap_or_default());
                    self.unhealthy_since=None;if hint.is_some_and(permanent_hint){self.desired=false;self.state=State::Failed;}else if status.success()&&!self.profile.restart{self.desired=false;self.state=State::Stopped;}else{self.schedule_retry();}
                }
                Ok(None)=>{
                    if stop_on_mismatch&&!gate.permits_start(){self.kill_owned().await;self.state=State::WaitingForIp;return;}
                    if !dependency_ready{self.kill_owned().await;self.state=State::WaitingForDependency;return;}
                    // Give a fresh process time to initialize before restarting an unhealthy endpoint.
                    if reachable==Some(false)&&self.started.map(|s|s.elapsed()>=Duration::from_secs(if self.profile.startup_grace_seconds==0{45}else{self.profile.startup_grace_seconds})).unwrap_or(false){
                        let since=*self.unhealthy_since.get_or_insert_with(Instant::now);
                        if since.elapsed()>=Duration::from_secs(30)&&self.profile.restart{
                            self.kill_owned().await;self.detail="MCP endpoint remained unavailable; restarting owned process".into();self.schedule_retry();return;
                        }
                    }else{self.unhealthy_since=None;}
                    self.state=State::Running;return;
                }
                Err(_)=>{self.kill_owned().await;self.desired=false;self.detail="Unable to query owned process; stopped for review".into();self.state=State::Failed;return;}
            }
        }
        if !self.desired{return;}
        if !gate.permits_start(){self.state=State::WaitingForIp;return;}
        if !dependency_ready{self.state=State::WaitingForDependency;return;}
        if self.failures>=8{self.state=State::Failed;return;}
        if Instant::now()<self.retry_at{self.state=State::Backoff;return;}
        let mut command=match build_command(&self.profile,vault){Ok(c)=>c,Err(_)=>{self.desired=false;self.state=State::Failed;self.detail="Invalid launch configuration, missing working directory or unavailable secret; review profile".into();return;}};
        match OwnedChild::spawn(&mut command).context("Process launch failed"){
            Ok(mut child)=>{
                let hint=Arc::new(Mutex::new(None));self.hint=hint.clone();
                if let Some(out)=child.stdout().take(){tokio::spawn(scan_diagnostics(out,hint.clone()));}
                if let Some(err)=child.stderr().take(){tokio::spawn(scan_diagnostics(err,hint));}
                self.child=Some(child);self.started=Some(Instant::now());self.state=State::Running;self.detail.clear();
            }
            Err(err)=>{
                self.detail="Unable to launch owned process; inspect runtime and permissions".into();
                if let Some(io)=err.downcast_ref::<std::io::Error>(){
                    self.detail=match io.kind(){std::io::ErrorKind::NotFound=>"Command or runtime not found; verify PATH and prerequisites",std::io::ErrorKind::PermissionDenied=>"Permission denied",std::io::ErrorKind::InvalidInput=>"Invalid executable or arguments",_=>"Process launch failed; inspect runtime and permissions"}.into();
                    if matches!(io.kind(),std::io::ErrorKind::NotFound|std::io::ErrorKind::PermissionDenied|std::io::ErrorKind::InvalidInput){self.desired=false;self.state=State::Failed;return;}
                }
                self.schedule_retry();
            }
        }
    }
    fn schedule_retry(&mut self){self.failures=self.failures.saturating_add(1);if !self.profile.restart||self.failures>=8{self.desired=false;self.state=State::Failed;}else{self.retry_at=Instant::now()+retry_delay(self.failures);self.state=State::Backoff;}}
}
pub fn retry_delay(failures:u32)->Duration{Duration::from_secs((1u64<<failures.saturating_sub(1).min(5)).min(30))}
#[cfg(windows)]
pub(crate) fn cmd_executable()->Result<std::path::PathBuf>{
    let root=std::env::var_os("SystemRoot").context("SystemRoot is missing")?;
    // CMD parses its own command line for /C; a forward slash in /cmd.exe
    // can be mistaken for that switch before the real arguments are reached.
    use std::os::windows::ffi::{OsStrExt,OsStringExt};
    let native=std::ffi::OsString::from_wide(&root.encode_wide().map(|c|if c==b'/' as u16{b'\\' as u16}else{c}).collect::<Vec<_>>());
    Ok(std::path::PathBuf::from(native).join("System32").join("cmd.exe"))
}
fn build_command(profile:&Profile,vault:&dyn SecretProvider)->Result<TokioCommandWrap>{
    profile.validate()?;
    let mut cmd=match profile.mode{
        LaunchMode::Observe=>bail!("Observed processes cannot be started"),
        LaunchMode::Direct=>{
            if profile.executable.trim().is_empty(){bail!("Executable is not configured");}
            if cfg!(windows)&&(profile.executable.to_ascii_lowercase().ends_with(".cmd")||profile.executable.to_ascii_lowercase().ends_with(".bat")){bail!("Use CMD mode for .cmd scripts such as npx.cmd");}
            let mut c=Command::new(&profile.executable);c.args(&profile.args);c
        }
        LaunchMode::Cmd=>{
            #[cfg(not(windows))] {bail!("CMD is only available on Windows");}
            #[cfg(windows)] {
                let mut c=Command::new(cmd_executable()?);
                c.args(["/d","/s","/c"]).raw_arg(format!("\"{}\"",profile.shell_command));c
            }
        }
        LaunchMode::PowerShell=>{
            let program=if cfg!(windows){std::path::PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot is missing")?).join("System32/WindowsPowerShell/v1.0/powershell.exe")}else{std::path::PathBuf::from("pwsh")};
            let mut c=Command::new(program);c.args(["-NoLogo","-NoProfile","-NonInteractive","-Command"]).arg(&profile.shell_command);c
        }
    };
    if let Some(cwd)=&profile.cwd{if !cwd.is_dir(){bail!("Working directory not found");}cmd.current_dir(cwd);}
    cmd.envs(&profile.env);
    for(name,id)in &profile.secret_env{let secret=vault.get(id).context("Missing or unavailable secret")?;let value=std::str::from_utf8(&secret).context("Secret must be UTF-8")?;if name=="TUNNELDECK_MCP_AUTH_HEADER"&&profile.tunnel.as_ref().is_some_and(|t|t.provider.is_default())&&id==&profile.probe_auth_secret{if !value.bytes().all(|b|b.is_ascii_graphic()){bail!("Invalid static MCP bearer token");}let header=zeroize::Zeroizing::new(format!("Bearer {value}"));cmd.env(name,header.as_str());}else{cmd.env(name,value);}}
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok(crate::owned_process::command(cmd,profile.hide_console))
}
/// Read bounded chunks and retain only fixed diagnostic codes, never arbitrary subprocess text.
async fn scan_diagnostics(mut input:impl AsyncRead+Unpin,hint:Arc<Mutex<Option<&'static str>>>){
    let mut buf=[0_u8;4096];let mut carry=String::new();
    loop{let n=match input.read(&mut buf).await{Ok(0)|Err(_)=>return,Ok(n)=>n};
        carry.push_str(&String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase());
        if let Some(code)=classify_output(&carry){if let Ok(mut h)=hint.lock(){*h=Some(code);}}
        if carry.len()>512{let mut start=carry.len()-512;while !carry.is_char_boundary(start){start+=1;}carry.drain(..start);}
    }
}
fn permanent_hint(s:&str)->bool{matches!(s,"Port already in use"|"Command or runtime not found; verify PATH and prerequisites"|"Required package/module missing; check the configured command"|"Authentication or authorization failed"|"Permission denied")}
pub fn classify_output(s:&str)->Option<&'static str>{
    if s.contains("eaddrinuse")||s.contains("address already in use"){Some("Port already in use")}
    else if s.contains("not recognized as an internal")||s.contains("command not found")||s.contains("enoent"){Some("Command or runtime not found; verify PATH and prerequisites")}
    else if s.contains("cannot find module")||s.contains("module not found"){Some("Required package/module missing; check the configured command")}
    else if s.contains("unauthorized")||s.contains("invalid api key")||s.contains("forbidden"){Some("Authentication or authorization failed")}
    else if s.contains("adb")&&s.contains("device")&&s.contains("offline"){Some("ADB device offline")}
    else if s.contains("permission denied")||s.contains("access is denied"){Some("Permission denied")}
    else{None}
}
#[cfg(test)]mod tests{use super::*;#[test]fn backoff_bounded(){assert_eq!(retry_delay(1),Duration::from_secs(1));assert_eq!(retry_delay(u32::MAX),Duration::from_secs(30));}#[test]fn diagnostic_does_not_return_input(){assert_eq!(classify_output("invalid api key: secret"),Some("Authentication or authorization failed"));}}

#[cfg(all(test,windows))]
mod windows_tests{
    use super::*;
    #[tokio::test]
    async fn gate_and_owned_process_stop(){
        let temp=tempfile::tempdir().unwrap();let vault=crate::vault::DpapiVault::new(temp.path());
        let profile=Profile{id:"test".into(),name:"test".into(),mode:LaunchMode::Cmd,shell_command:"ping -n 30 127.0.0.1 > nul".into(),hide_console:true,restart:true,..Default::default()};
        let mut supervisor=Supervisor::new(profile);supervisor.request_start();
        supervisor.tick(&Gate::Unavailable,true,false,None,&vault).await;assert_eq!(supervisor.state,State::WaitingForIp);assert!(supervisor.pid().is_none());
        supervisor.tick(&Gate::Disabled,true,false,None,&vault).await;assert_eq!(supervisor.state,State::Running);assert!(supervisor.pid().is_some());
        supervisor.stop().await;assert!(supervisor.pid().is_none());assert!(!supervisor.desired);
        supervisor.tick(&Gate::Disabled,true,false,None,&vault).await;assert_eq!(supervisor.state,State::Stopped);
    }
}

#[cfg(all(test,windows))]mod process_tree_tests{
 use super::*;
 #[tokio::test]async fn missing_binary_is_permanent_and_manual_stop_cancels_retry(){
  let d=tempfile::tempdir().unwrap();let vault=crate::vault::DpapiVault::new(d.path());
  let p=Profile{id:"missing".into(),name:"Fixture".into(),mode:LaunchMode::Direct,executable:d.path().join("missing.exe").to_string_lossy().into_owned(),restart:true,..Default::default()};
  let mut s=Supervisor::new(p);s.request_start();s.tick(&Gate::Disabled,true,false,None,&vault).await;assert_eq!(s.state,State::Failed);assert!(!s.desired);assert!(s.pid().is_none());
  s.stop().await;s.tick(&Gate::Disabled,true,false,None,&vault).await;assert_eq!(s.state,State::Stopped);
 }
}
