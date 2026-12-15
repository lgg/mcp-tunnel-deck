//! Windows-safe replacement uses a copy of the running executable as a short-lived helper.
use anyhow::{bail,Context,Result};
use serde::{Deserialize,Serialize};
use std::{fs,path::{Path,PathBuf},process::{Child,Command},time::{Duration,Instant}};
const JOURNAL:&str="update-transaction.json";
const MUTEX:&str="update-helper.lock";
/// Suppress Windows loader/crash modal dialogs in noninteractive update processes.
/// Children inherit the process error mode unless CREATE_DEFAULT_ERROR_MODE is set.
#[cfg(windows)]
pub fn suppress_error_dialogs(){
 use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode,SEM_FAILCRITICALERRORS,SEM_NOGPFAULTERRORBOX,SEM_NOOPENFILEERRORBOX};
 unsafe{SetErrorMode(SEM_FAILCRITICALERRORS|SEM_NOGPFAULTERRORBOX|SEM_NOOPENFILEERRORBOX);}
}
#[cfg(not(windows))]
pub fn suppress_error_dialogs(){}
/// Lightweight PE sanity check; not a signature check or proof of runnable code.
#[cfg(windows)]
pub fn validate_binary(path:&Path)->Result<()>{
 use std::io::{Read,Seek,SeekFrom};
 let mut f=fs::File::open(path)?;
 let mut dos=[0u8;64];f.read_exact(&mut dos).context("Truncated executable header")?;
 if &dos[..2]!=b"MZ"{bail!("Staged file is not a Windows executable");}
 let offset=u32::from_le_bytes(dos[60..64].try_into()?) as u64;
 if offset<64||offset>1024*1024||offset+24>f.metadata()?.len(){bail!("Invalid PE header offset");}
 f.seek(SeekFrom::Start(offset))?;let mut pe=[0u8;24];f.read_exact(&mut pe)?;
 if &pe[..4]!=b"PE\0\0"||u16::from_le_bytes([pe[4],pe[5]])!=0x8664||u16::from_le_bytes([pe[22],pe[23]])&0x2002!=0x0002{bail!("Expected a Windows x64 executable (not a DLL)");}
 Ok(())
}
#[cfg(not(windows))]
pub fn validate_binary(_:&Path)->Result<()>{Ok(())}
fn phase(data:&Path,value:&str){
 // Only fixed stage labels; never paths, command arguments, or raw errors.
 let _=crate::config::atomic_write(&data.join("update-phase.txt"),value.as_bytes());
}
fn wait_for_exit(child:&mut Child,limit:Duration)->Result<()>{
 let start=Instant::now();
 loop{
  if child.try_wait()?.is_some(){return Ok(());}
  if start.elapsed()>=limit{bail!("Replacement process did not terminate; retain journal for manual recovery");}
  std::thread::sleep(Duration::from_millis(100));
 }
}
#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal{schema:u32,nonce:String,previous_sha256:String,new_sha256:String,backup:String}
fn digest_valid(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn transaction_lock(data:&Path)->Result<fs::File>{
 let f=fs::OpenOptions::new().read(true).write(true).create(true).open(data.join(MUTEX))?;
 fs2::FileExt::try_lock_exclusive(&f).context("An update helper is still active")?;Ok(f)
}
pub fn helper_active(data:&Path)->bool{transaction_lock(data).is_err()}
pub fn interrupted(data:&Path)->bool{data.join(JOURNAL).exists()||crate::update_resume::exists(data)}
pub fn marker_pending(data:&Path,nonce:&str)->bool{crate::update_resume::valid_nonce(nonce)&&data.join(format!("update-started-{nonce}")).exists()}
fn read_journal(data:&Path)->Result<Journal>{
 let path=data.join(JOURNAL);
 if !crate::sessions::plain_file(&path)||fs::metadata(&path)?.len()>4096{bail!("Invalid update journal file");}
 let j:Journal=serde_json::from_slice(&fs::read(path)?)?;
 let name=j.backup.strip_prefix("TunnelDeck-").and_then(|s|s.strip_suffix(".exe"));
 if j.schema!=1||!crate::update_resume::valid_nonce(&j.nonce)||!digest_valid(&j.previous_sha256)||!digest_valid(&j.new_sha256)||!name.is_some_and(crate::update_resume::valid_nonce){bail!("Invalid update journal fields");}Ok(j)
}
/// Keep the verified current executable and backups; never guess which version should run.
/// Only an explicit user acknowledgement can clear an interrupted transaction.
pub fn acknowledge_interrupted(data:&Path)->Result<()>{
 let _guard=transaction_lock(data)?;let root=data.parent().context("Portable directory missing")?;
 let path=data.join(JOURNAL);
 if path.exists(){
  let j=read_journal(data)?;let backup=data.join("backups").join(&j.backup);let current=root.join("TunnelDeck.exe");
  if !crate::sessions::plain_file(&backup)||crate::updates::digest_file(&backup)?!=j.previous_sha256{bail!("Backup verification failed; restore manually without deleting files");}
  if !crate::sessions::plain_file(&current){bail!("Current executable missing or unsafe; restore manually");}
  let digest=crate::updates::digest_file(&current)?;
  if digest!=j.previous_sha256&&digest!=j.new_sha256{bail!("Current executable does not match the transaction; manual recovery required");}
  for (name,expected) in [("TunnelDeck.update.tmp",&j.new_sha256),("TunnelDeck.rollback.tmp",&j.previous_sha256)]{
   let p=root.join(name);if p.exists(){if !crate::sessions::plain_file(&p)||crate::updates::digest_file(&p)?!=*expected{bail!("Unrecognized update temporary file; inspect manually");}fs::remove_file(p)?;}
  }
  fs::remove_file(path)?;
 }else if root.join("TunnelDeck.update.tmp").exists()||root.join("TunnelDeck.rollback.tmp").exists(){bail!("Unjournaled swap file; inspect and remove manually");}
 crate::update_resume::discard(data)?;Ok(())
}

pub fn spawn_helper(portable:&Path,staged:&Path,expected:&str,nonce:&str)->Result<()>{
    if !crate::update_resume::valid_nonce(nonce){bail!("Invalid update nonce");}
    let root=portable.canonicalize()?;
    if root.join("data").join(JOURNAL).exists()||helper_active(&root.join("data")){bail!("Resolve previous update transaction first");}
    let staged=validate_staged(&root,staged)?;validate_binary(&staged)?;
    let current=std::env::current_exe()?.canonicalize()?;
    if current!=root.join("TunnelDeck.exe").canonicalize()?{bail!("Rename the running portable executable to TunnelDeck.exe before updating");}
    crate::platform::secure_private_directory(&root.join("data")).context("Update requires a private executable directory")?;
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
    suppress_error_dialogs();
    if !crate::update_resume::valid_nonce(nonce){bail!("Invalid update nonce");}
    let root=root.canonicalize()?;
    let helper=std::env::current_exe()?.canonicalize()?;
    if helper.parent()!=Some(root.join("data").canonicalize()?.as_path())||!helper.file_name().and_then(|s|s.to_str()).map(|s|s.starts_with("update-helper-")&&s.ends_with(".exe")).unwrap_or(false){bail!("Update helper must run from the portable data folder");}
    let staged=validate_staged(&root,staged)?;
    if !crate::sessions::plain_file(&staged){bail!("Invalid staged executable");}
    if expected.len()!=64||crate::updates::digest_file(&staged)?!=expected{bail!("Staged executable digest changed");}
    let data=root.join("data");crate::platform::secure_private_directory(&data).context("Update requires a private executable directory")?;let _transaction=transaction_lock(&data)?;phase(&data,"validating");
    let journal=data.join(JOURNAL);if journal.exists(){bail!("Previous update transaction exists; inspect before retry");}
    let lock=fs::OpenOptions::new().read(true).write(true).create(true).open(data.join("instance.lock"))?;
    let start=Instant::now();
    loop{if fs2::FileExt::try_lock_exclusive(&lock).is_ok(){break;}if start.elapsed()>=Duration::from_secs(30){bail!("Existing app did not exit; update cancelled");}std::thread::sleep(Duration::from_millis(200));}
    crate::supervisor_ipc::wait_stopped(&data,Duration::from_secs(30))?;
    let config=crate::config::Config::load(&data.join("config.json"))?;
    let plan=crate::update_resume::Plan::read(&data,&config,nonce)?.context("Missing approved update intent")?;
    if plan.target_digest!=expected{bail!("Staged digest does not match approved update");}
    let marker=data.join(format!("update-started-{nonce}"));
    if marker.exists(){bail!("Unexpected preexisting startup marker; manual recovery required");}
    if let Err(e)=validate_binary(&staged){phase(&data,"invalid-binary");return Err(e);}
    let current=root.join("TunnelDeck.exe");
    if !crate::sessions::plain_file(&current){bail!("Current executable is missing or unsafe");}
    let backup=root.join("data/backups").join(format!("TunnelDeck-{}.exe",uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(backup.parent().context("Backup directory")?)?;
    let swap=root.join("TunnelDeck.update.tmp");
    if swap.exists(){bail!("Existing update swap file; inspect before retry");}
    // Keep the previous executable at its normal path until the replacement is ready.
    let old_digest=crate::updates::digest_file(&current)?;
    phase(&data,"backup");verified_copy(&current,&backup,&old_digest)?;
    let record=Journal{schema:1,nonce:nonce.to_owned(),previous_sha256:old_digest.clone(),new_sha256:expected.to_owned(),backup:backup.file_name().and_then(|s|s.to_str()).context("Backup name")?.to_owned()};
    crate::config::atomic_write(&journal,&serde_json::to_vec_pretty(&record)?)?;
    verified_copy(&staged,&swap,expected)?;
    phase(&data,"replace");replace_file(&swap,&current)?;
    drop(lock);phase(&data,"launch");
    let launched=Command::new(&current).arg("--post-update").arg(&nonce).arg("--resume-intent").current_dir(&root).spawn();
    match launched{
        Ok(mut child)=>{
            if wait_started(&mut child,&marker){fs::remove_file(&journal)?;let _=fs::remove_file(marker);phase(&data,"committed");return Ok(());}
            phase(&data,"terminate-failed-child");
            if child.try_wait()?.is_none(){child.kill().context("Cannot terminate failed replacement")?;}
            wait_for_exit(&mut child,Duration::from_secs(10))?;
        }
        Err(_)=>{}
    }
    // A replacement that cannot initialize is rolled back; never delete the prior executable.
    phase(&data,"rollback");let failed=root.join("data/backups").join(format!("failed-update-{}.exe",uuid::Uuid::new_v4().simple()));
    // Another instance may have started while waiting for the marker; never overwrite it.
    let rollback_lock=fs::OpenOptions::new().read(true).write(true).open(root.join("data/instance.lock"))?;
    fs2::FileExt::try_lock_exclusive(&rollback_lock).context("Cannot roll back while another instance is active")?;
    crate::supervisor_ipc::wait_stopped(&data,Duration::from_secs(30))?;
    if crate::updates::digest_file(&current)?!=expected||crate::updates::digest_file(&backup)?!=old_digest{bail!("Rollback files changed; manual recovery required");}
    fs::copy(&current,&failed)?;
    let restore=root.join("TunnelDeck.rollback.tmp");
    if restore.exists(){bail!("Existing rollback swap; inspect before retry");}
    verified_copy(&backup,&restore,&old_digest)?;
    replace_file(&restore,&current)?;
    fs::remove_file(&journal)?;
    // Keep the one-shot intent if the older application cannot resume it; manual recovery is safe.
    drop(rollback_lock);drop(_transaction);
    phase(&data,"rolled-back");
    Command::new(&current).current_dir(&root).spawn().context("Previous executable restored but restart failed; launch it manually")?;
    bail!("Replacement failed startup; previous executable restored")
}
fn verified_copy(from:&Path,to:&Path,expected:&str)->Result<()>{
    let mut input=fs::File::open(from)?;let mut tmp=tempfile::NamedTempFile::new_in(to.parent().context("Missing destination directory")?)?;
    std::io::copy(&mut input,tmp.as_file_mut())?;tmp.as_file().sync_all()?;
    if crate::updates::digest_file(tmp.path())?!=expected{bail!("Copied executable digest mismatch");}
    tmp.persist_noclobber(to).map_err(|e|e.error)?;Ok(())
}
fn wait_started(child:&mut Child,marker:&Path)->bool{
    let start=Instant::now();
    while start.elapsed()<Duration::from_secs(45){
        if !matches!(child.try_wait(),Ok(None)){return false;}
        if crate::sessions::plain_file(marker)&&fs::metadata(marker).map(|m|m.len()==5).unwrap_or(false)&&fs::read(marker).ok().as_deref()==Some(b"ready"){return true;}
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}
pub fn mark_started(data:&Path,nonce:&str)->Result<()>{
    if nonce.len()!=32||!nonce.bytes().all(|b|b.is_ascii_hexdigit()){bail!("Invalid update marker");}
    let marker=data.join(format!("update-started-{nonce}"));if marker.exists(){bail!("Startup marker already exists");}
    crate::config::atomic_write(&marker,b"ready")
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

#[cfg(test)]mod recovery_tests{
 use super::*;
 fn fixture()->(tempfile::TempDir,PathBuf,Journal){
  let d=tempfile::tempdir().unwrap();let data=d.path().join("data");fs::create_dir_all(data.join("backups")).unwrap();
  let nonce=uuid::Uuid::new_v4().simple().to_string();let backup=format!("TunnelDeck-{nonce}.exe");
  fs::write(data.join("backups").join(&backup),b"previous").unwrap();fs::write(d.path().join("TunnelDeck.exe"),b"new").unwrap();
  let j=Journal{schema:1,nonce,previous_sha256:crate::updates::digest_file(&data.join("backups").join(&backup)).unwrap(),new_sha256:crate::updates::digest_file(&d.path().join("TunnelDeck.exe")).unwrap(),backup};
  crate::config::atomic_write(&data.join(JOURNAL),&serde_json::to_vec(&j).unwrap()).unwrap();(d,data,j)
 }
 #[test]fn acknowledge_keeps_verified_binary_and_backup(){let(d,data,j)=fixture();assert!(interrupted(&data));acknowledge_interrupted(&data).unwrap();assert!(!interrupted(&data));assert_eq!(fs::read(d.path().join("TunnelDeck.exe")).unwrap(),b"new");assert!(data.join("backups").join(j.backup).exists());}
 #[test]fn verified_copy_never_publishes_invalid_or_existing_file(){let d=tempfile::tempdir().unwrap();let a=d.path().join("from.exe");let b=d.path().join("to.exe");fs::write(&a,b"test").unwrap();assert!(verified_copy(&a,&b,&"0".repeat(64)).is_err());assert!(!b.exists());let digest=crate::updates::digest_file(&a).unwrap();verified_copy(&a,&b,&digest).unwrap();assert!(verified_copy(&a,&b,&digest).is_err());assert_eq!(fs::read(b).unwrap(),b"test");}
 #[test]fn modified_files_are_not_discarded(){let(d,data,_)=fixture();fs::write(d.path().join("TunnelDeck.exe"),b"unrecognized").unwrap();assert!(acknowledge_interrupted(&data).is_err());assert!(interrupted(&data));}
 #[test]fn cannot_acknowledge_active_helper(){let(_d,data,_)=fixture();let _lock=transaction_lock(&data).unwrap();assert!(helper_active(&data));assert!(acknowledge_interrupted(&data).is_err());}
}

#[cfg(all(test,windows))]mod pe_tests{use super::*;#[test]fn rejects_invalid_pe_and_accepts_running_test_exe(){let d=tempfile::tempdir().unwrap();let p=d.path().join("bad.exe");fs::write(&p,b"bad").unwrap();assert!(validate_binary(&p).is_err());assert!(validate_binary(&std::env::current_exe().unwrap()).is_ok());}}
