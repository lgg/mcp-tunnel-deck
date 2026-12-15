#![cfg(all(windows,feature="test-fixtures"))]
use mcp_tunnel_deck::{config::{LaunchMode,Profile},gate::Gate,supervisor::{Supervisor,State},tunnel::{self,Binding,ClientMode,ClientSettings},vault::SecretProvider};
use anyhow::Result;
use std::{path::{Path,PathBuf},time::Duration};
struct FixtureVault;
impl SecretProvider for FixtureVault{
 fn get(&self,id:&str)->Result<zeroize::Zeroizing<Vec<u8>>>{if id=="fixture"{Ok(zeroize::Zeroizing::new(b"fixture-value".to_vec()))}else{anyhow::bail!("Missing fixture reference")}}
 fn put(&self,_:&str,_:&[u8])->Result<()>{anyhow::bail!("Read-only fixture")}
}
fn exe()->PathBuf{PathBuf::from(env!("CARGO_BIN_EXE_tunneldeck-fixture"))}
fn direct(args:Vec<String>,cwd:&Path)->Profile{Profile{id:"fixture".into(),name:"Fixture".into(),mode:LaunchMode::Direct,executable:exe().to_string_lossy().into_owned(),args,cwd:Some(cwd.to_owned()),hide_console:true,restart:true,..Default::default()}}
struct ProcessHandle(windows_sys::Win32::Foundation::HANDLE);
impl ProcessHandle{
 fn open(pid:u32)->Self{let h=unsafe{windows_sys::Win32::System::Threading::OpenProcess(0x00100000,0,pid)};assert!(!h.is_null());Self(h)}
 fn wait(&self,ms:u32)->u32{unsafe{windows_sys::Win32::System::Threading::WaitForSingleObject(self.0,ms)}}
}
impl Drop for ProcessHandle{fn drop(&mut self){unsafe{windows_sys::Win32::Foundation::CloseHandle(self.0);}}}
async fn marker(path:&Path)->String{let deadline=tokio::time::Instant::now()+Duration::from_secs(8);loop{if let Ok(s)=std::fs::read_to_string(path){if !s.is_empty(){return s;}}assert!(tokio::time::Instant::now()<deadline,"fixture marker missing");tokio::time::sleep(Duration::from_millis(50)).await;}}
#[tokio::test]async fn owned_tree_is_cleaned_and_external_process_is_preserved(){
 let d=tempfile::tempdir().unwrap();let file=d.path().join("grandchild.pid");
 let mut external=tokio::process::Command::new(exe()).arg("sleep").kill_on_drop(true).spawn().unwrap();
 let mut s=Supervisor::new(direct(vec!["tree".into(),file.to_string_lossy().into_owned()],d.path()));
 s.request_start();s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;
 let parent=ProcessHandle::open(s.pid().unwrap());let child=ProcessHandle::open(marker(&file).await.parse().unwrap());
 assert_eq!(parent.wait(0),258);assert_eq!(child.wait(0),258);
 s.stop().await;assert_eq!(parent.wait(5000),0);assert_eq!(child.wait(5000),0);assert!(external.try_wait().unwrap().is_none());
 external.kill().await.unwrap();
}
#[tokio::test]async fn direct_argv_cwd_and_transient_recovery(){
 let d=tempfile::tempdir().unwrap();let f=d.path().join("argv.json");let args=vec!["space with \"quotes\" and trailing slash\\".to_owned(),"literal & symbols".into()];
 let mut p=direct([vec!["argv".into(),f.to_string_lossy().into_owned()],args.clone()].concat(),d.path());p.restart=false;
 let mut s=Supervisor::new(p);s.request_start();s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;
 let value:(PathBuf,Vec<String>)=serde_json::from_str(&marker(&f).await).unwrap();assert_eq!(value.0.canonicalize().unwrap(),d.path().canonicalize().unwrap());assert_eq!(value.1,args);s.stop().await;
 let mut s=Supervisor::new(direct(vec!["crash".into()],d.path()));s.request_start();s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;
 let deadline=tokio::time::Instant::now()+Duration::from_secs(5);while s.state!=State::Backoff{assert!(tokio::time::Instant::now()<deadline);tokio::time::sleep(Duration::from_millis(50)).await;s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;}
 assert_eq!(s.failures,1);s.stop().await;s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;assert_eq!(s.state,State::Stopped);assert!(s.pid().is_none());
}
#[tokio::test]async fn fake_tunnel_version_doctor_health_and_retained_managed_versions(){
 let d=tempfile::tempdir().unwrap();let root=d.path();let external=exe();assert_eq!(tunnel::version(&external).await.unwrap(),"9.0.0");
 let l=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let port=l.local_addr().unwrap().port();drop(l);
 let profile=Profile{id:"tunnel-fixture".into(),name:"Fixture tunnel".into(),mode:LaunchMode::Direct,endpoint:"http://127.0.0.1:9010/mcp".into(),tunnel:Some(Binding{health_port:port,tunnel_id_secret:"fixture".into(),api_key_secret:"fixture".into(),..Default::default()}),restart:false,..Default::default()};
 let settings=ClientSettings{mode:ClientMode::External,external_exe:external.clone(),managed_version:String::new()};
 let prepared=tunnel::prepare(&profile,&settings,root).unwrap();assert_eq!(tunnel::doctor(&prepared,&FixtureVault).await.unwrap(),"Tunnel doctor passed");
 let mut s=Supervisor::new(prepared);s.request_start();s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;
 let deadline=tokio::time::Instant::now()+Duration::from_secs(8);
 loop{if tunnel::health(profile.tunnel.as_ref().unwrap()).await.unwrap_or(false){break;}assert!(tokio::time::Instant::now()<deadline);tokio::time::sleep(Duration::from_millis(100)).await;}
 s.stop().await;assert!(!tunnel::health(profile.tunnel.as_ref().unwrap()).await.unwrap_or(false));
 for tag in ["v8.0.0","v9.0.0"]{let dir=root.join("bin/tunnel-client").join(tag);std::fs::create_dir_all(&dir).unwrap();std::fs::copy(&external,dir.join("tunnel-client.exe")).unwrap();}
 let mut managed=ClientSettings{mode:ClientMode::Managed,external_exe:external.clone(),managed_version:"v9.0.0".into()};
 assert!(managed.binary(root).unwrap().ends_with("v9.0.0/tunnel-client.exe"));managed.managed_version="v8.0.0".into();assert!(managed.binary(root).unwrap().ends_with("v8.0.0/tunnel-client.exe"));
 assert!(root.join("bin/tunnel-client/v9.0.0/tunnel-client.exe").is_file());assert_eq!(settings.binary(root).unwrap(),external);
}

