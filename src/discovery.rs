use anyhow::{bail,Context,Result};
use rmcp::{ServiceExt,model::{ClientInfo,ClientCapabilities,Implementation},transport::{StreamableHttpClientTransport,streamable_http_client::StreamableHttpClientTransportConfig}};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::{net::IpAddr,time::Duration};
use rmcp::transport::{SseClientTransport,sse_client::{SseClient,SseClientConfig,SseTransportError},common::client_side_sse::BoxedSseResponse};
use axum::http::Uri;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Origin { #[default] Local, Lan, Remote }

pub fn validate_endpoint(input:&str)->Result<reqwest::Url>{
    validate_origin(input, Origin::Local, false)
}

/// Only explicitly authorized literal RFC1918 IPv4 or ULA IPv6 origins are accepted.
/// No DNS resolution, public targets, link-local addresses or IPv4-mapped IPv6.
pub fn validate_origin(input:&str, origin:Origin, authorized:bool)->Result<reqwest::Url>{
    if origin==Origin::Remote{anyhow::ensure!(authorized,"Authorize this remote HTTPS origin first");return validate_remote(input);}
    let url=reqwest::Url::parse(input)?;
    if !matches!(url.scheme(),"http"|"https")||!url.username().is_empty()||url.password().is_some()||url.fragment().is_some()||url.query().is_some(){bail!("Invalid MCP endpoint");}
    let host=url.host_str().context("No endpoint host")?.trim_matches(['[',']']);
    let ip:IpAddr=host.parse().map_err(|_|anyhow::anyhow!("Use a literal IP address; hostnames are not supported"))?;
    match origin {
        Origin::Local if !ip.is_loopback() => bail!("Use a literal loopback IP (127.0.0.1 or ::1)"),
        Origin::Lan => {
            if !authorized { bail!("Authorize this trusted LAN origin first"); }
            let private=private_address(ip);
            if !private { bail!("Use a private RFC1918 IPv4 or ULA IPv6 address"); }
            let explicit_port=input.split_once("://").and_then(|(_,rest)|rest.split('/').next()).and_then(|authority|authority.rsplit_once(':')).and_then(|(literal,port)|if literal.trim_matches(['[',']']).parse::<IpAddr>().ok()==Some(ip){port.parse::<u16>().ok()}else{None});
            if explicit_port.is_none_or(|p|p==0)||url.path()=="/" { bail!("Enter the LAN MCP port and path"); }
        }
        _=>{}
    }
    Ok(url)
}
#[derive(Clone)]
struct LocalSse{http:reqwest::Client,origin:reqwest::Url,token:Option<std::sync::Arc<zeroize::Zeroizing<String>>>}
#[derive(Debug)]
struct LocalSseError;
impl std::fmt::Display for LocalSseError{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("Local SSE request rejected or failed")}}
impl std::error::Error for LocalSseError{}
fn same_origin(base:&reqwest::Url,uri:&Uri)->bool{
    reqwest::Url::parse(&uri.to_string()).map(|u|u.origin()==base.origin()&&u.username().is_empty()&&u.password().is_none()&&u.fragment().is_none()).unwrap_or(false)
}
impl SseClient for LocalSse{
    type Error=LocalSseError;
    async fn post_message(&self,uri:Uri,message:rmcp::model::ClientJsonRpcMessage,_auth:Option<String>)->std::result::Result<(),SseTransportError<Self::Error>>{
        if !same_origin(&self.origin,&uri){return Err(SseTransportError::Client(LocalSseError));}
        SseClient::post_message(&self.http,uri,message,self.token.as_ref().map(|s|s.as_str().to_owned())).await.map_err(|_|SseTransportError::Client(LocalSseError))
    }
    async fn get_stream(&self,uri:Uri,last:Option<String>,_auth:Option<String>)->std::result::Result<BoxedSseResponse,SseTransportError<Self::Error>>{
        if !same_origin(&self.origin,&uri){return Err(SseTransportError::Client(LocalSseError));}
        SseClient::get_stream(&self.http,uri,last,self.token.as_ref().map(|s|s.as_str().to_owned())).await.map_err(|_|SseTransportError::Client(LocalSseError))
    }
}
pub(crate) async fn open_legacy_sse(origin:reqwest::Url,http:reqwest::Client,token:Option<&str>)->Result<rmcp::service::RunningService<rmcp::RoleClient,ClientInfo>>{
 let input=origin.as_str().to_owned();
 anyhow::ensure!(token.is_none_or(|t|!t.is_empty()&&t.len()<=4096&&t.bytes().all(|b|b.is_ascii_graphic())),"Invalid MCP bearer token");
 let token=token.map(|s|std::sync::Arc::new(zeroize::Zeroizing::new(s.to_owned())));
 let transport=SseClientTransport::start_with_client(LocalSse{http,origin,token},SseClientConfig{sse_endpoint:input.into(),retry_policy:std::sync::Arc::new(rmcp::transport::common::client_side_sse::FixedInterval{max_times:Some(1),duration:Duration::from_secs(1)}),..Default::default()}).await.map_err(|_|anyhow::anyhow!("SSE endpoint connection failed"))?;
 ClientInfo::default().serve(transport).await.map_err(|_|anyhow::anyhow!("Legacy SSE initialize failed"))
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub enum TransportKind{Http,Sse}
#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct ServerInfo{pub name:String,pub version:String,pub protocol_version:String,pub capabilities:Value,pub tools:Vec<String>,pub resources:Vec<String>,pub prompts:Vec<String>,pub transport:TransportKind,pub metadata_complete:bool}
pub async fn probe(input:&str)->Result<ServerInfo>{connect(input,false,None).await}
pub async fn inspect(input:&str)->Result<ServerInfo>{connect(input,true,None).await}
pub async fn with_token(input:&str,metadata:bool,token:&str)->Result<ServerInfo>{
 if token.is_empty()||token.len()>4096||!token.bytes().all(|b|b.is_ascii_graphic()){bail!("Invalid MCP bearer token");}
 connect(input,metadata,Some(token)).await
}
async fn connect(input:&str,metadata:bool,token:Option<&str>)->Result<ServerInfo>{
    let origin=validate_endpoint(input)?;
    connect_url(origin,metadata,token).await
}
async fn connect_url(origin:reqwest::Url,metadata:bool,token:Option<&str>)->Result<ServerInfo>{
    let http=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build()?;
    connect_client(origin,metadata,token,http).await
}
async fn connect_client(origin:reqwest::Url,metadata:bool,token:Option<&str>,http:reqwest::Client)->Result<ServerInfo>{
    if token.is_some_and(|t|t.is_empty()||t.len()>4096||!t.bytes().all(|b|b.is_ascii_graphic())){bail!("Invalid MCP bearer token");}
    let input=origin.as_str().to_owned();
    let kind=if origin.path().trim_end_matches('/').ends_with("/sse"){TransportKind::Sse}else{TransportKind::Http};
    tokio::time::timeout(Duration::from_secs(if metadata{8}else{3}),async{
        let info=ClientInfo{protocol_version:Default::default(),capabilities:ClientCapabilities::default(),client_info:Implementation::from_build_env()};
        let client=match kind{
            TransportKind::Http=>{
                let mut config=StreamableHttpClientTransportConfig::with_uri(input.clone());if let Some(token)=token{config=config.auth_header(token);}
                let transport=StreamableHttpClientTransport::with_client(http,config);
                info.serve(transport).await.map_err(|_|anyhow::anyhow!("Streamable HTTP initialize failed; check endpoint, server and authorization"))?
            },
            TransportKind::Sse=>{
                let token=token.map(|s|std::sync::Arc::new(zeroize::Zeroizing::new(s.to_owned())));
                let transport=SseClientTransport::start_with_client(LocalSse{http,origin,token},SseClientConfig{sse_endpoint:input.into(),retry_policy:std::sync::Arc::new(rmcp::transport::common::client_side_sse::FixedInterval{max_times:Some(1),duration:Duration::from_secs(1)}),..Default::default()}).await.map_err(|_|anyhow::anyhow!("SSE endpoint connection failed"))?;
                info.serve(transport).await.map_err(|_|anyhow::anyhow!("Legacy SSE initialize failed"))?
            }
        };
        let info=client.peer_info().context("No server initialize response")?;
        let mut result=ServerInfo{name:info.server_info.name.chars().take(128).collect(),version:info.server_info.version.chars().take(64).collect(),protocol_version:serde_json::to_value(&info.protocol_version)?.as_str().unwrap_or("unknown").to_owned(),capabilities:serde_json::to_value(&info.capabilities)?,tools:vec![],resources:vec![],prompts:vec![],transport:kind,metadata_complete:metadata};
        if metadata{
            if info.capabilities.tools.is_some(){match client.list_tools(Default::default()).await{Ok(items)=>{result.metadata_complete&=items.next_cursor.is_none()&&items.tools.len()<=100;result.tools=items.tools.iter().take(100).map(|t|t.name.chars().take(128).collect()).collect();},Err(_)=>result.metadata_complete=false}}
            if info.capabilities.resources.is_some(){match client.list_resources(Default::default()).await{Ok(items)=>{result.metadata_complete&=items.next_cursor.is_none()&&items.resources.len()<=100;result.resources=items.resources.iter().take(100).map(|t|t.name.chars().take(128).collect()).collect();},Err(_)=>result.metadata_complete=false}}
            if info.capabilities.prompts.is_some(){match client.list_prompts(Default::default()).await{Ok(items)=>{result.metadata_complete&=items.next_cursor.is_none()&&items.prompts.len()<=100;result.prompts=items.prompts.iter().take(100).map(|t|t.name.chars().take(128).collect()).collect();},Err(_)=>result.metadata_complete=false}}
        }
        let _=tokio::time::timeout(Duration::from_millis(500),client.cancel()).await;
        Ok(result)
    }).await.map_err(|_|anyhow::anyhow!("MCP probe timed out"))?
}
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(rename_all="PascalCase")]
pub struct Listener{pub local_address:String,pub local_port:u16,pub owning_process:u32,#[serde(default)]pub process_name:String}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub enum ProbeStatus{Reachable,AuthRequired,AuthFailed,NonMcp,Unsupported,Unknown,Unreachable,Timeout}
impl ProbeStatus{pub fn key(self)->&'static str{match self{Self::Reachable=>"reachable",Self::AuthRequired=>"probe_auth_required",Self::AuthFailed=>"probe_auth_failed",Self::NonMcp=>"probe_non_mcp",Self::Unsupported=>"probe_unsupported",Self::Unknown=>"probe_unknown",Self::Unreachable=>"unreachable",Self::Timeout=>"probe_timeout"}}}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Found{pub origin:Origin,pub interface:String,pub endpoint:String,pub pid:Option<u32>,pub process:String,pub info:Option<ServerInfo>,pub status:ProbeStatus}
/// An unsuccessful MCP handshake is not evidence that an endpoint is offline.
/// Use a bounded, bounded protocol diagnostic using the same explicitly selected credential only after failed initialization.
pub async fn diagnose(input:&str)->ProbeStatus{
 let Ok(url)=validate_endpoint(input)else{return ProbeStatus::Unknown;};
 diagnose_url(url).await
}
async fn diagnose_url(url:reqwest::Url)->ProbeStatus{
 let Ok(client)=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(2)).build()else{return ProbeStatus::Unknown;};
 diagnose_client(url,client,None).await
}
async fn diagnose_client(url:reqwest::Url,client:reqwest::Client,token:Option<&str>)->ProbeStatus{
 let sse=url.path().trim_end_matches('/').ends_with("/sse");
 // HEAD cannot establish a transport. SSE GET and HTTP POST with an invalid JSON-RPC
 // request (no initialize/tool call) give conservative HTTP-level evidence.
 let request=if sse{client.get(url).header("Accept","text/event-stream")}else{client.post(url).header("Accept","application/json, text/event-stream").json(&serde_json::json!({"jsonrpc":"2.0","id":0}))};
 let request=if let Some(token)=token{request.bearer_auth(token)}else{request};
 match request.send().await{
  Ok(response)=>match response.status().as_u16(){401|403=>ProbeStatus::AuthRequired,405|415|426|501=>ProbeStatus::Unsupported,_ if response.status().is_success()&&response.headers().get("content-type").and_then(|v|v.to_str().ok()).is_some_and(|v|!v.starts_with("application/json")&&!v.starts_with("text/event-stream"))=>ProbeStatus::NonMcp,_=>ProbeStatus::Unknown},
  Err(e) if e.is_timeout()=>ProbeStatus::Timeout,
  Err(e) if e.is_connect()=>ProbeStatus::Unreachable,
  Err(_)=>ProbeStatus::Unknown
 }
}
/// Remote diagnostics are explicit, HTTPS-only, independent of local discovery.
pub fn validate_remote(input:&str)->Result<reqwest::Url>{
    let u=reqwest::Url::parse(input).map_err(|_|anyhow::anyhow!("Invalid remote HTTPS MCP URL"))?;
    if u.scheme()!="https"||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some()||u.port_or_known_default()!=Some(443)||u.path()=="/"{bail!("Enter a public HTTPS MCP URL with path, without credentials or query, on port 443");}
    let h=u.host_str().context("Missing remote hostname")?;
    if h.parse::<IpAddr>().is_ok()||!h.contains('.')||h.ends_with('.')||h.ends_with(".local")||h.ends_with(".localhost")||h.ends_with(".internal")||h.ends_with(".test")||h.ends_with(".invalid")||h.ends_with(".example"){bail!("Use a public HTTPS DNS hostname");}
    Ok(u)
}
fn public_ip(ip:IpAddr)->bool{
    match ip{
        IpAddr::V4(v)=>{let [a,b,c,_]=v.octets();!(a==0||a==10||a==127||a>=224||a==100&&(64..=127).contains(&b)||a==169&&b==254||a==172&&(16..=31).contains(&b)||a==192&&(b==168||b==0&&(c==0||c==2)||b==88&&c==99)||a==198&&(b==18||b==19||b==51&&c==100)||a==203&&b==0&&c==113)},
        IpAddr::V6(v)=>{let s=v.segments();(s[0]&0xe000)==0x2000&&s[0]!=0x2002&&!(s[0]==0x2001&&(s[1]<0x0200||s[1]==0xdb8))&&s[0]!=0x3fff},
    }
}
async fn remote_addresses(host:&str)->Result<Vec<std::net::SocketAddr>>{
    let addresses:Vec<_>=tokio::time::timeout(Duration::from_secs(3),tokio::net::lookup_host((host,443))).await??.take(33).collect();
    if addresses.is_empty()||addresses.len()>32||addresses.iter().any(|a|!public_ip(a.ip())){bail!("Remote DNS must resolve only to public addresses");}
    Ok(addresses)
}
async fn remote_client(u:&reqwest::Url)->Result<reqwest::Client>{
 let host=u.host_str().context("Missing remote hostname")?;let addresses=remote_addresses(host).await?;
 Ok(reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).resolve_to_addrs(host,&addresses).connect_timeout(Duration::from_secs(3)).read_timeout(Duration::from_secs(8)).build()?)
}
// Resolve on connection, not aggregate startup. Every resolution is checked as
// a whole and passed directly to the connector; no unchecked second lookup.
struct PublicResolver{host:String}
impl reqwest::dns::Resolve for PublicResolver{
 fn resolve(&self,name:reqwest::dns::Name)->reqwest::dns::Resolving{
  let host=self.host.clone();let exact=name.as_str()==host;
  Box::pin(async move{
   if !exact{return Err(Box::new(std::io::Error::other("Unreviewed DNS hostname")) as Box<dyn std::error::Error+Send+Sync>);}
   let addresses=remote_addresses(&host).await.map_err(|_|Box::new(std::io::Error::other("Public MCP DNS unavailable or prohibited")) as Box<dyn std::error::Error+Send+Sync>)?;
   Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs)
  })
 }
}
pub(crate) async fn router_client(u:&reqwest::Url,origin:Origin)->Result<reqwest::Client>{
 let builder=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(3)).read_timeout(Duration::from_secs(300));
 if origin==Origin::Remote{let checked=validate_remote(u.as_str())?;let host=checked.host_str().context("Missing remote hostname")?.to_owned();return Ok(builder.dns_resolver(std::sync::Arc::new(PublicResolver{host})).build()?);}
 Ok(builder.build()?)
}
pub async fn probe_remote(input:&str,token:Option<&str>)->ProbeStatus{
    let Ok(url)=validate_remote(input)else{return ProbeStatus::Unknown;};
    let Ok(client)=remote_client(&url).await else{return ProbeStatus::Unknown;};
    match connect_client(url.clone(),false,token,client.clone()).await{
        Ok(_)=>ProbeStatus::Reachable,
        Err(e)=>{let status=diagnose_client(url,client,token).await;let status=if token.is_some()&&status==ProbeStatus::AuthRequired{ProbeStatus::AuthFailed}else{status};if status==ProbeStatus::Unknown&&e.to_string()=="MCP probe timed out"{ProbeStatus::Timeout}else{status}}
    }
}
#[cfg(test)]
mod remote_boundary_tests{
    use super::*;
    #[test]fn only_public_https_names_and_addresses(){
        assert!(validate_remote("https://mcp.example.com/mcp").is_ok());
        for v in ["http://mcp.example.com/mcp","https://127.0.0.1/mcp","https://[::1]/mcp","https://x.local/mcp","https://a.example.com:8443/mcp","https://user@a.example.com/mcp","https://a.example.com/mcp?token=secret","https://a.example.com/"]{assert!(validate_remote(v).is_err(),"{v}");}
        for v in ["127.0.0.1","10.0.0.1","192.168.1.1","169.254.169.254","100.64.0.1","198.18.0.1","192.0.2.1","::1","fc00::1","::ffff:8.8.8.8","2001:db8::1","2002::1"]{assert!(!public_ip(v.parse().unwrap()),"{v}");}
        assert!(public_ip("8.8.8.8".parse().unwrap()));assert!(public_ip("2606:4700::1111".parse().unwrap()));
    }
}
/// Versioned, typed local protocol inspection contract. No tool execution.
pub trait McpProbeV1:Send+Sync{
 fn schema_version(&self)->u32{1}
 fn verify(&self,input:&str,metadata:bool,token:Option<&str>)->impl std::future::Future<Output=(ProbeStatus,Option<ServerInfo>)>+Send;
}
#[derive(Clone,Copy,Default)]
pub struct LocalProbe;
impl McpProbeV1 for LocalProbe{
 async fn verify(&self,input:&str,metadata:bool,token:Option<&str>)->(ProbeStatus,Option<ServerInfo>){
  probe_outcome_auth(input,metadata,token).await
 }
}
pub async fn probe_outcome(input:&str,metadata:bool)->(ProbeStatus,Option<ServerInfo>){LocalProbe.verify(input,metadata,None).await}
pub async fn probe_outcome_auth(input:&str,metadata:bool,token:Option<&str>)->(ProbeStatus,Option<ServerInfo>){
 probe_origin(input,Origin::Local,false,metadata,token).await
}
pub async fn probe_origin(input:&str,origin:Origin,authorized:bool,metadata:bool,token:Option<&str>)->(ProbeStatus,Option<ServerInfo>){
 let Ok(url)=validate_origin(input,origin,authorized)else{return (ProbeStatus::Unknown,None);};
 let client=if origin==Origin::Remote{remote_client(&url).await}else{reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(3)).read_timeout(Duration::from_secs(8)).build().map_err(anyhow::Error::from)};
 let Ok(client)=client else{return(ProbeStatus::Unknown,None);};
 let result=connect_client(url.clone(),metadata,token,client.clone()).await;
 match result{Ok(info)=>(ProbeStatus::Reachable,Some(info)),Err(e)=>{
  let status=tokio::time::timeout(Duration::from_secs(3),diagnose_client(url,client,token)).await.unwrap_or(ProbeStatus::Timeout);let status=if token.is_some()&&status==ProbeStatus::AuthRequired{ProbeStatus::AuthFailed}else{status};
  (if status==ProbeStatus::Unknown&&e.to_string()=="MCP probe timed out"{ProbeStatus::Timeout}else{status},None)
 }}
}
#[cfg(windows)]
fn native_listeners(filter:Option<(u16,u32)>)->Result<Vec<Listener>>{
 use windows_sys::Win32::{NetworkManagement::IpHelper::{GetExtendedTcpTable,TCP_TABLE_OWNER_PID_LISTENER,MIB_TCPROW_OWNER_PID,MIB_TCP6ROW_OWNER_PID},Networking::WinSock::{AF_INET,AF_INET6},Foundation::ERROR_INSUFFICIENT_BUFFER};
 use std::mem::size_of;
 let mut result=Vec::new();
 for family in [AF_INET,AF_INET6]{
  let mut bytes=0u32;
  let code=unsafe{GetExtendedTcpTable(std::ptr::null_mut(),&mut bytes,0,family as u32,TCP_TABLE_OWNER_PID_LISTENER,0)};
  if code!=ERROR_INSUFFICIENT_BUFFER&&code!=0{continue;}
  let mut storage=Vec::<u32>::new();let mut complete=false;
  for _ in 0..3{
   if bytes<4||bytes>4*1024*1024{break;}
   storage.resize((bytes as usize).div_ceil(4),0);
   let code=unsafe{GetExtendedTcpTable(storage.as_mut_ptr().cast(),&mut bytes,0,family as u32,TCP_TABLE_OWNER_PID_LISTENER,0)};
   if code==0{complete=true;break;}if code!=ERROR_INSUFFICIENT_BUFFER{break;}
  }
  if !complete||storage.is_empty(){continue;}
  let count=storage[0] as usize;let width=if family==AF_INET{size_of::<MIB_TCPROW_OWNER_PID>()}else{size_of::<MIB_TCP6ROW_OWNER_PID>()};
  if count>storage.len().saturating_mul(4).saturating_sub(4)/width{continue;}
  for index in 0..count.min(8192){
   let row=unsafe{storage.as_ptr().cast::<u8>().add(4+index*width)};
   let (ip,port,pid)=if family==AF_INET{
    let v=unsafe{std::ptr::read_unaligned(row.cast::<MIB_TCPROW_OWNER_PID>())};
    (IpAddr::V4(std::net::Ipv4Addr::from(v.dwLocalAddr.to_ne_bytes())),u16::from_be(v.dwLocalPort as u16),v.dwOwningPid)
   }else{
    let v=unsafe{std::ptr::read_unaligned(row.cast::<MIB_TCP6ROW_OWNER_PID>())};
    (IpAddr::V6(std::net::Ipv6Addr::from(v.ucLocalAddr)),u16::from_be(v.dwLocalPort as u16),v.dwOwningPid)
   };
   if let Some((wanted_port,wanted_pid))=filter{if port!=wanted_port||pid!=wanted_pid||ip!=IpAddr::V4(std::net::Ipv4Addr::LOCALHOST){continue;}}
   if ip.is_loopback()||ip.is_unspecified(){result.push(Listener{local_address:ip.to_string(),local_port:port,owning_process:pid,process_name:String::new()});if result.len()>=256{break;}}
  }
 }
 Ok(result)
}
#[cfg(windows)]
pub async fn listeners()->Result<Vec<Listener>>{tokio::task::spawn_blocking(||native_listeners(None)).await?}
#[cfg(windows)]
pub(crate) async fn owns_loopback_listener(port:u16,pid:u32)->Result<bool>{Ok(!tokio::task::spawn_blocking(move||native_listeners(Some((port,pid)))).await??.is_empty())}
#[cfg(not(windows))]
pub async fn listeners()->Result<Vec<Listener>>{Ok(vec![])}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub struct LanInterface{pub id:String,pub name:String,pub address:IpAddr,pub prefix:u8}
fn private_address(ip:IpAddr)->bool{match ip{IpAddr::V4(v)=>v.is_private(),IpAddr::V6(v)=>v.segments()[0]&0xfe00==0xfc00}}
impl LanInterface{
 fn allows(&self,target:IpAddr)->bool{
  if !private_address(self.address)||!private_address(target){return false;}
  match (self.address,target){
   (IpAddr::V4(a),IpAddr::V4(b)) if (1..=32).contains(&self.prefix)=>{let mask=u32::MAX<<(32-self.prefix);let network=u32::from(a)&mask;let target=u32::from(b);target&mask==network&&(self.prefix>=31||(target!=network&&target!=(network|!mask)))},
   (IpAddr::V6(a),IpAddr::V6(b)) if (1..=128).contains(&self.prefix)=>{let mask=u128::MAX<<(128-self.prefix);u128::from(a)&mask==u128::from(b)&mask},
   _=>false
  }
 }
}
#[cfg(windows)]
pub fn lan_interfaces()->Result<Vec<LanInterface>>{
 use windows_sys::Win32::{NetworkManagement::IpHelper::{GetAdaptersAddresses,IP_ADAPTER_ADDRESSES_LH},Networking::WinSock::{AF_UNSPEC,AF_INET,AF_INET6},Foundation::ERROR_BUFFER_OVERFLOW};
 let mut size=16384u32;let mut data=Vec::<u64>::new();let mut ok=false;
 for _ in 0..3{
  if size==0||size>2*1024*1024{bail!("Network interface inventory exceeds limit");}
  data.resize((size as usize).div_ceil(8),0);
  let result=unsafe{GetAdaptersAddresses(AF_UNSPEC as u32,0,std::ptr::null(),data.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),&mut size)};
  if result==0{ok=true;break;}if result!=ERROR_BUFFER_OVERFLOW{bail!("Network interface inventory error: {result}");}
 }
 if !ok{bail!("Network interface inventory changed; try again");}
 let mut output=Vec::new();let mut ptr=data.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
 for _ in 0..128{
  if ptr.is_null(){break;}let adapter=unsafe{&*ptr};ptr=adapter.Next;
  if adapter.OperStatus!=1||adapter.AdapterName.is_null(){continue;}
  let id=unsafe{std::ffi::CStr::from_ptr(adapter.AdapterName.cast())}.to_string_lossy().into_owned();
  let name=if adapter.FriendlyName.is_null(){id.clone()}else{let mut n=0usize;while n<256&&unsafe{*adapter.FriendlyName.add(n)}!=0{n+=1;}String::from_utf16_lossy(unsafe{std::slice::from_raw_parts(adapter.FriendlyName,n)})};
  let mut addr=adapter.FirstUnicastAddress;
  for _ in 0..128{
   if addr.is_null(){break;}let item=unsafe{&*addr};addr=item.Next;
   let sa=item.Address.lpSockaddr;let len=item.Address.iSockaddrLength;
   if sa.is_null()||!(16..=128).contains(&len){continue;}
   let bytes=unsafe{std::slice::from_raw_parts(sa.cast::<u8>(),len as usize)};let family=u16::from_ne_bytes([bytes[0],bytes[1]]);
   let ip=if family==AF_INET{IpAddr::V4(std::net::Ipv4Addr::new(bytes[4],bytes[5],bytes[6],bytes[7]))}else if family==AF_INET6&&len>=28{let mut octets=[0u8;16];octets.copy_from_slice(&bytes[8..24]);IpAddr::V6(std::net::Ipv6Addr::from(octets))}else{continue;};
   let prefix=item.OnLinkPrefixLength;
   if private_address(ip)&&prefix>0&&prefix<=if ip.is_ipv4(){32}else{128}{let value=LanInterface{id:format!("{id}:{ip}"),name:name.clone(),address:ip,prefix};if !output.iter().any(|v:&LanInterface|v.id==value.id){output.push(value);}}
  }
 }
 output.sort_by(|a,b|a.name.cmp(&b.name).then(a.address.cmp(&b.address)));output.truncate(128);Ok(output)
}
#[cfg(not(windows))]
pub fn lan_interfaces()->Result<Vec<LanInterface>>{Ok(vec![])}
pub fn selected_interface(id:&str)->Result<LanInterface>{lan_interfaces()?.into_iter().find(|i|i.id==id).context("Network interface no longer available; refresh the list")}
pub fn lan_targets(interface:&LanInterface,endpoints:&[String])->Result<Vec<String>>{
 if endpoints.is_empty()||endpoints.len()>32{bail!("Enter between 1 and 32 explicit LAN MCP endpoints");}
 let mut result=Vec::new();let mut seen=std::collections::BTreeSet::new();
 for endpoint in endpoints{
  if endpoint.len()>2048{bail!("LAN MCP endpoint is too long");}
  let url=validate_origin(endpoint,Origin::Lan,true)?;
  let target:IpAddr=url.host_str().context("Missing LAN host")?.trim_matches(['[',']']).parse()?;
  if !interface.allows(target){bail!("LAN MCP endpoint is outside the selected private interface subnet");}
  // Preserve explicit default ports (URL serialization can omit them), needed for authorization validation.
  if seen.insert(url.to_string()){result.push(endpoint.clone());}
 }
 Ok(result)
}
pub async fn probe_on_interface(interface:&LanInterface,endpoint:&str,metadata:bool)->(ProbeStatus,Option<ServerInfo>){
 if lan_targets(interface,&[endpoint.to_owned()]).is_err(){return (ProbeStatus::Unknown,None);}
 let Ok(url)=validate_origin(endpoint,Origin::Lan,true)else{return(ProbeStatus::Unknown,None);};
 let Ok(client)=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).local_address(interface.address).timeout(Duration::from_secs(if metadata{8}else{3})).build()else{return(ProbeStatus::Unknown,None);};
 match connect_client(url.clone(),metadata,None,client.clone()).await{Ok(info)=>(ProbeStatus::Reachable,Some(info)),Err(e)=>{let status=diagnose_client(url,client,None).await;(if status==ProbeStatus::Unknown&&e.to_string()=="MCP probe timed out"{ProbeStatus::Timeout}else{status},None)}}
}
pub async fn scan_lan(interface:LanInterface,endpoints:Vec<String>,mut report:impl FnMut(usize,usize,Option<Found>)+Send)->Result<Vec<Found>>{
 let endpoints=lan_targets(&interface,&endpoints)?;let total=endpoints.len();report(0,total,None);let limit=std::sync::Arc::new(tokio::sync::Semaphore::new(4));let mut tasks=tokio::task::JoinSet::new();
 for endpoint in endpoints{let interface=interface.clone();let limit=limit.clone();tasks.spawn(async move{let _permit=limit.acquire_owned().await.ok()?;let (status,info)=probe_on_interface(&interface,&endpoint,false).await;Some(Found{origin:Origin::Lan,interface:interface.id,endpoint,pid:None,process:String::new(),info,status})});}
 let mut found=Vec::new();let mut done=0;while let Some(result)=tasks.join_next().await{done+=1;match result{Ok(Some(item))=>{report(done,total,Some(item.clone()));found.push(item);},_=>report(done,total,None)}}found.sort_by(|a,b|a.endpoint.cmp(&b.endpoint));Ok(found)
}
type Candidate=(String,(Option<u32>,String));
/// Saved and known endpoints always precede opportunistic port candidates.
fn candidates(explicit:Vec<String>,listeners:Vec<Listener>)->Vec<Candidate>{
    let mut order=Vec::new();let mut map=std::collections::BTreeMap::new();
    for url in explicit.into_iter().take(100).chain(["http://127.0.0.1:9010/mcp".into(),"http://127.0.0.1:9020/mcp".into(),"http://127.0.0.1:9030/mcp".into()]){
        if let Ok(url)=validate_endpoint(&url){let url=url.to_string();if !map.contains_key(&url){order.push(url.clone());map.insert(url,(None,String::new()));}}
    }
    for l in listeners.into_iter().filter(|l|l.local_port>=1024).take(128){
        let host=if matches!(l.local_address.as_str(),"::"|"::1"){"[::1]"}else{"127.0.0.1"};
        for path in ["mcp","sse"]{let url=format!("http://{host}:{}/{path}",l.local_port);if !map.contains_key(&url){if order.len()>=160{continue;}order.push(url.clone());}map.insert(url,(Some(l.owning_process),l.process_name.clone()));}
    }
    order.into_iter().filter_map(|url|map.remove(&url).map(|meta|(url,meta))).collect()
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
#[serde(rename_all="snake_case")]
pub enum ScanScope{#[default]All,Ipv4,Ipv6}
impl ScanScope{fn accepts(self,endpoint:&str)->bool{validate_endpoint(endpoint).ok().is_some_and(|u|match self{Self::All=>true,Self::Ipv4=>u.host_str().is_some_and(|h|h.parse::<std::net::Ipv4Addr>().is_ok()),Self::Ipv6=>u.host_str().is_some_and(|h|h.trim_matches(['[',']']).parse::<std::net::Ipv6Addr>().is_ok())})}}
pub async fn scan(explicit:Vec<String>)->Result<Vec<Found>>{scan_progress(explicit,ScanScope::All,|_,_,_|{}).await}
pub async fn scan_progress(explicit:Vec<String>,scope:ScanScope,mut report:impl FnMut(usize,usize,Option<Found>)+Send)->Result<Vec<Found>>{
    // A denied or unavailable Windows listener inventory must not hide known endpoints.
    let candidates:Vec<_>=candidates(explicit,listeners().await.unwrap_or_default()).into_iter().filter(|(u,_)|scope.accepts(u)).collect();
    let total=candidates.len();report(0,total,None);
    let limit=std::sync::Arc::new(tokio::sync::Semaphore::new(8));
    let mut tasks=tokio::task::JoinSet::new();
    for(endpoint,(pid,process))in candidates{
        let limit=limit.clone();tasks.spawn(async move{let _permit=limit.acquire_owned().await.ok()?;let (status,info)=LocalProbe.verify(&endpoint,false,None).await;Some(Found{origin:Origin::Local,interface:String::new(),endpoint,pid,process,info,status})});
    }
    let mut found=Vec::new();let mut done=0;while let Some(result)=tasks.join_next().await{done+=1;match result{Ok(Some(item))=>{report(done,total,Some(item.clone()));found.push(item);},_=>report(done,total,None)}}
    found.sort_by(|a,b|a.endpoint.cmp(&b.endpoint));Ok(found)
}
#[cfg(test)]mod tests{use super::*;#[test]fn rejects_external_and_credentials(){for url in ["https://example.com/mcp","http://127.0.0.1.evil.example/mcp","http://user:pass@127.0.0.1/mcp","http://127.0.0.1/mcp?token=secret"]{assert!(validate_endpoint(url).is_err());}assert!(validate_endpoint("http://[::1]:9030/mcp").is_ok());}}

#[cfg(test)]mod sse_security_tests{use super::*;#[test]fn sse_post_is_same_origin_only(){let base=reqwest::Url::parse("http://127.0.0.1:8080/sse").unwrap();assert!(same_origin(&base,&"http://127.0.0.1:8080/messages?session_id=123".parse().unwrap()));for bad in ["http://127.0.0.1:8081/messages","https://127.0.0.1:8080/messages","http://example.com/messages"]{assert!(!same_origin(&base,&bad.parse().unwrap()));}}}

#[cfg(test)]
mod protocol_integration_tests{
 use super::*;
 #[derive(Clone)]struct Mock;
 impl rmcp::ServerHandler for Mock{}
 #[tokio::test]
 async fn actual_legacy_sse_roundtrip(){
  use rmcp::transport::sse_server::{SseServer,SseServerConfig};
  let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let bind=listener.local_addr().unwrap();
  let (server,router)=SseServer::new(SseServerConfig{bind,sse_path:"/sse".into(),post_path:"/message".into(),ct:tokio_util::sync::CancellationToken::new(),sse_keep_alive:None});
  let router=router.layer(axum::middleware::from_fn(|req:axum::extract::Request,next:axum::middleware::Next|async move{use axum::response::IntoResponse;if req.headers().get("authorization").and_then(|v|v.to_str().ok())!=Some("Bearer test-sse-token"){return axum::http::StatusCode::UNAUTHORIZED.into_response();}next.run(req).await}));
  let ct=server.with_service(||Mock);
  let task=tokio::spawn(async move{let _=axum::serve(listener,router).await;});
  assert_eq!(probe_outcome(&format!("http://{bind}/sse"),true).await.0,ProbeStatus::AuthRequired);
  let (status,info)=probe_outcome_auth(&format!("http://{bind}/sse"),true,Some("test-sse-token")).await;assert_eq!(status,ProbeStatus::Reachable);let info=info.unwrap();
  assert_eq!(info.transport,TransportKind::Sse);assert!(info.metadata_complete);
  ct.cancel();task.abort();let _=task.await;
 }
 #[tokio::test]
 async fn malicious_sse_endpoint_cannot_post_to_another_port(){
  use axum::{Router,routing::{get,post},http::header::CONTENT_TYPE};
  use std::sync::{Arc,atomic::{AtomicUsize,Ordering}};
  let foreign=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let addr=foreign.local_addr().unwrap();
  let count=Arc::new(AtomicUsize::new(0));let calls=count.clone();
  let router=Router::new().route("/message",post(move||{let calls=calls.clone();async move{calls.fetch_add(1,Ordering::SeqCst);"received"}}));
  let foreign_task=tokio::spawn(async move{let _=axum::serve(foreign,router).await;});
  let local=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let origin=local.local_addr().unwrap();
  let data=format!("event: endpoint\ndata: http://{addr}/message\n\n");
  let router=Router::new().route("/sse",get(move||{let data=data.clone();async move{([(CONTENT_TYPE,"text/event-stream")],data)}}));
  let local_task=tokio::spawn(async move{let _=axum::serve(local,router).await;});
  assert!(probe(&format!("http://{origin}/sse")).await.is_err());
  assert_eq!(count.load(Ordering::SeqCst),0);
  local_task.abort();foreign_task.abort();
 }
}

#[cfg(test)]mod candidate_tests{use super::*;#[test]fn known_endpoints_survive_busy_listener_inventory(){let list=(1024..1152).map(|port|Listener{local_address:"127.0.0.1".into(),local_port:port,owning_process:1,process_name:"fixture".into()}).collect();let candidates=candidates(vec!["http://127.0.0.1:65500/custom".into()],list);assert_eq!(candidates[0].0,"http://127.0.0.1:65500/custom");assert!(candidates.iter().any(|c|c.0=="http://127.0.0.1:9020/mcp"));assert!(candidates.len()<=160);}}

#[cfg(test)]mod typed_probe_tests{
 use super::*;
 #[tokio::test]async fn authenticated_non_mcp_is_not_reported_as_auth_failure(){
   use axum::{Router,routing::post,http::{HeaderMap,StatusCode},response::IntoResponse};
   let l=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let a=l.local_addr().unwrap();
   let t=tokio::spawn(async move{let _=axum::serve(l,Router::new().route("/mcp",post(|h:HeaderMap|async move{if h.get("authorization").and_then(|v|v.to_str().ok())==Some("Bearer valid"){(StatusCode::OK,"ordinary").into_response()}else{StatusCode::UNAUTHORIZED.into_response()}}))).await;});
   assert_eq!(probe_outcome_auth(&format!("http://{a}/mcp"),false,Some("valid")).await.0,ProbeStatus::NonMcp);
   assert_eq!(probe_outcome_auth(&format!("http://{a}/mcp"),false,Some("bad")).await.0,ProbeStatus::AuthFailed);t.abort();
 }
 #[tokio::test]async fn failed_protocol_is_not_false_online(){
  use axum::{Router,routing::{get,post},http::StatusCode};
  let l=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let a=l.local_addr().unwrap();
  let router=Router::new().route("/auth",post(||async{StatusCode::UNAUTHORIZED})).route("/sse",get(||async{StatusCode::FORBIDDEN})).route("/unsupported",post(||async{StatusCode::UNSUPPORTED_MEDIA_TYPE})).route("/ordinary",post(||async{"not MCP"}));
  let t=tokio::spawn(async move{let _=axum::serve(l,router).await;});
  for (p,want) in [("auth",ProbeStatus::AuthRequired),("sse",ProbeStatus::AuthRequired),("unsupported",ProbeStatus::Unsupported),("ordinary",ProbeStatus::NonMcp)]{assert_eq!(diagnose(&format!("http://{a}/{p}")).await,want);}
  t.abort();
 }
}

