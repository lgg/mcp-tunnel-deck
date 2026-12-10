use anyhow::{bail,Context,Result};
use rmcp::{ServiceExt,model::{ClientInfo,ClientCapabilities,Implementation},transport::{StreamableHttpClientTransport,streamable_http_client::StreamableHttpClientTransportConfig}};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::{net::IpAddr,time::Duration};
pub fn validate_endpoint(input:&str)->Result<reqwest::Url>{
    let url=reqwest::Url::parse(input)?;
    if !matches!(url.scheme(),"http"|"https")||!url.username().is_empty()||url.password().is_some()||url.fragment().is_some()||url.query().is_some(){bail!("Invalid MCP endpoint");}
    let host=url.host_str().context("No endpoint host")?.trim_matches(['[',']']);
    if !host.parse::<IpAddr>().map(|ip|ip.is_loopback()).unwrap_or(false){bail!("Use a literal loopback IP (127.0.0.1 or ::1)");}
    Ok(url)
}
#[derive(Debug,Clone)]
pub struct ServerInfo{pub name:String,pub version:String,pub protocol_version:String,pub capabilities:Value,pub tools:Vec<String>,pub resources:Vec<String>,pub prompts:Vec<String>}
pub async fn probe(input:&str)->Result<ServerInfo>{connect(input,false).await}
pub async fn inspect(input:&str)->Result<ServerInfo>{connect(input,true).await}
async fn connect(input:&str,metadata:bool)->Result<ServerInfo>{
    validate_endpoint(input)?;
    tokio::time::timeout(Duration::from_secs(if metadata{8}else{3}),async{
        let http=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build()?;
        let transport=StreamableHttpClientTransport::with_client(http,StreamableHttpClientTransportConfig::with_uri(input.to_owned()));
        let info=ClientInfo{protocol_version:Default::default(),capabilities:ClientCapabilities::default(),client_info:Implementation::from_build_env()};
        let client=info.serve(transport).await?;
        let info=client.peer_info().context("No server initialize response")?;
        let mut result=ServerInfo{name:info.server_info.name.clone(),version:info.server_info.version.clone(),protocol_version:serde_json::to_value(&info.protocol_version)?.as_str().unwrap_or("unknown").to_owned(),capabilities:serde_json::to_value(&info.capabilities)?,tools:vec![],resources:vec![],prompts:vec![]};
        if metadata{
            if info.capabilities.tools.is_some(){if let Ok(items)=client.list_tools(Default::default()).await{result.tools=items.tools.iter().take(100).map(|t|t.name.to_string()).collect();}}
            if info.capabilities.resources.is_some(){if let Ok(items)=client.list_resources(Default::default()).await{result.resources=items.resources.iter().take(100).map(|t|t.name.clone()).collect();}}
            if info.capabilities.prompts.is_some(){if let Ok(items)=client.list_prompts(Default::default()).await{result.prompts=items.prompts.iter().take(100).map(|t|t.name.clone()).collect();}}
        }
        let _=tokio::time::timeout(Duration::from_millis(500),client.cancel()).await;
        Ok(result)
    }).await?
}
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(rename_all="PascalCase")]
pub struct Listener{pub local_address:String,pub local_port:u16,pub owning_process:u32,#[serde(default)]pub process_name:String}
#[derive(Clone,Debug)]pub struct Found{pub endpoint:String,pub pid:Option<u32>,pub process:String,pub info:ServerInfo}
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
pub async fn scan(explicit:Vec<String>)->Result<Vec<Found>>{
    let mut candidates=std::collections::BTreeMap::new();
    for url in explicit.into_iter().chain(["http://127.0.0.1:9010/mcp".into(),"http://127.0.0.1:9020/mcp".into(),"http://127.0.0.1:9030/mcp".into()]){
        if validate_endpoint(&url).is_ok(){candidates.insert(url,(None,String::new()));}
    }
    let listeners=listeners().await?;
    for l in listeners.into_iter().filter(|l|l.local_port>=1024).take(64){
        let host=if matches!(l.local_address.as_str(),"::"|"::1"){"[::1]"}else{"127.0.0.1"};
        let url=format!("http://{host}:{}/mcp",l.local_port);
        candidates.insert(url,(Some(l.owning_process),l.process_name));
    }
    let limit=std::sync::Arc::new(tokio::sync::Semaphore::new(8));
    let mut tasks=tokio::task::JoinSet::new();
    for(endpoint,(pid,process))in candidates.into_iter().take(100){
        let limit=limit.clone();tasks.spawn(async move{let _permit=limit.acquire_owned().await.ok()?;let info=probe(&endpoint).await.ok()?;Some(Found{endpoint,pid,process,info})});
    }
    let mut found=Vec::new();while let Some(result)=tasks.join_next().await{if let Ok(Some(item))=result{found.push(item);}}
    found.sort_by(|a,b|a.endpoint.cmp(&b.endpoint));Ok(found)
}
#[cfg(test)]mod tests{use super::*;#[test]fn rejects_external_and_credentials(){for url in ["https://example.com/mcp","http://127.0.0.1.evil.example/mcp","http://user:pass@127.0.0.1/mcp","http://127.0.0.1/mcp?token=secret"]{assert!(validate_endpoint(url).is_err());}assert!(validate_endpoint("http://[::1]:9030/mcp").is_ok());}}
