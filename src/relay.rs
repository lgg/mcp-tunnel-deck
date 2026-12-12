//! Durable one-shot queue. No message bodies or full chat URLs are stored here.
use anyhow::{bail,Context,Result};
use rusqlite::{params,Connection,OptionalExtension,TransactionBehavior};
use serde::{Deserialize,Serialize};
use std::path::Path;
const COLS:&str="id,request_key,kind,target,delay,status,created,due,expires,attempts,updated,detail";
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub struct Job{pub id:String,pub request_key:String,pub kind:String,pub target:String,pub delay:i64,pub status:String,pub created:i64,pub due:i64,pub expires:i64,pub attempts:i64,pub updated:i64,pub detail:String}
#[derive(Clone,Debug)]pub struct Claimed{pub job:Job,pub fingerprint:String}
pub struct Queue{db:Connection}
pub fn now()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d|d.as_secs() as i64).unwrap_or(0)}
impl Queue{
    pub fn open(path:&Path)->Result<Self>{
        let db=Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,request_key TEXT UNIQUE NOT NULL,kind TEXT NOT NULL,target TEXT NOT NULL,fingerprint TEXT NOT NULL,delay INTEGER NOT NULL,status TEXT NOT NULL,created INTEGER NOT NULL,due INTEGER NOT NULL,expires INTEGER NOT NULL,attempts INTEGER NOT NULL DEFAULT 0,updated INTEGER NOT NULL,detail TEXT NOT NULL DEFAULT ''); CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value INTEGER NOT NULL); INSERT OR IGNORE INTO settings VALUES('paused',0); CREATE INDEX IF NOT EXISTS job_due ON jobs(status,due);")?;
        Ok(Self{db})
    }
    pub(crate) fn open_read_only(path:&Path)->Result<Self>{let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;db.busy_timeout(std::time::Duration::from_millis(100))?;Ok(Self{db})}
    pub fn paused(&self)->Result<bool>{Ok(self.db.query_row("SELECT value FROM settings WHERE key='paused'",[],|r|r.get::<_,i64>(0))?!=0)}
    pub fn set_paused(&self,paused:bool)->Result<()>{self.db.execute("UPDATE settings SET value=?1 WHERE key='paused'",[if paused{1_i64}else{0_i64}])?;Ok(())}
    pub fn schedule(&mut self,kind:&str,target:&str,fingerprint:&str,key:&str,delay:i64,max_per_day:u32,now:i64)->Result<Job>{
        if !matches!(kind,"probe"|"chat")||!(5..=86400).contains(&delay)||key.is_empty()||key.len()>96||!key.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'_'|b':'|b'-'))||target.len()>48||(kind=="chat"&&(target.is_empty()||!(1..=20).contains(&max_per_day))){bail!("Invalid scheduling request");}
        let tx=self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some((existing,old_fp))=tx.query_row(&format!("SELECT {COLS},fingerprint FROM jobs WHERE request_key=?1"),[key],|r|Ok((read_job(r)?,r.get::<_,String>(12)?))).optional()?{
            if existing.kind!=kind||existing.target!=target||existing.delay!=delay||old_fp!=fingerprint{bail!("Request key already used for a different operation");}
            return Ok(existing);
        }
        if tx.query_row("SELECT value FROM settings WHERE key='paused'",[],|r|r.get::<_,i64>(0))?!=0{bail!("Queue is paused; resume locally");}
        let count:i64=tx.query_row("SELECT count(*) FROM jobs WHERE status IN ('pending','running')",[],|r|r.get(0))?;
        if count>=100{bail!("Queue capacity reached");}
        if kind=="chat"{
            let conflicts:i64=tx.query_row("SELECT count(*) FROM jobs WHERE kind='chat' AND target=?1 AND status IN ('pending','running','uncertain')",[target],|r|r.get(0))?;
            if conflicts>0{bail!("Target already has an outstanding job");}
            let daily:i64=tx.query_row("SELECT count(*) FROM jobs WHERE kind='chat' AND target=?1 AND created>?2",params![target,now.saturating_sub(86400)],|r|r.get(0))?;
            if daily>=i64::from(max_per_day){bail!("Target daily budget reached");}
        }
        let due=now.checked_add(delay).context("Invalid clock")?;let expires=due.checked_add(900).context("Invalid deadline")?;
        let job=Job{id:uuid::Uuid::new_v4().to_string(),request_key:key.into(),kind:kind.into(),target:target.into(),delay,status:"pending".into(),created:now,due,expires,attempts:0,updated:now,detail:String::new()};
        tx.execute("INSERT INTO jobs(id,request_key,kind,target,fingerprint,delay,status,created,due,expires,attempts,updated,detail) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",params![job.id,job.request_key,job.kind,job.target,fingerprint,job.delay,job.status,job.created,job.due,job.expires,job.attempts,job.updated,job.detail])?;
        tx.commit()?;Ok(job)
    }
    pub fn recover(&self)->Result<usize>{Ok(self.db.execute("UPDATE jobs SET status='uncertain',detail='interrupted_dispatch',updated=?1 WHERE status='running'",[now()])?)}
    pub fn claim(&mut self,now:i64)->Result<Option<Claimed>>{
        let tx=self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("UPDATE jobs SET status='expired',detail='deadline_passed',updated=?1 WHERE status='pending' AND expires<=?1",[now])?;
        if tx.query_row("SELECT value FROM settings WHERE key='paused'",[],|r|r.get::<_,i64>(0))?!=0||tx.query_row("SELECT count(*) FROM jobs WHERE status='running'",[],|r|r.get::<_,i64>(0))?!=0{tx.commit()?;return Ok(None);}
        let result=tx.query_row(&format!("SELECT {COLS},fingerprint FROM jobs WHERE status='pending' AND due<=?1 ORDER BY due,created LIMIT 1"),[now],|r|Ok(Claimed{job:read_job(r)?,fingerprint:r.get(12)?})).optional()?;
        let result=if let Some(mut item)=result{tx.execute("UPDATE jobs SET status='running',attempts=attempts+1,updated=?1 WHERE id=?2",params![now,item.job.id])?;item.job.status="running".into();item.job.attempts+=1;item.job.updated=now;Some(item)}else{None};
        tx.commit()?;Ok(result)
    }
    pub fn finish(&mut self,id:&str,status:&str,detail:&str,now:i64)->Result<bool>{
        if !matches!(status,"retry"|"succeeded"|"dry_run"|"failed"|"blocked"|"uncertain"){bail!("Invalid dispatch status");}
        let tx=self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row=tx.query_row("SELECT due,expires,attempts FROM jobs WHERE id=?1 AND status='running'",[id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))).optional()?;
        let Some((mut due,expires,attempts))=row else{return Ok(false);};
        let(mut status,mut detail)=(status.to_owned(),detail.to_owned());
        if status=="retry"{due=now.saturating_add((30*attempts).min(120));if attempts>=5||due>=expires{status="blocked".into();detail=format!("retry_budget_exhausted:{detail}");}else{status="pending".into();}}
        tx.execute("UPDATE jobs SET status=?1,detail=?2,due=?3,updated=?4 WHERE id=?5",params![status,detail,due,now,id])?;tx.commit()?;Ok(true)
    }
    pub fn cancel(&self,id:&str)->Result<Job>{
        self.db.execute("UPDATE jobs SET status='cancelled',detail='cancelled_by_operator',updated=?1 WHERE id=?2 AND status='pending'",params![now(),id])?;
        let j=self.get(id)?.context("Unknown job ID")?;if j.status!="cancelled"{bail!("Only pending jobs can be cancelled");}Ok(j)
    }
    pub fn resolve(&self,id:&str)->Result<bool>{Ok(self.db.execute("UPDATE jobs SET status='resolved',detail='uncertainty_acknowledged_locally',updated=?1 WHERE id=?2 AND status='uncertain'",params![now(),id])?==1)}
    pub fn get(&self,id:&str)->Result<Option<Job>>{Ok(self.db.query_row(&format!("SELECT {COLS} FROM jobs WHERE id=?1"),[id],read_job).optional()?)}
    pub(crate) fn has_running(&self)->Result<bool>{Ok(self.db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE status='running')",[],|r|r.get::<_,i64>(0))?!=0)}
    pub fn list(&self,limit:u32)->Result<Vec<Job>>{if !(1..=100).contains(&limit){bail!("Limit must be 1–100");}let mut s=self.db.prepare(&format!("SELECT {COLS} FROM jobs ORDER BY CASE status WHEN 'running' THEN 0 WHEN 'pending' THEN 1 WHEN 'uncertain' THEN 2 ELSE 3 END,created DESC,id LIMIT ?1"))?;let rows=s.query_map([limit],read_job)?;Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)}
}
fn read_job(r:&rusqlite::Row<'_>)->rusqlite::Result<Job>{Ok(Job{id:r.get(0)?,request_key:r.get(1)?,kind:r.get(2)?,target:r.get(3)?,delay:r.get(4)?,status:r.get(5)?,created:r.get(6)?,due:r.get(7)?,expires:r.get(8)?,attempts:r.get(9)?,updated:r.get(10)?,detail:r.get(11)?})}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn durable_idempotency_and_uncertain_recovery(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("relay.sqlite3");let mut q=Queue::open(&p).unwrap();
        let j=q.schedule("chat","test","fp","unique",10,5,100).unwrap();
        assert_eq!(j,q.schedule("chat","test","fp","unique",10,5,101).unwrap());
        assert!(q.schedule("chat","test","other","unique",10,5,101).is_err());
        assert!(q.claim(109).unwrap().is_none());assert_eq!(q.claim(110).unwrap().unwrap().job.id,j.id);
        drop(q);let mut q=Queue::open(&p).unwrap();assert_eq!(q.recover().unwrap(),1);assert!(q.claim(111).unwrap().is_none());assert!(q.schedule("chat","test","fp","next",10,5,111).is_err());assert!(q.resolve(&j.id).unwrap());
    }
    #[test]fn pause_cancel_expiry_and_budget(){
        let d=tempfile::tempdir().unwrap();let mut q=Queue::open(&d.path().join("q")).unwrap();
        let j=q.schedule("chat","test","fp","key",5,1,100).unwrap();q.set_paused(true).unwrap();assert!(q.claim(105).unwrap().is_none());assert!(q.schedule("probe","","","new",5,5,100).is_err());assert_eq!(q.cancel(&j.id).unwrap().status,"cancelled");q.set_paused(false).unwrap();assert!(q.schedule("chat","test","fp","new",5,1,100).is_err());
        let j=q.schedule("probe","","","new",5,5,100).unwrap();assert!(q.claim(1005).unwrap().is_none());assert_eq!(q.get(&j.id).unwrap().unwrap().status,"expired");
    }
    #[test]fn retry_budget_is_bounded(){
        let d=tempfile::tempdir().unwrap();let mut q=Queue::open(&d.path().join("q")).unwrap();let j=q.schedule("probe","","","retry",5,5,100).unwrap();let mut t=105;
        for attempt in 1..=5 {let c=q.claim(t).unwrap().unwrap();assert_eq!(c.job.attempts,attempt);q.finish(&j.id,"retry","neo_unavailable",t).unwrap();let state=q.get(&j.id).unwrap().unwrap();if attempt<5{assert_eq!(state.status,"pending");t=state.due;}else{assert_eq!(state.status,"blocked");}}
    }
}

#[cfg(test)]#[test]fn read_only_queue_never_creates_or_writes(){let d=tempfile::tempdir().unwrap();let p=d.path().join("queue");assert!(Queue::open_read_only(&p).is_err());assert!(!p.exists());let q=Queue::open(&p).unwrap();q.set_paused(true).unwrap();let ro=Queue::open_read_only(&p).unwrap();assert!(ro.paused().unwrap());assert!(ro.set_paused(false).is_err());assert!(q.paused().unwrap());}

#[cfg(test)]#[test]fn running_job_survives_history_limit(){let d=tempfile::tempdir().unwrap();let mut q=Queue::open(&d.path().join("q")).unwrap();let j=q.schedule("probe","","","first",5,5,100).unwrap();assert_eq!(q.claim(105).unwrap().unwrap().job.id,j.id);for i in 0..110{let p=q.schedule("probe","","",&format!("k{i}"),5,5,200+i).unwrap();q.cancel(&p.id).unwrap();}assert!(q.has_running().unwrap());assert_eq!(q.list(1).unwrap()[0].id,j.id);q.finish(&j.id,"succeeded","ok",500).unwrap();assert!(!q.has_running().unwrap());}
