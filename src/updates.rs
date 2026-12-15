//! Verified release downloads. Official client and public app use separate trust/auth scopes.
use anyhow::{bail,Context,Result};
use serde::Deserialize;
use sha2::{Digest,Sha256};
use std::{fs,io::{Read,Write},path::{Path,PathBuf},time::Duration};
const API:&str="https://api.github.com";
pub const CLIENT_REPO:&str="openai/tunnel-client";
pub const APP_REPO:&str="lgg/mcp-tunnel-deck";
const SCREENSHOT_REPO:&str="ZhaiSoul/screenshot-mcp";
const SCREENSHOT_TAG:&str="v0.1";
const SCREENSHOT_ASSET:&str="screenshot-mcp-v0.1-windows-x64.zip";
const SCREENSHOT_SHA:&str="133676f924e5819b43a406c7f72be33b7657c8310ad47421f86488ec29f29dbb";
const SCREENSHOT_SIZE:u64=3873739;
const SCREENSHOT_ID:u64=409027093;
const UV_REPO:&str="astral-sh/uv";
const UV_TAG:&str="0.13.15";
const UV_ASSET:&str="uv-x86_64-pc-windows-msvc.zip";
const UV_SHA:&str="acd56d3aa1f34368c52f7f5d3230abdf3e17f43247c396c0096821f5219b5c6c";
const UV_SIZE:u64=16060919;
const UV_ID:u64=869648563;
const MOBILE_TAG:&str="1.0.21";
const MOBILE_SCRIPT:&str="node_modules/@mobilenext/mobile-mcp/lib/index.js";
const NODE_TAG:&str="v22.24.0";
const NODE_ASSET:&str="node-v22.24.0-win-x64.zip";
// Reviewed from https://nodejs.org/dist/v22.24.0/SHASUMS256.txt.
const NODE_SHA:&str="4263b6f719b291ceec663d4416100e745429f3981e76eb97d362409e635e3366";
#[derive(Clone,Debug,serde::Serialize,Deserialize)]
pub struct Release{pub tag_name:String,pub name:Option<String>,pub body:Option<String>,pub draft:bool,pub prerelease:bool,pub assets:Vec<Asset>}
#[derive(Clone,Debug,serde::Serialize,Deserialize)]
pub struct Asset{pub id:u64,pub name:String,pub size:u64,pub digest:Option<String>}
pub fn parse_tag(tag:&str)->Result<semver::Version>{
    let version=semver::Version::parse(tag.strip_prefix('v').context("Expected v-prefixed release tag")?)?;
    if !version.pre.is_empty()||!version.build.is_empty()||format!("v{version}")!=tag{bail!("Only stable canonical release tags are accepted");}Ok(version)
}
fn allowed_repo(repo:&str)->Result<()>{if !matches!(repo,CLIENT_REPO|APP_REPO|SCREENSHOT_REPO|UV_REPO){bail!("Untrusted release repository");}Ok(())}
fn http()->Result<reqwest::Client>{Ok(reqwest::Client::builder().user_agent("MCP-TunnelDeck").timeout(Duration::from_secs(90)).redirect(reqwest::redirect::Policy::none()).build()?)}
pub async fn latest(repo:&str,token:Option<&str>)->Result<Release>{
    latest_at(&http()?,API,repo,token).await
}
async fn latest_at(client:&reqwest::Client,api:&str,repo:&str,token:Option<&str>)->Result<Release>{
    allowed_repo(repo)?;if repo!=APP_REPO&&token.is_some(){bail!("Do not send private credentials to a public component repository");}
    let mut req=client.get(format!("{api}/repos/{repo}/releases/latest")).header("Accept","application/vnd.github+json");
    if let Some(token)=token{req=req.bearer_auth(token);}
    let mut res=req.send().await.map_err(|_|anyhow::anyhow!("Release metadata request failed"))?.error_for_status().map_err(|e|anyhow::anyhow!("Release metadata HTTP status: {}",e.status().map(|s|s.as_u16()).unwrap_or(0)))?;let mut bytes=Vec::new();
    while let Some(chunk)=res.chunk().await?{if bytes.len()+chunk.len()>2*1024*1024{bail!("Release metadata too large");}bytes.extend_from_slice(&chunk);}
    let release:Release=serde_json::from_slice(&bytes)?;parse_tag(&release.tag_name)?;
    if release.draft||release.prerelease{bail!("Release is not stable");}Ok(release)
}
impl Release{
    pub fn asset(&self,repo:&str)->Result<&Asset>{
        allowed_repo(repo)?;
        let expected=if repo==SCREENSHOT_REPO{anyhow::ensure!(self.tag_name==SCREENSHOT_TAG,"Only the reviewed screenshot pin is supported");SCREENSHOT_ASSET.to_owned()}else if repo==UV_REPO{anyhow::ensure!(self.tag_name==UV_TAG,"Only the reviewed uv pin is supported");UV_ASSET.to_owned()}else if repo==CLIENT_REPO{format!("tunnel-client-{}-windows-amd64.zip",self.tag_name)}else{format!("TunnelDeck-{}-windows-x64.zip",self.tag_name)};
        let mut matches=self.assets.iter().filter(|a|a.name==expected);let first=matches.next().context("Windows x64 release asset not found")?;if matches.next().is_some(){bail!("Ambiguous Windows x64 release asset");}Ok(first)
    }
}
pub fn verified_asset<'a>(release:&'a Release,repo:&str)->Result<&'a str>{
    let asset=release.asset(repo)?;let expected=asset.digest.as_deref().and_then(|s|s.strip_prefix("sha256:")).context("Release has no SHA-256 asset digest; use manual download")?;
    if expected.len()!=64||!expected.bytes().all(|b|b.is_ascii_hexdigit())||asset.size==0||asset.size>200*1024*1024{bail!("Invalid release asset metadata");}
    if repo==SCREENSHOT_REPO{anyhow::ensure!(asset.size==SCREENSHOT_SIZE&&asset.id==SCREENSHOT_ID&&expected.eq_ignore_ascii_case(SCREENSHOT_SHA),"Screenshot release does not match the reviewed pin");}
    if repo==UV_REPO{anyhow::ensure!(asset.size==UV_SIZE&&asset.id==UV_ID&&expected.eq_ignore_ascii_case(UV_SHA),"uv release does not match the reviewed pin");}
    Ok(expected)
}
pub async fn download(repo:&str,release:&Release,token:Option<&str>,directory:&Path)->Result<PathBuf>{
    download_at(&http()?,API,repo,release,token,directory,approved_redirect).await
}
fn approved_redirect(url:&reqwest::Url)->bool{
    url.scheme()=="https"&&url.username().is_empty()&&url.password().is_none()&&url.fragment().is_none()&&url.port_or_known_default()==Some(443)&&matches!(url.host_str(),Some("release-assets.githubusercontent.com"|"objects.githubusercontent.com"|"github.com"))
}
async fn download_at(client:&reqwest::Client,api:&str,repo:&str,release:&Release,token:Option<&str>,directory:&Path,redirect_ok:impl Fn(&reqwest::Url)->bool)->Result<PathBuf>{
    allowed_repo(repo)?;if repo==SCREENSHOT_REPO{anyhow::ensure!(release.tag_name==SCREENSHOT_TAG,"Unsupported screenshot release");}else if repo==UV_REPO{anyhow::ensure!(release.tag_name==UV_TAG,"Unsupported uv release");}else{parse_tag(&release.tag_name)?;}if release.draft||release.prerelease{bail!("Release is not stable");}if repo!=APP_REPO&&token.is_some(){bail!("Unexpected token for public release");}
    let asset=release.asset(repo)?;let expected=verified_asset(release,repo)?;
    fs::create_dir_all(directory)?;
    let url=if api==API&&token.is_none(){format!("https://github.com/{repo}/releases/download/{}/{}",release.tag_name,asset.name)}else{format!("{api}/repos/{repo}/releases/assets/{}",asset.id)};
    let mut request=client.get(url).header("Accept","application/octet-stream");
    if let Some(token)=token{request=request.bearer_auth(token);}
    let mut response=request.send().await.map_err(|_|anyhow::anyhow!("Release asset request failed"))?;
    if response.status().is_redirection(){
        let url=reqwest::Url::parse(response.headers().get("location").context("Missing release redirect")?.to_str()?)?;
        if !redirect_ok(&url){bail!("Unexpected release download redirect");}
        // Never forward the authorization header to the CDN.
        response=client.get(url).send().await.map_err(|_|anyhow::anyhow!("Release asset CDN request failed"))?;
    }
    if response.status().is_redirection(){bail!("Unexpected additional release redirect");}
    let mut response=response.error_for_status().map_err(|e|anyhow::anyhow!("Release asset HTTP status: {}",e.status().map(|s|s.as_u16()).unwrap_or(0)))?;
    let mut tmp=tempfile::NamedTempFile::new_in(directory)?;let mut hash=Sha256::new();let mut count=0_u64;
    while let Some(chunk)=response.chunk().await.map_err(|_|anyhow::anyhow!("Release asset stream interrupted"))?{count=count.saturating_add(chunk.len() as u64);if count>asset.size{bail!("Release asset exceeds expected size");}hash.update(&chunk);tmp.write_all(&chunk)?;}
    if count!=asset.size||format!("{:x}",hash.finalize())!=expected.to_ascii_lowercase(){bail!("Release asset digest or size mismatch");}
    tmp.as_file().sync_all()?;let dest=directory.join(&asset.name);tmp.persist(&dest).map_err(|e|e.error)?;Ok(dest)
}
pub fn extract_verified(archive:&Path,destination:&Path)->Result<()>{extract_verified_limit(archive,destination,512)}
fn extract_verified_limit(archive:&Path,destination:&Path,max_entries:usize)->Result<()>{
    if destination.exists(){bail!("Destination already exists");}
    let parent=destination.parent().context("No extraction parent")?;fs::create_dir_all(parent)?;
    let staging=tempfile::tempdir_in(parent)?;
    let mut zip=zip::ZipArchive::new(fs::File::open(archive)?)?;
    if zip.len()>max_entries{bail!("Archive has too many entries");}
    let mut total=0_u64;let mut seen=std::collections::BTreeSet::new();
    for i in 0..zip.len(){
        let mut file=zip.by_index(i)?;let rel=file.enclosed_name().context("Unsafe archive path")?;
        let rel=rel.to_path_buf();
        if rel.components().any(|c|!matches!(c,std::path::Component::Normal(_)))||rel.as_os_str().is_empty(){bail!("Unsafe archive entry");}
        if rel.components().any(|c|{let s=c.as_os_str().to_string_lossy();let stem=s.split('.').next().unwrap_or("").to_ascii_uppercase();s.ends_with(['.',' '])||s.contains([':', '\\'])||matches!(stem.as_str(),"CON"|"PRN"|"AUX"|"NUL"|"COM1"|"COM2"|"COM3"|"COM4"|"COM5"|"COM6"|"COM7"|"COM8"|"COM9"|"LPT1"|"LPT2"|"LPT3"|"LPT4"|"LPT5"|"LPT6"|"LPT7"|"LPT8"|"LPT9")})||file.unix_mode().map(|m|m&0o170000==0o120000).unwrap_or(false){bail!("Unsupported archive entry");}
        if !seen.insert(rel.to_string_lossy().to_ascii_lowercase()){bail!("Duplicate archive entry");}
        let dest=staging.path().join(&rel);
        if file.is_dir(){fs::create_dir_all(&dest)?;continue;}
        total=total.checked_add(file.size()).context("Archive size overflow")?;if total>500*1024*1024{bail!("Expanded archive too large");}
        if let Some(dir)=dest.parent(){fs::create_dir_all(dir)?;}
        let size=file.size();let mut out=fs::OpenOptions::new().create_new(true).write(true).open(&dest)?;
        let copied=std::io::copy(&mut file.by_ref().take(size+1),&mut out)?;
        if copied!=size{bail!("Archive entry size mismatch");}
        out.sync_all()?;
    }
    fs::rename(staging.path(),destination)?;Ok(())
}
// Compare every directory and regular file, including DLLs and auxiliary files. Never execute
// a pre-existing, unverified installation or overwrite a version with different contents.
fn installed_tree(root:&Path)->Result<std::collections::BTreeMap<PathBuf,Option<String>>>{installed_tree_with_limit(root,1024,500*1024*1024)}
fn installed_tree_with_limit(root:&Path,max_files:usize,max_bytes:u64)->Result<std::collections::BTreeMap<PathBuf,Option<String>>>{
 let mut files=std::collections::BTreeMap::new();let mut stack=vec![(root.to_path_buf(),0usize)];let mut bytes=0u64;
 while let Some((dir,depth))=stack.pop(){
  if depth>16||!crate::sessions::plain_directory(&dir){bail!("Unsafe client directory");}
  for entry in fs::read_dir(&dir)?{let path=entry?.path();let relative=path.strip_prefix(root)?.to_path_buf();
   if files.len()>=max_files{bail!("Too many installed client entries");}
   if crate::sessions::plain_directory(&path){files.insert(relative,None);stack.push((path,depth+1));}
   else if crate::sessions::plain_file(&path){bytes=bytes.checked_add(fs::metadata(&path)?.len()).context("Client size overflow")?;if bytes>max_bytes{bail!("Installed client too large");}files.insert(relative,Some(digest_file(&path)?));}
   else{bail!("Unsafe installed client entry");}
  }
 }Ok(files)
}
pub async fn install_client(portable:&Path,release:&Release)->Result<PathBuf>{
    let tag=parse_tag(&release.tag_name)?;if release.draft||release.prerelease{bail!("Release is not stable");}
    let root=portable.join("bin/tunnel-client");let target=root.join(&release.tag_name);
    crate::platform::secure_private_directory(&root)?;
    let downloads=portable.join("data/downloads");crate::platform::secure_private_directory(&downloads)?;let archive=download(CLIENT_REPO,release,None,&downloads).await?;
    let scratch=tempfile::tempdir_in(&root)?;let extracted=scratch.path().join("verified");
    extract_verified(&archive,&extracted)?;
    let binary=crate::tunnel::find_binary(&extracted,"tunnel-client.exe")?;
    let relative=binary.strip_prefix(&extracted)?.to_path_buf();
    let version=crate::tunnel::version(&binary).await.ok().and_then(|v|semver::Version::parse(&v).ok());
    if !version.is_some_and(|v|(v.major,v.minor,v.patch)==(tag.major,tag.minor,tag.patch)&&v.pre.is_empty()){bail!("Downloaded client failed its version check");}
    if target.exists(){
     if installed_tree(&target)?!=installed_tree(&extracted)?{bail!("Existing client version differs from the verified release; select a trusted existing client or move the conflicting version aside");}
    }else{fs::rename(&extracted,&target)?;}
    Ok(target.join(relative))
}
#[cfg(test)]#[test]fn installed_client_reuse_requires_exact_tree(){
 let d=tempfile::tempdir().unwrap();let a=d.path().join("a");let b=d.path().join("b");fs::create_dir(&a).unwrap();fs::create_dir(&b).unwrap();
 fs::write(a.join("tunnel-client.exe"),b"fixture").unwrap();fs::write(b.join("tunnel-client.exe"),b"fixture").unwrap();assert_eq!(installed_tree(&a).unwrap(),installed_tree(&b).unwrap());
 fs::write(b.join("extra.dll"),b"unexpected").unwrap();assert_ne!(installed_tree(&a).unwrap(),installed_tree(&b).unwrap());
 fs::remove_file(b.join("extra.dll")).unwrap();fs::write(b.join("tunnel-client.exe"),b"changed").unwrap();assert_ne!(installed_tree(&a).unwrap(),installed_tree(&b).unwrap());
}
pub fn digest_file(path:&Path)->Result<String>{
    let mut f=fs::File::open(path)?;let mut hasher=Sha256::new();let mut buf=[0u8;65536];loop{let n=f.read(&mut buf)?;if n==0{break;}hasher.update(&buf[..n]);}Ok(format!("{:x}",hasher.finalize()))
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn tags_strict(){assert!(parse_tag("v0.1.0").is_ok());assert!(parse_tag("../bad").is_err());assert!(parse_tag("v0.1.0-beta.1").is_err());}
}

