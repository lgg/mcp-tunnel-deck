use crate::config::{LaunchMode, Profile};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

/// Data-only launch adapter; no code is evaluated by the adapter loader.
/// Executing a generated profile still requires an explicit user start.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub mode: LaunchMode,
    #[serde(default)] pub executable: String,
    #[serde(default)] pub args: Vec<String>,
    #[serde(default)] pub shell_command: String,
    #[serde(default)] pub prerequisites: Vec<String>,
    #[serde(default)] pub setup_hint: String,
    #[serde(default)] pub env: BTreeMap<String,String>,
}
impl Adapter {
    pub fn load(path: &Path) -> Result<Self> {
        if !crate::sessions::plain_file(path){bail!("Adapter must be a regular file");}
        if std::fs::metadata(path)?.len() > 65536 { bail!("Adapter too large"); }
        let raw=std::fs::read_to_string(path)?;let a:Self=if path.extension().and_then(|s|s.to_str())==Some("toml"){toml::from_str(&raw)?}else{serde_json::from_str(&raw)?};
        if a.schema!=1 { bail!("Unsupported adapter schema"); }
        a.profile()?.validate()?;
        Ok(a)
    }
    pub fn profile(&self) -> Result<Profile> {
        if self.schema!=1 { bail!("Unsupported adapter schema"); }
        Ok(Profile { id:self.id.clone(),name:self.name.clone(),endpoint:self.endpoint.clone(),mode:self.mode.clone(),executable:self.executable.clone(),args:self.args.clone(),shell_command:self.shell_command.clone(),env:self.env.clone(),restart:true,..Profile::default() })
    }
}
pub fn load_directory(path:&Path)->Result<Vec<Adapter>> {
    if !path.exists() { return Ok(vec![]); }
    if !crate::sessions::plain_directory(path){bail!("Invalid adapter directory");}
    let mut result=Vec::new();
    for entry in std::fs::read_dir(path)? {
        let p=entry?.path();
        if matches!(p.extension().and_then(|v|v.to_str()),Some("json"|"toml")) && p.is_file() {
            if result.len()>=200{bail!("Too many adapter files");}
            result.push(Adapter::load(&p).with_context(||format!("Invalid adapter: {}",p.display()))?);
        }
    }
    result.sort_by(|a,b|a.id.cmp(&b.id));
    if result.windows(2).any(|w|w[0].id==w[1].id) { bail!("Duplicate adapter ID"); }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn builtin_example_valid() {
        let a:Adapter=serde_json::from_str(include_str!("../adapters/mobile-mcp.json")).unwrap();
        assert_eq!(a.profile().unwrap().mode,LaunchMode::Observe);
        a.profile().unwrap().validate().unwrap();
    }
}

pub fn portable_adapters(portable:&Path,data:&Path)->Result<Vec<Adapter>>{
 let mut rows:BTreeMap<String,Adapter>=BTreeMap::new();
 for raw in [include_str!("../adapters/browser-neo.json"),include_str!("../adapters/mobile-mcp.json")]{let a:Adapter=serde_json::from_str(raw)?;a.profile()?.validate()?;rows.insert(a.id.clone(),a);}
 for a in load_directory(&portable.join("adapters"))?{rows.entry(a.id.clone()).or_insert(a);}
 for a in load_directory(&data.join("adapters"))?{rows.insert(a.id.clone(),a);}
 Ok(rows.into_values().collect())
}

/// Versioned, data-only launch extension contract. Implementations do not launch code.
pub trait LaunchAdapterV1:Send+Sync{
 fn schema(&self)->u32;
 fn build_profile(&self)->Result<Profile>;
}
impl LaunchAdapterV1 for Adapter{
 fn schema(&self)->u32{self.schema}
 fn build_profile(&self)->Result<Profile>{let profile=self.profile()?;profile.validate()?;Ok(profile)}
}
#[cfg(test)]mod contract_tests{
 use super::*;
 #[test]fn independent_toml_adapter_without_ui_edits(){
  let dir=tempfile::tempdir().unwrap();let path=dir.path().join("example.toml");
  std::fs::write(&path,"schema = 1\nid = \"custom-mcp\"\nname = \"Custom MCP\"\nendpoint = \"http://127.0.0.1:39999/mcp\"\nmode = \"observe\"\n").unwrap();
  let a=Adapter::load(&path).unwrap();let contract:&dyn LaunchAdapterV1=&a;assert_eq!(contract.schema(),1);assert_eq!(contract.build_profile().unwrap().mode,LaunchMode::Observe);
  let raw=std::fs::read_to_string(&path).unwrap().replace("schema = 1","schema = 2");std::fs::write(&path,raw).unwrap();assert!(Adapter::load(&path).is_err());
 }
}
