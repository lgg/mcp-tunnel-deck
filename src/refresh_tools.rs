//! Local tool inventory snapshots. No ChatGPT plugin/account binding.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},path::Path};
use crate::{config::Config,mcp_health::Key};

pub type Tools=BTreeMap<String,String>;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Row{acknowledged:Tools,current:Tools}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Store{rows:BTreeMap<String,Row>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub struct Notice{pub id:String,pub fingerprint:String,pub added:usize,pub removed:usize,pub changed:usize}

fn hash<T:Serialize>(v:&T)->Result<String>{Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(v)?)))}
fn canonical(v:Value)->Value{match v{Value::Object(m)=>{let sorted:BTreeMap<_,_>=m.into_iter().map(|(k,v)|(k,canonical(v))).collect();Value::Object(sorted.into_iter().collect())},Value::Array(a)=>Value::Array(a.into_iter().map(canonical).collect()),other=>other}}
pub fn insert(tools:&mut Tools,tool:Value)->Result<()>{
 let name=tool.get("name").and_then(Value::as_str).context("Tool without a name")?.to_owned();
 anyhow::ensure!(!name.is_empty()&&name.len()<=256&&!name.chars().any(char::is_control),"Invalid tool name");
 let v=canonical(tool);anyhow::ensure!(serde_json::to_vec(&v)?.len()<=512*1024,"Tool metadata too large");
 anyhow::ensure!(tools.insert(name,hash(&v)?).is_none()&&tools.len()<=1000,"Duplicate or excessive tool inventory");Ok(())
}
impl Store{
 pub fn load(path:&Path)->Result<Self>{
  if !path.exists(){return Ok(Self::default());}
  anyhow::ensure!(crate::sessions::plain_file(path)&&std::fs::metadata(path)?.len()<=16*1024*1024,"Invalid tool snapshot store");
  let store:Self=serde_json::from_slice(&std::fs::read(path)?)?;
  anyhow::ensure!(store.rows.len()<=100&&store.rows.values().all(|r|[&r.current,&r.acknowledged].into_iter().all(|m|m.len()<=1000&&m.values().all(|h|h.len()==64&&h.bytes().all(|b|b.is_ascii_hexdigit())))),"Invalid tool snapshots");Ok(store)
 }
 pub fn save(&self,path:&Path)->Result<()>{crate::config::atomic_write(path,&serde_json::to_vec(self)?)}
 pub fn observe(&mut self,id:&str,current:Tools)->bool{
  match self.rows.get_mut(id){
   Some(row) if row.current==current=>false,
   Some(row)=>{row.current=current;true},
   None=>{self.rows.insert(id.to_owned(),Row{acknowledged:current.clone(),current});true}
  }
 }
 pub fn reconcile(&mut self,config:&Config)->bool{
  let ids=targets(config).into_values().collect::<BTreeSet<_>>();let old=self.rows.len();self.rows.retain(|id,_|ids.contains(id));self.rows.len()!=old
 }
 pub fn notices(&self)->Vec<Notice>{
  self.rows.iter().filter(|(_,r)|r.acknowledged!=r.current).filter_map(|(id,r)|Some(Notice{id:id.clone(),fingerprint:hash(&r.current).ok()?,added:r.current.keys().filter(|n|!r.acknowledged.contains_key(*n)).count(),removed:r.acknowledged.keys().filter(|n|!r.current.contains_key(*n)).count(),changed:r.current.iter().filter(|(n,h)|r.acknowledged.get(*n).is_some_and(|old|old!=*h)).count()})).collect()
 }
 pub fn acknowledge(&mut self,id:&str,fingerprint:&str)->Result<()>{
  let row=self.rows.get_mut(id).context("Tool snapshot unavailable")?;
  anyhow::ensure!(hash(&row.current)?==fingerprint,"Tool inventory changed again; review before acknowledging");row.acknowledged=row.current.clone();Ok(())
 }
}