#[cfg(test)]#[tokio::test]async fn timeout_is_not_reachable(){
 use axum::{Router,routing::post};
 let l=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let a=l.local_addr().unwrap();
 let t=tokio::spawn(async move{let _=axum::serve(l,Router::new().route("/mcp",post(||async{tokio::time::sleep(std::time::Duration::from_secs(60)).await;"late"}))).await;});
 assert_eq!(diagnose(&format!("http://{a}/mcp")).await,ProbeStatus::Timeout);t.abort();
}

#[cfg(test)]
mod lan_origin_tests {
 use super::*;
 #[test] fn only_authorized_literal_private_addresses() {
  for url in ["http://10.1.2.3:9010/mcp","http://172.31.2.3:9020/sse","https://192.168.1.4:8443/mcp","http://[fd00::42]:9010/mcp"] {
   assert!(validate_origin(url,Origin::Lan,true).is_ok(),"{url}");
   assert!(validate_origin(url,Origin::Lan,false).is_err(),"{url}");
   assert!(validate_endpoint(url).is_err(),"{url}");
  }
  for url in ["http://127.0.0.1:9010/mcp","http://8.8.8.8:9010/mcp","http://169.254.169.254:9010/mcp","http://100.64.0.1:9010/mcp","http://[::ffff:192.168.1.4]:9010/mcp","http://[fe80::1]:9010/mcp","http://[2001:4860::1]:9010/mcp","http://localhost:9010/mcp","http://192.168.1.4.example.org:9010/mcp","http://user:pass@192.168.1.4:9010/mcp","http://192.168.1.4:9010/mcp?token=secret","http://192.168.1.4:0/mcp","http://192.168.1.4:9010/"] {
   assert!(validate_origin(url,Origin::Lan,true).is_err(),"{url}");
  }
 }
}

