use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fs, net::IpAddr, path::{Path, PathBuf}};
use crate::gate::IpPolicy;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchMode { #[default] Observe, Direct, Cmd, PowerShell }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub origin: crate::discovery::Origin,
    pub lan_authorized: bool,
    pub id: String,
    pub tunnel: Option<crate::tunnel::Binding>,
    #[serde(skip_serializing_if="Option::is_none")] pub router: Option<crate::router::Plan>,
    pub name: String,
    pub endpoint: String,
    pub probe_auth_secret: String,
    pub mode: LaunchMode,
    pub executable: String,
    pub args: Vec<String>,
    pub shell_command: String,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub secret_env: BTreeMap<String, String>,
    pub depends_on: Vec<String>,
    pub auto_start: bool,
    pub restart: bool,
    pub hide_console: bool,
    #[serde(skip_serializing_if="is_false")] pub stop_with_tunnel: bool,
    #[serde(skip_serializing_if="is_false")] pub browser_watch: bool,
    #[serde(skip_serializing_if="is_zero")] pub startup_grace_seconds: u64,
}

fn is_false(value:&bool)->bool{!*value}
fn is_zero(value:&u64)->bool{*value==0}
impl Profile {
    pub fn endpoint_url(&self) -> Result<reqwest::Url> {
        crate::discovery::validate_origin(&self.endpoint, self.origin, self.lan_authorized)
    }
    pub fn validate(&self) -> Result<()> {
        if self.id.is_empty() || self.id.len() > 80 || !self.id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { bail!("Invalid profile ID"); }
        if self.name.trim().is_empty()||self.name.len()>512||self.name.contains('\0') { bail!("Invalid profile name"); }
        if let Some(tunnel)=&self.tunnel { tunnel.validate(&self.mode)?; if !tunnel.remote_probe_secret.is_empty()&&tunnel.remote_probe_secret.eq_ignore_ascii_case(&self.probe_auth_secret){bail!("Use a separate remote MCP probe secret reference");} if self.endpoint.is_empty(){bail!("Tunnel requires a local MCP endpoint");} if !tunnel.provider.is_default()&&self.mode==LaunchMode::Direct&&self.executable.trim().is_empty(){bail!("Provider executable is required");} }
        if !self.endpoint.is_empty() { self.endpoint_url()?; }
        if self.origin != crate::discovery::Origin::Local {
            if self.endpoint.is_empty() { bail!("Remote origin requires an explicit endpoint"); }
            if self.tunnel.is_none() && self.mode != LaunchMode::Observe { bail!("A remote MCP origin can only be observed; TunnelDeck cannot manage a remote process"); }
            if let Some(t)=&self.tunnel{
                if self.origin==crate::discovery::Origin::Remote&&self.mode==LaunchMode::Direct&&!self.probe_auth_secret.is_empty()&&!t.lan_forward_auth{bail!("Enable explicit bearer forwarding for this authenticated remote origin");}
                if t.provider.is_default()&&t.profile_file.is_some(){bail!("Imported OpenAI YAML is loopback-only; create a dedicated LAN binding");}
                if self.mode==LaunchMode::Direct{
                    if self.endpoint_url()?.path().trim_end_matches('/').ends_with("/sse"){bail!("LAN tunnel relay supports Streamable HTTP; legacy SSE inspection remains available");}
                    if !t.provider.is_default(){
                        if !t.external_route_ack{bail!("Review the authenticated provider route for this LAN origin before launch");}
                        if t.lan_forward_port.is_none_or(|port|port<1024)||t.lan_forward_secret.is_empty()||t.lan_forward_secret.len()>100||!t.lan_forward_secret.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){bail!("Choose a LAN relay port and generate a route capability");}
                    }
                }
            }
        }
        if !self.probe_auth_secret.is_empty(){if self.endpoint.is_empty()||self.probe_auth_secret.len()>100||!self.probe_auth_secret.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){bail!("Invalid MCP probe secret reference");}}
        if self.startup_grace_seconds>300{bail!("Startup grace exceeds five minutes");}
        if self.browser_watch&&(self.origin!=crate::discovery::Origin::Local||self.tunnel.is_some()||self.mode!=LaunchMode::Direct||!self.args.is_empty()||!self.shell_command.is_empty()||!self.env.is_empty()||!self.secret_env.is_empty()||!Path::new(&self.executable).is_absolute()){bail!("Browser monitoring requires an explicitly selected local BrowserOS executable without custom arguments");}
        match self.mode {
            LaunchMode::Direct if self.tunnel.is_none() && self.executable.trim().is_empty() => bail!("Executable is required"),
            LaunchMode::Cmd | LaunchMode::PowerShell if self.shell_command.trim().is_empty() => bail!("Shell command is required"),
            _ => {}
        }
        if self.env.keys().any(|k| { let key=k.to_ascii_uppercase(); key.ends_with("_TOKEN")||key.ends_with("_API_KEY")||key.ends_with("_SECRET")||key.ends_with("_PASSWORD")||matches!(key.as_str(),"TOKEN"|"PASSWORD"|"SECRET"|"API_KEY"|"AUTHORIZATION"|"CONTROL_PLANE_TUNNEL_ID") }) { bail!("Sensitive environment variables must use secret references"); }
        let mut names=BTreeSet::new();
        if self.env.keys().chain(self.secret_env.keys()).any(|k|!names.insert(k.to_ascii_uppercase())) { bail!("Duplicate environment key (case insensitive)"); }
        if self.secret_env.values().any(|id|id.is_empty()||id.len()>100||!id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))){bail!("Invalid environment secret reference");}
        if self.args.len()>256||self.args.iter().any(|a|a.len()>32768||a.contains('\0'))||self.executable.contains('\0')||self.shell_command.contains('\0')||self.env.values().any(|v|v.contains('\0')){bail!("Invalid process arguments or environment");}
        for k in self.env.keys().chain(self.secret_env.keys()) {
            if k.is_empty() || k.contains('=') || k.contains('\0') { bail!("Invalid environment key"); }
        }
        if let Some(router)=&self.router{router.validate_profile(self)?;}
        if self.depends_on.iter().any(|id| id == &self.id) { bail!("Self dependency"); }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub mcp_checks: crate::mcp_health::Policy,
    pub locale: String,
    pub dark: bool,
    pub start_with_windows: bool,
    pub close_to_tray: bool,
    pub stop_on_exit: bool,
    pub widget_always_on_top: bool,
    pub widget_controls_on_hover: bool,
    pub widget_show_title: bool,
    pub widget_show_indicator: bool,
    pub sidebar_collapsed: bool,
    pub sidebar_hover_expand: bool,
    pub github_token_secret: String,
    pub ip: IpPolicy,
    pub relay_enabled: bool,
    pub tunnel_client: crate::tunnel::ClientSettings,
    pub provider_executables: BTreeMap<String,String>,
    pub relay: crate::relay_config::RelayConfig,
    pub profiles: Vec<Profile>,
}
impl Default for Config {
    fn default() -> Self {
        Self { version: 1, mcp_checks: Default::default(), locale: "en".into(), dark: true, start_with_windows: false, close_to_tray: true, stop_on_exit: false, widget_always_on_top: true, widget_controls_on_hover: true, widget_show_title: true, widget_show_indicator: true, sidebar_collapsed: false, sidebar_hover_expand: true, github_token_secret: "github-release-token".into(), ip: IpPolicy::default(), relay_enabled: false, tunnel_client: crate::tunnel::ClientSettings::default(), provider_executables:BTreeMap::new(), relay: crate::relay_config::RelayConfig::default(), profiles: vec![
            Profile { id: "browser-neo".into(), name: "BrowserOS Neo".into(), endpoint: "http://127.0.0.1:9010/mcp".into(), ..Profile::default() },
            Profile { id: "mobile-mcp".into(), name: "Mobile MCP".into(), endpoint: "http://127.0.0.1:9020/mcp".into(), ..Profile::default() },
        ] }
    }
}
impl Config {
    pub fn validate(&self) -> Result<()> {
        if self.version != 1 { bail!("Unsupported config schema version"); }
        if self.locale.is_empty()||self.locale.len()>20||!self.locale.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'){bail!("Invalid locale code");}
        if self.github_token_secret.len()>100||!self.github_token_secret.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'-'|b'_')){bail!("Invalid GitHub release secret reference");}
        self.mcp_checks.validate()?;
        self.ip.validate()?;
        self.relay.validate()?;
        self.tunnel_client.validate()?;
        for (kind,path) in &self.provider_executables{if !matches!(kind.as_str(),"cloudflare"|"ngrok"|"custom")||!Path::new(path).is_absolute()||path.len()>32768||path.contains('\0'){bail!("Invalid provider executable preference");}}
        if self.profiles.len() > 100 { bail!("Maximum 100 profiles"); }
        let mut ids = BTreeSet::new();
        for p in &self.profiles { p.validate()?; if !ids.insert(&p.id) { bail!("Duplicate profile ID"); } }
        for p in &self.profiles { for dep in &p.depends_on { if !ids.contains(dep) { bail!("Unknown dependency: {dep}"); } } }
        let mut endpoint_ports=BTreeSet::new();let mut endpoints=BTreeSet::new();
        for p in &self.profiles { if !p.endpoint.is_empty(){let url=p.endpoint_url()?;if p.tunnel.is_none()&&!endpoints.insert(url.to_string()){bail!("Duplicate local MCP endpoint");}if p.origin==crate::discovery::Origin::Local{endpoint_ports.insert(url.port_or_known_default().context("Endpoint port missing")?);}}}
        let mut health_ports=BTreeSet::new();let mut route_ports=BTreeSet::new();let mut route_secrets=BTreeSet::new();let mut tunnel_ids=BTreeSet::new();let mut profile_files=BTreeSet::new();let mut external_ids=BTreeSet::new();
        for p in &self.profiles { if let Some(t)=&p.tunnel {
            if !health_ports.insert(t.health_port)||endpoint_ports.contains(&t.health_port)||(self.relay_enabled&&t.health_port==self.relay.port) { bail!("Conflicting tunnel health port"); }
            if p.origin!=crate::discovery::Origin::Local&&!t.provider.is_default()&&p.mode==LaunchMode::Direct{let port=t.lan_forward_port.context("Missing LAN relay port")?;if !route_ports.insert(port)||endpoint_ports.contains(&port)||port==self.relay.port||!route_secrets.insert(t.lan_forward_secret.to_ascii_lowercase()){bail!("Conflicting LAN relay port or capability reference");}}
            if !t.provider_secret.is_empty()&&t.provider==crate::tunnel_provider::Kind::Cloudflare&&!external_ids.insert(t.provider_secret.to_ascii_lowercase()){bail!("Duplicate Cloudflare tunnel token reference");}
            if !t.tunnel_id_secret.is_empty()&&!tunnel_ids.insert(t.tunnel_id_secret.to_ascii_lowercase()){bail!("Duplicate tunnel ID secret reference");}
            if let Some(f)=&t.profile_file{let key=format!("{}:{}",f.to_string_lossy().to_ascii_lowercase(),if t.provider==crate::tunnel_provider::Kind::Ngrok{t.provider_name.as_str()}else{""});if !profile_files.insert(key){bail!("Duplicate imported tunnel profile");}}
        } }
        if route_ports.iter().any(|port|health_ports.contains(port)){bail!("LAN relay port conflicts with a tunnel health port");}
        for p in &self.profiles{if let Some(router)=&p.router{router.validate_links(self,&p.id)?;}
            if p.tunnel.is_some(){for id in &p.depends_on{if let Some(router)=self.profiles.iter().find(|r|&r.id==id&&r.router.is_some()){anyhow::ensure!(p.origin==router.origin&&p.endpoint_url()?==router.endpoint_url()?&&p.probe_auth_secret==router.probe_auth_secret,"Linked tunnel must use its router endpoint and credential reference");}}}
        }
        self.start_order()?;
        Ok(())
    }
    pub fn start_order(&self) -> Result<Vec<String>> {
        let mut done = BTreeSet::new();
        let mut order = Vec::new();
        while order.len() < self.profiles.len() {
            let before = order.len();
            for p in &self.profiles {
                if !done.contains(&p.id) && p.depends_on.iter().all(|d| done.contains(d)) {
                    done.insert(p.id.clone()); order.push(p.id.clone());
                }
            }
            if before == order.len() { bail!("Dependency cycle or missing dependency"); }
        }
        Ok(order)
    }
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() { let mut fresh=Self::default();fresh.profiles.clear();return Ok(fresh); }
        if !crate::sessions::plain_file(path){bail!("Configuration is not a regular file");}
        if fs::metadata(path)?.len()>4*1024*1024 {bail!("Config exceeds size limit");}
        let value: Self = serde_json::from_slice(&fs::read(path)?).context("Invalid config; original has not been changed")?;
        value.validate()?; Ok(value)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        atomic_write(path, &serde_json::to_vec_pretty(self)?)
    }
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path.parent().context("No parent directory")?;
    fs::create_dir_all(parent)?;
    if !crate::sessions::plain_directory(parent)||path.exists()&&!crate::sessions::plain_file(path){bail!("Unsafe atomic write destination");}
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?; tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn parse_ip_list(value: &str) -> Result<Vec<IpAddr>> {
    value.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(|s| s.parse().with_context(|| format!("Invalid IP address: {s}"))).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn default_valid() { Config::default().validate().unwrap(); }
    #[test] fn dependency_order_and_cycle() {
        let mut c = Config::default();
        c.profiles[0].depends_on.push("mobile-mcp".into());
        assert_eq!(c.start_order().unwrap(), vec!["mobile-mcp", "browser-neo"]);
        c.profiles[1].depends_on.push("browser-neo".into());
        assert!(c.validate().is_err());
    }
    #[test] fn bad_config_does_not_replace_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, "broken").unwrap();
        assert!(Config::load(&path).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }
}

