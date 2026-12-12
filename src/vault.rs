use anyhow::{bail, Result};
use std::{path::{Path, PathBuf},io::Read};
use zeroize::Zeroizing;
pub trait SecretProvider: Send + Sync {
    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>>;
    fn put(&self, id: &str, value: &[u8]) -> Result<()>;
}
pub struct DpapiVault { root: PathBuf }
impl DpapiVault {
    pub fn new(root: impl AsRef<Path>) -> Self { Self { root: root.as_ref().to_owned() } }
    /// Stage a new credential pair under unique references, without mutating a saved binding.
    pub fn put_tunnel_pair(&self,id:&[u8],key:&[u8])->Result<(String,String)>{
        if id.is_empty()||key.is_empty()||id.len()>65536||key.len()>65536{bail!("Invalid tunnel credential size");}
        let nonce=uuid::Uuid::new_v4().simple().to_string();
        let id_ref=format!("openai-{nonce}-id");let key_ref=format!("openai-{nonce}-key");
        self.put(&id_ref,id)?;
        if let Err(error)=self.put(&key_ref,key){
            if let Ok(path)=self.path(&id_ref){if crate::sessions::plain_file(&path){let _=std::fs::remove_file(path);}}
            return Err(error);
        }
        Ok((id_ref,key_ref))
    }
    fn path(&self, id: &str) -> Result<PathBuf> {
        if id.is_empty() || id.len() > 100 || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { bail!("Invalid secret ID"); }
        if self.root.exists()&&!crate::sessions::plain_directory(&self.root){bail!("Invalid vault directory");}
        Ok(self.root.join(format!("{id}.enc")))
    }
}
impl SecretProvider for DpapiVault {
    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> {
        let path=self.path(id)?;if !crate::sessions::plain_file(&path){bail!("Secret unavailable or invalid vault file");}
        let mut bytes=Zeroizing::new(Vec::new());std::fs::File::open(path)?.take(262145).read_to_end(&mut bytes)?;
        if bytes.is_empty()||bytes.len()>262144{bail!("Invalid encrypted secret size");}let result=crypt(&bytes,false)?;if result.len()>65536{bail!("Invalid decrypted secret size");}Ok(result)
    }
    fn put(&self, id: &str, value: &[u8]) -> Result<()> {
        if value.is_empty() || value.len() > 65536 { bail!("Invalid secret size"); }
        let path=self.path(id)?;if path.exists()&&!crate::sessions::plain_file(&path){bail!("Invalid vault file");}
        #[cfg(windows)]crate::platform::secure_private_tree(&self.root)?;
        crate::config::atomic_write(&path, &crypt(value, true)?)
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
    #[test] fn rejects_oversized_and_non_file_vault_entries(){let d=tempfile::tempdir().unwrap();let vault=DpapiVault::new(d.path());std::fs::write(d.path().join("large.enc"),vec![0;262145]).unwrap();assert!(vault.get("large").is_err());std::fs::create_dir(d.path().join("directory.enc")).unwrap();assert!(vault.get("directory").is_err());assert!(vault.put("directory",b"fixture").is_err());}
    #[cfg(windows)]
    #[test] fn tunnel_pair_does_not_overwrite_existing_credentials(){
        let d=tempfile::tempdir().unwrap();let v=DpapiVault::new(d.path());
        let (a,b)=v.put_tunnel_pair(b"id-one",b"key-one").unwrap();
        let (c,e)=v.put_tunnel_pair(b"id-two",b"key-two").unwrap();
        assert_ne!(a,c);assert_ne!(b,e);assert_eq!(&v.get(&a).unwrap()[..],b"id-one");assert_eq!(&v.get(&b).unwrap()[..],b"key-one");assert_eq!(&v.get(&e).unwrap()[..],b"key-two");
        let before=std::fs::read_dir(d.path()).unwrap().count();assert!(v.put_tunnel_pair(b"id",b"").is_err());assert_eq!(std::fs::read_dir(d.path()).unwrap().count(),before);
    }
    #[cfg(windows)]
    #[test] fn dpapi_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let v = DpapiVault::new(d.path());
        v.put("test", b"secret").unwrap();
        assert_eq!(&v.get("test").unwrap()[..], b"secret");
        assert_ne!(std::fs::read(d.path().join("test.enc")).unwrap(), b"secret");
    }
}
