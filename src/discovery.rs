use anyhow::{bail,Context,Result};
use rmcp::{ServiceExt,model::{ClientInfo,ClientCapabilities,Implementation},transport::{StreamableHttpClientTransport,streamable_http_client::StreamableHttpClientTransportConfig}};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::{net::IpAddr,time::Duration};
use rmcp::transport::{SseClientTransport,sse_client::{SseClient,SseClientConfig,SseTransportError},common::client_side_sse::BoxedSseResponse};
use axum::http::Uri;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Origin { #[default] Local, Lan }

pub fn validate_endpoint(input:&str)->Result<reqwest::Url>{
    validate_origin(input, Origin::Local, false)
}

/// Only explicitly authorized literal RFC1918 IPv4 or ULA IPv6 origins are accepted.
/// No DNS resolution, public targets, link-local addresses or IPv4-mapped IPv6.
pub fn validate_origin(input:&str, origin:Origin, authorized:bool)->Result<reqwest::Url>{
    let url=reqwest::Url::parse(input)?;
    if !matches!(url.scheme(),"http"|"https")||!url.username().is_empty()||url.password().is_some()||url.fragment().is_some()||url.query().is_some(){bail!("Invalid MCP endpoint");}
    let host=url.host_str().context("No endpoint host")?.trim_matches(['[',']']);
    let ip:IpAddr=host.parse().map_err(|_|anyhow::anyhow!("Use a literal IP address; hostnames are not supported"))?;
    match origin {
        Origin::Local if !ip.is_loopback() => bail!("Use a literal loopback IP (127.0.0.1 or ::1)"),
        Origin::Lan => {
            if !authorized { bail!("Authorize this trusted LAN origin first"); }
            let private=match ip { IpAddr::V4(v)=>v.is_private()&&!matches!(v.octets()[3],0|255), IpAddr::V6(v)=>v.segments()[0]&0xfe00==0xfc00 };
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
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum TransportKind{Http,Sse}
#[derive(Debug,Clone)]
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
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ProbeStatus{Reachable,AuthRequired,AuthFailed,NonMcp,Unsupported,Unknown,Unreachable,Timeout}
impl ProbeStatus{pub fn key(self)->&'static str{match self{Self::Reachable=>"reachable",Self::AuthRequired=>"probe_auth_required",Self::AuthFailed=>"probe_auth_failed",Self::NonMcp=>"probe_non_mcp",Self::Unsupported=>"probe_unsupported",Self::Unknown=>"probe_unknown",Self::Unreachable=>"unreachable",Self::Timeout=>"probe_timeout"}}}
#[derive(Clone,Debug)]pub struct Found{pub endpoint:String,pub pid:Option<u32>,pub process:String,pub info:Option<ServerInfo>,pub status:ProbeStatus}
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
async fn remote_client(u:&reqwest::Url)->Result<reqwest::Client>{
    let host=u.host_str().context("Missing remote hostname")?;
    let addresses:Vec<_>=tokio::time::timeout(Duration::from_secs(3),tokio::net::lookup_host((host,443))).await??.take(33).collect();
    if addresses.is_empty()||addresses.len()>32||addresses.iter().any(|a|!public_ip(a.ip())){bail!("Remote DNS must resolve only to public addresses");}
    // Pin every validated resolution for the lifetime of this diagnostic. Never use a proxy or follow redirects.
    Ok(reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).resolve_to_addrs(host,&addresses).timeout(Duration::from_secs(3)).build()?)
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
 let result=connect_url(url.clone(),metadata,token).await;
 match result{Ok(info)=>(ProbeStatus::Reachable,Some(info)),Err(e)=>{
  let status=match reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(2)).build(){Ok(client)=>diagnose_client(url,client,token).await,Err(_)=>ProbeStatus::Unknown};let status=if token.is_some()&&status==ProbeStatus::AuthRequired{ProbeStatus::AuthFailed}else{status};
  (if status==ProbeStatus::Unknown&&e.to_string()=="MCP probe timed out"{ProbeStatus::Timeout}else{status},None)
 }}
}
#[cfg(windows)]
pub async fn listeners()->Result<Vec<Listener>>{
    let root=std::env::var_os("SystemRoot").context("SystemRoot is missing")?;
    let ps=std::path::PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let script=r#"$ErrorActionPreference='Stop'; @(Get-NetTCPConnection -State Listen | Where-Object { $_.LocalAddress -in @('127.0.0.1','::1','0.0.0.0','::') } | Select-Object -First 256 LocalAddress,LocalPort,OwningProcess,@{Name='ProcessName';Expression={ (Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).ProcessName }}) | ConvertTo-Json -Compress"#;
    let mut cmd=tokio::process::Command::new(ps);cmd.args(["-NoProfile","-NonInteractive","-Command",script]).creation_flags(0x08000000).kill_on_drop(true);
    let out=tokio::time::timeout(Duration::from_secs(12),cmd.output()).await??;
    if !out.status.success()||out.stdout.len()>256*1024{bail!("Unable to enumerate listening TCP ports");}
    let raw=String::from_utf8_lossy(&out.stdout);if raw.trim().is_empty(){return Ok(vec![]);}
    let mut v:Value=serde_json::from_str(raw.trim())?;
    if v.is_object(){v=Value::Array(vec![v]);}
    if let Some(items)=v.as_array_mut(){for item in items{if item.get("ProcessName").map(Value::is_null).unwrap_or(false){item["ProcessName"]=Value::String(String::new());}}}
    Ok(serde_json::from_value(v)?)
}
#[cfg(not(windows))]
pub async fn listeners()->Result<Vec<Listener>>{Ok(vec![])}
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
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,serde::Deserialize)]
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
        let limit=limit.clone();tasks.spawn(async move{let _permit=limit.acquire_owned().await.ok()?;let (status,info)=LocalProbe.verify(&endpoint,false,None).await;Some(Found{endpoint,pid,process,info,status})});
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