/// Track the locally exposed route once. A router-only backend is not itself
/// another exposed connection; a direct tunnel to that backend is.
pub fn targets(config:&Config)->BTreeMap<Key,String>{
 let routed=config.profiles.iter().filter_map(|p|p.router.as_ref()).flat_map(|r|r.sources.iter().map(|s|s.selection.profile_id.as_str())).collect::<BTreeSet<_>>();
 let direct=config.profiles.iter().filter(|p|p.tunnel.is_some()).flat_map(|p|p.depends_on.iter().map(String::as_str)).collect::<BTreeSet<_>>();
 let mut out=BTreeMap::new();
 for p in config.profiles.iter().filter(|p|p.router.is_some()){if let Some(key)=Key::of(p){out.insert(key,p.id.clone());}}
 for p in config.profiles.iter().filter(|p|p.router.is_none()&&p.tunnel.is_none()&&(!routed.contains(p.id.as_str())||direct.contains(p.id.as_str()))){if let Some(key)=Key::of(p){out.entry(key).or_insert_with(||p.id.clone());}}
 for p in config.profiles.iter().filter(|p|p.tunnel.is_some()){if let Some(key)=Key::of(p){out.entry(key).or_insert_with(||p.id.clone());}}
 out
}

#[cfg(test)]mod tests{
 use super::*;use serde_json::json;
 fn set(tools:Vec<Value>)->Tools{let mut map=Tools::new();for t in tools{insert(&mut map,t).unwrap();}map}
 #[test]fn changes_only_after_baseline_and_order_does_not_matter(){
  let a=json!({"name":"a","inputSchema":{"type":"object","properties":{}}});let b=json!({"name":"b","description":"old"});
  let mut store=Store::default();assert!(store.observe("r",set(vec![a.clone(),b.clone()])));assert!(store.notices().is_empty());
  assert!(!store.observe("r",set(vec![b.clone(),a.clone()])));assert!(store.notices().is_empty());
  let changed=json!({"name":"b","description":"new","_meta":{"openai/fileParams":["file"]}});
  assert!(store.observe("r",set(vec![changed.clone(),json!({"name":"c"})])));let n=store.notices().pop().unwrap();assert_eq!((n.added,n.removed,n.changed),(1,1,1));
  assert!(store.acknowledge("r","stale").is_err());store.acknowledge("r",&n.fingerprint).unwrap();assert!(store.notices().is_empty());
  let bytes=serde_json::to_vec(&store).unwrap();let restored:Store=serde_json::from_slice(&bytes).unwrap();assert!(restored.notices().is_empty());
 }
 #[test]fn revert_clears_pending(){let a=set(vec![json!({"name":"a"})]);let b=set(vec![json!({"name":"b"})]);let mut s=Store::default();s.observe("r",a.clone());s.observe("r",b);assert_eq!(s.notices().len(),1);s.observe("r",a);assert!(s.notices().is_empty());}
}

use crate::{config::Profile,discovery,vault::{DpapiVault,SecretProvider}};
use std::time::Duration;

/// Read the actual advertised tools/list, including metadata not represented in
/// the older typed MCP SDK. Never invoke a tool as part of this comparison.
pub async fn probe(profile:&Profile,root:&Path)->Result<Tools>{
 let url=discovery::validate_origin(&profile.endpoint,profile.origin,profile.lan_authorized)?;
 let token=if profile.probe_auth_secret.is_empty(){None}else{Some(DpapiVault::new(root.join("secrets")).get(&profile.probe_auth_secret)?)};
 let token=token.as_ref().map(|b|std::str::from_utf8(b)).transpose()?;
 anyhow::ensure!(token.is_none_or(|t|!t.is_empty()&&t.len()<=4096&&t.bytes().all(|b|b.is_ascii_graphic())),"Invalid MCP credential");
 let http=discovery::router_client(&url,profile.origin).await?;
 tokio::time::timeout(Duration::from_secs(20),async{
  if url.path().trim_end_matches('/').ends_with("/sse"){
   let client=discovery::open_legacy_sse(url,http,token).await?;
   let result=async{
    let mut tools=Tools::new();let mut cursor=None;let mut seen=BTreeSet::new();
    for _ in 0..20{
     let page=client.list_tools(cursor.take().map(|c|rmcp::model::PaginatedRequestParam{cursor:Some(c)})).await?;
     for tool in page.tools{insert(&mut tools,serde_json::to_value(tool)?)?;}
     match page.next_cursor{None=>return Ok(tools),Some(next) if seen.insert(next.clone())=>cursor=Some(next),_=>anyhow::bail!("Repeated tool-list cursor")}
    }anyhow::bail!("Tool-list page limit exceeded")
   }.await;
   let _=tokio::time::timeout(Duration::from_millis(500),client.cancel()).await;return result;
  }
  let mut session=HttpSession{http,url,token,session:None,version:None};
  let result=session.list().await;
  if session.session.is_some(){let _=tokio::time::timeout(Duration::from_millis(500),session.request(reqwest::Method::DELETE).send()).await;}
  result
 }).await?
}

