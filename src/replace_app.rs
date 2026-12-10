//! Windows-safe replacement uses a copy of the running executable as a short-lived helper.
use anyhow::{bail,Context,Result};
use std::{fs,path::{Path,PathBuf},process::{Child,Command},time::{Duration,Instant}};
pub fn spawn_helper(portable:&Path,staged:&Path,expected:&str)->Result<()>{
    let root=portable.canonicalize()?;
    let staged=validate_staged(&root,staged)?;
    let current=std::env::current_exe()?.canonicalize()?;
    if current!=root.join("TunnelDeck.exe").canonicalize()?{bail!("Rename the running portable executable to TunnelDeck.exe before updating");}
    let digest=crate::updates::digest_file(&staged)?;
    if digest!=expected{bail!("Staged executable changed since verification");}
    let helper=root.join("data").join(format!("update-helper-{}.exe",uuid::Uuid::new_v4().simple()));
    fs::copy(current,&helper)?;
    let mut cmd=Command::new(&helper);
    cmd.arg("--apply-update").arg(&root).arg(&staged).arg(digest);
    #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
    cmd.spawn()?;
    Ok(())
}
fn validate_staged(root:&Path,staged:&Path)->Result<PathBuf>{
    let base=root.join("data/staged").canonicalize()?;
    let file=staged.canonicalize()?;
    if !file.starts_with(&base)||file.file_name().and_then(|s|s.to_str())!=Some("TunnelDeck.exe")||!file.is_file(){bail!("Invalid staged update path");}
    Ok(file)
}
pub fn apply(root:&Path,staged:&Path,expected:&str)->Result<()>{
    let root=root.canonicalize()?;
    let helper=std::env::current_exe()?.canonicalize()?;
    if helper.parent()!=Some(root.join("data").canonicalize()?.as_path())||!helper.file_name().and_then(|s|s.to_str()).map(|s|s.starts_with("update-helper-")&&s.ends_with(".exe")).unwrap_or(false){bail!("Update helper must run from the portable data folder");}
    let staged=validate_staged(&root,staged)?;
    if expected.len()!=64||crate::updates::digest_file(&staged)?!=expected{bail!("Staged executable digest changed");}
    let lock=fs::OpenOptions::new().read(true).write(true).create(true).open(root.join("data/instance.lock"))?;
    let start=Instant::now();
    loop{if fs2::FileExt::try_lock_exclusive(&lock).is_ok(){break;}if start.elapsed()>=Duration::from_secs(30){bail!("Existing app did not exit; update cancelled");}std::thread::sleep(Duration::from_millis(200));}
    let current=root.join("TunnelDeck.exe");
    let backup=root.join("data/backups").join(format!("TunnelDeck-{}.exe",uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(backup.parent().context("Backup directory")?)?;
    let swap=root.join("TunnelDeck.update.tmp");
    if swap.exists(){bail!("Existing update swap file; inspect before retry");}
    fs::copy(&staged,&swap)?;
    if crate::updates::digest_file(&swap)?!=expected{let _=fs::remove_file(&swap);bail!("Copied executable digest mismatch");}
    fs::rename(&current,&backup)?;
    if let Err(e)=fs::rename(&swap,&current){fs::rename(&backup,&current)?;return Err(e.into());}
    drop(lock);
    let nonce=uuid::Uuid::new_v4().simple().to_string();
    let marker=root.join("data").join(format!("update-started-{nonce}"));
    let launched=Command::new(&current).arg("--post-update").arg(&nonce).current_dir(&root).spawn();
    match launched{
        Ok(mut child)=>{
            if wait_started(&mut child,&marker){let _=fs::remove_file(marker);return Ok(());}
            let _=child.kill();let _=child.wait();
        }
        Err(_)=>{}
    }
    // A replacement that cannot initialize is rolled back; never delete the prior executable.
    let failed=root.join("data/backups").join(format!("failed-update-{}.exe",uuid::Uuid::new_v4().simple()));
    fs::rename(&current,&failed)?;
    if let Err(e)=fs::copy(&backup,&current){let _=fs::rename(&failed,&current);return Err(e.into());}
    let _=Command::new(&current).current_dir(&root).spawn();
    bail!("Replacement failed startup; previous executable restored")
}
fn wait_started(child:&mut Child,marker:&Path)->bool{
    let start=Instant::now();
    while start.elapsed()<Duration::from_secs(20){
        if marker.is_file(){return true;}
        if child.try_wait().ok().flatten().is_some(){return false;}
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}
pub fn mark_started(data:&Path,nonce:&str)->Result<()>{
    if nonce.len()!=32||!nonce.bytes().all(|b|b.is_ascii_hexdigit()){bail!("Invalid update marker");}
    crate::config::atomic_write(&data.join(format!("update-started-{nonce}")),b"ready")
}
pub fn cleanup_helpers(data:&Path){
    if let Ok(entries)=fs::read_dir(data){for entry in entries.flatten(){let p=entry.path();if p.is_file()&&p.file_name().and_then(|s|s.to_str()).map(|s|s.starts_with("update-helper-")&&s.ends_with(".exe")).unwrap_or(false){let _=fs::remove_file(p);}}}
}
