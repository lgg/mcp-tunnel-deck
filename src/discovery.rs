use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{net::IpAddr, time::Duration};
pub fn validate_endpoint(input: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(input)?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() || url.query().is_some() { bail!("Invalid MCP endpoint"); }
    let host = url.host_str().context("No endpoint host")?;
    let host = host.trim_matches(['[', ']']);
    if !host.parse::<IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false) { bail!("Use a literal loopback IP (127.0.0.1 or ::1)"); }
    Ok(url)
}
#[derive(Debug, Clone)]
pub struct ServerInfo { pub name: String, pub version: String, pub protocol_version: String, pub capabilities: Value }

/// Conservative initialize-only probe. Does not execute tools. Full SDK session integration is a separate release task.
pub async fn probe(input: &str) -> Result<ServerInfo> {
    let url = validate_endpoint(input)?;
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(3)).build()?;
    let mut response = client.post(url.clone()).header("Accept", "application/json, text/event-stream").json(&json!({
        "jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"TunnelDeck discovery","version":env!("CARGO_PKG_VERSION")}}
    })).send().await?.error_for_status()?;
    let session = response.headers().get("Mcp-Session-Id").cloned();
    let sse = response.headers().get("Content-Type").and_then(|v| v.to_str().ok()).map(|v| v.starts_with("text/event-stream")).unwrap_or(false);
    let mut bytes = Vec::new();
    let value = loop {
        if let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > 262144 { bail!("MCP response too large"); }
            bytes.extend_from_slice(&chunk);
            if sse {
                let t = String::from_utf8_lossy(&bytes);
                if let Some(v) = t.lines().filter_map(|line| line.strip_prefix("data:")).filter_map(|data| serde_json::from_str::<Value>(data.trim()).ok()).find(|v| v.get("id").and_then(Value::as_i64) == Some(1)) { break v; }
            }
        } else { break serde_json::from_slice::<Value>(&bytes)?; }
    };
    drop(response);
    if value.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || value.get("id").and_then(Value::as_i64) != Some(1) { bail!("Not an MCP initialize response"); }
    let result = value.get("result").context("MCP initialize failed")?;
    let protocol = result["protocolVersion"].as_str().context("Missing protocol version")?.to_owned();
    let name = result["serverInfo"]["name"].as_str().context("Missing server name")?.to_owned();
    let version = result["serverInfo"]["version"].as_str().context("Missing server version")?.to_owned();
    let capabilities = result["capabilities"].clone();
    if !capabilities.is_object() { bail!("Missing MCP capabilities"); }
    if let Some(session) = session {
        let _ = client.delete(url).header("Mcp-Session-Id", session).header("MCP-Protocol-Version", &protocol).send().await;
    }
    Ok(ServerInfo { name, version, protocol_version: protocol, capabilities })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn rejects_external_and_credentials() {
        for url in ["https://example.com/mcp","http://127.0.0.1.evil.example/mcp","http://user:pass@127.0.0.1/mcp"] { assert!(validate_endpoint(url).is_err()); }
        assert!(validate_endpoint("http://[::1]:9030/mcp").is_ok());
    }
}
