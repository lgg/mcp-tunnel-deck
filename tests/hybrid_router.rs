#![cfg(all(windows,feature="test-fixtures"))]
// Mandatory real-binary integration test in the existing single release Cargo gate.
// No cloud account, Docker daemon or hardware is touched by these fixtures.
#[path="fixtures/mcp_rpc.rs"]mod mcp_rpc;
use std::{collections::{BTreeMap,BTreeSet},path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering}},time::Duration};
use axum::{Router,Json,extract::Path,http::{HeaderMap,StatusCode},response::{IntoResponse,Response},routing::post};
use mcp_tunnel_deck::{bridge,config::{Config,Profile},discovery,router::{self,Plan,Selection},updates,vault::{DpapiVault,SecretProvider}};
use rmcp::{ServiceExt,RoleClient,model::{ClientInfo,CallToolRequestParam,CallToolResult},transport::{StreamableHttpClientTransport,streamable_http_client::StreamableHttpClientTransportConfig},service::RunningService};
use serde_json::{json,Value};
use tokio::{net::TcpListener,task::JoinHandle};
const AUTH:&str="fixture-ingress-token-123456789012345678901234567890";
const UPSTREAM:&str="fixture-upstream-token-123456789012345678901234567890";
struct Task<T>(JoinHandle<T>);
impl<T> Task<T>{async fn stop(mut self){self.0.abort();let _=(&mut self.0).await;}}
impl<T> Drop for Task<T>{fn drop(&mut self){self.0.abort();}}
fn port()->u16{std::net::TcpListener::bind(("127.0.0.1",0)).unwrap().local_addr().unwrap().port()}
async fn peer(label:&'static str)->(String,Task<()>,Arc<AtomicBool>){
 let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();
 let available=Arc::new(AtomicBool::new(true));let online=available.clone();
 let router=Router::new().route("/mcp",post(move|headers:HeaderMap,Json(request):Json<Value>|{let online=online.clone();async move{
   if !online.load(Ordering::Acquire){return StatusCode::SERVICE_UNAVAILABLE.into_response();}
   if headers.get("authorization").and_then(|v|v.to_str().ok())!=Some(concat!("Bearer ","fixture-upstream-token-123456789012345678901234567890")){return StatusCode::UNAUTHORIZED.into_response();}
   let result:Response=match mcp_rpc::reply(label,&request){Some(value)=>Json(value).into_response(),None=>StatusCode::ACCEPTED.into_response()};result
 }}));
 let task=Task(tokio::spawn(async move{axum::serve(listener,router).await.unwrap()}));
 (format!("http://{addr}/mcp"),task,available)
}
async fn connect(endpoint:&str,token:&str)->anyhow::Result<RunningService<RoleClient,ClientInfo>>{
 let http=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build()?;
 let transport=StreamableHttpClientTransport::with_client(http,StreamableHttpClientTransportConfig::with_uri(endpoint.to_owned()).auth_header(token));
 Ok(tokio::time::timeout(Duration::from_secs(8),ClientInfo::default().serve(transport)).await??)
}
async fn wait_connect(endpoint:&str,token:&str)->RunningService<RoleClient,ClientInfo>{
 let deadline=tokio::time::Instant::now()+Duration::from_secs(120);
 loop{if let Ok(c)=connect(endpoint,token).await{return c;}assert!(tokio::time::Instant::now()<deadline,"MCP startup timed out: {endpoint}");tokio::time::sleep(Duration::from_millis(200)).await;}
}
async fn call(client:&RunningService<RoleClient,ClientInfo>,name:&str,text:&str)->anyhow::Result<CallToolResult>{
 let arguments=Some(serde_json::from_value(json!({"text":text}))?);
 Ok(tokio::time::timeout(Duration::from_secs(40),client.call_tool(CallToolRequestParam{name:name.to_owned().into(),arguments})).await??)
}
fn assert_echo(value:CallToolResult,expected:&str){assert_ne!(value.is_error,Some(true));assert_eq!(serde_json::to_value(value).unwrap().pointer("/content/0/text").and_then(Value::as_str),Some(expected));}
fn selection(id:&str,ns:&str)->Selection{Selection{profile_id:id.into(),namespace:ns.into(),tools:BTreeSet::from(["echo".into()]),allow_write:false}}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn pinned_proxy_routes_real_stdio_and_http_with_exact_permissions(){
 let root=tempfile::tempdir().unwrap();let path=root.path();let vault=DpapiVault::new(path.join("secrets"));
 vault.put("fixture-ingress",AUTH.as_bytes()).unwrap();vault.put("fixture-http",UPSTREAM.as_bytes()).unwrap();vault.put("fixture-bridge",UPSTREAM.as_bytes()).unwrap();
 let install=path.join("router install — тест");std::fs::create_dir(&install).unwrap();
 let binary=updates::install_router(&install,path).await.expect("Mandatory pinned release download and checksum verification");binary.verify_registered(path).unwrap();
 let (http_a,a,_)=peer("docker-fixture").await;let (http_b,b,online)=peer("remote-fixture").await;let (http_c,c,initially_offline)=peer("offline-fixture").await;initially_offline.store(false,Ordering::Release);
 let bridge_port=port();let bridge_url=format!("http://127.0.0.1:{bridge_port}/mcp");
 let mut config=Config::default();config.profiles=vec![
  Profile{id:"http-a".into(),name:"Gateway fixture".into(),endpoint:http_a.clone(),probe_auth_secret:"fixture-http".into(),..Default::default()},
  Profile{id:"http-b".into(),name:"Remote host simulation".into(),endpoint:http_b.clone(),probe_auth_secret:"fixture-http".into(),..Default::default()},
  Profile{id:"http-c".into(),name:"Offline at launch".into(),endpoint:http_c.clone(),probe_auth_secret:"fixture-http".into(),..Default::default()},
  Profile{id:"native-fixture".into(),name:"Native fixture".into(),endpoint:bridge_url.clone(),probe_auth_secret:"fixture-bridge".into(),..Default::default()},
 ];
 let plan=Plan::build(&config,"router-fixture",binary.clone(),port(),"fixture-ingress".into(),vec![selection("native-fixture","native"),selection("http-a","docker"),selection("http-b","remote"),selection("http-c","offline")]).unwrap();
 let url=plan.endpoint();let profile=plan.profile("router-fixture".into(),"Router fixture".into()).unwrap();config.profiles.push(profile.clone());config.save(&path.join("config.json")).unwrap();
 let settings=bridge::Settings{executable:PathBuf::from(env!("CARGO_BIN_EXE_tunneldeck-fixture")),args:vec!["mcp-stdio".into(),"native".into()],cwd:path.to_owned(),port:bridge_port,env:BTreeMap::new(),allowed_tools:BTreeSet::from(["echo".into()]),token_secret_ref:"fixture-bridge".into(),allow_unauthenticated_local:false,ip:Default::default(),managed_config:true,secret_env:BTreeMap::new(),owner_profile:None,executable_sha256:None,network:None,docker:None,tool_digests:BTreeMap::new()};
 let secrets=path.join("secrets");let bridge_task=Task(tokio::spawn(async move{bridge::run(settings,&secrets).await.unwrap()}));
 let direct=wait_connect(&bridge_url,UPSTREAM).await;
 assert_echo(call(&direct,"echo","direct").await.unwrap(),"native:direct");
 let prepared=router::prepare(&profile,path,&vault).await.expect("Actual mcp-proxy --check must accept generated config");
 let plan_path=PathBuf::from(&prepared.args[1]);let owned_root=path.to_owned();
 let router_task=Task(tokio::spawn(async move{router::run(&plan_path,&owned_root).await.unwrap()}));
 let client=wait_connect(&url,AUTH).await;
 let http=reqwest::Client::builder().no_proxy().build().unwrap();
 assert_eq!(http.post(&url).send().await.unwrap().status(),StatusCode::UNAUTHORIZED);
 assert_eq!(http.get(format!("{url}admin/health")).bearer_auth(AUTH).send().await.unwrap().status(),StatusCode::NOT_FOUND);
 let listed=tokio::time::timeout(Duration::from_secs(15),client.list_tools(Default::default())).await.unwrap().unwrap();
 let names=listed.tools.iter().map(|t|t.name.to_string()).collect::<BTreeSet<_>>();
 assert_eq!(names,BTreeSet::from(["native__echo".into(),"docker__echo".into(),"remote__echo".into()]));
 for tool in &listed.tools{let schema=serde_json::to_value(tool).unwrap();assert_eq!(schema.pointer("/inputSchema/properties/text/type").and_then(Value::as_str),Some("string"));assert_eq!(schema.pointer("/annotations/readOnlyHint").and_then(Value::as_bool),Some(true));}
 let (n,d,r)=tokio::join!(call(&client,"native__echo","A"),call(&client,"docker__echo","B"),call(&client,"remote__echo","C"));
 assert_echo(n.unwrap(),"native:A");assert_echo(d.unwrap(),"docker-fixture:B");assert_echo(r.unwrap(),"remote-fixture:C");
 let blocked=call(&client,"docker__hidden","blocked").await;assert!(blocked.is_err()||blocked.unwrap().is_error==Some(true));
 // Two independent downstream sessions must coexist and direct route survives router stop.
 let second=connect(&url,AUTH).await.unwrap();assert_echo(call(&second,"docker__echo","second").await.unwrap(),"docker-fixture:second");
 online.store(false,Ordering::Release);let offline=call(&client,"remote__echo","offline").await;assert!(offline.is_err()||offline.unwrap().is_error==Some(true));
 assert_echo(call(&client,"native__echo","after-failure").await.unwrap(),"native:after-failure");
 second.cancel().await.unwrap();client.cancel().await.unwrap();
 router_task.stop().await;assert_echo(call(&direct,"echo","after-router-stop").await.unwrap(),"native:after-router-stop");direct.cancel().await.unwrap();
 assert!(!a.0.is_finished());assert!(!bridge_task.0.is_finished());a.stop().await;b.stop().await;c.stop().await;bridge_task.stop().await;
 thirty_source_runtime(path,&vault,binary).await;
}
async fn thirty_source_runtime(path:&std::path::Path,vault:&DpapiVault,binary:router::BinaryReceipt){
 let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();
 let routes=Router::new().route("/source/{index}",post(|Path(index):Path<usize>,headers:HeaderMap,Json(request):Json<Value>|async move{
  if headers.get("authorization").and_then(|v|v.to_str().ok())!=Some(concat!("Bearer ","fixture-upstream-token-123456789012345678901234567890")){return StatusCode::UNAUTHORIZED.into_response();}
  let label=format!("source-{index:02}");let Some(id)=request.get("id").cloned()else{return StatusCode::ACCEPTED.into_response();};
  let result=match request.get("method").and_then(Value::as_str){
   Some("tools/list")=>{
    let offset=if request.pointer("/params/cursor").and_then(Value::as_str)==Some("second"){15}else{0};
    let tools=(offset..offset+15).map(|i|json!({"name":format!("tool_{i:02}"),"description":"Read-only synthetic fixture","inputSchema":{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]},"annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}})).collect::<Vec<_>>();
    if offset==0{json!({"tools":tools,"nextCursor":"second"})}else{json!({"tools":tools})}
   }
   Some("tools/call")=>{
    let name=request.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
    if !(0..30).any(|i|name==format!("tool_{i:02}")){return Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Unknown fixture tool"}})).into_response();}
    let arg=request.pointer("/params/arguments/text").and_then(Value::as_str).unwrap_or("");
    json!({"content":[{"type":"text","text":format!("{label}:{arg}")}],"isError":false})
   }
   _=>return match mcp_rpc::reply(&label,&request){Some(value)=>Json(value).into_response(),None=>StatusCode::ACCEPTED.into_response()}
  };
  Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
 }));
 let server=Task(tokio::spawn(async move{axum::serve(listener,routes).await.unwrap()}));
 let mut config=Config::default();config.profiles=(0..30).map(|i|Profile{id:format!("source-{i:02}"),name:format!("Synthetic {i}"),endpoint:format!("http://{addr}/source/{i}"),probe_auth_secret:"fixture-http".into(),..Default::default()}).collect();
 let selections=(0..30).map(|i|Selection{profile_id:format!("source-{i:02}"),namespace:format!("s{i:02}"),tools:(0..30).map(|j|format!("tool_{j:02}")).collect(),allow_write:false}).collect();
 let plan=Plan::build(&config,"router-load-fixture",binary,port(),"fixture-ingress".into(),selections).unwrap();let endpoint=plan.endpoint();let profile=plan.profile("router-load-fixture".into(),"Load fixture".into()).unwrap();
 config.profiles.push(profile.clone());config.save(&path.join("config.json")).unwrap();
 let prepared=router::prepare(&profile,path,vault).await.unwrap();let plan_path=PathBuf::from(&prepared.args[1]);let owned_root=path.to_owned();
 let start=std::time::Instant::now();let task=Task(tokio::spawn(async move{router::run(&plan_path,&owned_root).await.unwrap()}));
 let client=wait_connect(&endpoint,AUTH).await;
 let expected=(0..30).flat_map(|i|(0..30).map(move|j|format!("s{i:02}__tool_{j:02}"))).collect::<BTreeSet<_>>();
 let mut found=BTreeSet::new();let mut cursor=None;let mut cursors=BTreeSet::new();
 for _ in 0..10{
  let page=tokio::time::timeout(Duration::from_secs(30),client.list_tools(cursor.take().map(|cursor|rmcp::model::PaginatedRequestParam{cursor:Some(cursor)}))).await.unwrap().unwrap();
  for t in page.tools{assert!(found.insert(t.name.to_string()),"Duplicate advertised tool");}
  match page.next_cursor{None=>break,Some(next)=>{assert!(cursors.insert(next.clone()),"Repeated pagination cursor");cursor=Some(next);}}
 }
 assert_eq!(found,expected);
 // Sample all sources with bounded parallelism below the ingress concurrency ceiling.
 for offset in (0..30).step_by(4){
  let requests=(offset..(offset+4).min(30)).map(|i|{let client=&client;async move{let result=call(client,&format!("s{i:02}__tool_29"),"load").await.unwrap();assert_echo(result,&format!("source-{i:02}:load"));}});
  futures_util::future::join_all(requests).await;
 }
 eprintln!("30-source/900-tool runtime fixture completed in {:?}",start.elapsed());
 client.cancel().await.unwrap();task.stop().await;server.stop().await;
}
