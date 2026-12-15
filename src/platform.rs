//! Platform integration stays behind this boundary. Windows startup is explicitly opt-in.
use anyhow::{bail,Context,Result};
use std::path::{Path,PathBuf};
pub fn system_locale()->String{
    #[cfg(windows)]{
        let mut buffer=[0u16;85];
        let count=unsafe{use windows_sys::Win32::Globalization::*;let language=GetUserDefaultUILanguage();let n=LCIDToLocaleName(language as u32,buffer.as_mut_ptr(),buffer.len() as i32,0);if n>1{n}else{GetUserDefaultLocaleName(buffer.as_mut_ptr(),buffer.len() as i32)}};
        if count>1{return String::from_utf16_lossy(&buffer[..count as usize-1]);}
    }
    std::env::var("LANG").unwrap_or_else(|_|"en".into()).split('.').next().unwrap_or("en").replace('_',"-")
}
#[cfg(windows)]
pub fn set_startup(enabled:bool,exe:&Path)->Result<()>{
    use winreg::{enums::*,RegKey};
    let hkcu=RegKey::predef(HKEY_CURRENT_USER);
    let path="Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    let key=if enabled{hkcu.create_subkey(path)?.0}else{match hkcu.open_subkey_with_flags(path,KEY_SET_VALUE){Ok(k)=>k,Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e.into())}};
    if enabled{
        if !exe.is_absolute()||!exe.is_file()||exe.to_string_lossy().contains('"'){bail!("Invalid executable path for startup");}
        key.set_value("MCP TunnelDeck",&format!("\"{}\" --autostart",exe.display()))?;
    }else{
        match key.delete_value("MCP TunnelDeck"){Ok(())=>{},Err(e)if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.into())}
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn set_startup(enabled:bool,_:&Path)->Result<()>{if enabled{bail!("Windows startup is unavailable on this platform");}Ok(())}
#[cfg(windows)]
pub fn startup_registered(exe:&Path)->bool{
    use winreg::{enums::*,RegKey};
    RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run").and_then(|k|k.get_value::<String,_>("MCP TunnelDeck")).map(|v|v==format!("\"{}\" --autostart",exe.display())).unwrap_or(false)
}
#[cfg(not(windows))]
pub fn startup_registered(_:&Path)->bool{false}