#[cfg(test)]#[test]fn discovery_scope_limits_address_family(){assert!(ScanScope::Ipv4.accepts("http://127.0.0.1:9010/mcp"));assert!(!ScanScope::Ipv4.accepts("http://[::1]:9010/mcp"));assert!(ScanScope::Ipv6.accepts("http://[::1]:9010/mcp"));assert!(!ScanScope::All.accepts("http://192.168.1.1:9010/mcp"));}

#[cfg(test)]mod interface_scope_tests{use super::*;#[test]fn private_source_and_prefix_are_enforced(){let i=LanInterface{id:"fixture".into(),name:"fixture".into(),address:"192.168.10.8".parse().unwrap(),prefix:24};assert!(lan_targets(&i,&["http://192.168.10.20:9020/mcp".into()]).is_ok());for u in ["http://192.168.11.20:9020/mcp","http://127.0.0.1:9020/mcp","http://8.8.8.8:9020/mcp","http://192.168.10.20/mcp","http://192.168.10.20:9020/mcp?token=x"]{assert!(lan_targets(&i,&[u.into()]).is_err(),"{u}");}assert!(lan_targets(&i,&vec!["http://192.168.10.20:9020/mcp".into();33]).is_err());}#[test]fn ipv6_never_crosses_selected_prefix(){let i=LanInterface{id:"v6".into(),name:"v6".into(),address:"fd01:2:3:4::1".parse().unwrap(),prefix:64};assert!(lan_targets(&i,&["http://[fd01:2:3:4::a]:9020/mcp".into()]).is_ok());assert!(lan_targets(&i,&["http://[fd01:2:3:5::a]:9020/mcp".into()]).is_err());assert!(lan_targets(&i,&["http://192.168.10.20:9020/mcp".into()]).is_err());}}

