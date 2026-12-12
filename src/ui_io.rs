//! Coalesced best-effort geometry persistence; never wait for filesystem I/O on a UI thread.
use std::{path::PathBuf,sync::{Arc,Mutex,mpsc}};
pub struct LatestWriter{pending:Arc<Mutex<Option<Vec<u8>>>>,wake:mpsc::SyncSender<()>}
impl LatestWriter{
 pub fn start(path:PathBuf)->std::io::Result<Self>{
  let pending=Arc::new(Mutex::new(None::<Vec<u8>>));let data=pending.clone();let(wake,rx)=mpsc::sync_channel::<()>(1);
  std::thread::Builder::new().name("tunneldeck-ui-geometry".into()).spawn(move||{while rx.recv().is_ok(){let bytes=data.lock().ok().and_then(|mut slot|slot.take());if let Some(bytes)=bytes{let _=mcp_tunnel_deck::config::atomic_write(&path,&bytes);}}})?;
  Ok(Self{pending,wake})
 }
 pub fn submit(&self,bytes:Vec<u8>){if let Ok(mut slot)=self.pending.try_lock(){*slot=Some(bytes);let _=self.wake.try_send(());}}
}
#[cfg(test)]mod tests{use super::*;#[test]fn writer_persists_latest_geometry(){let d=tempfile::tempdir().unwrap();let p=d.path().join("geometry.json");let w=LatestWriter::start(p.clone()).unwrap();let start=std::time::Instant::now();loop{w.submit(b"[12,34]".to_vec());if std::fs::read(&p).ok().as_deref()==Some(b"[12,34]".as_slice()){break;}assert!(start.elapsed()<std::time::Duration::from_secs(3));std::thread::sleep(std::time::Duration::from_millis(10));}}}