/// Protect only the app-owned directory. Never change ACLs on the portable parent,
/// never follow junctions/symlinks, and never modify a multiply-linked file.
#[cfg(windows)]
fn local_directory(path:&Path)->Result<()>{
    use std::path::{Component,Prefix};
    let mut parts=path.components();
    if !matches!(parts.next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))||!path.is_absolute(){bail!("Use a private local Windows directory");}
    if parts.any(|c|matches!(c,Component::ParentDir|Component::CurDir)){bail!("Invalid app data path");}
    for ancestor in path.ancestors().skip(1){if !ancestor.as_os_str().is_empty()&&!crate::sessions::plain_directory(ancestor){bail!("Portable directory has an invalid or redirected ancestor");}}
    if std::fs::symlink_metadata(path).is_ok()&&!crate::sessions::plain_directory(path){bail!("App data must be a plain directory");}
    Ok(())
}
#[cfg(windows)]
fn check_owned_tree(root:&Path)->Result<()>{
    use std::os::windows::{io::AsRawHandle,fs::OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION,GetFileInformationByHandle};
    let mut pending=vec![root.to_path_buf()];let mut count=0usize;
    while let Some(dir)=pending.pop(){
        if !crate::sessions::plain_directory(&dir){bail!("Redirected app data directory");}
        for entry in std::fs::read_dir(dir)?{
            let path=entry?.path();count+=1;if count>16000{bail!("App data has too many entries for safe ACL migration");}
            if crate::sessions::plain_directory(&path){pending.push(path);}
            else if crate::sessions::plain_file(&path){
                // Metadata-only access also works for the exclusively byte-range-locked instance file.
                let file=std::fs::OpenOptions::new().access_mode(0).share_mode(7).custom_flags(0x00200000).open(&path)?;
                let mut info:BY_HANDLE_FILE_INFORMATION=unsafe{std::mem::zeroed()};
                let ok=unsafe{GetFileInformationByHandle(file.as_raw_handle().cast(),&mut info)};
                if ok==0||info.nNumberOfLinks!=1{bail!("App data contains an invalid or multiply-linked file");}
            }else{bail!("App data contains a redirected or unsupported entry");}
        }
    }
    Ok(())
}
#[cfg(windows)]
const ACL_SCRIPT:&str=r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false)
$p=$env:TUNNELDECK_ACL_PATH
# .NET Framework ACL APIs do not need the PowerShell Security module.
if ($p.StartsWith('\\?\') -and $p.Length -lt 264) { $p=$p.Substring(4) }
$mode=$env:TUNNELDECK_ACL_MODE
$identity=[System.Security.Principal.WindowsIdentity]::GetCurrent()
$user=$identity.User
$system=[System.Security.Principal.SecurityIdentifier]::new('S-1-5-18')
$admins=[System.Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
$trusted=@($user.Value,$system.Value,$admins.Value)
function AssertOwner($acl) {
  if ($acl.GetOwner([System.Security.Principal.SecurityIdentifier]).Value -notin $trusted) { throw 'Untrusted directory owner' }
}
function AssertParent($path) {
  $parent=[System.IO.Path]::GetDirectoryName($path)
  if (!$parent) { throw 'Missing app directory parent' }
  $acl=[System.IO.Directory]::GetAccessControl($parent)
  if ($acl.GetOwner([System.Security.Principal.SecurityIdentifier]).Value -notin $trusted) { [Console]::Error.WriteLine('Untrusted app directory parent owner'); exit 42 }
  $danger=[System.Security.AccessControl.FileSystemRights]::WriteData -bor [System.Security.AccessControl.FileSystemRights]::AppendData -bor [System.Security.AccessControl.FileSystemRights]::Delete -bor [System.Security.AccessControl.FileSystemRights]::DeleteSubdirectoriesAndFiles -bor [System.Security.AccessControl.FileSystemRights]::ChangePermissions -bor [System.Security.AccessControl.FileSystemRights]::TakeOwnership
  foreach ($ace in $acl.GetAccessRules($true,$true,[System.Security.Principal.SecurityIdentifier])) {
    if ($ace.AccessControlType -eq 'Allow' -and $ace.IdentityReference.Value -notin $trusted -and ($ace.PropagationFlags -band [System.Security.AccessControl.PropagationFlags]::InheritOnly) -eq 0 -and ($ace.FileSystemRights -band $danger) -ne 0) { [Console]::Error.WriteLine('Shared writable parent; use a private folder'); exit 42 }
  }
}
function PrivateAcl([bool]$dir) {
  if ($dir) { $acl=[System.Security.AccessControl.DirectorySecurity]::new(); $inherit=[System.Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit' }
  else { $acl=[System.Security.AccessControl.FileSecurity]::new(); $inherit=[System.Security.AccessControl.InheritanceFlags]::None }
  $acl.SetAccessRuleProtection($true,$false)
  $acl.SetOwner($user)
  foreach ($sid in @($user,$system)) {
    $rule=[System.Security.AccessControl.FileSystemAccessRule]::new($sid,[System.Security.AccessControl.FileSystemRights]::FullControl,$inherit,[System.Security.AccessControl.PropagationFlags]::None,[System.Security.AccessControl.AccessControlType]::Allow)
    $acl.AddAccessRule($rule)
  }
  return $acl
}
function ProtectItem($path,[bool]$dir) {
  if ($dir) {
    $old=[System.IO.Directory]::GetAccessControl($path)
    AssertOwner $old
    [System.IO.Directory]::SetAccessControl($path,(PrivateAcl $true))
  } else {
    $old=[System.IO.File]::GetAccessControl($path)
    AssertOwner $old
    [System.IO.File]::SetAccessControl($path,(PrivateAcl $false))
  }
}
AssertParent $p
if ($mode -eq 'probe') { exit 0 }
if (![System.IO.Directory]::Exists($p)) { [System.IO.Directory]::CreateDirectory($p,(PrivateAcl $true)) | Out-Null }
ProtectItem $p $true
if ($mode -eq 'tree') {
  $pending=[System.Collections.Generic.Stack[string]]::new()
  $pending.Push($p)
  $count=0
  while ($pending.Count -gt 0) {
    $dir=$pending.Pop()
    foreach ($item in [System.IO.Directory]::EnumerateFileSystemEntries($dir)) {
      $count++
      $attributes=[System.IO.File]::GetAttributes($item)
      if ($count -gt 16000 -or ($attributes -band [System.IO.FileAttributes]::ReparsePoint)) { throw 'Unsafe app data tree' }
      $isDir=($attributes -band [System.IO.FileAttributes]::Directory) -ne 0
      ProtectItem $item $isDir
      if ($isDir) { $pending.Push($item) }
    }
  }
}
"#;
#[cfg(windows)]
fn apply_private_acl(path:&Path,mode:&str)->Result<()>{
    use std::{os::windows::process::CommandExt,process::{Command,Stdio},time::{Duration,Instant}};
    let system=std::env::var_os("SystemRoot").ok_or_else(||anyhow::anyhow!("SystemRoot missing"))?;
    let ps=std::path::PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child=Command::new(ps).args(["-NoLogo","-NoProfile","-NonInteractive","-Command",ACL_SCRIPT])
        .env_remove("PSModulePath").env("TUNNELDECK_ACL_PATH",path).env("TUNNELDECK_ACL_MODE",mode)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).creation_flags(0x08000000).spawn()?;
    let stderr=child.stderr.take().map(|stream|std::thread::spawn(move||{use std::io::Read;let mut data=Vec::new();let _=stream.take(8192).read_to_end(&mut data);String::from_utf8_lossy(&data).into_owned()}));
    let deadline=Instant::now()+Duration::from_secs(60);
    loop{
        if let Some(status)=child.try_wait()?{let detail=stderr.and_then(|t|t.join().ok()).unwrap_or_default();if status.success(){return Ok(());}if status.code()==Some(42){return Err(SharedParent.into());}bail!("Cannot secure app data (private local NTFS directory required): {}",detail.trim().chars().take(1500).collect::<String>());}
        if Instant::now()>=deadline{let _=child.kill();let _=child.wait();bail!("App data ACL operation timed out");}
        std::thread::sleep(Duration::from_millis(25));
    }
}
/// Secure creation before opening the instance lock.
#[cfg(windows)]
pub fn secure_private_directory(path:&Path)->Result<()>{
    local_directory(path)?;apply_private_acl(path,"root")
}
#[cfg(not(windows))]
pub fn secure_private_directory(path:&Path)->Result<()>{std::fs::create_dir_all(path)?;Ok(())}
/// Invoke only after acquiring exclusive ownership of the app data.
#[cfg(windows)]
pub fn secure_private_tree(path:&Path)->Result<()>{
    local_directory(path)?;
    if !path.exists(){return secure_private_directory(path);}
    check_owned_tree(path)?;apply_private_acl(path,"tree")
}
#[cfg(not(windows))]
pub fn secure_private_tree(path:&Path)->Result<()>{secure_private_directory(path)}
#[cfg(all(test,windows))]
mod acl_tests{
 use super::*;
 #[test]fn rejects_shared_parent_without_touching_sibling(){
    use std::{os::windows::process::CommandExt,process::Command};
    let d=tempfile::tempdir().unwrap();let shared=d.path().join("shared");std::fs::create_dir(&shared).unwrap();
    let sibling=d.path().join("sibling");std::fs::write(&sibling,b"unchanged").unwrap();
    let ps=std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let script=r#"$ErrorActionPreference='Stop';$p=$env:TUNNELDECK_TEST_DIR;$acl=[System.IO.Directory]::GetAccessControl($p);$sid=[System.Security.Principal.SecurityIdentifier]::new('S-1-5-11');$rule=[System.Security.AccessControl.FileSystemAccessRule]::new($sid,[System.Security.AccessControl.FileSystemRights]::Modify,[System.Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit',[System.Security.AccessControl.PropagationFlags]::None,[System.Security.AccessControl.AccessControlType]::Allow);$acl.AddAccessRule($rule);[System.IO.Directory]::SetAccessControl($p,$acl)"#;
    assert!(Command::new(ps).args(["-NoProfile","-NonInteractive","-Command",script]).env_remove("PSModulePath").env("TUNNELDECK_TEST_DIR",&shared).creation_flags(0x08000000).status().unwrap().success());
    let data=shared.join("data");assert!(secure_private_directory(&data).is_err());assert!(!data.exists());assert_eq!(std::fs::read(sibling).unwrap(),b"unchanged");
 }
 #[test]fn private_data_roundtrip_and_hardlink_rejected(){
    let temp=tempfile::tempdir().unwrap();let root=temp.path().join("data");
    secure_private_directory(&root).unwrap();let file=root.join("example");std::fs::write(&file,b"fixture").unwrap();
    let lock_path=root.join("instance.lock");let lock=std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&lock_path).unwrap();fs2::FileExt::try_lock_exclusive(&lock).unwrap();
    secure_private_tree(&root).unwrap();assert_eq!(std::fs::read(&file).unwrap(),b"fixture");drop(lock);
    let other=temp.path().join("unrelated");std::fs::hard_link(&file,&other).unwrap();assert!(secure_private_tree(&root).is_err());assert_eq!(std::fs::read(other).unwrap(),b"fixture");
 }
}

#[cfg(windows)]
#[derive(Debug)]
struct SharedParent;
#[cfg(windows)]
impl std::fmt::Display for SharedParent{
 fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("Shared writable or untrusted app directory parent")}
}
#[cfg(windows)]impl std::error::Error for SharedParent{}