pub async fn stage_app(portable:&Path,release:&Release,token:Option<&str>)->Result<(PathBuf,String)>{
    let current=semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
    if parse_tag(&release.tag_name)?<=current{bail!("Release is not newer than the running application");}
    // Each attempt has its own directory. An interrupted or failed preflight never blocks a retry.
    let root=portable.join("data/staged").join(format!("{}-{}",release.tag_name,uuid::Uuid::new_v4().simple()));
    let archive=download(APP_REPO,release,token,&portable.join("data/downloads")).await?;
    verify_stage(&archive,&root,&release.tag_name).await
}
async fn verify_stage(archive:&Path,root:&Path,tag:&str)->Result<(PathBuf,String)>{
    extract_verified(archive,root)?;
    let result=async{
        let binary=crate::tunnel::find_binary(&root,"TunnelDeck.exe")?;
        crate::replace_app::validate_binary(&binary)?;
        let digest=digest_file(&binary)?;
        let mut cmd=tokio::process::Command::new(&binary);cmd.arg("--self-check").arg(tag).kill_on_drop(true);
        #[cfg(windows)]cmd.creation_flags(0x08000000);
        let status=tokio::time::timeout(Duration::from_secs(15),cmd.status()).await??;
        if !status.success()||digest_file(&binary)?!=digest{bail!("New binary failed verified preflight; current executable is unchanged");}
        Ok((binary,digest))
    }.await;
    if result.is_err(){let _=fs::remove_dir_all(&root);}result
}

