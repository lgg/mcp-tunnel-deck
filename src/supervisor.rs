use crate::{config::{LaunchMode, Profile}, gate::Gate, vault::SecretProvider};
use anyhow::{bail, Context, Result};
use std::{process::Stdio, time::{Duration, Instant}};
use tokio::process::{Child, Command};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State { Observed, Stopped, WaitingForIp, WaitingForDependency, Running, Backoff, Failed }
pub struct Supervisor {
    pub profile: Profile,
    pub state: State,
    pub desired: bool,
    pub failures: u32,
    pub detail: String,
    child: Option<Child>,
    started: Option<Instant>,
    retry_at: Instant,
}
impl Supervisor {
    pub fn new(profile: Profile) -> Self {
        let state = if profile.mode == LaunchMode::Observe { State::Observed } else { State::Stopped };
        Self { profile,state,desired:false,failures:0,detail:String::new(),child:None,started:None,retry_at:Instant::now() }
    }
    pub fn request_start(&mut self) {
        if self.profile.mode == LaunchMode::Observe { return; }
        self.desired=true; self.failures=0; self.retry_at=Instant::now();
        if self.child.is_none() { self.state=State::Stopped; }
    }
    pub async fn stop(&mut self) {
        self.desired=false;
        if let Some(mut child)=self.child.take() { let _=child.kill().await; let _=child.wait().await; }
        self.state=if self.profile.mode==LaunchMode::Observe { State::Observed } else { State::Stopped };
    }
    pub fn block_conflict(&mut self) { self.desired=false; self.state=State::Failed; self.detail="Endpoint is already in use by another process; use observe mode".into(); }
    pub fn pid(&self) -> Option<u32> { self.child.as_ref().and_then(Child::id) }
    pub async fn tick(&mut self, gate: &Gate, dependency_ready: bool, stop_on_mismatch: bool, vault: &dyn SecretProvider) {
        if self.profile.mode==LaunchMode::Observe { return; }
        if let Some(child)=self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.child=None;
                    if self.started.take().map(|t|t.elapsed() >= Duration::from_secs(60)).unwrap_or(false) { self.failures=0; }
                    self.detail=format!("Process exited: {status}");
                    self.schedule_retry();
                }
                Ok(None) => {
                    if stop_on_mismatch && !gate.permits_start() {
                        if let Some(mut child)=self.child.take() { let _=child.kill().await; let _=child.wait().await; }
                        self.state=State::WaitingForIp;
                    } else { self.state=State::Running; }
                    return;
                }
                Err(_) => { self.detail="Unable to query child process".into(); self.state=State::Failed; return; }
            }
        }
        if !self.desired { return; }
        if !gate.permits_start() { self.state=State::WaitingForIp; return; }
        if !dependency_ready { self.state=State::WaitingForDependency; return; }
        if self.failures >= 8 { self.state=State::Failed; return; }
        if Instant::now() < self.retry_at { self.state=State::Backoff; return; }
        match build_command(&self.profile,vault).and_then(|mut cmd|cmd.spawn().context("Process launch failed")) {
            Ok(child) => { self.child=Some(child); self.started=Some(Instant::now()); self.state=State::Running; self.detail.clear(); }
            Err(err) => { self.detail=format!("Launch failed: {err}"); self.schedule_retry(); }
        }
    }
    fn schedule_retry(&mut self) {
        self.failures=self.failures.saturating_add(1);
        if !self.profile.restart || self.failures>=8 { self.desired=false; self.state=State::Failed; }
        else { self.retry_at=Instant::now()+retry_delay(self.failures); self.state=State::Backoff; }
    }
}
pub fn retry_delay(failures: u32)->Duration { Duration::from_secs((1u64 << failures.saturating_sub(1).min(5)).min(30)) }
fn build_command(profile:&Profile,vault:&dyn SecretProvider)->Result<Command> {
    profile.validate()?;
    let mut cmd=match profile.mode {
        LaunchMode::Observe=>bail!("Observed processes cannot be started"),
        LaunchMode::Direct=>{
            let mut c=Command::new(&profile.executable); c.args(&profile.args); c
        }
        LaunchMode::Cmd=>{
            if !cfg!(windows) { bail!("CMD is only available on Windows"); }
            let mut c=Command::new("cmd.exe");
            c.args(["/d","/s","/c"]).arg(&profile.shell_command); c
        }
        LaunchMode::PowerShell=>{
            let mut c=Command::new(if cfg!(windows) {"powershell.exe"} else {"pwsh"});
            c.args(["-NoLogo","-NoProfile","-NonInteractive","-Command"]).arg(&profile.shell_command); c
        }
    };
    if let Some(cwd)=&profile.cwd { if !cwd.is_dir() { bail!("Working directory not found"); } cmd.current_dir(cwd); }
    cmd.envs(&profile.env);
    for (name,id) in &profile.secret_env {
        let secret=vault.get(id).context("Missing or unavailable secret")?;
        let value=std::str::from_utf8(&secret).context("Secret must be UTF-8")?;
        cmd.env(name,value);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)] if profile.hide_console { cmd.creation_flags(0x08000000); }
    Ok(cmd)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn backoff_bounded() { assert_eq!(retry_delay(1),Duration::from_secs(1)); assert_eq!(retry_delay(u32::MAX),Duration::from_secs(30)); }
}