struct HttpSession<'a>{http:reqwest::Client,url:reqwest::Url,token:Option<&'a str>,session:Option<reqwest::header::HeaderValue>,version:Option<String>}
impl HttpSession<'_>{
 fn request(&self,method:reqwest::Method)->reqwest::RequestBuilder{
  let mut req=self.http.request(method,self.url.clone()).header("Accept","application/json, text/event-stream");
  if let Some(token)=self.token{req=req.bearer_auth(token);}
  if let Some(id)=&self.session{req=req.header("Mcp-Session-Id",id);}
  if let Some(version)=&self.version{req=req.header("MCP-Protocol-Version",version);}
  req
 }
 async fn post(&mut self,request:Value,id:Option<u64>)->Result<Value>{
  let response=self.request(reqwest::Method::POST).json(&request).send().await?.error_for_status()?;
  if let Some(session)=response.headers().get("Mcp-Session-Id"){
   anyhow::ensure!(session.as_bytes().len()<=512,"Invalid MCP session identifier");self.session=Some(session.clone());
  }
  let Some(id)=id else{return Ok(Value::Null);};
  let value=read_reply(response,id).await?;
  anyhow::ensure!(value.get("jsonrpc").and_then(Value::as_str)==Some("2.0")&&value.get("id").and_then(Value::as_u64)==Some(id)&&value.get("error").is_none(),"MCP inventory request failed");
  value.get("result").cloned().context("MCP inventory reply has no result")
 }
 async fn list(&mut self)->Result<Tools>{
  use serde_json::json;
  let init=self.post(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"TunnelDeck inventory","version":env!("CARGO_PKG_VERSION")}}}),Some(1)).await?;
  let version=init.get("protocolVersion").and_then(Value::as_str).context("No MCP protocol version")?;
  anyhow::ensure!(version.len()<=40&&version.bytes().all(|b|b.is_ascii_digit()||b==b'-'),"Invalid MCP protocol version");self.version=Some(version.to_owned());
  self.post(json!({"jsonrpc":"2.0","method":"notifications/initialized"}),None).await?;
  let capabilities=init.get("capabilities").and_then(Value::as_object).context("Missing server capabilities")?;
  let mut tools=Tools::new();if !capabilities.contains_key("tools"){return Ok(tools);}
  let mut seen=BTreeSet::new();let mut cursor=None::<String>;
  for id in 2..22{
   let params=cursor.take().map(|cursor|json!({"cursor":cursor})).unwrap_or_else(||json!({}));
   let page=self.post(json!({"jsonrpc":"2.0","id":id,"method":"tools/list","params":params}),Some(id)).await?;
   let rows=page.get("tools").and_then(Value::as_array).context("Missing tools/list array")?;
   for tool in rows{insert(&mut tools,tool.clone())?;}
   match page.get("nextCursor"){
    None|Some(Value::Null)=>return Ok(tools),
    Some(Value::String(next)) if !next.is_empty()&&next.len()<=4096&&seen.insert(next.clone())=>cursor=Some(next.clone()),
    _=>anyhow::bail!("Invalid or repeated tool-list cursor"),
   }
  }anyhow::bail!("Tool-list page limit exceeded")
 }
}
async fn read_reply(mut response:reqwest::Response,id:u64)->Result<Value>{
 const LIMIT:usize=16*1024*1024;
 let kind=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v|v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
 if kind.starts_with("application/json"){
  let mut bytes=Vec::new();while let Some(chunk)=response.chunk().await?{anyhow::ensure!(bytes.len()+chunk.len()<=LIMIT,"Tool-list response too large");bytes.extend_from_slice(&chunk);}return Ok(serde_json::from_slice(&bytes)?);
 }
 anyhow::ensure!(kind.starts_with("text/event-stream"),"Unsupported MCP inventory response");
 let mut bytes=Vec::new();let mut event=Vec::new();let mut total=0usize;
 while let Some(chunk)=response.chunk().await?{
  total+=chunk.len();anyhow::ensure!(total<=LIMIT,"Tool-list stream too large");bytes.extend_from_slice(&chunk);
  let mut offset=0;
  while let Some(end)=bytes[offset..].iter().position(|b|*b==b'\n'){
   let end=offset+end;let line=&bytes[offset..end];let line=line.strip_suffix(b"\r").unwrap_or(line);offset=end+1;
   if line.is_empty(){
    if !event.is_empty(){let value:Value=serde_json::from_slice(&event)?;event.clear();if value.get("id").and_then(Value::as_u64)==Some(id){return Ok(value);}}
   }else if let Some(data)=line.strip_prefix(b"data:"){
    if !event.is_empty(){event.push(b'\n');}event.extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
   }
  }
  if offset>0{bytes.drain(..offset);}
 }
 anyhow::bail!("MCP inventory stream ended before its response")
}

