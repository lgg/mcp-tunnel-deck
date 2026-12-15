//! Test-only executable, excluded from production builds and archives.
use std::{env,fs,io::{Read,Write},net::TcpListener,path::PathBuf,process::{Command,Stdio},time::{Duration,Instant}};
mod mcp_rpc;
fn main(){
 let args=env::args().skip(1).collect::<Vec<_>>();
 match args.first().map(String::as_str){
  Some("--version")=>println!("tunnel-client 9.0.0"),
  Some("doctor")=>{
   if env::var("CONTROL_PLANE_API_KEY").ok().as_deref()!=Some("fixture-value"){eprintln!("invalid api key: fixture-not-a-secret");std::process::exit(2);}
   println!("fixture doctor passed");
  },
  Some("run")=>{
   if env::var("CONTROL_PLANE_API_KEY").ok().as_deref()!=Some("fixture-value"){eprintln!("unauthorized");std::process::exit(2);}
   let addr=args.windows(2).find(|a|a[0]=="--health.listen-addr").map(|a|a[1].as_str()).expect("fixture health address");
   let listener=TcpListener::bind(addr).unwrap();listener.set_nonblocking(true).unwrap();let deadline=Instant::now()+Duration::from_secs(30);
   while Instant::now()<deadline{
    if let Ok((mut stream,_))=listener.accept(){let _=stream.set_read_timeout(Some(Duration::from_secs(1)));let mut buf=[0u8;2048];let _=stream.read(&mut buf);let _=stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");}
    else{std::thread::sleep(Duration::from_millis(10));}
   }
  },
  Some("mcp-stdio")=>mcp_rpc::stdio(args.get(1).map(String::as_str).unwrap_or("native")),
  Some("sleep")=>std::thread::sleep(Duration::from_secs(30)),
  Some("sleep-long")=>std::thread::sleep(Duration::from_secs(180)),
  Some("tree")|Some("tree-crash")|Some("tree-long")=>{
   let marker=PathBuf::from(&args[1]);
   let mut child=Command::new(env::current_exe().unwrap()).arg(if args[0]=="tree-long"{"sleep-long"}else{"sleep"}).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
   atomic_marker(&marker,child.id().to_string().as_bytes());if args[0]=="tree-crash"{std::thread::sleep(Duration::from_millis(1500));std::process::exit(42);}let _=child.wait();
  },
  Some("argv")=>{
   let marker=PathBuf::from(&args[1]);atomic_marker(&marker,&serde_json::to_vec(&(env::current_dir().unwrap(),&args[2..])).unwrap());
  },
  Some("runner-report")=>{
   let path=PathBuf::from(env::var_os("TUNNELDECK_RESULT").unwrap());let session=env::var("TUNNELDECK_SESSION_ID").unwrap();let attempt=env::var("TUNNELDECK_ATTEMPT_ID").unwrap();
   atomic_marker(&path,&serde_json::to_vec(&serde_json::json!({"schema":1,"session_id":session,"attempt_id":attempt,"outcome":"completed","retry_safe":false})).unwrap());
  },
  Some("crash")=>{eprintln!("fixture transient exit");std::process::exit(42);},
  _=>std::process::exit(1)
 }
}

fn atomic_marker(path:&std::path::Path,bytes:&[u8]){let temp=path.with_extension("tmp");fs::write(&temp,bytes).unwrap();fs::rename(temp,path).unwrap();}
