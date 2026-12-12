//! Capability-scoped, loopback-only Streamable HTTP route to one authorized LAN MCP.
use crate::{config::Profile,gate::Authorization,discovery::Origin,tunnel_provider::Kind,vault::SecretProvider};
use anyhow::{bail,Context,Result};
use axum::{body::{Body,to_bytes},extract::{Request,State},http::{header,HeaderMap,Method,StatusCode},response::{IntoResponse,Response},Router};
use futures_util::StreamExt;
use std::{sync::{Arc,Mutex},time::Duration};
use tokio::{net::TcpListener,sync::Semaphore,task::JoinHandle};
use tokio_util::sync::CancellationToken;

const MAX_REQUEST:usize=8*1024*1024;
const MAX_RESPONSE:usize=64*1024*1024;
pub fn valid_capability(s:&str)->bool{s.len()==32&&s.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))}
pub fn new_capability()->String{uuid::Uuid::new_v4().simple().to_string()}
pub fn route_path(token:&str)->Result<String>{if !valid_capability(token){bail!("Generate a valid LAN route capability in the vault");}Ok(format!("/mcp/{token}"))}
pub fn route_url(port:u16,token:&str)->Result<String>{Ok(format!("http://127.0.0.1:{port}{}",route_path(token)?))}
#[derive(Clone)]
struct RelayState{
    target:reqwest::Url,http:reqwest::Client,route:String,host:String,forward_auth:bool,inbound_auth:Option<header::HeaderValue>,upstream_auth:Option<header::HeaderValue>,
    activation:Arc<Mutex<Option<(CancellationToken,Authorization)>>>,limit:Arc<Semaphore>,
}
pub struct Forwarder{url:String,activation:Arc<Mutex<Option<(CancellationToken,Authorization)>>>,task:Option<JoinHandle<()>>}
impl Forwarder{
    pub async fn start(p:&Profile,vault:&dyn SecretProvider)->Result<Self>{
        if p.origin==Origin::Local{bail!("Remote relay requires explicit non-local origin");}
        let target=p.endpoint_url()?;
        if target.path().trim_end_matches('/').ends_with("/sse"){bail!("LAN tunnel forwarding supports Streamable HTTP; legacy SSE may be inspected but requires a separate compatible secure route");}
        let binding=p.tunnel.as_ref().context("LAN tunnel binding missing")?;
        let (port,token)=if binding.provider==Kind::OpenAi{(0,new_capability())}else{
            let port=binding.lan_forward_port.context("Choose an unused LAN relay port")?;
            let secret=vault.get(&binding.lan_forward_secret).context("Generate and save LAN relay capability first")?;
            (port,std::str::from_utf8(&secret).context("Invalid LAN relay capability")?.to_owned())
        };
        if p.origin==Origin::Remote{let route=route_path(&token)?;let http=crate::discovery::router_client(&target,p.origin).await?;Self::start_guarded(target,http,port,route,binding.lan_forward_auth,None,None).await}else{Self::start_target(target,port,&token,binding.lan_forward_auth).await}
    }
    async fn start_target(target:reqwest::Url,port:u16,token:&str,forward_auth:bool)->Result<Self>{
        let route=route_path(token)?;let http=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(3)).read_timeout(Duration::from_secs(300)).build()?;
        Self::start_guarded(target,http,port,route,forward_auth,None,None).await
    }
    pub(crate) async fn start_router(target:reqwest::Url,http:reqwest::Client,token:&str,upstream:Option<&str>)->Result<Self>{
        anyhow::ensure!(valid_capability(token),"Invalid router route capability");
        let make_header=|value:&str|->Result<header::HeaderValue>{anyhow::ensure!(!value.is_empty()&&value.len()<=4096&&value.bytes().all(|b|b.is_ascii_graphic()),"Invalid router bearer credential");let mut h=header::HeaderValue::from_str(&format!("Bearer {value}"))?;h.set_sensitive(true);Ok(h)};
        Self::start_guarded(target,http,0,"/mcp".into(),false,Some(make_header(token)?),upstream.map(make_header).transpose()?).await
    }
    pub(crate) async fn start_router_ingress(target:reqwest::Url,port:u16,token:&str,internal:&str)->Result<Self>{
        anyhow::ensure!(token.len()>=32&&token.len()<=4096&&token.bytes().all(|b|b.is_ascii_graphic())&&valid_capability(internal),"Invalid router ingress credentials");
        let make=|value:&str|->Result<header::HeaderValue>{let mut h=header::HeaderValue::from_str(&format!("Bearer {value}"))?;h.set_sensitive(true);Ok(h)};
        let http=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(3)).read_timeout(Duration::from_secs(300)).build()?;
        Self::start_guarded(target,http,port,"/".into(),false,Some(make(token)?),Some(make(internal)?)).await
    }
    async fn start_guarded(target:reqwest::Url,http:reqwest::Client,port:u16,route:String,forward_auth:bool,inbound_auth:Option<header::HeaderValue>,upstream_auth:Option<header::HeaderValue>)->Result<Self>{
        let listener=TcpListener::bind(("127.0.0.1",port)).await.context("Unable to bind local MCP relay port")?;
        let port=listener.local_addr()?.port();
        let host=format!("127.0.0.1:{port}");
        let url=format!("http://{host}{route}");
        let activation=Arc::new(Mutex::new(None));
        let state=RelayState{target,http,route,host,forward_auth,inbound_auth,upstream_auth,activation:activation.clone(),limit:Arc::new(Semaphore::new(8))};
        let task=tokio::spawn(async move{let _=axum::serve(listener,Router::new().fallback(relay).with_state(state)).await;});
        Ok(Self{url,activation,task:Some(task)})
    }
    pub async fn close(mut self){self.set_enabled(false);if let Some(task)=self.task.take(){task.abort();let _=task.await;}}
    pub fn url(&self)->&str{&self.url}
    pub fn set_enabled(&self,enabled:bool){
        self.set_authorization(if enabled{Authorization::Disabled}else{Authorization::Blocked});
    }
    pub(crate) fn set_authorization(&self,authorization:Authorization){
        if let Ok(mut active)=self.activation.lock(){
            if authorization.permits(){if let Some((_,lease))=active.as_mut(){*lease=authorization;}else{*active=Some((CancellationToken::new(),authorization));}}
            else if let Some((token,_))=active.take(){token.cancel();}
        }
    }
}
impl Drop for Forwarder{fn drop(&mut self){self.set_enabled(false);if let Some(task)=self.task.take(){task.abort();}}}
fn same_capability(a:&[u8],b:&[u8])->bool{a.len()==b.len()&&a.iter().zip(b).fold(0u8,|acc,(x,y)|acc|(*x^*y))==0}
fn answer(status:StatusCode,message:&'static str)->Response{(status,message).into_response()}
fn copy_headers(from:&HeaderMap,to:&mut HeaderMap,names:&[&str]){
    for &name in names{if let Ok(name)=header::HeaderName::from_bytes(name.as_bytes()){for value in from.get_all(&name).iter(){to.append(name.clone(),value.clone());}}}
}
fn permits(state:&RelayState,token:&CancellationToken)->bool{
    !token.is_cancelled()&&state.activation.lock().ok().and_then(|v|v.as_ref().map(|(_,a)|a.permits())).unwrap_or(false)
}
async fn revoked(state:RelayState,token:CancellationToken){
    loop{
        if !permits(&state,&token){return;}
        tokio::select!{_=token.cancelled()=>return,_=tokio::time::sleep(Duration::from_millis(250))=>{}}
    }
}
async fn relay(State(state):State<RelayState>,request:Request)->Response{
    if request.uri().path()!=state.route||request.uri().query().is_some()||request.headers().get(header::HOST).and_then(|v|v.to_str().ok())!=Some(state.host.as_str()){
        return answer(StatusCode::NOT_FOUND,"Unknown route");
    }
    if state.inbound_auth.is_some()&&request.headers().contains_key(header::ORIGIN){return answer(StatusCode::FORBIDDEN,"Browser origins not accepted by router relay");}
    if let Some(expected)=&state.inbound_auth{let provided=request.headers().get(header::AUTHORIZATION);if provided.is_none_or(|v|!same_capability(v.as_bytes(),expected.as_bytes()))||request.headers().get_all(header::AUTHORIZATION).iter().count()!=1{return answer(StatusCode::UNAUTHORIZED,"Router backend authentication required");}}
    if !matches!(*request.method(),Method::GET|Method::POST|Method::DELETE){return answer(StatusCode::METHOD_NOT_ALLOWED,"Unsupported MCP method");}
    let Some((active,lease))=state.activation.lock().ok().and_then(|v|v.clone())else{return answer(StatusCode::SERVICE_UNAVAILABLE,"LAN route inactive");};
    if active.is_cancelled()||!lease.permits(){return answer(StatusCode::SERVICE_UNAVAILABLE,"LAN route inactive");}
    let Ok(permit)=state.limit.clone().try_acquire_owned()else{return answer(StatusCode::TOO_MANY_REQUESTS,"LAN route busy");};
    let (parts,body)=request.into_parts();
    let bytes=tokio::select!{
        _=revoked(state.clone(),active.clone())=>return answer(StatusCode::SERVICE_UNAVAILABLE,"LAN route inactive"),
        result=tokio::time::timeout(Duration::from_secs(10),to_bytes(body,MAX_REQUEST))=>match result{Ok(Ok(bytes))=>bytes,_=>return answer(StatusCode::PAYLOAD_TOO_LARGE,"Invalid or oversized request")}
    };
    let mut headers=HeaderMap::new();
    copy_headers(&parts.headers,&mut headers,&["accept","content-type","mcp-session-id","mcp-protocol-version","last-event-id"]);
    if let Some(auth)=&state.upstream_auth{headers.insert(header::AUTHORIZATION,auth.clone());}else if state.forward_auth{copy_headers(&parts.headers,&mut headers,&["authorization"]);}
    if !permits(&state,&active){return answer(StatusCode::SERVICE_UNAVAILABLE,"LAN route inactive");}
    let outgoing=state.http.request(parts.method,state.target.clone()).headers(headers).body(bytes);
    let response=tokio::select!{
        _=revoked(state.clone(),active.clone())=>return answer(StatusCode::SERVICE_UNAVAILABLE,"LAN route inactive"),
        result=outgoing.send()=>match result{Ok(response)=>response,Err(_)=>return answer(StatusCode::BAD_GATEWAY,"LAN origin unavailable")}
    };
    if response.status().is_redirection(){return answer(StatusCode::BAD_GATEWAY,"LAN origin redirect blocked");}
    let status=response.status();
    let mut headers=HeaderMap::new();
    copy_headers(response.headers(),&mut headers,&["content-type","mcp-session-id","mcp-protocol-version","cache-control"]);
    // No upstream Location, cookies or arbitrary OAuth discovery URLs escape this route.
    if status==StatusCode::UNAUTHORIZED{headers.insert(header::WWW_AUTHENTICATE,header::HeaderValue::from_static("Bearer"));}
    let mut total=0usize;
    let stream=response.bytes_stream().take_until(revoked(state,active)).map(move|chunk|{
        let _keep_permit=&permit;
        let chunk=chunk.map_err(|_|std::io::Error::other("LAN response interrupted"))?;
        total=total.saturating_add(chunk.len());
        if total>MAX_RESPONSE{return Err(std::io::Error::other("LAN response exceeds limit"));}
        Ok(chunk)
    });
    let mut result=Response::new(Body::from_stream(stream));*result.status_mut()=status;*result.headers_mut()=headers;result
}
#[cfg(test)]
mod tests{
    use super::*;
    use axum::{routing::post,http::HeaderMap};
    #[tokio::test]async fn guarded_route_is_exact_revocable_and_does_not_forward_unrelated_headers(){
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let origin=listener.local_addr().unwrap();
        let upstream=tokio::spawn(async move{let _=axum::serve(listener,Router::new().route("/fixed",post(|headers:HeaderMap|async move{
            assert!(headers.get("cookie").is_none());assert!(headers.get("authorization").is_none());assert_eq!(headers.get("mcp-protocol-version").unwrap(),"2025-03-26");"ok"
        }))).await;});
        let forward=Forwarder::start_target(reqwest::Url::parse(&format!("http://{origin}/fixed")).unwrap(),0,&new_capability(),false).await.unwrap();
        let client=reqwest::Client::builder().no_proxy().build().unwrap();
        assert_eq!(client.post(forward.url()).send().await.unwrap().status(),StatusCode::SERVICE_UNAVAILABLE);
        forward.set_enabled(true);
        assert_eq!(client.post(forward.url()).header("cookie","unrelated").header("authorization","Bearer unrelated").header("mcp-protocol-version","2025-03-26").send().await.unwrap().text().await.unwrap(),"ok");
        assert_eq!(client.post(format!("{}?route=other",forward.url())).send().await.unwrap().status(),StatusCode::NOT_FOUND);
        assert_eq!(client.post(format!("{}/other",forward.url())).send().await.unwrap().status(),StatusCode::NOT_FOUND);
        forward.set_enabled(false);
        assert_eq!(client.post(forward.url()).send().await.unwrap().status(),StatusCode::SERVICE_UNAVAILABLE);
        upstream.abort();
    }
    #[tokio::test]async fn expired_gate_cannot_authorize_forwarding(){
        use crate::gate::ObservedAt;
        let f=Forwarder::start_target(reqwest::Url::parse("http://127.0.0.1:1/mcp").unwrap(),0,&new_capability(),false).await.unwrap();
        f.set_authorization(Authorization::Fresh(ObservedAt{monotonic:std::time::Instant::now(),wall:std::time::SystemTime::now()-Duration::from_secs(5)}));
        assert_eq!(reqwest::Client::builder().no_proxy().build().unwrap().post(f.url()).send().await.unwrap().status(),StatusCode::SERVICE_UNAVAILABLE);
    }
    #[tokio::test]async fn redirect_is_blocked(){
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let origin=listener.local_addr().unwrap();
        let upstream=tokio::spawn(async move{let _=axum::serve(listener,Router::new().route("/fixed",post(||async{axum::response::Redirect::temporary("http://127.0.0.1:1/other")}))).await;});
        let forward=Forwarder::start_target(reqwest::Url::parse(&format!("http://{origin}/fixed")).unwrap(),0,&new_capability(),true).await.unwrap();
        forward.set_enabled(true);
        let response=reqwest::Client::builder().no_proxy().build().unwrap().post(forward.url()).send().await.unwrap();
        assert_eq!(response.status(),StatusCode::BAD_GATEWAY);assert!(response.headers().get("location").is_none());upstream.abort();
    }
}

