//! Windows-safe replacement uses a copy of the running executable as a short-lived helper.
use anyhow::{bail,Context,Result};
use std::{fs,path::{Path,PathBuf},process::{Child,Command},time::{Duration,Instant}};
pub fn spawn_helper(portable:&Path,staged:&Path,expected:&str,nonce:&str)->Result<()>{
    if !crate::update_resume::valid_nonce(nonce){bail!("Invalid update nonce");}
    let root=portable.canonicalize()?;
    let staged=validate_staged(&root,staged)?;
    let current=std::env::current_exe()?.canonicalize()?;
    if current!=root.join("TunnelDeck.exe").canonicalize()?{bail!("Rename the running portable executable to TunnelDeck.exe before updating");}
    let digest=crate::updates::digest_file(&staged)?;
    if digest!=expected{bail!("Staged executable changed since verification");}
    let helper=root.join("data").join(format!("update-helper-{}.exe",uuid::Uuid::new_v4().simple()));
    fs::copy(current,&helper)?;
    let mut cmd=Command::new(&helper);
    cmd.arg("--apply-update").arg(&root).arg(&staged).arg(digest).arg(nonce);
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
pub fn apply(root:&Path,staged:&Path,expected:&str,nonce:&str)->Result<()>{
    if !crate::update_resume::valid_nonce(nonce){bail!("Invalid update nonce");}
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
    // Keep the previous executable at its normal path until the replacement is ready.
    let old_digest=crate::updates::digest_file(&current)?;
    fs::copy(&current,&backup)?;
    fs::File::open(&backup)?.sync_all()?;
    if crate::updates::digest_file(&backup)?!=old_digest{bail!("Previous executable backup verification failed");}
    fs::File::open(&swap)?.sync_all()?;
    let journal=root.join("data/update-transaction.json");
    if journal.exists(){bail!("Previous update transaction exists; inspect before retry");}
    crate::config::atomic_write(&journal,&serde_json::to_vec_pretty(&serde_json::json!({"schema":1,"nonce":nonce,"previous_sha256":old_digest,"new_sha256":expected,"backup":backup.file_name().and_then(|s|s.to_str()).context("Backup name")?}))?)?;
    replace_file(&swap,&current)?;
    drop(lock);
    let marker=root.join("data").join(format!("update-started-{nonce}"));
    let launched=Command::new(&current).arg("--post-update").arg(&nonce).current_dir(&root).spawn();
    match launched{
        Ok(mut child)=>{
            if wait_started(&mut child,&marker){let _=fs::remove_file(marker);let _=fs::remove_file(&journal);return Ok(());}
            let _=child.kill();let _=child.wait();
        }
        Err(_)=>{}
    }
    // A replacement that cannot initialize is rolled back; never delete the prior executable.
    let failed=root.join("data/backups").join(format!("failed-update-{}.exe",uuid::Uuid::new_v4().simple()));
    // Another instance may have started while waiting for the marker; never overwrite it.
    let rollback_lock=fs::OpenOptions::new().read(true).write(true).open(root.join("data/instance.lock"))?;
    fs2::FileExt::try_lock_exclusive(&rollback_lock).context("Cannot roll back while another instance is active")?;
    if crate::updates::digest_file(&current)?!=expected||crate::updates::digest_file(&backup)?!=old_digest{bail!("Rollback files changed; manual recovery required");}
    fs::copy(&current,&failed)?;
    let restore=root.join("TunnelDeck.rollback.tmp");
    if restore.exists(){bail!("Existing rollback swap; inspect before retry");}
    fs::copy(&backup,&restore)?;fs::File::open(&restore)?.sync_all()?;
    if crate::updates::digest_file(&restore)?!=old_digest{bail!("Rollback copy failed verification");}
    replace_file(&restore,&current)?;
    let _=fs::remove_file(&journal);
    // Keep the one-shot intent if the older application cannot resume it; manual recovery is safe.
    drop(rollback_lock);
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

#[cfg(windows)]
fn replace_file(from:&Path,to:&Path)->Result<()>{
 use std::os::windows::ffi::OsStrExt;
 use windows_sys::Win32::Storage::FileSystem::{MoveFileExW,MOVEFILE_REPLACE_EXISTING,MOVEFILE_WRITE_THROUGH};
 let a:Vec<u16>=from.as_os_str().encode_wide().chain(Some(0)).collect();let b:Vec<u16>=to.as_os_str().encode_wide().chain(Some(0)).collect();
 if unsafe{MoveFileExW(a.as_ptr(),b.as_ptr(),MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)}==0{return Err(std::io::Error::last_os_error().into());}Ok(())
}
#[cfg(not(windows))]
fn replace_file(from:&Path,to:&Path)->Result<()>{fs::rename(from,to)?;Ok(())}
#[cfg(test)]mod tests{use super::*;#[test]fn swap_replaces_without_removing_destination_first(){let d=tempfile::tempdir().unwrap();let a=d.path().join("old.exe");let b=d.path().join("swap.exe");fs::write(&a,b"old").unwrap();fs::write(&b,b"new").unwrap();replace_file(&b,&a).unwrap();assert_eq!(fs::read(a).unwrap(),b"new");assert!(!b.exists());}}
