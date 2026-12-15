use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, time::{Duration,Instant,SystemTime}};

/// Both clocks must agree that a reading is recent; suspend or a backwards wall clock
/// must not extend previously granted launch authority.
#[derive(Clone,Copy,Debug)]
pub(crate) struct ObservedAt{pub(crate) monotonic:Instant,pub(crate) wall:SystemTime}
impl Serialize for ObservedAt{fn serialize<S:serde::Serializer>(&self,s:S)->std::result::Result<S::Ok,S::Error>{self.wall.serialize(s)}}
impl<'de> Deserialize<'de> for ObservedAt{fn deserialize<D:serde::Deserializer<'de>>(d:D)->std::result::Result<Self,D::Error>{let wall=SystemTime::deserialize(d)?;let monotonic=Instant::now().checked_sub(wall.elapsed().unwrap_or_default()).unwrap_or_else(Instant::now);Ok(Self{wall,monotonic})}}
impl ObservedAt{
    pub(crate) fn now()->Self{Self{monotonic:Instant::now(),wall:SystemTime::now()}}
    pub(crate) fn fresh(self,limit:Duration)->bool{self.monotonic.elapsed()<=limit&&self.wall.elapsed().is_ok_and(|age|age<=limit)}
}
#[derive(Clone,Copy,Debug)]
pub(crate) enum Authorization{Disabled,Blocked,Fresh(ObservedAt)}
impl Authorization{
    pub(crate) fn from_gate(enabled:bool,gate:&Gate,at:Option<ObservedAt>)->Self{
        if !enabled{Self::Disabled}else if matches!(gate,Gate::Allowed(_)){at.map(Self::Fresh).unwrap_or(Self::Blocked)}else{Self::Blocked}
    }
    pub(crate) fn permits(self)->bool{match self{Self::Disabled=>true,Self::Blocked=>false,Self::Fresh(at)=>at.fresh(Duration::from_secs(4))}}
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IpPolicy {
    pub enabled: bool,
    pub allowed: Vec<IpAddr>,
    pub lookup_url: String,
    pub stop_on_mismatch: bool,
}
impl Default for IpPolicy {
    fn default() -> Self { Self { enabled: false, allowed: vec![], lookup_url: "https://api64.ipify.org".into(), stop_on_mismatch: false } }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gate { Disabled, Allowed(IpAddr), Mismatch(IpAddr), Unavailable }
impl Gate {
    pub fn permits_start(&self) -> bool { matches!(self, Self::Disabled | Self::Allowed(_)) }
}
pub trait IpProvider {
    fn schema_version(&self)->u32{1}
    fn observed_ip(&self) -> impl std::future::Future<Output = Result<IpAddr>> + Send;
}
pub struct HttpsIpProvider { url: String }
impl HttpsIpProvider {
    pub fn new(url: String) -> Self { Self { url } }
}
impl IpProvider for HttpsIpProvider {
    async fn observed_ip(&self) -> Result<IpAddr> {
        let url = reqwest::Url::parse(&self.url)?;
        if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() || url.query().is_some() { bail!("IP lookup must be HTTPS without credentials or query"); }
        let client = reqwest::Client::builder().timeout(Duration::from_secs(5)).redirect(reqwest::redirect::Policy::none()).build()?;
        let mut response = client.get(url).send().await?.error_for_status()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > 128 { bail!("Unexpected IP response"); }
            bytes.extend_from_slice(&chunk);
        }
        Ok(std::str::from_utf8(&bytes)?.trim().parse()?)
    }
}
impl IpPolicy {
    pub fn validate(&self) -> Result<()> {
        if self.enabled && self.allowed.is_empty() { bail!("Enabled IP guard requires at least one approved IP address"); }
        let url = reqwest::Url::parse(&self.lookup_url)?;
        if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() || url.query().is_some() { bail!("Invalid IP lookup URL"); }
        Ok(())
    }
    pub fn classify(&self, observed: Option<IpAddr>) -> Gate {
        if !self.enabled { return Gate::Disabled; }
        match observed {
            Some(ip) if self.allowed.contains(&ip) => Gate::Allowed(ip),
            Some(ip) => Gate::Mismatch(ip),
            None => Gate::Unavailable,
        }
    }
    pub async fn check(&self, provider: &impl IpProvider) -> Gate {
        if !self.enabled { return Gate::Disabled; }
        self.classify(provider.observed_ip().await.ok())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn fail_closed() {
        let policy = IpPolicy { enabled: true, allowed: vec!["203.0.113.1".parse().unwrap()], ..IpPolicy::default() };
        assert!(!policy.classify(None).permits_start());
        assert!(!policy.classify(Some("203.0.113.2".parse().unwrap())).permits_start());
        assert!(policy.classify(Some("203.0.113.1".parse().unwrap())).permits_start());
    }
    #[test] fn disabled_is_not_a_network_dependency() { assert!(IpPolicy::default().classify(None).permits_start()); }
}

#[cfg(test)]mod provider_failure_tests{
 use super::*;
 struct Missing;
 impl IpProvider for Missing{async fn observed_ip(&self)->Result<IpAddr>{bail!("offline fixture")}}
 struct Wrong;
 impl IpProvider for Wrong{async fn observed_ip(&self)->Result<IpAddr>{Ok("2001:db8::2".parse().unwrap())}}
 #[tokio::test]async fn failure_and_ipv6_mismatch_are_closed(){let policy=IpPolicy{enabled:true,allowed:vec!["2001:db8::1".parse().unwrap()],..Default::default()};assert_eq!(policy.check(&Missing).await,Gate::Unavailable);assert!(!policy.check(&Wrong).await.permits_start());assert_eq!(IpPolicy::default().check(&Missing).await,Gate::Disabled);}
}