#[cfg(test)]#[tokio::test]async fn router_guard_separates_credentials_and_blocks_redirects(){let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let origin=listener.local_addr().unwrap();let server=tokio::spawn(async move{let _=axum::serve(listener,Router::new().route("/fixed",axum::routing::post(|headers:HeaderMap|async move{assert_eq!(headers.get(header::AUTHORIZATION).unwrap(),"Bearer upstream-only");assert!(headers.get("cookie").is_none());axum::response::Redirect::temporary("http://127.0.0.1:1/other")}))).await;});let target=reqwest::Url::parse(&format!("http://{origin}/fixed")).unwrap();let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap();let token=new_capability();let guard=Forwarder::start_router(target,client,&token,Some("upstream-only")).await.unwrap();guard.set_enabled(true);let http=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap();assert_eq!(http.post(guard.url()).send().await.unwrap().status(),StatusCode::UNAUTHORIZED);let response=http.post(guard.url()).bearer_auth(&token).header("cookie","ignored").send().await.unwrap();assert_eq!(response.status(),StatusCode::BAD_GATEWAY);assert!(response.headers().get("location").is_none());guard.close().await;server.abort();}

#[cfg(test)]#[tokio::test]async fn router_ingress_only_exposes_exact_mcp_path(){let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();let token="external-authentication-token-123456";let internal=new_capability();let expected=internal.clone();let upstream=tokio::spawn(async move{let _=axum::serve(listener,Router::new().route("/",axum::routing::post(move|h:HeaderMap|{let expected=expected.clone();async move{assert_eq!(h.get(header::AUTHORIZATION).unwrap().to_str().unwrap(),format!("Bearer {expected}")); "ok"}})).route("/admin",axum::routing::get(||async{"never"}))).await;});let guard=Forwarder::start_router_ingress(reqwest::Url::parse(&format!("http://{addr}/")).unwrap(),0,token,&internal).await.unwrap();guard.set_enabled(true);let client=reqwest::Client::builder().no_proxy().build().unwrap();assert_eq!(client.post(guard.url()).send().await.unwrap().status(),StatusCode::UNAUTHORIZED);assert_eq!(client.post(guard.url()).bearer_auth(token).header("origin","https://example.com").send().await.unwrap().status(),StatusCode::FORBIDDEN);assert_eq!(client.get(format!("{}admin",guard.url())).bearer_auth(token).send().await.unwrap().status(),StatusCode::NOT_FOUND);assert_eq!(client.post(guard.url()).bearer_auth(token).send().await.unwrap().text().await.unwrap(),"ok");guard.close().await;upstream.abort();}
