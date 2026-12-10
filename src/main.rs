#![cfg_attr(all(windows,not(debug_assertions)),windows_subsystem="windows")]
use eframe::egui;
use mcp_tunnel_deck::{adapter,config::{Config,LaunchMode,Profile},controller::{Action,Controller},gate::Gate,i18n::Catalog,supervisor::State,vault::{DpapiVault,SecretProvider}};
use std::{fs,path::PathBuf,time::Duration};
use zeroize::Zeroizing;

fn main()->anyhow::Result<()> {
    let portable=std::env::current_exe()?.parent().ok_or_else(||anyhow::anyhow!("No executable directory"))?.to_path_buf();
    let root=portable.join("data");
    fs::create_dir_all(&root)?;
    let lock=fs::OpenOptions::new().read(true).write(true).create(true).open(root.join("instance.lock"))?;
    if fs2::FileExt::try_lock_exclusive(&lock).is_err(){anyhow::bail!("TunnelDeck is already running");}
    let config=Config::load(&root.join("config.json"))?;
    if !root.join("config.json").exists(){config.save(&root.join("config.json"))?;}
    let controller=Controller::launch(config.clone(),root.clone())?;
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([900.,600.]).with_min_inner_size([420.,330.]),..Default::default()};
    eframe::run_native("TunnelDeck",options,Box::new(move|_|Ok(Box::new(Deck::new(config,controller,root,portable,lock))))).map_err(|e|anyhow::anyhow!("GUI failed: {e}"))?;
    Ok(())
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Page {Overview,Profiles,Settings,Relay,Diagnostics}
struct Deck {
    config:Config, controller:Controller,root:PathBuf,portable:PathBuf,_lock:fs::File,
    page:Page,compact:bool, catalog:Catalog, ip_input:String, message:String, secret_id:String,secret_value:Zeroizing<String>,target_alias:String,
}
impl Deck {
    fn new(config:Config,controller:Controller,root:PathBuf,portable:PathBuf,lock:fs::File)->Self {
        let locale=if config.locale=="system"{system_locale()}else{config.locale.clone()};
        let catalog=Catalog::load(&locale,&portable.join("locales")).unwrap_or_else(|_|Catalog::load("en",std::path::Path::new(".")).expect("embedded English"));
        let ip_input=config.ip.allowed.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        Self{config,controller,root,portable,_lock:lock,page:Page::Overview,compact:false,catalog,ip_input,message:String::new(),secret_id:String::new(),secret_value:Zeroizing::new(String::new()),target_alias:String::new()}
    }
    fn save(&mut self){
        match mcp_tunnel_deck::config::parse_ip_list(&self.ip_input).and_then(|ips|{self.config.ip.allowed=ips;self.config.validate()}) {
            Ok(())=>{let _=self.controller.tx.send(Action::Apply(self.config.clone()));let locale=if self.config.locale=="system"{system_locale()}else{self.config.locale.clone()};if let Ok(c)=Catalog::load(&locale,&self.portable.join("locales")){self.catalog=c;}self.message.clear();}
            Err(e)=>self.message=e.to_string()
        }
    }
}
fn system_locale()->String{
    // Environment fallback; native Windows locale adapter is still required.
    std::env::var("LANG").ok().and_then(|s|s.split(['_','-','.']).next().map(str::to_owned)).unwrap_or_else(||"en".into())
}
impl eframe::App for Deck {
    fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame){
        let mut visuals=if self.config.dark{egui::Visuals::dark()}else{egui::Visuals::light()};
        let color=if self.config.dark{egui::Color32::from_gray(211)}else{egui::Color32::from_gray(35)};
        visuals.override_text_color=Some(color);
        visuals.panel_fill=if self.config.dark{egui::Color32::from_gray(30)}else{egui::Color32::from_gray(250)};
        visuals.window_fill=visuals.panel_fill;
        visuals.selection.bg_fill=if self.config.dark{egui::Color32::from_gray(65)}else{egui::Color32::from_gray(212)};
        visuals.hyperlink_color=color;
        ctx.set_visuals(visuals);
        ctx.request_repaint_after(Duration::from_millis(700));
        let snapshot=self.controller.snapshot.lock().map(|s|s.clone()).unwrap_or_default();
        let mut save=false;
        let catalog=&self.catalog;
        egui::TopBottomPanel::top("top").show(ctx,|ui|{
            ui.add_space(5.);
            ui.horizontal(|ui|{
                ui.heading("TunnelDeck");
                ui.label(catalog.get("dev_build"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    if ui.button(catalog.get(if self.compact{"full_view"}else{"show_widget"})).clicked(){
                        self.compact=!self.compact;self.page=Page::Overview;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(if self.compact{egui::vec2(460.,340.)}else{egui::vec2(900.,600.)}));
                    }
                });
            });ui.add_space(5.);
        });
        if !self.compact {egui::SidePanel::left("nav").default_width(150.).show(ctx,|ui|{
            ui.add_space(12.);
            for (p,key) in [(Page::Overview,"overview"),(Page::Profiles,"profiles"),(Page::Relay,"relay"),(Page::Diagnostics,"diagnostics"),(Page::Settings,"settings")] {
                ui.selectable_value(&mut self.page,p,catalog.get(key));ui.add_space(6.);
            }
        });}
        egui::CentralPanel::default().show(ctx,|ui|{
            egui::ScrollArea::vertical().show(ui,|ui|{
                match self.page{
                    Page::Overview=>{
                        ui.heading(catalog.get("overview"));ui.add_space(8.);
                        let gate_text=match &snapshot.gate{Gate::Disabled=>catalog.get("disabled").to_owned(),Gate::Allowed(ip)=>format!("{} · {ip}",catalog.get("ip_allowed")),Gate::Mismatch(ip)=>format!("{} · {ip}",catalog.get("ip_mismatch")),Gate::Unavailable=>catalog.get("ip_unavailable").into()};
                        ui.label(format!("{}: {gate_text}",catalog.get("ip_guard")));
                        ui.horizontal(|ui|{if ui.button(catalog.get("start_all")).clicked(){let _=self.controller.tx.send(Action::StartAll);}if ui.button(catalog.get("stop_all")).clicked(){let _=self.controller.tx.send(Action::StopAll);}});
                        ui.separator();
                        for entry in &snapshot.entries{
                            ui.horizontal(|ui|{
                                ui.vertical(|ui|{ui.strong(&entry.name);ui.small(&entry.endpoint);});
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                    if entry.mode!=LaunchMode::Observe {
                                        if ui.button(catalog.get(if entry.desired{"stop"}else{"start"})).clicked(){let a=if entry.desired{Action::Stop(entry.id.clone())}else{Action::Start(entry.id.clone())};let _=self.controller.tx.send(a);}
                                    }
                                    ui.label(catalog.get(state_key(entry.state)));
                                    ui.small(catalog.get(match entry.reachable{Some(true)=>"reachable",Some(false)=>"unreachable",None=>"health_unknown"}));
                                });
                            });
                            if !entry.detail.is_empty(){ui.small(&entry.detail);}
                            ui.separator();
                        }
                        if snapshot.entries.is_empty(){ui.label(catalog.get("no_profiles"));}
                    }
                    Page::Profiles=>{
                        ui.heading(catalog.get("profiles"));ui.small(catalog.get("apply_hint"));
                        let mut remove=None;
                        for (i,p) in self.config.profiles.iter_mut().enumerate(){
                            ui.push_id(i,|ui|{
                                egui::CollapsingHeader::new(&p.name).id_salt("profile").show(ui,|ui|{
                                    field(ui,catalog.get("id"),&mut p.id);field(ui,catalog.get("name"),&mut p.name);field(ui,catalog.get("endpoint"),&mut p.endpoint);
                                    egui::ComboBox::from_id_salt("mode").selected_text(catalog.get(mode_key(&p.mode))).show_ui(ui,|ui|{for mode in [LaunchMode::Observe,LaunchMode::Direct,LaunchMode::Cmd,LaunchMode::PowerShell]{let label=catalog.get(mode_key(&mode));ui.selectable_value(&mut p.mode,mode,label);}});
                                    if p.mode==LaunchMode::Direct{field(ui,catalog.get("executable"),&mut p.executable);json_field(ui,catalog.get("args"),&mut p.args);}
                                    if matches!(p.mode,LaunchMode::Cmd|LaunchMode::PowerShell){field(ui,catalog.get("shell_command"),&mut p.shell_command);}
                                    if p.mode!=LaunchMode::Observe{
                                        let mut cwd=p.cwd.as_ref().map(|p|p.to_string_lossy().to_string()).unwrap_or_default();
                                        if field(ui,catalog.get("cwd"),&mut cwd){p.cwd=if cwd.is_empty(){None}else{Some(PathBuf::from(cwd))};}
                                        json_field(ui,catalog.get("environment"),&mut p.env);json_field(ui,catalog.get("secret_environment"),&mut p.secret_env);
                                        let mut deps=p.depends_on.join(", ");if field(ui,catalog.get("deps"),&mut deps){p.depends_on=deps.split(',').map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned).collect();}
                                        ui.checkbox(&mut p.auto_start,catalog.get("autostart"));ui.checkbox(&mut p.restart,catalog.get("restart"));ui.checkbox(&mut p.hide_console,catalog.get("hide_console"));
                                    }
                                    if ui.button(catalog.get("remove")).clicked(){remove=Some(i);}
                                });
                            });
                        }
                        if let Some(i)=remove{self.config.profiles.remove(i);}
                        if ui.button(catalog.get("add")).clicked(){self.config.profiles.push(Profile{id:format!("profile-{}",uuid::Uuid::new_v4().simple()),name:"MCP".into(),..Profile::default()});}
                        ui.separator();
                        if let Ok(adapters)=adapter::load_directory(&self.portable.join("adapters")){
                            for a in adapters{if !self.config.profiles.iter().any(|p|p.id==a.id)&&ui.button(format!("{}: {}",catalog.get("adapter"),a.name)).clicked(){if let Ok(p)=a.profile(){self.config.profiles.push(p);}}}
                        }
                        if ui.button(catalog.get("save")).clicked(){save=true;}
                    }
                    Page::Settings=>{
                        ui.heading(catalog.get("settings"));
                        ui.checkbox(&mut self.config.dark,catalog.get("theme"));
                        egui::ComboBox::from_id_salt("language").selected_text(&self.config.locale).show_ui(ui,|ui|{for code in ["system","en","ru"]{ui.selectable_value(&mut self.config.locale,code.into(),code);}});
                        ui.separator();ui.checkbox(&mut self.config.ip.enabled,catalog.get("ip_guard"));
                        field(ui,catalog.get("allowed_ips"),&mut self.ip_input);field(ui,catalog.get("lookup_url"),&mut self.config.ip.lookup_url);
                        ui.checkbox(&mut self.config.ip.stop_on_mismatch,catalog.get("stop_mismatch"));
                        if ui.button(catalog.get("save")).clicked(){save=true;}
                        ui.separator();field(ui,catalog.get("secret_name"),&mut self.secret_id);
                        ui.label(catalog.get("secret_value"));ui.add(egui::TextEdit::singleline(&mut *self.secret_value).password(true));
                        if ui.button(catalog.get("save_secret")).clicked(){let result=DpapiVault::new(self.root.join("secrets")).put(&self.secret_id,self.secret_value.as_bytes());self.secret_value=Zeroizing::new(String::new());self.message=match result{Ok(())=>catalog.get("secret_saved").into(),Err(e)=>e.to_string()};}
                    }
                    Page::Relay=>{
                        ui.heading(catalog.get("relay"));
                        ui.label(catalog.get(if snapshot.relay.alive{"running"}else if snapshot.relay.desired{"waiting"}else{"stopped"}));
                        if !snapshot.relay.error.is_empty(){ui.label(&snapshot.relay.error);}
                        ui.horizontal(|ui|{
                            if snapshot.relay.enabled{
                                if ui.button(catalog.get(if snapshot.relay.desired{"stop"}else{"start"})).clicked(){let _=self.controller.tx.send(if snapshot.relay.desired{Action::RelayStop}else{Action::RelayStart});}
                            }
                            if ui.button(catalog.get(if snapshot.relay.paused{"resume"}else{"pause"})).clicked(){let _=self.controller.tx.send(Action::RelayPause(!snapshot.relay.paused));}
                        });
                        ui.separator();ui.heading(catalog.get("jobs"));ui.small(catalog.get("relay_warning"));
                        if snapshot.relay.jobs.is_empty(){ui.label(catalog.get("no_jobs"));}
                        for job in &snapshot.relay.jobs{
                            ui.push_id(&job.id,|ui|{
                                ui.horizontal(|ui|{
                                    ui.vertical(|ui|{ui.strong(format!("{} · {}",job.kind,job.target));ui.small(format!("{} · {}",job.status,job.detail));ui.small(format!("{} · UTC epoch {}",job.id,job.due));});
                                    if job.status=="pending"&&ui.button(catalog.get("cancel")).clicked(){let _=self.controller.tx.send(Action::RelayCancel(job.id.clone()));}
                                    if job.status=="uncertain"&&ui.button(catalog.get("resolve")).clicked(){let _=self.controller.tx.send(Action::RelayResolve(job.id.clone()));}
                                });ui.separator();
                            });
                        }
                        ui.collapsing(catalog.get("relay_settings"),|ui|{
                            ui.small(catalog.get("apply_hint"));
                            ui.checkbox(&mut self.config.relay_enabled,catalog.get("relay_enable"));
                            ui.label(catalog.get("relay_port"));ui.add(egui::DragValue::new(&mut self.config.relay.port).range(1024..=65535));
                            field(ui,catalog.get("neo_url"),&mut self.config.relay.neo_url);
                            ui.checkbox(&mut self.config.relay.chat_enabled,catalog.get("relay_chat_enable"));
                            let mut remove=None;
                            for(alias,target)in &mut self.config.relay.targets{
                                ui.push_id(alias,|ui|{ui.collapsing(alias,|ui|{
                                    field(ui,catalog.get("target_url"),&mut target.url);ui.label(catalog.get("target_message"));ui.text_edit_multiline(&mut target.message);
                                    ui.label(catalog.get("daily_budget"));ui.add(egui::DragValue::new(&mut target.max_per_day).range(1..=20));
                                    ui.checkbox(&mut target.dry_run,catalog.get("dry_run"));
                                    if ui.button(catalog.get("remove")).clicked(){remove=Some(alias.clone());}
                                });});
                            }
                            if let Some(a)=remove{self.config.relay.targets.remove(&a);}
                            field(ui,catalog.get("target_alias"),&mut self.target_alias);
                            if ui.button(catalog.get("add_target")).clicked()&&!self.target_alias.trim().is_empty(){self.config.relay.targets.entry(self.target_alias.trim().to_owned()).or_default();self.target_alias.clear();}
                            if ui.button(catalog.get("save")).clicked(){save=true;}
                        });
                    }
                    Page::Diagnostics=>{
                        ui.heading(catalog.get("diagnostics"));
                        for entry in &snapshot.entries{ui.strong(&entry.name);ui.label(format!("PID: {}",entry.pid.map(|v|v.to_string()).unwrap_or_else(||"—".into())));ui.label(catalog.get(state_key(entry.state)));if !entry.detail.is_empty(){ui.label(&entry.detail);}ui.separator();}
                    }
                }
                if !snapshot.message.is_empty(){ui.label(&snapshot.message);}if !self.message.is_empty(){ui.label(&self.message);}
            });
        });
        if save{self.save();}
    }
}
fn state_key(state:State)->&'static str{match state{State::Observed=>"external",State::Stopped=>"stopped",State::WaitingForIp=>"waiting",State::WaitingForDependency=>"dependency",State::Running=>"running",State::Backoff=>"backoff",State::Failed=>"failed"}}
fn mode_key(mode:&LaunchMode)->&'static str{match mode{LaunchMode::Observe=>"external",LaunchMode::Direct=>"direct",LaunchMode::Cmd=>"cmd",LaunchMode::PowerShell=>"powershell"}}
fn field(ui:&mut egui::Ui,label:&str,value:&mut String)->bool{ui.label(label);ui.text_edit_singleline(value).changed()}
fn json_field<T:serde::Serialize+serde::de::DeserializeOwned>(ui:&mut egui::Ui,label:&str,value:&mut T){
    ui.label(label);
    // Retain editing text across frames, including invalid intermediate JSON.
    let id=ui.id().with(label);
    let mut raw=ui.data_mut(|d|d.get_temp::<String>(id)).unwrap_or_else(||serde_json::to_string(value).unwrap_or_default());
    if ui.text_edit_multiline(&mut raw).changed(){if let Ok(v)=serde_json::from_str(&raw){*value=v;}ui.data_mut(|d|d.insert_temp(id,raw.clone()));}
    if serde_json::from_str::<T>(&raw).is_err(){ui.small("Invalid JSON — last valid value retained");}
}
