#![cfg_attr(all(windows,not(debug_assertions)),windows_subsystem="windows")]
use anyhow::Context;
use mcp_tunnel_deck::{config::Config,platform,replace_app,relay::Queue,sessions,vault::{DpapiVault,SecretProvider}};
use std::{fs,path::{Path,PathBuf},sync::OnceLock};
static ERROR_LOCATION:OnceLock<PathBuf>=OnceLock::new();
mod desktop;
mod ui_io;
fn main(){
 let args:Vec<_>=std::env::args_os().skip(1).collect();
 let headless=args.iter().any(|a|matches!(a.to_str(),Some("--supervisor"|"--smoke-gui"|"--self-check"|"--apply-update"|"--post-update"|"--bridge"|"--router"|"--codex-runner")));
 if headless{replace_app::suppress_error_dialogs();}
 if let Err(error)=run(){
  let detail=format!("{error:#}").chars().take(3500).collect::<String>();
  eprintln!("{detail}");
  let report=ERROR_LOCATION.get().filter(|path|mcp_tunnel_deck::config::atomic_write(path,format!("TunnelDeck {}\n{detail}\n",env!("CARGO_PKG_VERSION")).as_bytes()).is_ok());
  #[cfg(windows)]if !headless{
   let summary=format!("TunnelDeck could not start.\n\n{detail}\n\n{}",report.map(|p|format!("Details: {}. Review before sharing.",p.display())).unwrap_or_else(||"No safe error-log location was available.".into()));
   let webview=detail.contains("Tauri/WebView2 desktop");
   let summary=if webview{format!("{summary}\n\nIf Microsoft Edge WebView2 Runtime is missing, choose Yes to open the official Microsoft download page, install the Evergreen Runtime and launch TunnelDeck again.\n\nЕсли WebView2 отсутствует, нажмите «Да», установите Evergreen Runtime и запустите TunnelDeck повторно.")}else{summary};
   let message:Vec<u16>=summary.encode_utf16().filter(|v|*v!=0).chain(Some(0)).collect();
   let title:Vec<u16>="TunnelDeck".encode_utf16().chain(Some(0)).collect();
   unsafe{
    use windows_sys::Win32::UI::{WindowsAndMessaging::{MessageBoxW,MB_OK,MB_YESNO,MB_ICONERROR,IDYES,SW_SHOWNORMAL},Shell::ShellExecuteW};
    let answer=MessageBoxW(std::ptr::null_mut(),message.as_ptr(),title.as_ptr(),(if webview{MB_YESNO}else{MB_OK})|MB_ICONERROR);
    if webview&&answer==IDYES{let verb:Vec<u16>="open".encode_utf16().chain(Some(0)).collect();let url:Vec<u16>="https://developer.microsoft.com/microsoft-edge/webview2/#download-section".encode_utf16().chain(Some(0)).collect();let _=ShellExecuteW(std::ptr::null_mut(),verb.as_ptr(),url.as_ptr(),std::ptr::null(),std::ptr::null(),SW_SHOWNORMAL);}
   }
  }
  std::process::exit(1);
 }
}
fn run()->anyhow::Result<()> {
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    if args.first().and_then(|s|s.to_str())==Some("--supervisor"){
        anyhow::ensure!(args.len()==1||(args.len()==2&&args[1]=="--deferred"),"Invalid Supervisor startup arguments");
        let exe=std::env::current_exe()?;let layout=platform::storage_for(exe.parent().context("Missing portable directory")?)?;
        let root=layout.data();let _=ERROR_LOCATION.set(root.join("supervisor-error.txt"));
        return mcp_tunnel_deck::supervisor_ipc::serve(root,args.len()==2,!layout.fallback);
    }
    if args.first().and_then(|s|s.to_str())==Some("--self-check"){
        if let Some(tag)=args.get(1){anyhow::ensure!(tag==concat!("v",env!("CARGO_PKG_VERSION")),"Staged binary version does not match release");}
        Config::default().validate()?;
        let temp=tempfile::tempdir()?;
        Queue::open(&temp.path().join("relay.sqlite3"))?;
        #[cfg(windows)] {let vault=DpapiVault::new(temp.path().join("secrets"));vault.put("self-check",b"test")?;let value=vault.get("self-check")?;anyhow::ensure!(value.as_slice()==b"test","DPAPI roundtrip failed");}
        return Ok(());
    }
    if args.first().and_then(|s|s.to_str())==Some("--codex-runner"){
        anyhow::ensure!(args.len()==3,"Use --codex-runner <absolute Codex executable> <session UUID or new>");
        let mode=args[2].to_str().ok_or_else(||anyhow::anyhow!("Invalid session ID"))?;
        let rt=tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        return rt.block_on(mcp_tunnel_deck::codex_adapter::run(Path::new(&args[1]),mode));
    }
    if args.first().and_then(|s|s.to_str())==Some("--router"){
        anyhow::ensure!(args.len()==2,"Use --router <absolute saved plan>");let exe=std::env::current_exe()?;let portable=exe.parent().context("Missing portable directory")?;let layout=platform::storage_for(portable)?;let rt=tokio::runtime::Builder::new_multi_thread().enable_all().build()?;return rt.block_on(mcp_tunnel_deck::router::run(Path::new(&args[1]),&layout.data()));
    }
    if args.first().and_then(|s|s.to_str())==Some("--bridge"){
        anyhow::ensure!(args.len()==2,"Use --bridge <absolute settings JSON path>");
        let path=Path::new(&args[1]);anyhow::ensure!(path.is_absolute(),"Bridge settings path must be absolute");
        let settings=mcp_tunnel_deck::bridge::Settings::load(path)?;
        let exe=std::env::current_exe()?;let portable=exe.parent().ok_or_else(||anyhow::anyhow!("Missing portable directory"))?;
        let rt=tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        let layout=platform::storage_for(portable).context("Bridge: select trusted data directory")?;
        if let Some(owner)=&settings.owner_profile{
            let config=Config::load(&layout.data().join("config.json"))?;
            anyhow::ensure!(config.profiles.iter().any(|p|p.id==*owner&&p.mode==mcp_tunnel_deck::config::LaunchMode::Direct&&p.args.len()==2&&p.args[0]=="--bridge"&&Path::new(&p.args[1])==path&&p.endpoint==format!("http://127.0.0.1:{}/mcp",settings.port)&&p.probe_auth_secret==settings.token_secret_ref),"Managed source is not part of the current saved configuration");
            let digest=mcp_tunnel_deck::updates::digest_file(path)?;anyhow::ensure!(path.file_name().and_then(|n|n.to_str())==Some(format!("{digest}.json").as_str()),"Managed source settings integrity mismatch");
        }
        return rt.block_on(mcp_tunnel_deck::bridge::run(settings,&layout.data().join("secrets")));
    }
    if args.first().and_then(|s|s.to_str())==Some("--apply-update"){
        anyhow::ensure!(args.len()==5,"Invalid update arguments");
        return replace_app::apply(Path::new(&args[1]),Path::new(&args[2]),args[3].to_str().ok_or_else(||anyhow::anyhow!("Invalid digest"))?,args[4].to_str().ok_or_else(||anyhow::anyhow!("Invalid update nonce"))?);
    }
    let post_update=if args.first().and_then(|s|s.to_str())==Some("--post-update"){args.get(1).and_then(|s|s.to_str()).map(str::to_owned)}else{None};
    if args.first().and_then(|s|s.to_str())==Some("--post-update"){anyhow::ensure!(post_update.as_deref().is_some_and(mcp_tunnel_deck::update_resume::valid_nonce),"Invalid post-update nonce");}
    let require_intent=args.iter().any(|a|a=="--resume-intent");
    anyhow::ensure!(!require_intent||post_update.is_some(),"Resume intent requires a post-update launch");
    let autostart=args.first().and_then(|s|s.to_str())==Some("--autostart");
    let smoke=args.iter().any(|a|a=="--smoke-gui");
    let portable=std::env::current_exe()?.parent().context("No executable directory")?.to_path_buf();
    let layout=platform::storage_for(&portable).context("Startup: select secure data directory")?;
    anyhow::ensure!(!layout.fallback||post_update.is_none(),"Cannot finish a portable update in relocated storage; restore the original private directory");
    let root=layout.data();
    let workspace=layout.workspace.clone();
    let _=ERROR_LOCATION.set(workspace.join("startup-error.txt"));
    let lock_path=root.join("instance.lock");
    anyhow::ensure!(!lock_path.exists()||sessions::plain_file_for_ui(&lock_path),"Startup: invalid instance lock path");
    let lock=fs::OpenOptions::new().read(true).write(true).create(true).open(&lock_path).context("Startup: open instance lock")?;
    fs2::FileExt::try_lock_exclusive(&lock).context("Startup: another instance is running or the lock cannot be acquired")?;
    if post_update.is_none()&&replace_app::helper_active(&root){anyhow::bail!("Startup: an update helper is still active; do not start a second instance");}
    // A live Supervisor already owns this private data tree. Reopening UI must not
    // rewrite ACLs on its active locks, runtime cache or files being installed.
    if !mcp_tunnel_deck::supervisor_ipc::running(&root)?{platform::secure_private_tree(&root).context("Startup: protect existing data (NTFS ownership, ACL and link checks)")?;}
    platform::secure_private_directory(&workspace.join("logs")).context("Startup: protect logs directory")?;
    replace_app::cleanup_helpers(&root);
    let config=Config::load(&root.join("config.json")).context("Startup: load and validate config.json")?;
    if require_intent{let nonce=post_update.as_deref().context("Startup: missing update nonce")?;anyhow::ensure!(replace_app::helper_active(&root)&&mcp_tunnel_deck::update_resume::Plan::read(&root,&config,nonce)?.is_some(),"Startup: approved update transaction is not active");}
    if smoke{anyhow::ensure!(!config.relay_enabled&&!config.profiles.iter().any(|p|p.auto_start),"Smoke requires no managed autostart");}
    if !root.join("config.json").exists(){config.save(&root.join("config.json")).context("Startup: write initial configuration")?;}
    // Browser cache is deliberately separate from protected config/vault data and the updater.
    let webview=workspace.join("webview-cache");
    platform::secure_private_directory(&webview).context("Startup: secure WebView2 cache directory")?;
    desktop::run(config,root,workspace,webview,lock,autostart,post_update,require_intent,smoke,layout.fallback,layout.legacy_data).context("Startup: Tauri/WebView2 desktop")
}