#[cfg(test)]
#[test]fn malformed_locale_and_release_reference_rejected(){let mut c=Config::default();c.locale="../ru".into();assert!(c.validate().is_err());c.locale="system".into();c.github_token_secret="../token".into();assert!(c.validate().is_err());}

#[cfg(test)]#[test]fn duplicates_and_atomic_destination_failures_are_safe(){
 let mut cfg=Config::default();cfg.profiles.push(cfg.profiles[0].clone());assert!(cfg.validate().is_err());
 let d=tempfile::tempdir().unwrap();let bad=d.path().join("directory");fs::create_dir(&bad).unwrap();fs::write(bad.join("keep"),b"original").unwrap();
 assert!(atomic_write(&bad,b"replacement").is_err());assert_eq!(fs::read(bad.join("keep")).unwrap(),b"original");
}

#[cfg(test)]
mod lan_profile_tests {
    use super::*;
    use crate::discovery::Origin;
    #[test] fn legacy_local_profile_defaults_to_loopback() {
        let p: Profile = serde_json::from_str(r#"{"id":"old","name":"Old","endpoint":"http://127.0.0.1:9010/mcp"}"#).unwrap();
        assert_eq!(p.origin, Origin::Local);
        assert!(!p.lan_authorized);
        p.validate().unwrap();
    }
    #[test] fn lan_origin_requires_explicit_consent_and_no_remote_process() {
        let mut p = Profile{id:"lan".into(), name:"LAN".into(), endpoint:"http://192.168.1.25:9010/mcp".into(), origin:Origin::Lan, ..Default::default()};
        assert!(p.validate().is_err());
        p.lan_authorized=true;
        p.validate().unwrap();
        p.mode=LaunchMode::Direct; p.executable="remote.exe".into();
        assert!(p.validate().is_err());
        p.mode=LaunchMode::Observe;
        p.tunnel=Some(crate::tunnel::Binding::default());
        p.validate().unwrap();
        p.tunnel.as_mut().unwrap().profile_file=Some(std::path::PathBuf::from("legacy.yaml"));
        assert!(p.validate().is_err());
    }
    #[test] fn lan_origin_port_does_not_conflict_with_local_agent() {
        let mut cfg=Config::default();
        cfg.profiles.push(Profile{id:"lan".into(),name:"LAN".into(),endpoint:"http://192.168.1.25:8080/mcp".into(),origin:Origin::Lan,lan_authorized:true,tunnel:Some(crate::tunnel::Binding{provider:crate::tunnel_provider::Kind::Cloudflare,health_port:8080,..Default::default()}),..Default::default()});
        cfg.validate().unwrap();
    }
}

#[cfg(test)]#[test]fn fresh_install_has_no_fake_configured_profiles(){let d=tempfile::tempdir().unwrap();assert!(Config::load(&d.path().join("config.json")).unwrap().profiles.is_empty());let p:Profile=serde_json::from_value(serde_json::json!({"id":"old","name":"Old"})).unwrap();assert!(!p.stop_with_tunnel);assert!(!p.browser_watch);assert_eq!(p.startup_grace_seconds,0);}