async fn start_tree(mode:&str,dir:&Path)->(Supervisor,ProcessHandle,ProcessHandle){
 let f=dir.join(format!("{mode}.pid"));let mut s=Supervisor::new(direct(vec![mode.into(),f.to_string_lossy().into_owned()],dir));
 s.request_start();s.tick(&Gate::Disabled,false,false,None,&FixtureVault).await;
 assert_eq!(s.state,State::WaitingForDependency);assert!(s.pid().is_none());
 s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;
 let parent=ProcessHandle::open(s.pid().unwrap());let child=ProcessHandle::open(marker(&f).await.parse().unwrap());
 (s,parent,child)
}
#[tokio::test]async fn supervisor_drop_terminates_the_entire_owned_tree(){
 let d=tempfile::tempdir().unwrap();let (s,parent,child)=start_tree("tree",d.path()).await;
 drop(s);assert_eq!(parent.wait(5000),0,"root must exit on drop");assert_eq!(child.wait(5000),0,"descendant must exit on drop");
}
#[tokio::test]async fn root_crash_cleans_descendants_before_retry(){
 let d=tempfile::tempdir().unwrap();let (mut s,parent,child)=start_tree("tree-crash",d.path()).await;
 assert_eq!(parent.wait(5000),0,"fixture root must crash");
 let deadline=tokio::time::Instant::now()+Duration::from_secs(5);
 while s.state!=State::Backoff{assert!(tokio::time::Instant::now()<deadline,"root crash must be observed promptly");tokio::time::sleep(Duration::from_millis(50)).await;s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;}
 assert_eq!(child.wait(5000),0,"descendant must exit before retry");s.stop().await;
}
#[tokio::test]async fn dependency_loss_stops_the_entire_owned_tree(){
 let d=tempfile::tempdir().unwrap();let (mut s,parent,child)=start_tree("tree",d.path()).await;
 s.tick(&Gate::Disabled,false,false,None,&FixtureVault).await;assert_eq!(s.state,State::WaitingForDependency);assert!(s.pid().is_none());
 assert_eq!(parent.wait(5000),0);assert_eq!(child.wait(5000),0);s.stop().await;
}
#[tokio::test]async fn runner_report_is_durable_and_completed_work_cannot_replay(){
 use mcp_tunnel_deck::{runner,sessions::SessionStore,checkpoint::Checkpoint,gate::IpPolicy};
 let d=tempfile::tempdir().unwrap();let id=uuid::Uuid::new_v4().simple().to_string();let cp=Checkpoint{project:"fixture/repo".into(),goal:"test runner".into(),..Default::default()};SessionStore::new(d.path()).save(&id,&cp).unwrap();
 let settings=runner::Settings{executable:exe(),args:vec!["runner-report".into()],cwd:d.path().into(),timeout_seconds:15,..Default::default()};
 runner::dry_run(d.path(),&id,&settings).unwrap();let state=runner::run(d.path().to_owned(),id.clone(),settings.clone(),IpPolicy::default()).await.unwrap();assert_eq!(state.status,"completed");
 assert!(runner::dry_run(d.path(),&id,&settings).is_err());assert_eq!(runner::state(d.path(),&id).unwrap().unwrap().status,"completed");assert_eq!(runner::history(d.path(),&id).unwrap().last().unwrap().status,"completed");
}