#[derive(Debug)]
pub struct StorageLayout{
 pub workspace:PathBuf,
 pub fallback:bool,
 pub legacy_data:bool,
}
impl StorageLayout{pub fn data(&self)->PathBuf{self.workspace.join("data")}}

#[cfg(windows)]
fn workspace_key(portable:&Path)->Result<String>{
 use sha2::{Digest,Sha256};
 use std::os::windows::ffi::OsStrExt;
 let canonical=portable.canonicalize()?;
 let mut digest=Sha256::new();
 for unit in canonical.as_os_str().encode_wide(){digest.update(unit.to_le_bytes());}
 Ok(format!("{:x}",digest.finalize())[..32].to_owned())
}
#[cfg(windows)]
fn present(path:&Path)->Result<bool>{match std::fs::symlink_metadata(path){Ok(_)=>Ok(true),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(false),Err(e)=>Err(e.into())}}
/// A shared executable directory is never a trusted configuration or update destination.
/// Keep private portable layouts; a per-launch-directory fallback is sticky across ACL
/// changes and manual updates, preventing silent switching to stale adjacent data.
#[cfg(windows)]
fn storage_at(portable:&Path,local:&Path)->Result<StorageLayout>{
 use anyhow::Context;
 local_directory(portable)?;
 let base=local.join("TunnelDeck-Data");
 let workspace=base.join(workspace_key(portable)?);
 let legacy=portable.join("data");
 if !present(&workspace)?{
  // Check only the parent before looking at an existing untrusted legacy tree.
  match apply_private_acl(&legacy,"probe").and_then(|_|secure_private_directory(&legacy)){
   Ok(())=>return Ok(StorageLayout{workspace:portable.to_path_buf(),fallback:false,legacy_data:false}),
   Err(e) if e.downcast_ref::<SharedParent>().is_some()=>{},
   Err(e)=>return Err(e),
  }
 }
 secure_private_directory(&base).context("Secure per-user storage base")?;
 secure_private_directory(&workspace).context("Secure per-launch-directory storage")?;
 secure_private_directory(&workspace.join("data")).context("Secure per-user app data")?;
 Ok(StorageLayout{workspace,fallback:true,legacy_data:present(&legacy).unwrap_or(true)})
}
#[cfg(windows)]
pub fn storage_for(portable:&Path)->Result<StorageLayout>{
 let local=std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or_else(||anyhow::anyhow!("LOCALAPPDATA is unavailable"))?;
 storage_at(portable,&local)
}
#[cfg(not(windows))]
pub fn storage_for(portable:&Path)->Result<StorageLayout>{
 secure_private_directory(&portable.join("data"))?;
 Ok(StorageLayout{workspace:portable.to_path_buf(),fallback:false,legacy_data:false})
}
#[cfg(all(test,windows))]
mod storage_tests{
 use super::*;
 fn share(dir:&Path){
  use std::{os::windows::process::CommandExt,process::Command};
  let ps=PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/WindowsPowerShell/v1.0/powershell.exe");
  let script=r#"$ErrorActionPreference='Stop';$p=$env:TUNNELDECK_TEST_DIR;$acl=[System.IO.Directory]::GetAccessControl($p);$sid=[System.Security.Principal.SecurityIdentifier]::new('S-1-5-11');$rule=[System.Security.AccessControl.FileSystemAccessRule]::new($sid,[System.Security.AccessControl.FileSystemRights]::Modify,[System.Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit',[System.Security.AccessControl.PropagationFlags]::None,[System.Security.AccessControl.AccessControlType]::Allow);$acl.AddAccessRule($rule);[System.IO.Directory]::SetAccessControl($p,$acl)"#;
  assert!(Command::new(ps).args(["-NoProfile","-NonInteractive","-Command",script]).env_remove("PSModulePath").env("TUNNELDECK_TEST_DIR",dir).creation_flags(0x08000000).status().unwrap().success());
 }
 #[test]fn shared_launch_uses_sticky_private_storage_without_importing_untrusted_data(){
  let tmp=tempfile::tempdir().unwrap();
  let local=tmp.path().join("local");secure_private_directory(&local).unwrap();
  let app=tmp.path().join("app");secure_private_directory(&app).unwrap();share(&app);
  let legacy=app.join("data");std::fs::create_dir(&legacy).unwrap();std::fs::write(legacy.join("config.json"),b"legacy-untrusted").unwrap();
  let layout=storage_at(&app,&local).unwrap();assert!(layout.fallback&&layout.legacy_data);assert_ne!(layout.data(),legacy);
  assert!(!layout.data().join("config.json").exists());
  use crate::vault::{DpapiVault,SecretProvider};
  let mut config=crate::config::Config::default();config.dark=false;config.save(&layout.data().join("config.json")).unwrap();
  DpapiVault::new(layout.data().join("secrets")).put("fixture",b"private").unwrap();
  let again=storage_at(&app,&local).unwrap();assert_eq!(again.data(),layout.data());
  assert!(!crate::config::Config::load(&again.data().join("config.json")).unwrap().dark);
  assert_eq!(DpapiVault::new(again.data().join("secrets")).get("fixture").unwrap().as_slice(),b"private");
  assert_eq!(std::fs::read(legacy.join("config.json")).unwrap(),b"legacy-untrusted");
  secure_private_directory(&app).unwrap();
  assert_eq!(storage_at(&app,&local).unwrap().data(),layout.data());
  let other=tmp.path().join("other");secure_private_directory(&other).unwrap();share(&other);
  let separate=storage_at(&other,&local).unwrap();assert_ne!(separate.data(),layout.data());assert!(separate.fallback&&!separate.legacy_data);assert!(!other.join("data").exists());
 }
 #[test]fn private_launch_preserves_existing_layout(){
  let tmp=tempfile::tempdir().unwrap();let app=tmp.path().join("app");secure_private_directory(&app).unwrap();
  let layout=storage_at(&app,tmp.path()).unwrap();assert!(!layout.fallback);assert_eq!(layout.data(),app.join("data"));
 }
}