#[cfg(test)]mod mock_release_tests{
 use super::*;
 use axum::{Router,routing::get,http::{StatusCode,HeaderMap},response::IntoResponse};
 async fn server(router:Router)->(String,tokio::task::JoinHandle<()>){
  let l=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let a=l.local_addr().unwrap();let t=tokio::spawn(async move{let _=axum::serve(l,router).await;});(format!("http://{a}"),t)
 }
 fn release(bytes:&[u8])->Release{Release{tag_name:"v9.0.0".into(),name:None,body:None,draft:false,prerelease:false,assets:vec![Asset{id:7,name:"TunnelDeck-v9.0.0-windows-x64.zip".into(),size:bytes.len() as u64,digest:Some(format!("sha256:{:x}",Sha256::digest(bytes)))}]}}
 #[tokio::test]async fn metadata_auth_and_invalid(){
  let (api,t)=server(Router::new().route("/repos/lgg/mcp-tunnel-deck/releases/latest",get(|h:HeaderMap|async move{
   if h.get("authorization").and_then(|v|v.to_str().ok())!=Some("Bearer local-fixture"){return (StatusCode::UNAUTHORIZED,"").into_response();}
   (StatusCode::OK,"{invalid").into_response()
  }))).await;
  let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap();assert!(latest_at(&client,&api,APP_REPO,None).await.unwrap_err().to_string().contains("401"));
  assert!(latest_at(&client,&api,APP_REPO,Some("local-fixture")).await.is_err());
  assert!(latest_at(&client,&api,CLIENT_REPO,Some("local-fixture")).await.is_err());t.abort();
 }
 #[tokio::test]async fn download_redirect_strips_auth_and_verifies_digest(){
  let (cdn,ct)=server(Router::new().route("/zip",get(|h:HeaderMap|async move{if h.contains_key("authorization"){return (StatusCode::FORBIDDEN,"").into_response();}(StatusCode::OK,"fixture").into_response()}))).await;
  let location=format!("{cdn}/zip");let dest=location.clone();
  let (api,t)=server(Router::new().route("/repos/lgg/mcp-tunnel-deck/releases/assets/7",get(move|h:HeaderMap|{let location=location.clone();async move{
   if h.get("authorization").and_then(|v|v.to_str().ok())!=Some("Bearer local-fixture"){return StatusCode::UNAUTHORIZED.into_response();}
   (StatusCode::FOUND,[("location",location)]).into_response()
  }}))).await;
  let dir=tempfile::tempdir().unwrap();let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap();
  let path=download_at(&client,&api,APP_REPO,&release(b"fixture"),Some("local-fixture"),dir.path(),|u|u.as_str()==dest).await.unwrap();
  assert_eq!(fs::read(&path).unwrap(),b"fixture");
  assert!(download_at(&client,&api,APP_REPO,&release(b"wrong!!"),Some("local-fixture"),dir.path(),|u|u.as_str()==dest).await.is_err());assert!(download_at(&client,&api,APP_REPO,&release(b"longer fixture"),Some("local-fixture"),dir.path(),|u|u.as_str()==dest).await.is_err());
  assert!(download_at(&client,&api,APP_REPO,&release(b"fixture"),Some("local-fixture"),dir.path(),approved_redirect).await.is_err());
  assert_eq!(fs::read(&path).unwrap(),b"fixture");assert_eq!(fs::read_dir(dir.path()).unwrap().count(),1);t.abort();ct.abort();
 }
 #[test]fn archive_failures_leave_destination_absent(){
  use zip::{ZipWriter,write::SimpleFileOptions};
  let dir=tempfile::tempdir().unwrap();
  for (i,names) in [vec!["../escape"],vec!["CON.txt"],vec!["A.exe","a.exe"]].into_iter().enumerate(){
   let archive=dir.path().join(format!("{i}.zip"));let mut z=ZipWriter::new(fs::File::create(&archive).unwrap());for name in names{z.start_file(name,SimpleFileOptions::default()).unwrap();z.write_all(b"fixture").unwrap();}z.finish().unwrap();
   let out=dir.path().join(format!("out-{i}"));assert!(extract_verified(&archive,&out).is_err());assert!(!out.exists());
  }
 }
 #[test]fn release_redirect_and_asset_are_strict(){
  for u in ["http://github.com/x","https://github.com.evil.example/x","https://user@github.com/x","https://github.com:444/x"]{assert!(!approved_redirect(&u.parse().unwrap()));}
  let mut r=release(b"x");r.assets.push(r.assets[0].clone());assert!(r.asset(APP_REPO).is_err());
 }
}