#[cfg(test)]
#[tokio::test]
async fn http_inventory_preserves_raw_metadata_and_pagination(){
 use axum::{Router,Json,extract::Path as AxumPath,http::StatusCode,response::{IntoResponse,Response},routing::post};
 use serde_json::json;
 use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
 let changed=Arc::new(AtomicBool::new(false));let change=changed.clone();
 let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let port=listener.local_addr().unwrap().port();
 let app=Router::new().route("/{transport}",post(move|AxumPath(transport):AxumPath<String>,Json(request):Json<Value>|{let change=change.clone();async move{
  let Some(id)=request.get("id").cloned()else{return StatusCode::ACCEPTED.into_response();};
  let result=match request.get("method").and_then(Value::as_str){
   Some("initialize")=>json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}),
   Some("tools/list") if request.pointer("/params/cursor").is_none()=>json!({"tools":[{"name":"import_file","inputSchema":{"type":"object"},"_meta":{"openai/fileParams":if change.load(Ordering::Acquire){vec!["new"]}else{vec!["file"]}}}],"nextCursor":"page2"}),
   Some("tools/list")=>json!({"tools":[{"name":"export_file","inputSchema":{"type":"object"}}]}),
   _=>return StatusCode::BAD_REQUEST.into_response(),
  };
  let reply=json!({"jsonrpc":"2.0","id":id,"result":result});
  if transport=="events"{let response:Response=([("content-type","text/event-stream")],format!("data: {}\n\n",reply)).into_response();response}else{Json(reply).into_response()}
 }}));
 let task=tokio::spawn(async move{axum::serve(listener,app).await.unwrap()});
 let root=tempfile::tempdir().unwrap();
 let p=Profile{endpoint:format!("http://127.0.0.1:{port}/json"),..Default::default()};
 let original=probe(&p,root.path()).await.unwrap();assert_eq!(original.len(),2);
 let mut sse=p.clone();sse.endpoint=format!("http://127.0.0.1:{port}/events");assert_eq!(probe(&sse,root.path()).await.unwrap(),original);
 let mut store=Store::default();store.observe("endpoint",original);assert!(store.notices().is_empty());
 changed.store(true,Ordering::Release);store.observe("endpoint",probe(&p,root.path()).await.unwrap());
 let n=store.notices().pop().unwrap();assert_eq!((n.added,n.removed,n.changed),(0,0,1));task.abort();
}
