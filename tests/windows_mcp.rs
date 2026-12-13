#![cfg(all(windows,feature="test-fixtures"))]
// Real upstream package metadata and authenticated bridge test. No desktop action
// or cloud account is required or invoked.
use std::{collections::BTreeSet,time::Duration};
use mcp_tunnel_deck::{bridge,config::Config,source_setup::Recipe,updates,vault::{DpapiVault,SecretProvider}};
use rmcp::{ServiceExt,model::ClientInfo,transport::{StreamableHttpClientTransport,streamable_http_client::StreamableHttpClientTransportConfig}};
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn real_windows_mcp_package_and_reviewed_bridge(){
 let root=tempfile::tempdir().unwrap();
 let work=root.path().join("Windows MCP test");std::fs::create_dir(&work).unwrap();
 let runtime=updates::install_uv(&work,root.path()).await.expect("Verified portable uv archive");
 assert_eq!(updates::install_uv(&work,root.path()).await.unwrap(),runtime);
 let port=std::net::TcpListener::bind(("127.0.0.1",0)).unwrap().local_addr().unwrap().port();
 let draft=Recipe::Windows.prepare(Some(&runtime),&work,root.path(),"source-windows-test".into(),port).await.expect("Real Windows MCP dependency preparation");
 let mut settings=draft.settings(root.path(),Default::default(),BTreeSet::from(["preview-only".into()])).await.unwrap();
 let vault_root=root.path().join("secrets");let vault=DpapiVault::new(vault_root.clone());
 let inventory=bridge::preview_catalog(&settings,Some(&vault)).await.expect("Real Windows MCP tools/list");
 for name in ["Screenshot","Snapshot","Click","Type"]{assert!(inventory.iter().any(|t|t.name==name),"Missing upstream tool {name}");}
 let selected=BTreeSet::from(["Screenshot".to_owned(),"Snapshot".to_owned()]);
 settings.allowed_tools=selected.clone();
 settings.tool_digests=inventory.iter().filter(|t|selected.contains(&t.name)).map(|t|(t.name.clone(),t.digest.clone())).collect();
 let token="windows-mcp-fixture-token-123456789012345678901234567890";
 vault.put(&settings.token_secret_ref,token.as_bytes()).unwrap();
 let mut config=Config::default();let profile=draft.stage(&settings,root.path(),&vault).unwrap();config.profiles.push(profile);config.save(&root.path().join("config.json")).unwrap();
 let endpoint=format!("http://127.0.0.1:{port}/mcp");
 let http=reqwest::Client::builder().no_proxy().build().unwrap();
 for _ in 0..2 {
  let s=settings.clone();let v=vault_root.clone();let task=tokio::spawn(async move{bridge::run(s,&v).await});
  let deadline=tokio::time::Instant::now()+Duration::from_secs(160);
  let client=loop{
   assert!(!task.is_finished(),"Real bridge exited during startup");
   let transport=StreamableHttpClientTransport::with_client(http.clone(),StreamableHttpClientTransportConfig::with_uri(endpoint.clone()).auth_header(token));
   if let Ok(Ok(c))=tokio::time::timeout(Duration::from_secs(5),ClientInfo::default().serve(transport)).await{break c;}
   assert!(tokio::time::Instant::now()<deadline,"Real bridge startup deadline");tokio::time::sleep(Duration::from_millis(300)).await;
  };
  assert_eq!(http.post(&endpoint).send().await.unwrap().status(),reqwest::StatusCode::UNAUTHORIZED);
  let list=client.list_tools(Default::default()).await.unwrap();
  assert_eq!(list.tools.iter().map(|t|t.name.to_string()).collect::<BTreeSet<_>>(),selected);
  client.cancel().await.unwrap();task.abort();let _=task.await;
 }
}