#[cfg(test)]#[tokio::test]async fn oversized_metadata_and_old_versions_are_rejected_before_download(){
 use axum::{Router,routing::get};
 let l=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let base=format!("http://{}",l.local_addr().unwrap());
 let task=tokio::spawn(async move{let _=axum::serve(l,Router::new().route("/repos/lgg/mcp-tunnel-deck/releases/latest",get(||async{"x".repeat(2*1024*1024+1)}))).await;});
 let client=reqwest::Client::builder().no_proxy().build().unwrap();assert!(latest_at(&client,&base,APP_REPO,None).await.unwrap_err().to_string().contains("too large"));task.abort();
 let d=tempfile::tempdir().unwrap();for tag in ["v0.0.1",concat!("v",env!("CARGO_PKG_VERSION")),"v9.0.0-beta.1"]{let r=Release{tag_name:tag.into(),name:None,body:None,draft:false,prerelease:false,assets:vec![]};assert!(stage_app(d.path(),&r,None).await.is_err());}assert!(!d.path().join("data").exists());
}
#[cfg(test)]#[tokio::test]async fn invalid_staged_executable_leaves_current_files_unchanged(){
 use zip::{ZipWriter,write::SimpleFileOptions};
 let d=tempfile::tempdir().unwrap();let current=d.path().join("TunnelDeck.exe");fs::write(&current,b"current").unwrap();let archive=d.path().join("bad.zip");let mut z=ZipWriter::new(fs::File::create(&archive).unwrap());z.start_file("TunnelDeck.exe",SimpleFileOptions::default()).unwrap();z.write_all(b"invalid").unwrap();z.finish().unwrap();
 let staged=d.path().join("stage");assert!(verify_stage(&archive,&staged,"v9.0.0").await.is_err());assert!(!staged.exists());assert_eq!(fs::read(current).unwrap(),b"current");
}

#[cfg(test)]#[tokio::test]async fn truncated_http_download_never_replaces_existing_archive(){
 use tokio::io::{AsyncReadExt,AsyncWriteExt};
 let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
 let api=format!("http://{}",listener.local_addr().unwrap());
 let peer=tokio::spawn(async move{
  let (mut socket,_)=listener.accept().await.unwrap();let mut request=Vec::new();
  while !request.ends_with(b"\r\n\r\n"){let mut byte=[0u8;1];if socket.read_exact(&mut byte).await.is_err(){return;}request.push(byte[0]);if request.len()>16384{return;}}
  socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nfi").await.unwrap();socket.shutdown().await.unwrap();
 });
 let dir=tempfile::tempdir().unwrap();let name="TunnelDeck-v9.0.0-windows-x64.zip";let original=dir.path().join(name);fs::write(&original,b"original").unwrap();
 let release=Release{tag_name:"v9.0.0".into(),name:None,body:None,draft:false,prerelease:false,assets:vec![Asset{id:7,name:name.into(),size:7,digest:Some(format!("sha256:{:x}",Sha256::digest(b"fixture")))}]};
 let client=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).redirect(reqwest::redirect::Policy::none()).build().unwrap();
 assert!(download_at(&client,&api,APP_REPO,&release,Some("test-key"),dir.path(),approved_redirect).await.is_err());
 assert_eq!(fs::read(original).unwrap(),b"original");assert_eq!(fs::read_dir(dir.path()).unwrap().count(),1);peer.await.unwrap();
}

/// Read-only metadata; third-party clients are never installed by the OpenAI updater.
pub async fn public_provider_release(kind:&str)->Result<String>{
 if kind!="cloudflare"{bail!("No verified automatic release feed for this provider");}
 let client=reqwest::Client::builder().user_agent("MCP-TunnelDeck").timeout(Duration::from_secs(15)).redirect(reqwest::redirect::Policy::none()).build()?;
 let mut response=client.get("https://api.github.com/repos/cloudflare/cloudflared/releases/latest").header("Accept","application/vnd.github+json").send().await?.error_for_status()?;
 let mut bytes=Vec::new();while let Some(chunk)=response.chunk().await?{if bytes.len()+chunk.len()>2*1024*1024{bail!("Provider metadata too large");}bytes.extend_from_slice(&chunk);}
 let release:Release=serde_json::from_slice(&bytes)?;let version=semver::Version::parse(release.tag_name.trim_start_matches('v'))?;if release.draft||release.prerelease||!version.pre.is_empty(){bail!("Provider release is not stable");}Ok(version.to_string())
}


/// Install FastMCP and a pinned private Python runtime. Wheels are hash-locked;
// no global Python, PATH change, package scripts or unreviewed source builds.
pub async fn install_router(selected:&Path,data:&Path)->Result<crate::router::BinaryReceipt>{
 use crate::router::{self,BinaryReceipt};
 anyhow::ensure!(selected.is_absolute()&&crate::sessions::plain_directory(selected),"Select an existing, writable installation directory");
 let root=selected.join("TunnelDeck-router");crate::platform::secure_private_directory(&root)?;
 for (_,row) in components(data)?{
  if row.kind=="router"&&row.directory.parent()==Some(root.as_path())&&row.intact(){
   let path=row.binary();let receipt=BinaryReceipt{sha256:digest_file(&path)?,path,tag:router::TAG.into()};receipt.register(data)?;return Ok(receipt);
  }
 }
 let uvx=install_uv(selected,data).await?;let uv=uvx.with_file_name("uv.exe");verify_managed_binary(data,&uvx)?;
 let scratch=tempfile::tempdir_in(&root)?;let stage=scratch.path().join("install");crate::platform::secure_private_directory(&stage)?;
 let runtime=stage.join("runtime");let packages=stage.join("packages");let cache=scratch.path().join("cache");
 let lock=scratch.path().join("requirements.lock");crate::config::atomic_write(&lock,include_bytes!("../router/requirements.lock"))?;
 let uv_command=||{let mut cmd=tokio::process::Command::new(&uv);cmd.env_clear();for key in ["SystemRoot","WINDIR","TEMP","TMP","USERPROFILE","LOCALAPPDATA","APPDATA"]{if let Some(v)=std::env::var_os(key){cmd.env(key,v);}}cmd.env("UV_PYTHON_INSTALL_DIR",&runtime).env("UV_CACHE_DIR",&cache).env("UV_NO_PROGRESS","1").env("UV_NO_MODIFY_PATH","1").arg("--no-config");cmd};
 let mut cmd=uv_command();cmd.args(["python","install",router::PYTHON_VERSION,"--no-bin"]);
 let out=crate::tunnel::bounded_output(cmd,256*1024,Duration::from_secs(300)).await?;anyhow::ensure!(out.status.success(),"Private Python installation failed");
 // uv creates a minor-version junction even with --no-bin. The exact runtime
 // is used directly, so remove only the known junction before recording the tree.
 let alias=runtime.join("cpython-3.12-windows-x86_64-none");
 if fs::symlink_metadata(&alias).is_ok(){anyhow::ensure!(!crate::sessions::plain_directory(&alias),"Unexpected Python alias directory");fs::remove_dir(&alias)?;}
 let python=stage.join(router::PYTHON_RELATIVE);anyhow::ensure!(crate::sessions::plain_file(&python),"Pinned Python executable missing");
 let mut cmd=uv_command();cmd.args(["pip","sync"]).arg(&lock).arg("--target").arg(&packages).arg("--python").arg(&python).args(["--require-hashes","--only-binary",":all:","--link-mode","copy","--quiet"]);
 let out=crate::tunnel::bounded_output(cmd,256*1024,Duration::from_secs(300)).await?;anyhow::ensure!(out.status.success(),"FastMCP hash-locked dependency installation failed");
 let relative=PathBuf::from(router::PYTHON_RELATIVE);
 let initial=root.join(router::TAG);let target=if fs::symlink_metadata(&initial).is_ok(){root.join(format!("{}-repair-{}",router::TAG,uuid::Uuid::new_v4().simple()))}else{initial};
 // The managed CPython is relocatable; use its actual interpreter rather than
 // a venv shim so Windows listener ownership is bound to the real process PID.
 fs::rename(&stage,&target)?;
 let result:Result<BinaryReceipt>=async{
  let path=target.join(&relative);let cmd=router::python_command(&path,"import site,sys; site.addsitedir(sys.argv[1]); import importlib.metadata as m; from fastmcp import FastMCP,Client; from fastmcp.server import create_proxy; print(m.version('fastmcp'))")?;
  let out=crate::tunnel::bounded_output(cmd,32768,Duration::from_secs(30)).await?;
  anyhow::ensure!(out.status.success()&&String::from_utf8_lossy(&out.stdout).trim()==router::TAG,"FastMCP version/import check failed (status {}): {} {}",out.status,String::from_utf8_lossy(&out.stdout).chars().take(400).collect::<String>(),String::from_utf8_lossy(&out.stderr).chars().take(1800).collect::<String>());
  let tree=installed_tree_with_limit(&target,30000,1024*1024*1024)?;let receipt=BinaryReceipt{sha256:digest_file(&path)?,path,tag:router::TAG.into()};
  register_component(data,"router",router::TAG,&target,&relative,tree)?;receipt.register(data)?;Ok(receipt)
 }.await;
 // Preserve any failed tree for inspection; never recursively delete an
 // unverified directory after it has left our private staging directory.
 result
}

