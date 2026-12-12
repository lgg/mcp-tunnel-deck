//! Benign deterministic MCP fixture shared by HTTP and STDIO test transports.
use serde_json::{json,Value};
pub fn reply(label:&str,request:&Value)->Option<Value>{
 let id=request.get("id")?.clone();
 let method=request.get("method").and_then(Value::as_str).unwrap_or("");
 let result=match method{
  "initialize"=>json!({"protocolVersion":request.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("2025-03-26"),"capabilities":{"tools":{}},"serverInfo":{"name":label,"version":"1.0.0"}}),
  "ping"=>json!({}),
  "tools/list"=>json!({"tools":[{"name":"echo","description":"Echo fixture text","inputSchema":{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]},"annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}},{"name":"hidden","description":"Must not be exposed","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":false,"destructiveHint":true}}]}),
  "tools/call"=>{
   if request.pointer("/params/name").and_then(Value::as_str)!=Some("echo"){return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Tool not permitted"}}));}
   let text=request.pointer("/params/arguments/text").and_then(Value::as_str).unwrap_or("");
   json!({"content":[{"type":"text","text":format!("{label}:{text}")}],"isError":false})
  },
  _=>return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unsupported fixture method"}}))
 };
 Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
#[allow(dead_code)]
pub fn stdio(label:&str){
 use std::io::{BufRead,Write};
 let stdin=std::io::stdin();let mut stdout=std::io::stdout().lock();
 for line in stdin.lock().lines(){let Ok(line)=line else{break;};let Ok(request)=serde_json::from_str::<Value>(&line)else{break;};if let Some(value)=reply(label,&request){if writeln!(stdout,"{value}").and_then(|_|stdout.flush()).is_err(){break;}}}
}