#[cfg(test)]mod subnet_host_tests{use super::*;
 #[test]fn ipv4_host_bits_follow_actual_prefix(){let mut i=LanInterface{id:"fixture".into(),name:"fixture".into(),address:"192.168.10.8".parse().unwrap(),prefix:23};let ok=|i:&LanInterface,ip:&str|i.allows(ip.parse().unwrap());assert!(ok(&i,"192.168.10.255"));assert!(ok(&i,"192.168.11.0"));assert!(!ok(&i,"192.168.10.0"));assert!(!ok(&i,"192.168.11.255"));i.prefix=28;assert!(!ok(&i,"192.168.10.15"));assert!(ok(&i,"192.168.10.14"));i.prefix=31;assert!(ok(&i,"192.168.10.9"));}
 #[test]fn dedup_preserves_explicit_port(){let i=LanInterface{id:"fixture".into(),name:"fixture".into(),address:"192.168.10.8".parse().unwrap(),prefix:24};let a="http://192.168.10.20:80/mcp".to_owned();let b="http://192.168.10.20:080/mcp".to_owned();assert_eq!(lan_targets(&i,&[a.clone(),b]).unwrap(),vec![a]);}
}

#[cfg(test)]#[tokio::test]async fn router_remote_client_is_constructed_without_dns(){let u=validate_remote("https://nonexistent.example.com/mcp").unwrap();assert!(router_client(&u,Origin::Remote).await.is_ok());}