pub async fn install_screenshot(selected:&Path,data:&Path)->Result<PathBuf>{
 anyhow::ensure!(selected.is_absolute()&&crate::sessions::plain_directory(selected),"Select an existing, writable installation directory");
 let root=selected.join("TunnelDeck-screenshot");crate::platform::secure_private_directory(&root)?;
 let downloads=data.join("source-downloads");crate::platform::secure_private_directory(&downloads)?;
 let release=Release{tag_name:SCREENSHOT_TAG.into(),name:None,body:None,draft:false,prerelease:false,assets:vec![Asset{id:SCREENSHOT_ID,name:SCREENSHOT_ASSET.into(),size:SCREENSHOT_SIZE,digest:Some(format!("sha256:{SCREENSHOT_SHA}"))}]};
 let archive=download(SCREENSHOT_REPO,&release,None,&downloads).await?;let data=data.to_owned();
 tokio::task::spawn_blocking(move||{
  let scratch=tempfile::tempdir_in(&root)?;let extracted=scratch.path().join("verified");extract_verified(&archive,&extracted)?;
  let executable=crate::tunnel::find_binary(&extracted,"screenshot-mcp.exe")?;let relative=executable.strip_prefix(&extracted)?.to_owned();
  let tree=installed_tree(&extracted)?;let target=place_verified(&root,SCREENSHOT_TAG,&extracted,&tree)?;
  register_component(&data,"screenshot",SCREENSHOT_TAG,&target,&relative,tree)?;
  Ok(target.join(relative))
 }).await?
}

/// Install the reviewed official portable uv runtime without touching global PATH.
pub async fn install_uv(selected:&Path,data:&Path)->Result<PathBuf>{
 anyhow::ensure!(selected.is_absolute()&&crate::sessions::plain_directory(selected),"Select an existing, writable installation directory");
 let root=selected.join("TunnelDeck-uv");crate::platform::secure_private_directory(&root)?;
 for (_,row) in components(data)?{
  if row.kind=="uv"&&row.directory.parent()==Some(root.as_path())&&row.intact(){return Ok(row.binary());}
 }
 let downloads=data.join("source-downloads");crate::platform::secure_private_directory(&downloads)?;
 let release=Release{tag_name:UV_TAG.into(),name:None,body:None,draft:false,prerelease:false,assets:vec![Asset{id:UV_ID,name:UV_ASSET.into(),size:UV_SIZE,digest:Some(format!("sha256:{UV_SHA}"))}]};
 let archive=download(UV_REPO,&release,None,&downloads).await?;let data=data.to_owned();
 tokio::task::spawn_blocking(move||{
  let scratch=tempfile::tempdir_in(&root)?;let extracted=scratch.path().join("verified");extract_verified(&archive,&extracted)?;
  let executable=crate::tunnel::find_binary(&extracted,"uvx.exe")?;let relative=executable.strip_prefix(&extracted)?.to_owned();
  let uv=crate::tunnel::find_binary(&extracted,"uv.exe")?;anyhow::ensure!(uv.parent()==executable.parent(),"Incomplete uv runtime");
  let tree=installed_tree(&extracted)?;let target=place_verified(&root,UV_TAG,&extracted,&tree)?;
  register_component(&data,"uv",UV_TAG,&target,&relative,tree)?;
  Ok(target.join(relative))
 }).await?
}

#[cfg(test)]#[test]fn uv_pin_rejects_modified_metadata(){
 let mut release=Release{tag_name:UV_TAG.into(),name:None,body:None,draft:false,prerelease:false,assets:vec![Asset{id:UV_ID,name:UV_ASSET.into(),size:UV_SIZE,digest:Some(format!("sha256:{UV_SHA}"))}]};
 assert_eq!(verified_asset(&release,UV_REPO).unwrap(),UV_SHA);
 release.assets[0].id+=1;assert!(verified_asset(&release,UV_REPO).is_err());release.assets[0].id=UV_ID;
 release.assets[0].digest=Some(format!("sha256:{}","0".repeat(64)));assert!(verified_asset(&release,UV_REPO).is_err());
 release.tag_name="0.0.0".into();assert!(release.asset(UV_REPO).is_err());
}

