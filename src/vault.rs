use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;
pub trait SecretProvider: Send + Sync {
    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>>;
    fn put(&self, id: &str, value: &[u8]) -> Result<()>;
}
pub struct DpapiVault { root: PathBuf }
impl DpapiVault {
    pub fn new(root: impl AsRef<Path>) -> Self { Self { root: root.as_ref().to_owned() } }
    fn path(&self, id: &str) -> Result<PathBuf> {
        if id.is_empty() || id.len() > 100 || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { bail!("Invalid secret ID"); }
        Ok(self.root.join(format!("{id}.enc")))
    }
}
impl SecretProvider for DpapiVault {
    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> { crypt(&std::fs::read(self.path(id)?)?, false) }
    fn put(&self, id: &str, value: &[u8]) -> Result<()> {
        if value.is_empty() || value.len() > 65536 { bail!("Invalid secret size"); }
        crate::config::atomic_write(&self.path(id)?, &crypt(value, true)?)
    }
}
#[cfg(not(windows))]
fn crypt(_: &[u8], _: bool) -> Result<Zeroizing<Vec<u8>>> { bail!("DPAPI is only available on Windows") }
#[cfg(windows)]
fn crypt(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN}};
    use std::ptr::{null, null_mut};
    let mut source = Zeroizing::new(input.to_vec());
    let blob = CRYPT_INTEGER_BLOB { cbData: source.len().try_into()?, pbData: source.as_mut_ptr() };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // Windows allocates the result; copy into zeroizing storage and free it.
    unsafe {
        let ok = if protect { CryptProtectData(&blob, null(), null(), null_mut(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
                 else { CryptUnprotectData(&blob, null_mut(), null(), null_mut(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) };
        if ok == 0 { return Err(std::io::Error::last_os_error().into()); }
        if out.pbData.is_null() || out.cbData == 0 { if !out.pbData.is_null() { LocalFree(out.pbData.cast()); } bail!("Empty DPAPI output"); }
        let result = Zeroizing::new(std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec());
        for i in 0..out.cbData as usize { std::ptr::write_volatile(out.pbData.add(i), 0); }
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn rejects_path_traversal() { assert!(DpapiVault::new(".").path("../secret").is_err()); }
    #[cfg(windows)]
    #[test] fn dpapi_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let v = DpapiVault::new(d.path());
        v.put("test", b"secret").unwrap();
        assert_eq!(&v.get("test").unwrap()[..], b"secret");
        assert_ne!(std::fs::read(d.path().join("test.enc")).unwrap(), b"secret");
    }
}