/// Router review reads only tool metadata, with bounded pagination and exact names.
/// Resource/prompt inventories are not requested because this router hides them.
pub async fn inspect_router_tools(input:&str,origin:Origin,authorized:bool,token:Option<&str>)->Result<(String,Vec<String>)>{
 let u=validate_origin(input,origin,authorized)?;
 anyhow::ensure!(!u.path().trim_end_matches('/').ends_with("/sse"),"Legacy SSE requires a reviewed bridge");
 anyhow::ensure!(token.is_none_or(|t|!t.is_empty()&&t.len()<=4096&&t.bytes().all(|b|b.is_ascii_graphic())),"Invalid source bearer credential");
 let http=router_client(&u,origin).await?;
 tokio::time::timeout(Duration::from_secs(15),async{
  let mut config=StreamableHttpClientTransportConfig::with_uri(u.to_string());if let Some(token)=token{config=config.auth_header(token);}
  let client=ClientInfo::default().serve(StreamableHttpClientTransport::with_client(http,config)).await.map_err(|_|anyhow::anyhow!("Source MCP initialization failed"))?;
  let name=client.peer_info().context("Missing source identity")?.server_info.name.chars().take(128).collect();
  let tools=async{
   let mut names=std::collections::BTreeSet::new();let mut cursors=std::collections::BTreeSet::new();let mut cursor=None;
   for _ in 0..10{
    let page=client.list_tools(cursor.take().map(|cursor|rmcp::model::PaginatedRequestParam{cursor:Some(cursor)})).await.map_err(|_|anyhow::anyhow!("Source tools/list failed"))?;
    for tool in page.tools{let name=tool.name.to_string();anyhow::ensure!(!name.is_empty()&&name.len()<=128&&!name.chars().any(char::is_control)&&names.insert(name),"Invalid or duplicate upstream tool name");}
    anyhow::ensure!(names.len()<=1000,"Source tool inventory exceeds limit");
    match page.next_cursor{None=>return Ok(names.into_iter().filter(|n|!crate::source_setup::management_tool(n)).collect::<Vec<_>>()),Some(next) if cursors.insert(next.clone())=>cursor=Some(next),_=>bail!("Repeated source page cursor")}
   }
   bail!("Source tool inventory exceeds page limit")
  }.await;
  let _=tokio::time::timeout(Duration::from_secs(2),client.cancel()).await;
  Ok((name,tools?))
 }).await?
}