type ComponentTree=std::collections::BTreeMap<PathBuf,Option<String>>;
#[derive(Clone,Debug,serde::Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstalledComponent{pub kind:String,pub tag:String,pub directory:PathBuf,pub executable:PathBuf,tree:ComponentTree}
impl InstalledComponent{
 fn key(&self)->Result<String>{Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(self)?)))}
 fn validate(&self)->Result<()>{
  let (prefix,tag,exe)=match self.kind.as_str(){"router"=>("TunnelDeck-router",crate::router::TAG,"python.exe"),"screenshot"=>("TunnelDeck-screenshot",SCREENSHOT_TAG,"screenshot-mcp.exe"),"uv"=>("TunnelDeck-uv",UV_TAG,"uvx.exe"),"node"=>("TunnelDeck-node",NODE_TAG,"node.exe"),"mobile-mcp"=>("TunnelDeck-mobile-mcp",MOBILE_TAG,"index.js"),"native-zip"=>{
   let tag=self.tag.as_str();anyhow::ensure!(tag.len()==88&&tag.starts_with("sha256-")&&tag.is_ascii()&&tag.as_bytes()[71]==b'-'&&tag[7..71].bytes().all(|b|b.is_ascii_hexdigit())&&tag[72..].bytes().all(|b|b.is_ascii_hexdigit()),"Invalid native archive identity");
   let exe=self.executable.file_name().and_then(|v|v.to_str()).context("Missing native executable name")?;validate_native_name(exe)?;("TunnelDeck-native",tag,exe)
  },_=>bail!("Unknown managed component")};
  anyhow::ensure!(self.tag==tag&&self.directory.is_absolute()&&self.directory.parent().and_then(Path::file_name).and_then(|s|s.to_str())==Some(prefix),"Invalid managed installation location");
  let name=self.directory.file_name().and_then(|s|s.to_str()).context("Invalid installation directory")?;
  anyhow::ensure!(name==tag||name.strip_prefix(format!("{tag}-repair-").as_str()).is_some_and(|s|s.len()==32&&s.bytes().all(|b|b.is_ascii_hexdigit())),"Invalid version directory");
  anyhow::ensure!(self.executable.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case(exe))&&self.executable.components().all(|c|matches!(c,std::path::Component::Normal(_)))&&self.tree.get(&self.executable).is_some_and(Option::is_some),"Invalid executable entry");
  anyhow::ensure!(!self.tree.is_empty()&&self.tree.len()<=if matches!(self.kind.as_str(),"router"|"node"|"mobile-mcp"){30000}else{1024}&&self.tree.iter().all(|(p,d)|!p.as_os_str().is_empty()&&p.components().all(|c|matches!(c,std::path::Component::Normal(_)))&&d.as_ref().is_none_or(|v|v.len()==64&&v.bytes().all(|b|b.is_ascii_hexdigit()))),"Invalid installation manifest");
  Ok(())
 }
 pub fn binary(&self)->PathBuf{self.directory.join(&self.executable)}
 fn actual_tree(&self)->Result<ComponentTree>{if matches!(self.kind.as_str(),"router"|"node"|"mobile-mcp"){installed_tree_with_limit(&self.directory,30000,1024*1024*1024)}else{installed_tree(&self.directory)}}
 pub fn intact(&self)->bool{self.validate().is_ok()&&self.actual_tree().is_ok_and(|actual|actual==self.tree)}
}
fn validate_native_name(name:&str)->Result<()>{
 anyhow::ensure!(name.len()>4&&name.len()<=128&&name.to_ascii_lowercase().ends_with(".exe")&&name.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'-'|b'_'|b' '))&&!name.starts_with('.')&&!name.starts_with(' '),"Enter the exact executable filename, without a path");Ok(())
}
/// Import only a user-selected archive with a reviewed digest; never execute its contents.
pub fn install_native_zip(selected:&Path,archive:&Path,sha256:&str,exe:&str,data:&Path)->Result<PathBuf>{
 validate_native_name(exe)?;
 anyhow::ensure!(sha256.len()==64&&sha256.bytes().all(|b|b.is_ascii_hexdigit()),"Enter the expected SHA-256 from the trusted publisher");
 anyhow::ensure!(selected.is_absolute()&&crate::sessions::plain_directory(selected),"Select an existing installation directory");
 anyhow::ensure!(archive.is_absolute()&&crate::sessions::plain_file(archive)&&archive.extension().is_some_and(|v|v.eq_ignore_ascii_case("zip")),"Select a regular local ZIP archive");
 let root=selected.join("TunnelDeck-native");crate::platform::secure_private_directory(&root)?;
 let scratch=tempfile::tempdir_in(&root)?;let copy=scratch.path().join("reviewed.zip");
 let size=fs::metadata(archive)?.len();anyhow::ensure!(size>0&&size<=500*1024*1024,"Native ZIP exceeds size limit");
 let mut src=fs::File::open(archive)?;let mut dst=fs::OpenOptions::new().create_new(true).write(true).open(&copy)?;
 let copied=std::io::copy(&mut std::io::Read::by_ref(&mut src).take(size+1),&mut dst)?;anyhow::ensure!(copied==size,"Archive size changed");dst.sync_all()?;drop(dst);
 anyhow::ensure!(digest_file(&copy)?.eq_ignore_ascii_case(sha256),"Native ZIP digest mismatch");
 let extracted=scratch.path().join("verified");extract_verified(&copy,&extracted)?;
 let binary=crate::tunnel::find_binary(&extracted,exe)?;let relative=binary.strip_prefix(&extracted)?.to_path_buf();
 anyhow::ensure!(fs::metadata(&binary)?.len()<=100*1024*1024,"Native executable exceeds size limit");
 let name_hash=format!("{:x}",Sha256::digest(exe.as_bytes()));let tag=format!("sha256-{}-{}",sha256.to_ascii_lowercase(),&name_hash[..16]);
 let tree=installed_tree(&extracted)?;let target=place_verified(&root,&tag,&extracted,&tree)?;
 register_component(data,"native-zip",&tag,&target,&relative,tree)?;Ok(target.join(relative))
}
/// Managed installations must retain the complete reviewed tree, not just the EXE.
pub fn verify_managed_binary(data:&Path,path:&Path)->Result<()>{
 let actual=path.canonicalize()?;
 for (_,row) in components(data)?{
  let same=row.binary()==path||row.binary().canonicalize().is_ok_and(|p|p==actual);
  if same{anyhow::ensure!(row.intact(),"Managed component contents changed; repair before execution");return Ok(());}
 }
 // External executables remain supported; their own reviewed digest is checked by the bridge.
 Ok(())
}
fn place_verified(root:&Path,tag:&str,extracted:&Path,tree:&ComponentTree)->Result<PathBuf>{
 let initial=root.join(tag);
 let target=match fs::symlink_metadata(&initial){
  Err(e) if e.kind()==std::io::ErrorKind::NotFound=>initial,
  Err(e)=>return Err(e.into()),
  Ok(_)=>{if installed_tree(&initial).is_ok_and(|existing|&existing==tree){return Ok(initial);}
   // Preserve the damaged version. Select the new copy through profile review.
   root.join(format!("{tag}-repair-{}",uuid::Uuid::new_v4().simple()))}
 };
 fs::rename(extracted,&target)?;Ok(target)
}
fn register_component(data:&Path,kind:&str,tag:&str,directory:&Path,relative:&Path,tree:ComponentTree)->Result<()>{
 let component=InstalledComponent{kind:kind.into(),tag:tag.into(),directory:directory.to_owned(),executable:relative.to_owned(),tree};component.validate()?;
 let root=data.join("hybrid-installations");crate::platform::secure_private_directory(&root)?;
 let key=component.key()?;let bytes=serde_json::to_vec(&component)?;
 anyhow::ensure!(bytes.len()<=if matches!(kind,"router"|"node"|"mobile-mcp"){8*1024*1024}else{512*1024},"Installation manifest exceeds limit");
 if !root.join(format!("{key}.json")).exists(){anyhow::ensure!(fs::read_dir(&root)?.take(257).count()<256,"Too many managed installation records; remove unused versions first");}
 crate::config::atomic_write(&root.join(format!("{key}.json")),&bytes)
}
pub fn components(data:&Path)->Result<Vec<(String,InstalledComponent)>>{
 let root=data.join("hybrid-installations");
 match fs::symlink_metadata(&root){Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),Err(e)=>return Err(e.into()),Ok(_)=>{}}
 anyhow::ensure!(crate::sessions::plain_directory(&root),"Unsafe installation registry");
 let mut rows=Vec::new();
 for entry in fs::read_dir(root)?.take(257){let path=entry?.path();anyhow::ensure!(rows.len()<256&&crate::sessions::plain_file(&path)&&fs::metadata(&path)?.len()<=8*1024*1024,"Invalid installation registry entry");
  let row:InstalledComponent=serde_json::from_slice(&fs::read(&path)?)?;row.validate()?;let key=row.key()?;anyhow::ensure!(path.file_name().and_then(|s|s.to_str())==Some(format!("{key}.json").as_str()),"Installation manifest integrity mismatch");rows.push((key,row));
 }
 rows.sort_by(|a,b|a.1.directory.cmp(&b.1.directory));Ok(rows)
}
fn component_references(component:&InstalledComponent,data:&Path,config:&crate::config::Config)->Result<Vec<String>>{
 let mut profiles=config.profiles.clone();profiles.extend(crate::hybrid_history::retained_profiles(data,config)?);
 let binary=component.binary();let root=component.directory.canonicalize().ok();let mut refs=std::collections::BTreeSet::new();
 let referenced=|path:&Path|!path.as_os_str().is_empty()&&(path==binary.as_path()||path.starts_with(&component.directory)||root.as_ref().is_some_and(|root|path.canonicalize().is_ok_and(|p|p.starts_with(root))));
 for profile in profiles{
  let direct=profile.router.as_ref().is_some_and(|r|referenced(&r.binary.path))||referenced(Path::new(&profile.executable))||profile.cwd.as_ref().is_some_and(|p|referenced(p))||profile.args.iter().any(|a|referenced(Path::new(a)))||profile.env.get("TUNNELDECK_ADAPTER_RUNTIME").is_some_and(|p|referenced(Path::new(p)))||profile.env.get("ADB_PATH").is_some_and(|p|referenced(Path::new(p)));
  let bridged=if profile.id.starts_with("source-")&&profile.args.first().is_some_and(|s|s=="--bridge"){
   if let crate::source_setup::SourceKind::Native{executable,cwd,args,..}=crate::source_setup::Draft::from_profile(&profile,data)?.source{referenced(&executable)||referenced(&cwd)||args.iter().any(|a|referenced(Path::new(a)))}else{false}
  }else{false};
  if direct||bridged{refs.insert(profile.id);}
 }
 Ok(refs.into_iter().collect())
}
#[derive(serde::Serialize)]
pub struct ComponentUsage{pub key:String,pub kind:String,pub tag:String,pub directory:PathBuf,pub path:PathBuf,pub intact:bool,pub bytes:Option<u64>,pub references:Vec<String>}
pub fn component_usage(data:&Path,config:&crate::config::Config)->Result<Vec<ComponentUsage>>{
 let mut rows=Vec::new();let mut seen=std::collections::BTreeSet::new();
 for(key,c)in components(data)?{
  let identity=c.directory.canonicalize().unwrap_or_else(|_|c.directory.clone());anyhow::ensure!(seen.insert(identity),"Duplicate managed installation location");
  let references=component_references(&c,data,config)?;
  let tree=c.actual_tree().ok();let intact=tree.as_ref().is_some_and(|t|t==&c.tree);
  let bytes=tree.as_ref().and_then(|t|t.iter().filter(|(_,d)|d.is_some()).try_fold(0u64,|sum,(p,_)|sum.checked_add(fs::metadata(c.directory.join(p)).ok()?.len())));
  rows.push(ComponentUsage{key,path:c.binary(),kind:c.kind,tag:c.tag,directory:c.directory,intact,bytes,references});
 }Ok(rows)
}
pub fn remove_component(data:&Path,key:&str,config:&crate::config::Config)->Result<()>{
 anyhow::ensure!(key.len()==64&&key.bytes().all(|b|b.is_ascii_hexdigit()),"Invalid installation identity");
 let (_,component)=components(data)?.into_iter().find(|(id,_)|id==key).context("Installation no longer registered")?;
 anyhow::ensure!(component_references(&component,data,config)?.is_empty(),"Installation is referenced by a current or previous profile");
 anyhow::ensure!(component.actual_tree()?==component.tree,"Installation contents changed; do not delete user or unknown files automatically");
 let parent=component.directory.parent().context("Installation parent missing")?;
 let trash=parent.join(format!(".removed-{}",uuid::Uuid::new_v4().simple()));
 fs::rename(&component.directory,&trash)?;
 if let Err(e)=fs::remove_dir_all(&trash){bail!("Installation moved aside but cleanup failed: {} ({e})",trash.display());}
 fs::remove_file(data.join("hybrid-installations").join(format!("{key}.json")))?;Ok(())
}
#[cfg(test)]#[test]fn repair_never_overwrites_current_installation(){
 let d=tempfile::tempdir().unwrap();let target=d.path().join("v0.1");fs::create_dir(&target).unwrap();fs::write(target.join("user.txt"),b"keep").unwrap();let stage=d.path().join("stage");fs::create_dir(&stage).unwrap();fs::write(stage.join("screenshot-mcp.exe"),b"verified").unwrap();let tree=installed_tree(&stage).unwrap();
 let repaired=place_verified(d.path(),"v0.1",&stage,&tree).unwrap();assert_ne!(target,repaired);assert_eq!(fs::read(target.join("user.txt")).unwrap(),b"keep");assert_eq!(installed_tree(&repaired).unwrap(),tree);
}

