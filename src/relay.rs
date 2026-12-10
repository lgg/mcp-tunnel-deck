//! Durable, single-worker queue primitives. Transport and browser dispatch are not enabled yet.
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::path::Path;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Job { pub id: String, pub request_key: String, pub kind: String, pub target: String, pub due: i64, pub expires: i64, pub status: String }
pub struct Queue { db: Connection }
impl Queue {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,request_key TEXT UNIQUE NOT NULL,kind TEXT NOT NULL,target TEXT NOT NULL,due INTEGER NOT NULL,expires INTEGER NOT NULL,status TEXT NOT NULL,delay INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value INTEGER NOT NULL); INSERT OR IGNORE INTO settings VALUES('paused',0); CREATE INDEX IF NOT EXISTS job_due ON jobs(status,due);")?;
        Ok(Self { db })
    }
    pub fn paused(&self) -> Result<bool> { Ok(self.db.query_row("SELECT value FROM settings WHERE key='paused'", [], |r| r.get::<_,i64>(0))? != 0) }
    pub fn set_paused(&self, paused: bool) -> Result<()> { self.db.execute("UPDATE settings SET value=?1 WHERE key='paused'", [if paused { 1_i64 } else { 0_i64 }])?; Ok(()) }
    pub fn schedule(&mut self, kind: &str, target: &str, key: &str, delay: i64, now: i64) -> Result<Job> {
        if !matches!(kind, "probe" | "chat") || !(5..=86400).contains(&delay) || key.is_empty() || key.len() > 128 || target.len() > 100 || (kind == "chat" && target.is_empty()) { bail!("Invalid scheduling request"); }
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some((existing, old_delay)) = tx.query_row("SELECT id,request_key,kind,target,due,expires,status,delay FROM jobs WHERE request_key=?1", [key], |r| Ok((read_job(r)?, r.get::<_,i64>(7)?))).optional()? {
            if existing.kind != kind || existing.target != target || old_delay != delay { bail!("Request key already used for a different operation"); }
            return Ok(existing);
        }
        if tx.query_row("SELECT value FROM settings WHERE key='paused'", [], |r| r.get::<_,i64>(0))? != 0 { bail!("Queue is paused"); }
        let count: i64 = tx.query_row("SELECT count(*) FROM jobs WHERE status IN ('pending','active','uncertain')", [], |r| r.get(0))?;
        if count >= 100 { bail!("Queue capacity reached"); }
        if kind == "chat" {
            let conflicts: i64 = tx.query_row("SELECT count(*) FROM jobs WHERE kind='chat' AND target=?1 AND status IN ('pending','active','uncertain')",[target],|r|r.get(0))?;
            if conflicts > 0 { bail!("Target already has an outstanding job"); }
        }
        let due = now.checked_add(delay).context("Invalid clock")?;
        let expires = due.checked_add(900).context("Invalid deadline")?;
        let job = Job { id: uuid::Uuid::new_v4().to_string(), request_key: key.into(), kind: kind.into(), target: target.into(), due, expires, status: "pending".into() };
        tx.execute("INSERT INTO jobs VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",params![job.id,job.request_key,job.kind,job.target,job.due,job.expires,job.status,delay])?;
        tx.commit()?; Ok(job)
    }
    pub fn recover(&self) -> Result<usize> { Ok(self.db.execute("UPDATE jobs SET status='uncertain' WHERE status='active'", [])?) }
    pub fn claim(&mut self, now: i64) -> Result<Option<Job>> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("UPDATE jobs SET status='expired' WHERE status='pending' AND expires<=?1",[now])?;
        if tx.query_row("SELECT value FROM settings WHERE key='paused'", [], |r| r.get::<_,i64>(0))? != 0 || tx.query_row("SELECT count(*) FROM jobs WHERE status='active'", [], |r| r.get::<_,i64>(0))? != 0 { tx.commit()?; return Ok(None); }
        let job = tx.query_row("SELECT id,request_key,kind,target,due,expires,status FROM jobs WHERE status='pending' AND due<=?1 ORDER BY due,id LIMIT 1",[now],read_job).optional()?;
        let job = if let Some(mut j) = job { tx.execute("UPDATE jobs SET status='active' WHERE id=?1",[&j.id])?; j.status = "active".into(); Some(j) } else { None };
        tx.commit()?; Ok(job)
    }
    pub fn finish(&self, id: &str, status: &str) -> Result<bool> {
        if !matches!(status,"succeeded"|"dry_run"|"failed"|"blocked"|"uncertain") { bail!("Invalid terminal status"); }
        Ok(self.db.execute("UPDATE jobs SET status=?1 WHERE id=?2 AND status='active'",params![status,id])? == 1)
    }
    pub fn cancel(&self, id: &str) -> Result<bool> { Ok(self.db.execute("UPDATE jobs SET status='cancelled' WHERE id=?1 AND status='pending'",[id])? == 1) }
    pub fn resolve(&self, id: &str) -> Result<bool> { Ok(self.db.execute("UPDATE jobs SET status='resolved' WHERE id=?1 AND status='uncertain'",[id])? == 1) }
    pub fn get(&self, id: &str) -> Result<Option<Job>> { Ok(self.db.query_row("SELECT id,request_key,kind,target,due,expires,status FROM jobs WHERE id=?1",[id],read_job).optional()?) }
    pub fn list(&self, limit: u32) -> Result<Vec<Job>> {
        let mut stmt = self.db.prepare("SELECT id,request_key,kind,target,due,expires,status FROM jobs ORDER BY due DESC,id LIMIT ?1")?;
        let rows = stmt.query_map([limit.min(100)],read_job)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}
fn read_job(r: &rusqlite::Row<'_>) -> rusqlite::Result<Job> {
    Ok(Job { id:r.get(0)?,request_key:r.get(1)?,kind:r.get(2)?,target:r.get(3)?,due:r.get(4)?,expires:r.get(5)?,status:r.get(6)? })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn durable_idempotency_and_uncertain_recovery() {
        let d=tempfile::tempdir().unwrap(); let p=d.path().join("queue.sqlite3");
        let mut q=Queue::open(&p).unwrap();
        let j=q.schedule("chat","test","unique",10,100).unwrap();
        assert_eq!(j,q.schedule("chat","test","unique",10,101).unwrap());
        assert!(q.schedule("chat","test","unique",11,101).is_err());
        assert!(q.claim(109).unwrap().is_none());
        assert_eq!(q.claim(110).unwrap().unwrap().id,j.id);
        drop(q); let mut q=Queue::open(&p).unwrap();
        assert_eq!(q.recover().unwrap(),1);
        assert!(q.claim(111).unwrap().is_none());
        assert!(q.schedule("chat","test","next",10,111).is_err());
        assert!(q.resolve(&j.id).unwrap());
    }
    #[test] fn pause_cancel_and_expiry() {
        let d=tempfile::tempdir().unwrap(); let mut q=Queue::open(&d.path().join("q")).unwrap();
        let j=q.schedule("probe","","key",5,100).unwrap();
        q.set_paused(true).unwrap(); assert!(q.claim(105).unwrap().is_none());
        assert!(q.schedule("probe","","new",5,100).is_err());
        assert!(q.cancel(&j.id).unwrap()); q.set_paused(false).unwrap();
        let j=q.schedule("probe","","new",5,100).unwrap();
        assert!(q.claim(1005).unwrap().is_none()); assert_eq!(q.get(&j.id).unwrap().unwrap().status,"expired");
    }
}
