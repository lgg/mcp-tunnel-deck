//! Platform integration stays behind this boundary. Windows startup is explicitly opt-in.
use anyhow::{bail,Result};
use std::path::Path;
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