#[cfg(test)]#[test]fn native_zip_requires_exact_digest_and_preserves_previous_installation(){
 use std::io::Write;
 let d=tempfile::tempdir().unwrap();let archive=d.path().join("server.zip");let mut z=zip::ZipWriter::new(fs::File::create(&archive).unwrap());z.start_file("app/server.exe",zip::write::SimpleFileOptions::default()).unwrap();z.write_all(b"fixture executable").unwrap();z.start_file("app/helper.dll",zip::write::SimpleFileOptions::default()).unwrap();z.write_all(b"fixture dll").unwrap();z.finish().unwrap();
 let hash=digest_file(&archive).unwrap();assert!(install_native_zip(d.path(),&archive,&"a".repeat(64),"server.exe",d.path()).is_err());
 let first=install_native_zip(d.path(),&archive,&hash,"server.exe",d.path()).unwrap();assert_eq!(install_native_zip(d.path(),&archive,&hash,"server.exe",d.path()).unwrap(),first);
 fs::write(first.with_file_name("helper.dll"),b"tampered").unwrap();assert!(verify_managed_binary(d.path(),&first).is_err());
 let repaired=install_native_zip(d.path(),&archive,&hash,"server.exe",d.path()).unwrap();assert_ne!(first,repaired);assert_eq!(fs::read(first.with_file_name("helper.dll")).unwrap(),b"tampered");verify_managed_binary(d.path(),&repaired).unwrap();
}

