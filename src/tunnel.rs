use anyhow::{bail, Context, Result};
use serde_yaml::Value;
use std::path::{Path, PathBuf};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedProfile { pub name: String, pub path: PathBuf, pub health_address: Option<String> }
/// Read-only inventory. Never mutates an existing official client profile.
pub fn inventory(directory: &Path) -> Result<Vec<ImportedProfile>> {
    let mut out = Vec::new();
    if !directory.exists() { return Ok(out); }
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        if !matches!(path.extension().and_then(|x| x.to_str()), Some("yaml" | "yml")) || !path.is_file() { continue; }
        if std::fs::metadata(&path)?.len() > 1024 * 1024 { continue; }
        let name = path.file_stem().and_then(|s| s.to_str()).context("Non-UTF8 profile name")?.to_owned();
        if !valid_profile_name(&name) { continue; }
        let raw = std::fs::read(&path)?;
        let value: Value = match serde_yaml::from_slice(&raw) { Ok(v) => v, Err(_) => continue };
        let health_address = value.get("health").and_then(|v| v.get("listen_addr")).and_then(Value::as_str).map(str::to_owned);
        out.push(ImportedProfile { name, path, health_address });
    }
    out.sort_by(|a,b| a.name.cmp(&b.name)); Ok(out)
}
pub fn valid_profile_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}
pub fn command(binary: &Path, profile: &str, doctor: bool) -> Result<std::process::Command> {
    if !valid_profile_name(profile) { bail!("Invalid tunnel profile name"); }
    if !binary.is_file() { bail!("Tunnel-client executable not found"); }
    let mut cmd = std::process::Command::new(binary);
    cmd.arg(if doctor { "doctor" } else { "run" }).arg("--profile").arg(profile);
    if doctor { cmd.arg("--explain"); }
    Ok(cmd)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn inventory_read_only() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("mobile-mcp.yaml");
        let body = "health:\n  listen_addr: '127.0.0.1:8081'\n";
        std::fs::write(&path, body).unwrap();
        let profiles = inventory(d.path()).unwrap();
        assert_eq!(profiles[0].health_address.as_deref(), Some("127.0.0.1:8081"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), body);
    }
}