pub fn browser_executable(path:&Path)->bool{
 path.is_absolute()&&crate::sessions::plain_file(path)&&path.file_name().and_then(|n|n.to_str()).is_some_and(|n|["browseros.exe","browseros-neo.exe","browseros_neo.exe","browserclaw.exe"].iter().any(|v|n.eq_ignore_ascii_case(v)))
}
#[cfg(windows)]
fn with_browser_processes<T>(path:&Path,terminate:bool,mut visit:impl FnMut(u32,windows_sys::Win32::Foundation::HANDLE)->Result<T>)->Result<Vec<T>>{
 use anyhow::Context;
 use windows_sys::Win32::{Foundation::{CloseHandle,HANDLE,INVALID_HANDLE_VALUE},System::{RemoteDesktop::ProcessIdToSessionId,Diagnostics::ToolHelp::{CreateToolhelp32Snapshot,Process32FirstW,Process32NextW,PROCESSENTRY32W,TH32CS_SNAPPROCESS},Threading::{OpenProcess,QueryFullProcessImageNameW,GetCurrentProcessId,PROCESS_QUERY_LIMITED_INFORMATION,PROCESS_TERMINATE}}};
 use std::os::windows::ffi::OsStringExt;
 struct Handle(HANDLE);impl Drop for Handle{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
 if !browser_executable(path){bail!("BrowserOS executable not found");}
 let canonical=path.canonicalize()?.to_string_lossy().to_lowercase();
 let raw=unsafe{CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0)};if raw==INVALID_HANDLE_VALUE{bail!("Process inventory unavailable");}let snapshot=Handle(raw);
 let mut info:PROCESSENTRY32W=unsafe{std::mem::zeroed()};info.dwSize=std::mem::size_of::<PROCESSENTRY32W>() as u32;
 if unsafe{Process32FirstW(snapshot.0,&mut info)}==0{bail!("Process inventory unavailable");}
 let wanted=path.file_name().context("Missing browser executable name")?.to_string_lossy().to_string();
 let mut session=0u32;if unsafe{ProcessIdToSessionId(GetCurrentProcessId(),&mut session)}==0{bail!("Current Windows session unavailable");}
 let mut out=Vec::new();loop{
  let name=String::from_utf16_lossy(&info.szExeFile[..info.szExeFile.iter().position(|v|*v==0).unwrap_or(info.szExeFile.len())]);
  let mut candidate_session=0u32;if name.eq_ignore_ascii_case(&wanted)&&unsafe{ProcessIdToSessionId(info.th32ProcessID,&mut candidate_session)}!=0&&candidate_session==session{
   let access=PROCESS_QUERY_LIMITED_INFORMATION|if terminate{PROCESS_TERMINATE}else{0};
   let handle=unsafe{OpenProcess(access,0,info.th32ProcessID)};
   if !handle.is_null(){let handle=Handle(handle);let mut buffer=vec![0u16;32768];let mut len=buffer.len() as u32;
    if unsafe{QueryFullProcessImageNameW(handle.0,0,buffer.as_mut_ptr(),&mut len)}!=0{
     let image=PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len as usize]));
     if image.canonicalize().ok().is_some_and(|p|p.to_string_lossy().to_lowercase()==canonical){out.push(visit(info.th32ProcessID,handle.0)?);}
    }
   }
  }
  if unsafe{Process32NextW(snapshot.0,&mut info)}==0{break;}
 }Ok(out)
}
pub fn browser_pids(path:&Path)->Result<Vec<u32>>{
 #[cfg(windows)]{with_browser_processes(path,false,|pid,_|Ok(pid))}
 #[cfg(not(windows))]{let _=path;bail!("BrowserOS process tracking is available only on Windows")}
}
/// Called only after explicit restart or opted-in pair stop. The same opened
/// process handle is checked and terminated, avoiding PID-reuse or name-only kills.
pub fn stop_browser(path:&Path)->Result<()>{
 #[cfg(windows)]{
  use windows_sys::Win32::System::Threading::TerminateProcess;
  with_browser_processes(path,true,|_,handle|{if unsafe{TerminateProcess(handle,0)}==0{bail!("BrowserOS process could not be stopped");}Ok(())})?;
  for _ in 0..15{if browser_pids(path)?.is_empty(){return Ok(());}std::thread::sleep(std::time::Duration::from_millis(200));}
  bail!("BrowserOS is still running; close it manually");
 }
 #[cfg(not(windows))]{let _=path;bail!("BrowserOS process tracking is available only on Windows")}
}
pub fn launch_browser(path:&Path)->Result<()>{
 if !browser_executable(path){bail!("Select the installed BrowserOS executable");}
 if !browser_pids(path)?.is_empty(){return Ok(());}
 std::process::Command::new(path).spawn()?;Ok(())
}

