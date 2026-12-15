//! Economical protocol checks. Operational process/IP/provider readiness is separate.
use crate::{config::Profile, discovery::{Origin, ProbeStatus}, gate::ObservedAt};
use serde::{Deserialize,Serialize};
use std::{collections::BTreeMap,time::{Duration,Instant,SystemTime}};
use anyhow::{bail,Result};

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Interval { Events, Minutes15, Hour1, Hours6, #[default] Hours12, Hours24, Custom }
impl Interval {
    pub const ALL:[Self;7]=[Self::Events,Self::Minutes15,Self::Hour1,Self::Hours6,Self::Hours12,Self::Hours24,Self::Custom];
    pub fn key(self)->&'static str { match self {Self::Events=>"checks_events_only",Self::Minutes15=>"checks_15m",Self::Hour1=>"checks_1h",Self::Hours6=>"checks_6h",Self::Hours12=>"checks_12h",Self::Hours24=>"checks_24h",Self::Custom=>"checks_custom"} }
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Unit { Minutes, #[default] Hours, Days }
impl Unit {
    pub const ALL:[Self;3]=[Self::Minutes,Self::Hours,Self::Days];
    pub fn key(self)->&'static str { match self {Self::Minutes=>"checks_minutes",Self::Hours=>"checks_hours",Self::Days=>"checks_days"} }
    fn seconds(self)->u64 {match self{Self::Minutes=>60,Self::Hours=>3600,Self::Days=>86400}}
}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Policy {
    pub enabled:bool,pub interval:Interval,pub custom_value:u64,pub custom_unit:Unit,
    pub on_startup:bool,pub on_start:bool,pub on_config:bool,pub on_network:bool,
}
impl Default for Policy {
    fn default()->Self {Self{enabled:true,interval:Interval::Hours12,custom_value:12,custom_unit:Unit::Hours,on_startup:true,on_start:true,on_config:true,on_network:false}}
}
impl Policy {
    pub fn validate(&self)->Result<()> {
        let custom=self.custom_value.checked_mul(self.custom_unit.seconds());
        if self.interval==Interval::Custom&&!custom.is_some_and(|s|(900..=365*86400).contains(&s)){bail!("Custom MCP check interval must be between 15 minutes and 365 days");}
        Ok(())
    }
    pub fn period(&self)->Option<Duration>{
        if !self.enabled{return None;}
        let seconds=match self.interval{Interval::Events=>return None,Interval::Minutes15=>900,Interval::Hour1=>3600,Interval::Hours6=>21600,Interval::Hours12=>43200,Interval::Hours24=>86400,Interval::Custom=>self.custom_value.checked_mul(self.custom_unit.seconds())?};
        (900..=365*86400).contains(&seconds).then(||Duration::from_secs(seconds))
    }
    pub fn stale_after(&self)->Duration { self.period().unwrap_or(Duration::from_secs(86400)).saturating_add(Duration::from_secs(300)) }
}
/// URL normalization plus origin and credential reference; never includes token values.
#[derive(Clone,Debug,PartialEq,Eq,PartialOrd,Ord,Serialize,Deserialize)]
pub struct Key {pub endpoint:String,pub origin:Origin,pub secret_ref:String}
impl Key {
    pub fn of(p:&Profile)->Option<Self>{
        let url=p.endpoint_url().ok()?;
        let reference=&p.probe_auth_secret;
        if reference.len()>100||!reference.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){return None;}
        Some(Self{endpoint:url.to_string(),origin:p.origin,secret_ref:reference.to_ascii_lowercase()})
    }
}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Record{pub status:ProbeStatus,at:ObservedAt,pub last_success:Option<SystemTime>,invalidated:bool}
impl Record {
    pub fn age(&self)->Duration {self.at.wall.elapsed().unwrap_or(Duration::MAX).max(self.at.monotonic.elapsed())}
    pub fn fresh(&self,limit:Duration)->bool {!self.invalidated&&self.at.fresh(limit)}
    pub fn checked_at(&self)->SystemTime {self.at.wall}
    pub fn available(&self)->Option<bool>{match self.status{ProbeStatus::Reachable=>Some(true),ProbeStatus::Unreachable|ProbeStatus::Timeout=>Some(false),_=>None}}
}
#[derive(Clone)]
struct Queued{profile:Profile,manual:bool,due:Instant}
#[derive(Default)]
pub struct Queue{
    pub records:BTreeMap<Key,Record>,
    waiting:BTreeMap<Key,Queued>,
    pub running:Option<(Key,bool)>,
}
impl Queue {
    pub fn enqueue(&mut self,p:&Profile,manual:bool,event_after_start:bool){
        let Some(k)=Key::of(p)else{return;};
        if let Some((running,is_manual))=&mut self.running {
            if *running==k {if manual{*is_manual=true;}if !event_after_start{return;}}
        }
        if let Some(q)=self.waiting.get_mut(&k){if manual{q.manual=true;q.due=Instant::now();}else if event_after_start&&!q.manual{q.due=Instant::now()+Duration::from_secs(10);}return;}
        if self.waiting.len()>=200{return;}
        let now=Instant::now();
        let recently=self.records.get(&k).is_some_and(|r|r.fresh(Duration::from_secs(10)));
        if !manual&&!event_after_start&&recently{return;}
        let due=if !manual&&event_after_start{now+Duration::from_secs(10)}else{now};
        self.waiting.insert(k,Queued{profile:p.clone(),manual,due});
    }
    pub fn next(&mut self)->Option<(Key,Profile)>{
        if self.running.is_some(){return None;}
        let now=Instant::now();
        let key=self.waiting.iter().filter(|(_,q)|q.due<=now).min_by_key(|(_,q)|(!q.manual,q.due)).map(|(k,_)|k.clone())?;
        let q=self.waiting.remove(&key)?;
        self.running=Some((key.clone(),q.manual));
        Some((key,q.profile))
    }
    pub fn finish(&mut self,key:Key,status:ProbeStatus){
        if !self.running.as_ref().is_some_and(|(k,_)|*k==key){return;}
        self.running=None;
        let at=ObservedAt::now();
        let last_success=if status==ProbeStatus::Reachable{Some(at.wall)}else{self.records.get(&key).and_then(|r|r.last_success)};
        if self.records.len()>=300&&!self.records.contains_key(&key){if let Some(old)=self.records.iter().max_by_key(|(_,r)|r.age()).map(|(k,_)|k.clone()){self.records.remove(&old);}}
        self.records.insert(key,Record{status,at,last_success,invalidated:false});
    }
    /// True if the caller must abort its automatic in-flight task.
    pub fn disable_auto(&mut self)->bool{
        self.waiting.retain(|_,q|q.manual);
        if self.running.as_ref().is_some_and(|(_,manual)|!*manual){self.running=None;true}else{false}
    }
    pub fn pending(&self)->Vec<Key>{self.waiting.keys().cloned().chain(self.running.iter().map(|(k,_)|k.clone())).collect()}
    pub fn record(&self,p:&Profile)->Option<&Record>{self.records.get(&Key::of(p)?)}
    pub fn fresh_success(&self,p:&Profile)->bool{self.record(p).is_some_and(|r|r.fresh(Duration::from_secs(60))&&r.status==ProbeStatus::Reachable)}
    pub fn invalidate_origin(&mut self,p:&Profile)->bool{let Some(key)=Key::of(p)else{return false;};if let Some(r)=self.records.get_mut(&key){r.invalidated=true;}self.waiting.remove(&key);if self.running.as_ref().is_some_and(|(k,_)|*k==key){self.running=None;true}else{false}}
    pub fn retain_keys(&mut self,keys:&std::collections::BTreeSet<Key>)->bool{
        self.records.retain(|k,_|keys.contains(k));self.waiting.retain(|k,_|keys.contains(k));
        if self.running.as_ref().is_some_and(|(k,_)|!keys.contains(k)){self.running=None;true}else{false}
    }
    pub fn launch_check(&mut self,p:&Profile){
        let eligible=self.record(p).is_none_or(|r|(!r.fresh(Duration::from_secs(60))||matches!(r.status,ProbeStatus::Unreachable|ProbeStatus::Timeout|ProbeStatus::Unknown)&&r.age()>=Duration::from_secs(15))&&(r.status==ProbeStatus::Reachable||matches!(r.status,ProbeStatus::Unreachable|ProbeStatus::Timeout|ProbeStatus::Unknown)&&r.age()>=Duration::from_secs(15)||r.age()>=Duration::from_secs(900)));
        if eligible{self.enqueue(p,false,false);}
    }
    pub fn invalidate_secret(&mut self,id:&str)->bool{
        let id=id.to_ascii_lowercase();
        self.records.retain(|k,_|k.secret_ref!=id);self.waiting.retain(|k,_|k.secret_ref!=id);
        if self.running.as_ref().is_some_and(|(k,_)|k.secret_ref==id){self.running=None;true}else{false}
    }
}
pub struct Clock{last:ObservedAt}
impl Default for Clock{fn default()->Self{Self{last:ObservedAt::now()}}}
impl Clock{
    pub fn reset(&mut self){self.last=ObservedAt::now();}
    pub fn due(&mut self,policy:&Policy)->bool{
        let Some(period)=policy.period()else{return false;};
        // One batch after resume, never replay every missed interval.
        if self.last.monotonic.elapsed()>=period||self.last.wall.elapsed().is_ok_and(|age|age>=period){self.reset();true}else{false}
    }
}

/// UDP connect selects a source route without sending a datagram. This is a
/// route-address change hint, not a complete network inventory or MCP probe.
pub fn route_hint(profiles:&[Profile])->Vec<Option<std::net::IpAddr>>{
    use std::net::{IpAddr,SocketAddr,UdpSocket};
    let targets=profiles.iter().filter_map(|p|p.endpoint_url().ok()).filter_map(|u|{
        let ip:IpAddr=u.host_str()?.trim_matches(['[',']']).parse().ok()?;
        if ip.is_loopback(){return None;}
        Some(SocketAddr::new(ip,u.port_or_known_default()?))
    });
    let defaults:[SocketAddr;2]=["192.0.2.1:9".parse().unwrap(),"[2001:db8::1]:9".parse().unwrap()];
    defaults.into_iter().chain(targets).map(|target|{
        let bind=if target.is_ipv4(){"0.0.0.0:0"}else{"[::]:0"};
        let socket=UdpSocket::bind(bind).ok()?;
        socket.connect(target).ok()?;Some(socket.local_addr().ok()?.ip())
    }).collect()
}
#[cfg(test)]
mod tests{
    use super::*;
    fn profile()->Profile{Profile{id:"x".into(),name:"X".into(),endpoint:"http://127.0.0.1:9010/mcp".into(),..Default::default()}}
    #[test]fn defaults_and_custom_units(){let mut p=Policy::default();assert_eq!(p.period(),Some(Duration::from_secs(43200)));p.interval=Interval::Custom;p.custom_value=33;assert_eq!(p.period(),Some(Duration::from_secs(118800)));p.custom_value=3;p.custom_unit=Unit::Days;assert_eq!(p.period(),Some(Duration::from_secs(259200)));p.custom_value=u64::MAX;assert!(p.validate().is_err());p.custom_value=0;assert!(p.validate().is_err());}
    #[test]fn off_and_events_have_no_period(){let mut p=Policy::default();p.interval=Interval::Events;assert_eq!(p.period(),None);p.enabled=false;p.interval=Interval::Hours12;assert_eq!(p.period(),None);}
    #[test]fn missed_periods_coalesce(){let p=Policy::default();let mut c=Clock{last:ObservedAt{monotonic:Instant::now(),wall:SystemTime::now()-Duration::from_secs(5*86400)}};assert!(c.due(&p));assert!(!c.due(&p));}
    #[test]fn equivalent_checks_are_single_flight_and_manual_survives_off(){let p=profile();let mut q=Queue::default();q.enqueue(&p,false,false);q.enqueue(&p,false,false);assert_eq!(q.pending().len(),1);let (k,_)=q.next().unwrap();q.enqueue(&p,true,false);assert!(!q.disable_auto());assert!(q.next().is_none());q.finish(k,ProbeStatus::Reachable);assert!(q.fresh_success(&p));q.enqueue(&p,false,false);assert!(q.pending().is_empty());q.enqueue(&p,true,false);assert_eq!(q.pending().len(),1);}
    #[test]fn disabled_cancels_only_automatic(){let p=profile();let mut q=Queue::default();q.enqueue(&p,false,false);let (k,_)=q.next().unwrap();assert!(q.disable_auto());q.finish(k,ProbeStatus::Reachable);assert!(q.record(&p).is_none());}
    #[test]fn changed_endpoint_or_secret_cannot_reuse_old_result(){let mut p=profile();let mut q=Queue::default();q.enqueue(&p,true,false);let (k,_)=q.next().unwrap();p.endpoint="http://127.0.0.1:9020/mcp".into();q.finish(k,ProbeStatus::Reachable);assert!(q.record(&p).is_none());p.endpoint="http://127.0.0.1:9010/mcp".into();p.probe_auth_secret="different".into();assert!(q.record(&p).is_none());}
    #[test]fn process_transition_revokes_cached_authority_without_erasing_history(){let p=profile();let mut q=Queue::default();q.enqueue(&p,true,false);let (k,_)=q.next().unwrap();q.finish(k,ProbeStatus::Reachable);assert!(q.fresh_success(&p));q.invalidate_origin(&p);assert!(!q.fresh_success(&p));assert!(q.record(&p).unwrap().last_success.is_some());}
    #[test]fn case_insensitive_secret_replacement_revokes_cached_authority(){let mut p=profile();p.probe_auth_secret="My-Key".into();let mut q=Queue::default();q.enqueue(&p,true,false);let(k,_)=q.next().unwrap();q.finish(k,ProbeStatus::Reachable);assert!(q.fresh_success(&p));q.invalidate_secret("MY-KEY");assert!(q.record(&p).is_none());}
    #[test]fn discarded_draft_cancels_running_and_queued_checks(){let p=profile();let mut q=Queue::default();q.enqueue(&p,true,false);let(k,_)=q.next().unwrap();assert!(q.retain_keys(&Default::default()));q.finish(k,ProbeStatus::Reachable);assert!(q.record(&p).is_none());}
    #[test]fn launch_check_refreshes_expired_success_but_backs_off_failures(){let p=profile();let mut q=Queue::default();let k=Key::of(&p).unwrap();q.records.insert(k.clone(),Record{status:ProbeStatus::Reachable,at:ObservedAt{monotonic:Instant::now(),wall:SystemTime::now()-Duration::from_secs(61)},last_success:None,invalidated:false});q.launch_check(&p);assert_eq!(q.pending().len(),1);let(k,_)=q.next().unwrap();q.finish(k,ProbeStatus::AuthFailed);q.launch_check(&p);assert!(q.pending().is_empty());}
    #[test]fn stale_is_not_launch_authority(){let p=profile();let mut q=Queue::default();q.records.insert(Key::of(&p).unwrap(),Record{status:ProbeStatus::Reachable,at:ObservedAt{monotonic:Instant::now(),wall:SystemTime::now()-Duration::from_secs(61)},last_success:None,invalidated:false});assert!(!q.fresh_success(&p));assert_eq!(q.record(&p).unwrap().status,ProbeStatus::Reachable);}
}