/// Official Windows x64 Node LTS portable archive. It is installed only in a
/// private app-owned location, never added to global PATH or registered as MSI.
pub async fn install_node(selected:&Path,data:&Path)->Result<PathBuf>{
 anyhow::ensure!(selected.is_absolute()&&crate::sessions::plain_directory(selected),"Select an existing, writable installation directory");
 let root=selected.join("TunnelDeck-node");crate::platform::secure_private_directory(&root)?;
 for (_,row) in components(data)?{
  if row.kind=="node"&&row.directory.parent()==Some(root.as_path())&&row.intact(){return Ok(row.binary());}
 }
 let scratch=tempfile::tempdir_in(&root)?;
 let archive=scratch.path().join(NODE_ASSET);
 let mut response=http()?.get(format!("https://nodejs.org/dist/{NODE_TAG}/{NODE_ASSET}")).send().await?.error_for_status()?;
 anyhow::ensure!(!response.status().is_redirection(),"Unexpected Node release redirect");
 let mut file=fs::OpenOptions::new().create_new(true).write(true).open(&archive)?;
 let mut hash=Sha256::new();let mut size=0u64;
 while let Some(chunk)=response.chunk().await?{
  size=size.checked_add(chunk.len() as u64).context("Node archive size overflow")?;anyhow::ensure!(size<=80*1024*1024,"Node archive too large");hash.update(&chunk);file.write_all(&chunk)?;
 }
 anyhow::ensure!(size>0&&format!("{:x}",hash.finalize())==NODE_SHA,"Node archive checksum mismatch");file.sync_all()?;drop(file);
 let extracted=scratch.path().join("verified");extract_verified_limit(&archive,&extracted,30000)?;
 let relative=PathBuf::from("node-v22.24.0-win-x64/node.exe");let node=extracted.join(&relative);
 let npx=node.parent().context("Node directory missing")?.join("node_modules/npm/bin/npx-cli.js");
 anyhow::ensure!(crate::sessions::plain_file(&node)&&crate::sessions::plain_file(&npx),"Node archive lacks Node or NPX");
 let mut cmd=tokio::process::Command::new(&node);cmd.arg("--version");
 let out=crate::tunnel::bounded_output(cmd,1024,Duration::from_secs(8)).await?;
 anyhow::ensure!(out.status.success()&&String::from_utf8_lossy(&out.stdout).trim()==NODE_TAG,"Node version check failed");
 let mut cmd=tokio::process::Command::new(&node);cmd.arg(&npx).arg("--version");
 let out=crate::tunnel::bounded_output(cmd,1024,Duration::from_secs(8)).await?;
 anyhow::ensure!(out.status.success()&&semver::Version::parse(String::from_utf8_lossy(&out.stdout).trim()).is_ok(),"NPX version check failed");
 let tree=installed_tree_with_limit(&extracted,30000,1024*1024*1024)?;
 let initial=root.join(NODE_TAG);
 let target=if fs::symlink_metadata(&initial).is_ok(){root.join(format!("{NODE_TAG}-repair-{}",uuid::Uuid::new_v4().simple()))}else{initial};
 fs::rename(&extracted,&target)?;register_component(data,"node",NODE_TAG,&target,&relative,tree)?;
 Ok(target.join(relative))
}
#[cfg(all(test,windows,feature="test-fixtures"))]
#[tokio::test]
async fn managed_node_official_archive_and_reuse(){
 let dir=tempfile::tempdir().unwrap();let data=dir.path().join("data");
 crate::platform::secure_private_directory(&data).unwrap();
 let node=install_node(dir.path(),&data).await.unwrap();
 let first=components(&data).unwrap();assert_eq!(first.len(),1);assert!(first[0].1.intact());
 assert_eq!(install_node(dir.path(),&data).await.unwrap(),node);
 let mut config=crate::config::Config::default();config.profiles=vec![crate::config::Profile{id:"node-fixture".into(),name:"Node".into(),mode:crate::config::LaunchMode::Direct,executable:node.to_string_lossy().into_owned(),..Default::default()}];
 let usage=component_usage(&data,&config).unwrap();assert_eq!(usage.len(),1);assert!(usage[0].bytes.unwrap()>1024*1024);assert_eq!(usage[0].references,vec!["node-fixture"]);assert!(remove_component(&data,&first[0].0,&config).is_err());
 let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let port=listener.local_addr().unwrap().port();drop(listener);
 let profile=crate::adapter::node_profile_with_adb(crate::config::Profile{id:"mobile-fixture".into(),name:"Mobile MCP".into(),..Default::default()},&node,port,false,false,false,None).await.unwrap();
 let profile=crate::adapter::prepared_mobile_profile(profile,&data,None).await.unwrap();let script=PathBuf::from(&profile.args[0]);assert!(script.is_file());assert_eq!(profile.args[1],"--listen");
 let reused=crate::adapter::prepared_mobile_profile(profile.clone(),&data,None).await.unwrap();assert_eq!(reused.args,profile.args);
 let mut supervisor=crate::supervisor::Supervisor::new(profile.clone());let vault=crate::vault::DpapiVault::new(data.join("secrets"));supervisor.request_start();supervisor.tick(&crate::gate::Gate::Disabled,true,false,None,&vault).await;assert!(supervisor.pid().is_some());
 let start=std::time::Instant::now();let tools=loop{if let Ok(tools)=crate::refresh_tools::probe(&profile,&data).await{break tools;}supervisor.tick(&crate::gate::Gate::Disabled,true,false,None,&vault).await;assert!(start.elapsed()<Duration::from_secs(30)&&supervisor.pid().is_some(),"Mobile MCP failed: {}",supervisor.detail);tokio::time::sleep(Duration::from_millis(200)).await;};
 assert!(tools.keys().any(|name|name.contains("list_available_devices")||name.contains("list_devices")),"Mobile MCP tool inventory missing device enumeration");eprintln!("Verified {} Mobile MCP tools",tools.len());supervisor.stop().await;
 config.profiles.push(profile);let rows=component_usage(&data,&config).unwrap();let mobile=rows.iter().find(|r|r.kind=="mobile-mcp").unwrap();assert_eq!(mobile.references,vec!["mobile-fixture"]);assert!(remove_component(&data,&mobile.key,&config).is_err());let key=mobile.key.clone();config.profiles.clear();remove_component(&data,&key,&config).unwrap();assert!(!script.exists());
 remove_component(&data,&first[0].0,&config).unwrap();assert!(!node.exists());assert!(components(&data).unwrap().is_empty());
}

/// Install the reviewed stock package in a private, versioned directory.
/// Lifecycle scripts are disabled; start Node directly, not npx on every boot.
pub async fn install_mobile_package(selected:&Path,data:&Path,node:&Path)->Result<PathBuf>{
 anyhow::ensure!(selected.is_absolute()&&crate::sessions::plain_directory(selected),"Select an existing, writable installation directory");
 verify_managed_binary(data,node)?;
 crate::adapter::prerequisite_versions("mobile-mcp",node).await?;
 let root=selected.join("TunnelDeck-mobile-mcp");crate::platform::secure_private_directory(&root)?;
 for (_,row) in components(data)?{
  if row.kind=="mobile-mcp"&&row.directory.parent()==Some(root.as_path())&&row.intact(){return Ok(row.binary());}
 }
 let scratch=tempfile::tempdir_in(&root)?;let stage=scratch.path().join("package");crate::platform::secure_private_directory(&stage)?;
 let config=scratch.path().join("user.npmrc");let global=scratch.path().join("global.npmrc");crate::config::atomic_write(&config,b"")?;crate::config::atomic_write(&global,b"")?;
 let npm=node.parent().context("Missing Node directory")?.join("node_modules/npm/bin/npm-cli.js");
 anyhow::ensure!(crate::sessions::plain_file(&npm),"Node distribution lacks npm");
 let mut cmd=tokio::process::Command::new(node);cmd.arg(crate::adapter::node_script_arg(&npm)).arg("--prefix").arg(&stage).arg("--cache").arg(scratch.path().join("cache")).arg("--userconfig").arg(&config).arg("--globalconfig").arg(&global).args(["--registry","https://registry.npmjs.org/","install","--save-exact","--ignore-scripts","--no-audit","--no-fund","--omit=dev","--no-bin-links","--package-lock",crate::adapter::MOBILE_PACKAGE]).current_dir(&stage);
 cmd.env_clear();for key in ["SystemRoot","WINDIR","TEMP","TMP","USERPROFILE","HOME","APPDATA","LOCALAPPDATA","COMSPEC","PATH","PATHEXT","HOMEDRIVE","HOMEPATH"]{if let Some(value)=std::env::var_os(key){cmd.env(key,value);}}
 let out=crate::tunnel::bounded_output(cmd,1024*1024,Duration::from_secs(300)).await?;
 anyhow::ensure!(out.status.success(),"Mobile MCP package installation failed; check npm connectivity and disk space");
 let package=stage.join("node_modules/@mobilenext/mobile-mcp/package.json");
 anyhow::ensure!(crate::sessions::plain_file(&package)&&fs::metadata(&package)?.len()<1024*1024,"Missing Mobile MCP package metadata");
 let meta:serde_json::Value=serde_json::from_slice(&fs::read(package)?)?;
 anyhow::ensure!(meta["name"].as_str()==Some("@mobilenext/mobile-mcp")&&meta["version"].as_str()==Some(MOBILE_TAG),"Unexpected Mobile MCP package version");
 let script=stage.join(MOBILE_SCRIPT);crate::adapter::verify_mobile_script(node,&script).await?;
 let tree=installed_tree_with_limit(&stage,30000,1024*1024*1024)?;
 let initial=root.join(MOBILE_TAG);let target=if fs::symlink_metadata(&initial).is_ok(){root.join(format!("{MOBILE_TAG}-repair-{}",uuid::Uuid::new_v4().simple()))}else{initial};
 fs::rename(&stage,&target)?;register_component(data,"mobile-mcp",MOBILE_TAG,&target,Path::new(MOBILE_SCRIPT),tree)?;
 Ok(target.join(MOBILE_SCRIPT))
}