#[test]fn ordinary_app_binary_is_built_by_integration_gate(){
 let path=Path::new(env!("CARGO_BIN_EXE_mcp-tunnel-deck"));
 assert!(path.is_file(),"Cargo integration gate must build the normal release executable");
}

#[tokio::test]async fn aborted_runner_cleans_owned_descendants(){
 use mcp_tunnel_deck::{runner,sessions::SessionStore,checkpoint::Checkpoint,gate::IpPolicy};
 let d=tempfile::tempdir().unwrap();let id=uuid::Uuid::new_v4().simple().to_string();
 SessionStore::new(d.path()).save(&id,&Checkpoint{project:"fixture/repo".into(),goal:"cancel runner fixture".into(),..Default::default()}).unwrap();
 let f=d.path().join("child.pid");let settings=runner::Settings{executable:exe(),args:vec!["tree".into(),f.to_string_lossy().into_owned()],cwd:d.path().into(),timeout_seconds:60,..Default::default()};
 let task=tokio::spawn(runner::run(d.path().to_owned(),id.clone(),settings,IpPolicy::default()));
 let child=ProcessHandle::open(marker(&f).await.parse().unwrap());task.abort();assert!(task.await.unwrap_err().is_cancelled());assert_eq!(child.wait(5000),0,"runner cancellation must terminate owned descendants");
 runner::mark_uncertain(d.path(),&id).unwrap();assert!(runner::state(d.path(),&id).unwrap().unwrap().uncertain());
}