#[cfg(windows)]
pub fn pick_directory(owner:usize)->Result<Option<PathBuf>>{
 use std::os::windows::ffi::OsStringExt;
 use windows_sys::Win32::{System::Com::{CoInitializeEx,CoUninitialize,CoTaskMemFree,COINIT_APARTMENTTHREADED},UI::Shell::{BROWSEINFOW,SHBrowseForFolderW,SHGetPathFromIDListW,BIF_RETURNONLYFSDIRS,BIF_NEWDIALOGSTYLE}};
 let hr=unsafe{CoInitializeEx(std::ptr::null(),COINIT_APARTMENTTHREADED as u32)};anyhow::ensure!(hr>=0,"Windows folder picker COM initialization failed");
 struct Apartment;impl Drop for Apartment{fn drop(&mut self){unsafe{CoUninitialize();}}}let _apartment=Apartment;
 let mut display=vec![0u16;32768];let mut path=vec![0u16;32768];
 let mut info:BROWSEINFOW=unsafe{std::mem::zeroed()};info.hwndOwner=owner as _;info.pszDisplayName=display.as_mut_ptr();info.ulFlags=BIF_RETURNONLYFSDIRS|BIF_NEWDIALOGSTYLE;
 let pidl=unsafe{SHBrowseForFolderW(&info)};if pidl.is_null(){return Ok(None);}
 let ok=unsafe{let ok=SHGetPathFromIDListW(pidl,path.as_mut_ptr());CoTaskMemFree(pidl.cast());ok};
 anyhow::ensure!(ok!=0,"Choose a filesystem directory, not a virtual folder");
 let end=path.iter().position(|v|*v==0).context("Invalid directory path")?;
 let dir=PathBuf::from(std::ffi::OsString::from_wide(&path[..end]));anyhow::ensure!(dir.is_absolute()&&crate::sessions::plain_directory(&dir),"Choose an existing filesystem directory");Ok(Some(dir))
}
#[cfg(windows)]
pub fn pick_executable(owner:usize)->Result<Option<PathBuf>>{pick_local_file(owner,"exe")}
#[cfg(windows)]
pub fn pick_archive(owner:usize)->Result<Option<PathBuf>>{pick_local_file(owner,"zip")}
#[cfg(windows)]
pub fn pick_script(owner:usize)->Result<Option<PathBuf>>{pick_local_file(owner,"js")}
#[cfg(windows)]
fn pick_local_file(owner:usize,kind:&str)->Result<Option<PathBuf>>{
 use std::os::windows::ffi::OsStringExt;
 use windows_sys::Win32::UI::Controls::Dialogs::{OPENFILENAMEW,GetOpenFileNameW,CommDlgExtendedError,OFN_EXPLORER,OFN_FILEMUSTEXIST,OFN_PATHMUSTEXIST,OFN_NOCHANGEDIR};
 let filter:Vec<u16>=(match kind{"zip"=>"ZIP archive (*.zip)\0*.zip\0\0","js"=>"JavaScript entry point (*.js;*.mjs;*.cjs)\0*.js;*.mjs;*.cjs\0\0",_=>"Executable (*.exe)\0*.exe\0\0"}).encode_utf16().collect();
 let mut buffer=vec![0u16;32768];
 let mut data:OPENFILENAMEW=unsafe{std::mem::zeroed()};
 data.lStructSize=std::mem::size_of::<OPENFILENAMEW>() as u32;data.hwndOwner=owner as _;data.lpstrFilter=filter.as_ptr();data.lpstrFile=buffer.as_mut_ptr();data.nMaxFile=buffer.len() as u32;data.Flags=OFN_EXPLORER|OFN_FILEMUSTEXIST|OFN_PATHMUSTEXIST|OFN_NOCHANGEDIR;
 if unsafe{GetOpenFileNameW(&mut data)}==0{let code=unsafe{CommDlgExtendedError()};if code==0{return Ok(None);}bail!("Windows file picker error: {code}");}
 let end=buffer.iter().position(|v|*v==0).context("Invalid file path")?;
 let path=PathBuf::from(std::ffi::OsString::from_wide(&buffer[..end]));if kind=="zip"{anyhow::ensure!(path.is_absolute()&&crate::sessions::plain_file(&path)&&path.extension().is_some_and(|v|v.eq_ignore_ascii_case("zip")),"Choose a regular local ZIP archive");Ok(Some(path.canonicalize()?))}else if kind=="js"{anyhow::ensure!(path.is_absolute()&&crate::sessions::plain_file(&path)&&path.extension().is_some_and(|v|["js","mjs","cjs"].iter().any(|e|v.eq_ignore_ascii_case(e))),"Choose a regular local JavaScript file");Ok(Some(path.canonicalize()?))}else{Ok(Some(validate_provider_executable("custom",&path)?))}
}
pub fn validate_provider_executable(kind:&str,path:&Path)->Result<PathBuf>{
 if !path.is_absolute()||!crate::sessions::plain_file(path){bail!("Choose an existing executable at an absolute path");}
 let name=path.file_name().and_then(|v|v.to_str()).unwrap_or_default().to_ascii_lowercase();
 let accepted=match kind{"open_ai"=>name=="tunnel-client.exe","cloudflare"=>matches!(name.as_str(),"cloudflared.exe"|"cloudflared-windows-amd64.exe"|"cloudflared-windows-386.exe"),"ngrok"=>name=="ngrok.exe","custom"=>name.ends_with(".exe"),_=>false};
 if !accepted{bail!("Executable name does not match the selected client");}Ok(path.canonicalize()?)
}
#[cfg(test)]#[test]fn provider_executable_must_match_known_client(){let d=tempfile::tempdir().unwrap();let path=d.path().join("ngrok.exe");std::fs::write(&path,b"fixture").unwrap();assert!(validate_provider_executable("ngrok",&path).is_ok());assert!(validate_provider_executable("cloudflare",&path).is_err());assert!(validate_provider_executable("custom",&path).is_ok());}

pub async fn provider_version(kind:&str,path:&Path)->Result<String>{let binary=validate_provider_executable(kind,path)?;if kind=="custom"{bail!("Custom client version command is not assumed");}let mut cmd=tokio::process::Command::new(binary);cmd.arg(if kind=="ngrok"{"version"}else{"--version"});let out=crate::tunnel::bounded_output(cmd,4096,std::time::Duration::from_secs(8)).await?;anyhow::ensure!(out.status.success(),"Client version command failed");let raw=String::from_utf8_lossy(&out.stdout);let fallback=String::from_utf8_lossy(&out.stderr);let version=if raw.trim().is_empty(){fallback.trim()}else{raw.trim()};Ok(version.split_whitespace().find_map(|s|semver::Version::parse(s.trim_start_matches('v')).ok()).context("Client did not report a recognizable version")?.to_string())}
