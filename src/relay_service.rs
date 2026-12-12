//! Opt-in loopback MCP service and a single independent durable worker.
use crate::{relay::{self,Queue,Claimed},relay_config::{RelayConfig,Target},gate::Authorization};
use anyhow::{Context,Result};
use rmcp::{ServiceExt,ServerHandler,ErrorData as McpError,handler::server::{router::tool::ToolRouter,wrapper::Parameters},model::*,tool,tool_handler,tool_router,schemars,transport::{StreamableHttpClientTransport,streamable_http_client::StreamableHttpClientTransportConfig,streamable_http_server::{StreamableHttpService,session::local::LocalSessionManager}}};
use serde::Deserialize;
use serde_json::{json,Value};
use std::{path::Path,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},time::Duration};
use tokio::task::JoinHandle;
use axum::{Router,Json,extract::Request,http::StatusCode,middleware::{self,Next},response::{IntoResponse,Response},routing::get};

#[derive(Clone)]
struct Shared{queue:Arc<Mutex<Queue>>,config:Arc<RelayConfig>,alive:Arc<AtomicBool>,admitting:Arc<AtomicBool>,authorization:Arc<Mutex<Authorization>>}
impl Shared{
    fn with_queue<T>(&self,f:impl FnOnce(&mut Queue)->Result<T>)->Result<T>{let mut q=self.queue.lock().map_err(|_|anyhow::anyhow!("Queue lock unavailable"))?;f(&mut q)}
    fn allowed(&self)->bool{self.authorization.lock().map(|a|a.permits()).unwrap_or(false)}
    fn ready(&self)->bool{self.alive.load(Ordering::Acquire)&&self.admitting.load(Ordering::Acquire)&&self.allowed()&&self.with_queue(|q|q.paused()).is_ok_and(|paused|!paused)}
    fn check_schedule(&self)->Result<()>{if !self.ready(){anyhow::bail!("Relay is not ready or IP guard is waiting");}Ok(())}
    fn schedule<T>(&self,f:impl FnOnce(&mut Queue)->Result<T>)->Result<T>{self.with_queue(|q|{anyhow::ensure!(self.alive.load(Ordering::Acquire)&&self.admitting.load(Ordering::Acquire)&&self.allowed(),"Relay is not admitting tasks");f(q)})}
    fn claim(&self)->Result<Option<Claimed>>{self.with_queue(|q|{if !self.alive.load(Ordering::Acquire)||!self.admitting.load(Ordering::Acquire)||!self.allowed(){return Ok(None);}q.claim(relay::now())})}
}
#[derive(Clone)]
struct RelayServer{shared:Shared,tool_router:ToolRouter<Self>}
#[derive(Deserialize,schemars::JsonSchema)]struct ProbeArgs{delay_seconds:i64,request_key:String}
#[derive(Deserialize,schemars::JsonSchema)]struct ChatArgs{target:String,delay_seconds:i64,request_key:String}
#[derive(Deserialize,schemars::JsonSchema)]struct JobArgs{job_id:String}
#[derive(Deserialize,schemars::JsonSchema)]struct ListArgs{#[serde(default="default_limit")]limit:u32}
fn default_limit()->u32{20}
fn reply(result:Result<Value>)->std::result::Result<CallToolResult,McpError>{
    match result {Ok(value)=>Ok(CallToolResult::structured(value)),Err(e)=>Ok(CallToolResult::error(vec![Content::text(e.to_string())]))}
}
#[tool_router]
impl RelayServer{
    fn new(shared:Shared)->Self{Self{shared,tool_router:Self::tool_router()}}
    #[tool(description="Show worker readiness, pause state, version and locally approved target aliases.")]
    fn relay_health(&self)->std::result::Result<CallToolResult,McpError>{
        let s=&self.shared;
        reply(s.with_queue(|q|Ok(json!({"version":env!("CARGO_PKG_VERSION"),"worker_alive":s.alive.load(Ordering::Acquire),"paused":q.paused()?,"chat_enabled":s.config.chat_enabled,"ip_allowed":s.allowed(),"targets":s.config.targets.iter().map(|(alias,t)|json!({"alias":alias,"dry_run":t.dry_run,"max_per_day":t.max_per_day})).collect::<Vec<_>>()}))))
    }
    #[tool(description="Schedule a read-only one-shot Neo connectivity probe. Reuse a request key only to retry the same request.")]
    fn schedule_probe(&self,Parameters(a):Parameters<ProbeArgs>)->std::result::Result<CallToolResult,McpError>{
        reply((||{self.shared.check_schedule()?;self.shared.schedule(|q|Ok(serde_json::to_value(q.schedule("probe","","",&a.request_key,a.delay_seconds,5,relay::now())?)?))})())
    }
    #[tool(description="Schedule one locally configured fixed message for an approved alias. Do not use for repeated or limit-bypassing jobs. Dry-run does not write.")]
    fn schedule_chat_message(&self,Parameters(a):Parameters<ChatArgs>)->std::result::Result<CallToolResult,McpError>{
        reply((||{let s=&self.shared;s.check_schedule()?;if !s.config.chat_enabled{anyhow::bail!("Chat scheduling disabled locally");}let target=s.config.targets.get(&a.target).context("Unknown local target alias")?;let fp=target.fingerprint()?;s.schedule(|q|Ok(serde_json::to_value(q.schedule("chat",&a.target,&fp,&a.request_key,a.delay_seconds,target.max_per_day,relay::now())?)?))})())
    }
    #[tool(description="Get a persistent job by ID. Success means observed submission, not completion of the chat response.")]
    fn get_job(&self,Parameters(a):Parameters<JobArgs>)->std::result::Result<CallToolResult,McpError>{reply(self.shared.with_queue(|q|Ok(serde_json::to_value(q.get(&a.job_id)?.context("Unknown job ID")?)?)))}
    #[tool(description="List recent jobs, including cancelled and uncertain outcomes.")]
    fn list_jobs(&self,Parameters(a):Parameters<ListArgs>)->std::result::Result<CallToolResult,McpError>{reply(self.shared.with_queue(|q|Ok(json!({"jobs":q.list(a.limit)?}))))}
    #[tool(description="Cancel a pending job. A running dispatch cannot be recalled.")]
    fn cancel_job(&self,Parameters(a):Parameters<JobArgs>)->std::result::Result<CallToolResult,McpError>{reply(self.shared.with_queue(|q|Ok(serde_json::to_value(q.cancel(&a.job_id)?)?)))}
    #[tool(description="Persistently pause scheduling and claiming. Resume only from the local application.")]
    fn pause_queue(&self)->std::result::Result<CallToolResult,McpError>{reply(self.shared.with_queue(|q|{q.set_paused(true)?;Ok(json!({"paused":true}))}))}
}
#[tool_handler]
impl ServerHandler for RelayServer{
    fn get_info(&self)->ServerInfo{ServerInfo{protocol_version:ProtocolVersion::default(),capabilities:ServerCapabilities::builder().enable_tools().build(),server_info:Implementation::from_build_env(),instructions:Some("Finite one-shot jobs, locally approved targets only. Never replay an uncertain chat dispatch.".into())}}
}
pub struct RelayRuntime{shared:Shared,server:JoinHandle<()>,worker:JoinHandle<()>}
impl RelayRuntime{
    pub(crate) async fn start_guarded(config:RelayConfig,path:&Path,authorization:Authorization)->Result<Self>{
        config.validate()?;
        if !authorization.permits(){anyhow::bail!("IP guard blocked Relay startup");}
        let listener=tokio::net::TcpListener::bind(("127.0.0.1",config.port)).await.context("Relay port is unavailable")?;
        let queue=Queue::open(path)?;queue.recover()?;
        if !authorization.permits(){anyhow::bail!("IP authorization expired before Relay startup");}
        let shared=Shared{queue:Arc::new(Mutex::new(queue)),config:Arc::new(config),alive:Arc::new(AtomicBool::new(true)),admitting:Arc::new(AtomicBool::new(true)),authorization:Arc::new(Mutex::new(authorization))};
        let s=shared.clone();
        let service=StreamableHttpService::new(move||Ok(RelayServer::new(s.clone())),LocalSessionManager::default().into(),Default::default());
        let h=shared.clone();let r=shared.clone();
        let router=Router::new().nest_service("/mcp",service)
            .route("/health",get(||async{Json(json!({"status":"ok","version":env!("CARGO_PKG_VERSION")}))}))
            .route("/healthz",get(||async{Json(json!({"status":"ok","version":env!("CARGO_PKG_VERSION")}))}))
            .route("/ready",get(move||{let s=r.clone();async move{let ready=s.ready();(if ready{StatusCode::OK}else{StatusCode::SERVICE_UNAVAILABLE},Json(json!({"ready":ready})))}}))
            .layer(middleware::from_fn(local_request));
        let server=tokio::spawn(async move{let _=axum::serve(listener,router).await;h.alive.store(false,Ordering::Release);});
        let w=shared.clone();
        let worker=tokio::spawn(async move{worker_loop(w.clone()).await;w.alive.store(false,Ordering::Release);});
        Ok(Self{shared,server,worker})
    }
    pub fn alive(&self)->bool{self.shared.alive.load(Ordering::Acquire)&&!self.server.is_finished()&&!self.worker.is_finished()}
    pub(crate) fn set_authorization(&self,authorization:Authorization){if let Ok(mut a)=self.shared.authorization.lock(){*a=authorization;}}
    pub(crate) fn schedule_local(&self,kind:&str,target:&str,key:&str,delay:i64)->Result<relay::Job>{
        self.shared.check_schedule()?;
        match kind{
            "probe" if target.is_empty()=>self.shared.schedule(|q|q.schedule("probe","","",key,delay,5,relay::now())),
            "chat"=>{if !self.shared.config.chat_enabled{anyhow::bail!("Chat scheduling disabled locally");}let approved=self.shared.config.targets.get(target).context("Unknown local target alias")?;let fp=approved.fingerprint()?;self.shared.schedule(|q|q.schedule("chat",target,&fp,key,delay,approved.max_per_day,relay::now()))},
            _=>anyhow::bail!("Unknown task kind")
        }
    }
    pub(crate) fn quiesce_if_idle(&self)->Result<bool>{let q=match self.shared.queue.try_lock(){Ok(q)=>q,Err(std::sync::TryLockError::WouldBlock)=>return Ok(false),Err(_)=>anyhow::bail!("Queue lock unavailable")};if q.has_running()?{return Ok(false);}self.shared.admitting.store(false,Ordering::Release);Ok(true)}
    pub(crate) fn resume_admission(&self){self.shared.admitting.store(true,Ordering::Release);}
    pub(crate) fn try_snapshot(&self)->Result<Option<(bool,Vec<relay::Job>)>>{match self.shared.queue.try_lock(){Ok(q)=>Ok(Some((q.paused()?,q.list(100)?))),Err(std::sync::TryLockError::WouldBlock)=>Ok(None),Err(_)=>anyhow::bail!("Queue lock unavailable")}}
    pub fn jobs(&self)->Result<Vec<relay::Job>>{self.shared.with_queue(|q|q.list(100))}
    pub fn paused(&self)->Result<bool>{self.shared.with_queue(|q|q.paused())}
    pub fn pause(&self,value:bool)->Result<()>{self.shared.with_queue(|q|q.set_paused(value))}
    pub fn cancel(&self,id:&str)->Result<relay::Job>{self.shared.with_queue(|q|q.cancel(id))}
    pub fn resolve(&self,id:&str)->Result<bool>{self.shared.with_queue(|q|q.resolve(id))}
    pub async fn stop(self){
        self.set_authorization(Authorization::Blocked);self.shared.alive.store(false,Ordering::Release);
        self.server.abort();self.worker.abort();let _=self.server.await;let _=self.worker.await;
        let _=self.shared.with_queue(|q|{q.recover()?;Ok(())});
    }
}
async fn local_request(req:Request,next:Next)->Response{
    // Reject browser-origin requests and unexpected Host headers to mitigate loopback DNS rebinding.
    if req.headers().contains_key("origin"){return StatusCode::FORBIDDEN.into_response();}
    let host=req.headers().get("host").and_then(|v|v.to_str().ok()).or_else(||req.uri().authority().map(|a|a.as_str()));
    if !host.map(|v|v=="127.0.0.1"||v=="localhost"||v.strip_prefix("127.0.0.1:").or_else(||v.strip_prefix("localhost:")).and_then(|p|p.parse::<u16>().ok()).is_some()).unwrap_or(false){return StatusCode::FORBIDDEN.into_response();}
    next.run(req).await
}
async fn worker_loop(s:Shared){
    loop{
        if !s.alive.load(Ordering::Acquire){return;}
        if !s.allowed(){tokio::time::sleep(Duration::from_millis(500)).await;continue;}
        let claimed=match s.claim(){Ok(v)=>v,Err(_)=>return};
        if let Some(item)=claimed{
            let(status,detail)=if !s.allowed(){("retry","ip_guard_blocked")}
                else if item.job.kind=="probe"{dispatch(&s,&s.config.neo_url,PROBE,true).await}
                else{process_chat(&s,&item).await};
            if s.with_queue(|q|q.finish(&item.job.id,status,detail,relay::now())).is_err(){return;}
        }else{tokio::time::sleep(Duration::from_millis(500)).await;}
    }
}
const PROBE:&str="const pages = await browser.pages.list(); return {status:'succeeded',reason:'neo_reachable'};";
fn chat_code(t:&Target)->Result<String>{Ok(format!("const target = {};\nconst message = {};\nconst dryRun = {};\n{}",serde_json::to_string(&t.url)?,serde_json::to_string(&t.message)?,t.dry_run,include_str!("relay_chat.js")))}
async fn process_chat(s:&Shared,item:&Claimed)->(&'static str,&'static str){
    let config=&s.config;
    let Some(target)=config.targets.get(&item.job.target)else{return("blocked","local_target_configuration_changed");};
    if !config.chat_enabled||target.fingerprint().ok().as_deref()!=Some(item.fingerprint.as_str()){return("blocked","local_target_configuration_changed");}
    match chat_code(target){Ok(code)=>dispatch(s,&config.neo_url,&code,false).await,Err(_)=>("blocked","local_target_configuration_changed")}
}
async fn dispatch(s:&Shared,url:&str,code:&str,probe:bool)->(&'static str,&'static str){
    let mut invoked=false;
    let result=tokio::time::timeout(Duration::from_secs(75),async{
        let http=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build()?;
        let transport=StreamableHttpClientTransport::with_client(http,StreamableHttpClientTransportConfig::with_uri(url.to_owned()));
        let info=ClientInfo{protocol_version:Default::default(),capabilities:ClientCapabilities::default(),client_info:Implementation::from_build_env()};
        let client=info.serve(transport).await?;
        let tools=client.list_tools(Default::default()).await?;
        if !tools.tools.iter().any(|t|t.name.as_ref()=="run"){let _=client.cancel().await;return Ok::<_,anyhow::Error>(("blocked","neo_run_tool_missing"));}
        // The MCP handshake can take longer than the authorization lease. Never dispatch
        // a tool using a stale grant, even if the controller is paused or blocked.
        if !s.allowed()||!s.alive.load(Ordering::Acquire){let _=tokio::time::timeout(Duration::from_secs(2),client.cancel()).await;return Ok(("retry","ip_guard_blocked"));}
        invoked=true;
        let r=client.call_tool(CallToolRequestParam{name:"run".into(),arguments:json!({"code":code,"timeout":30000}).as_object().cloned()}).await?;
        if r.is_error==Some(true){anyhow::bail!("Neo tool failed");}
        let outcome=decode(r.into_typed::<Value>()?).context("Unexpected Neo outcome")?;
        // Closing the transport must not convert an observed successful result into uncertainty.
        let _=tokio::time::timeout(Duration::from_secs(2),client.cancel()).await;
        Ok(outcome)
    }).await;
    match result{Ok(Ok(outcome)) if !probe||outcome==("succeeded","neo_reachable")=>outcome,Ok(Ok(("blocked","neo_run_tool_missing")))=>("blocked","neo_run_tool_missing"),Ok(Ok(("retry","ip_guard_blocked")))=>("retry","ip_guard_blocked"),Ok(Ok(_))=>("failed","unexpected_probe_result"),_ if !invoked||probe=>("retry","neo_unavailable_or_probe_failed"),_=>("uncertain","neo_call_outcome_unknown")}
}
fn decode(mut v:Value)->Option<(&'static str,&'static str)>{
    if v.get("ok").and_then(Value::as_bool)==Some(false){return None;}
    if let Some(value)=v.get_mut("value"){v=value.take();}
    let pair=(v.get("status")?.as_str()?,v.get("reason")?.as_str()?);
    const ALLOWED:&[(&str,&str)]=&[
        ("succeeded","neo_reachable"),("succeeded","new_user_message_observed"),("dry_run","composer_ready_no_write"),("retry","generation_in_progress"),
        ("blocked","multiple_matching_tabs"),("blocked","chat_url_variant"),("blocked","chat_not_ready_or_login_required"),("blocked","existing_draft"),("blocked","snapshot_incomplete"),("blocked","composer_ref_ambiguous"),("blocked","chat_changed_before_input"),("blocked","composer_focus_not_verified"),
        ("uncertain","draft_written_send_not_verified"),("uncertain","send_ref_ambiguous_draft_retained"),("uncertain","chat_changed_after_input"),("uncertain","click_dispatched_delivery_not_confirmed"),("uncertain","send_focus_not_verified")];
    ALLOWED.iter().copied().find(|&p|p==pair)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[derive(Clone)]
    struct FakeNeo{tool_router:ToolRouter<Self>}
    #[derive(Deserialize,schemars::JsonSchema)]struct FakeRun{code:String,timeout:u64}
    #[tool_router]
    impl FakeNeo{
        fn new()->Self{Self{tool_router:Self::tool_router()}}
        #[tool(description="Fake local test peer; never opens a browser.")]
        fn run(&self,Parameters(a):Parameters<FakeRun>)->std::result::Result<CallToolResult,McpError>{
            Ok(if a.code.contains("neo_reachable")&&a.timeout==30000{CallToolResult::structured(json!({"ok":true,"value":{"status":"succeeded","reason":"neo_reachable"}}))}else{CallToolResult::error(vec![Content::text("Unexpected test input")])})
        }
    }
    #[tool_handler]
    impl ServerHandler for FakeNeo{fn get_info(&self)->ServerInfo{ServerInfo{capabilities:ServerCapabilities::builder().enable_tools().build(),..Default::default()}}}
    #[tokio::test]
    async fn relay_mcp_roundtrip(){
        let dir=tempfile::tempdir().unwrap();
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let port=listener.local_addr().unwrap().port();drop(listener);
        let peer=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let neo_port=peer.local_addr().unwrap().port();
        let fake=StreamableHttpService::new(||Ok(FakeNeo::new()),LocalSessionManager::default().into(),Default::default());
        let peer_task=tokio::spawn(async move{let _=axum::serve(peer,Router::new().nest_service("/mcp",fake)).await;});
        let mut cfg=RelayConfig::default();cfg.port=port;cfg.neo_url=format!("http://127.0.0.1:{neo_port}/mcp");
        let runtime=RelayRuntime::start_guarded(cfg,&dir.path().join("relay.sqlite3"),Authorization::Disabled).await.unwrap();
        let url=format!("http://127.0.0.1:{port}/mcp");
        let info=crate::discovery::inspect(&url).await.unwrap();assert_eq!(info.tools.len(),7);
        let client=ClientInfo::default().serve(StreamableHttpClientTransport::with_client(reqwest::Client::builder().no_proxy().build().unwrap(),StreamableHttpClientTransportConfig::with_uri(url))).await.unwrap();
        let result=client.call_tool(CallToolRequestParam{name:"schedule_probe".into(),arguments:json!({"delay_seconds":5,"request_key":"test-roundtrip"}).as_object().cloned()}).await.unwrap();
        assert_ne!(result.is_error,Some(true));assert_eq!(runtime.jobs().unwrap().len(),1);
        let _=client.cancel().await;
        tokio::time::timeout(Duration::from_secs(15),async{loop{if runtime.jobs().unwrap().first().map(|j|j.status.as_str()=="succeeded").unwrap_or(false){break;}tokio::time::sleep(Duration::from_millis(250)).await;}}).await.unwrap();
        runtime.stop().await;peer_task.abort();
    }
    #[tokio::test]
    async fn relay_authorization_expires_without_controller_refresh(){
        let d=tempfile::tempdir().unwrap();
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let port=listener.local_addr().unwrap().port();drop(listener);
        let mut cfg=RelayConfig::default();cfg.port=port;
        let runtime=RelayRuntime::start_guarded(cfg,&d.path().join("relay.sqlite3"),Authorization::Disabled).await.unwrap();
        use std::time::{Instant,SystemTime};
        runtime.set_authorization(Authorization::Fresh(crate::gate::ObservedAt{monotonic:Instant::now(),wall:SystemTime::now()-Duration::from_secs(5)}));
        assert!(!runtime.shared.allowed());assert!(!runtime.shared.ready());assert!(runtime.shared.check_schedule().is_err());
        runtime.set_authorization(Authorization::Fresh(crate::gate::ObservedAt::now()));assert!(runtime.shared.allowed());
        runtime.stop().await;
    }
    #[test]fn decodes_only_known_outcomes(){assert_eq!(decode(json!({"ok":true,"value":{"status":"succeeded","reason":"neo_reachable"}})),Some(("succeeded","neo_reachable")));assert!(decode(json!({"status":"succeeded","reason":"arbitrary"})).is_none());}
    #[test]fn message_is_json_literal(){let t=Target{message:"quote \" newline\nend".into(),..Target::default()};let code=chat_code(&t).unwrap();assert!(code.contains("quote \\\" newline\\nend"));}
}

#[cfg(test)]#[tokio::test]async fn quiescence_fences_claims_and_admission(){let d=tempfile::tempdir().unwrap();let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let port=listener.local_addr().unwrap().port();drop(listener);let mut cfg=RelayConfig::default();cfg.port=port;if cfg.neo_url==format!("http://127.0.0.1:{port}/mcp"){cfg.neo_url="http://127.0.0.1:9011/mcp".into();}let r=RelayRuntime::start_guarded(cfg,&d.path().join("q"),Authorization::Disabled).await.unwrap();r.pause(true).unwrap();assert!(!r.shared.ready());r.pause(false).unwrap();assert!(r.quiesce_if_idle().unwrap());assert!(r.schedule_local("probe","","blocked",5).is_err());assert!(r.shared.claim().unwrap().is_none());r.resume_admission();assert!(r.schedule_local("probe","","accepted",5).is_ok());r.stop().await;}