#[tokio::test]async fn browser_monitor_preserves_external_process_and_restart_targets_exact_executable(){
 let d=tempfile::tempdir().unwrap();let a=d.path().join("a");let b=d.path().join("b");std::fs::create_dir(&a).unwrap();std::fs::create_dir(&b).unwrap();
 let a=a.join("browseros.exe");let b=b.join("browseros.exe");std::fs::copy(exe(),&a).unwrap();std::fs::copy(exe(),&b).unwrap();
 let mut first=tokio::process::Command::new(&a).arg("sleep").kill_on_drop(true).spawn().unwrap();let mut second=tokio::process::Command::new(&b).arg("sleep").kill_on_drop(true).spawn().unwrap();
 let pid=first.id().unwrap();let other=second.id().unwrap();let ids=mcp_tunnel_deck::platform::browser_pids(&a).unwrap();assert!(ids.contains(&pid));assert!(!ids.contains(&other));
 let mut p=direct(vec![],d.path());p.executable=a.to_string_lossy().into_owned();p.browser_watch=true;let mut s=Supervisor::new(p);s.request_start();s.tick(&Gate::Disabled,true,false,None,&FixtureVault).await;
 assert_eq!(s.runtime_pid(),Some(pid));s.stop().await;assert!(first.try_wait().unwrap().is_none());mcp_tunnel_deck::platform::stop_browser(&a).unwrap();assert!(tokio::time::timeout(Duration::from_secs(4),first.wait()).await.unwrap().is_ok());assert!(second.try_wait().unwrap().is_none());second.kill().await.unwrap();
}

#[test]
fn independent_supervisor_survives_client_detach_and_reconnect(){
 use mcp_tunnel_deck::{config::Config,controller::Action,supervisor_ipc::{self,Client}};
 use std::{process::{Command,Child,Stdio},time::Instant,thread};
 struct Owned(Child);
 impl Drop for Owned{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
 fn wait(mut predicate:impl FnMut()->bool){let start=Instant::now();while !predicate(){assert!(start.elapsed()<Duration::from_secs(30),"Supervisor condition timed out");thread::sleep(Duration::from_millis(100));}}
 let dir=tempfile::tempdir().unwrap();let root=dir.path().join("data");
 mcp_tunnel_deck::platform::secure_private_directory(&root).unwrap();
 let app=dir.path().join("TunnelDeck.exe");std::fs::copy(env!("CARGO_BIN_EXE_mcp-tunnel-deck"),&app).unwrap();
 let marker=dir.path().join("owned-child.pid");
 let mut config=Config::default();config.profiles=vec![direct(vec!["tree-long".into(),marker.to_string_lossy().into_owned()],dir.path())];config.profiles[0].auto_start=true;config.save(&root.join("config.json")).unwrap();
 let mut cmd=Command::new(&app);cmd.arg("--supervisor").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
 use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);
 let mut supervisor=Owned(cmd.spawn().unwrap());let supervisor_pid=supervisor.0.id();
 wait(||supervisor_ipc::running(&root).unwrap_or(false)&&root.join("supervisor-endpoint.json").is_file()); eprintln!("fixture: descriptor ready");
 let first=Client::connect_or_launch(root.clone()).unwrap(); eprintln!("fixture: attached first client");
 wait(||first.snapshot.lock().unwrap().entries.iter().any(|e|e.id=="fixture"&&e.state==State::Running&&e.pid.is_some())&&marker.is_file());
 eprintln!("fixture: managed process ready"); let parent_pid=first.snapshot.lock().unwrap().entries[0].pid.unwrap();
 let child_pid=std::fs::read_to_string(&marker).unwrap().parse().unwrap();
 let parent=ProcessHandle::open(parent_pid);let child=ProcessHandle::open(child_pid);
 drop(first);thread::sleep(Duration::from_secs(1));
 assert!(supervisor.0.try_wait().unwrap().is_none());assert_eq!(parent.wait(0),258);assert_eq!(child.wait(0),258);
 eprintln!("fixture: detached first client"); let second=Client::connect_or_launch(root.clone()).unwrap(); eprintln!("fixture: attached second client");assert_eq!(supervisor.0.id(),supervisor_pid);
 wait(||second.snapshot.lock().unwrap().entries.iter().any(|e|e.pid==Some(parent_pid)));
 eprintln!("fixture: same PID after reconnect"); second.send(Action::StopAll).unwrap();assert_eq!(parent.wait(10000),0);assert_eq!(child.wait(10000),0);
 eprintln!("fixture: children stopped"); second.stop().unwrap();eprintln!("fixture: supervisor stopped");wait(||supervisor.0.try_wait().unwrap().is_some());assert!(!supervisor_ipc::running(&root).unwrap());
}
