#![cfg_attr(all(windows,not(debug_assertions)),windows_subsystem="windows")]
use eframe::egui;
use mcp_tunnel_deck::adapter::LaunchAdapterV1;
use mcp_tunnel_deck::{adapter,config::{Config,LaunchMode,Profile},controller::{Action,Controller},gate::Gate,i18n::Catalog,supervisor::State,vault::{DpapiVault,SecretProvider}};
use std::{fs,path::{Path,PathBuf},time::Duration,sync::{Arc,atomic::{AtomicBool,Ordering}}};
use mcp_tunnel_deck::{tunnel,platform,replace_app,relay::Queue,i18n,recommended,checkpoint,handoff_backend,sessions,runner};
use zeroize::Zeroizing;
mod ui_design;
mod ui_draft;
mod ui_io;
#[cfg(windows)]mod native_shell;

fn main(){
    let headless=std::env::args_os().skip(1).any(|a|matches!(a.to_str(),Some("--smoke-gui"|"--self-check"|"--apply-update"|"--post-update"|"--bridge"|"--codex-runner")));
    if headless{replace_app::suppress_error_dialogs();}
    if let Err(error)=run(){
        let text=format!("{error:#}");
        eprintln!("{text}");
        let args:Vec<_>=std::env::args_os().skip(1).collect();
        let smoke=args.iter().any(|a|a=="--smoke-gui"||a=="--self-check"||a=="--apply-update"||a=="--post-update"||a=="--bridge"||a=="--codex-runner");
        if let Ok(exe)=std::env::current_exe(){if let Some(dir)=exe.parent(){let path=dir.join("startup-error.txt");let safe=if text.starts_with("GUI failed:"){text.chars().take(2000).collect::<String>()}else{"Startup failed before GUI initialization. Check portable directory permissions, existing instance and configuration.".into()};let _=fs::write(path,safe);}}
        #[cfg(windows)]if !smoke{
            let message:Vec<u16>="TunnelDeck could not start. Check startup-error.txt beside the executable. Try --renderer glow if DirectX is unavailable.".encode_utf16().chain(Some(0)).collect();
            let title:Vec<u16>="TunnelDeck".encode_utf16().chain(Some(0)).collect();
            unsafe{windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(std::ptr::null_mut(),message.as_ptr(),title.as_ptr(),windows_sys::Win32::UI::WindowsAndMessaging::MB_OK|windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR);}
        }
        std::process::exit(1);
    }
}
fn run()->anyhow::Result<()> {
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    if args.first().and_then(|s|s.to_str())==Some("--self-check"){
        if let Some(tag)=args.get(1){anyhow::ensure!(tag==concat!("v",env!("CARGO_PKG_VERSION")),"Staged binary version does not match release");}
        Config::default().validate()?;
        let temp=tempfile::tempdir()?;
        Queue::open(&temp.path().join("relay.sqlite3"))?;
        #[cfg(windows)] {let vault=DpapiVault::new(temp.path().join("secrets"));vault.put("self-check",b"test")?;let value=vault.get("self-check")?;anyhow::ensure!(value.as_slice()==b"test","DPAPI roundtrip failed");}
        return Ok(());
    }
    if args.first().and_then(|s|s.to_str())==Some("--codex-runner"){
        anyhow::ensure!(args.len()==3,"Use --codex-runner <absolute Codex executable> <session UUID or new>");
        let mode=args[2].to_str().ok_or_else(||anyhow::anyhow!("Invalid session ID"))?;
        let rt=tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        return rt.block_on(mcp_tunnel_deck::codex_adapter::run(Path::new(&args[1]),mode));
    }
    if args.first().and_then(|s|s.to_str())==Some("--bridge"){
        anyhow::ensure!(args.len()==2,"Use --bridge <absolute settings JSON path>");
        let path=Path::new(&args[1]);anyhow::ensure!(path.is_absolute(),"Bridge settings path must be absolute");
        let settings=mcp_tunnel_deck::bridge::Settings::load(path)?;
        let exe=std::env::current_exe()?;let portable=exe.parent().ok_or_else(||anyhow::anyhow!("Missing portable directory"))?;
        let rt=tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        return rt.block_on(mcp_tunnel_deck::bridge::run(settings,&portable.join("data/secrets")));
    }
    if args.first().and_then(|s|s.to_str())==Some("--apply-update"){
        anyhow::ensure!(args.len()==5,"Invalid update arguments");
        return replace_app::apply(Path::new(&args[1]),Path::new(&args[2]),args[3].to_str().ok_or_else(||anyhow::anyhow!("Invalid digest"))?,args[4].to_str().ok_or_else(||anyhow::anyhow!("Invalid update nonce"))?);
    }
    let post_update=if args.first().and_then(|s|s.to_str())==Some("--post-update"){args.get(1).and_then(|s|s.to_str()).map(str::to_owned)}else{None};
    if args.first().and_then(|s|s.to_str())==Some("--post-update"){anyhow::ensure!(post_update.as_deref().is_some_and(mcp_tunnel_deck::update_resume::valid_nonce),"Invalid post-update nonce");}
    let require_intent=args.iter().any(|a|a=="--resume-intent");
    anyhow::ensure!(!require_intent||post_update.is_some(),"Resume intent requires a post-update launch");
    let autostart=args.first().and_then(|s|s.to_str())==Some("--autostart");
    let smoke=args.iter().any(|a|a=="--smoke-gui");
    let renderer=args.windows(2).find(|a|a[0]=="--renderer").and_then(|a|a[1].to_str()).unwrap_or("wgpu").parse::<eframe::Renderer>().map_err(anyhow::Error::msg)?;
    let portable=std::env::current_exe()?.parent().ok_or_else(||anyhow::anyhow!("No executable directory"))?.to_path_buf();
    let root=portable.join("data");
    platform::secure_private_directory(&root)?;
    let lock_path=root.join("instance.lock");
    anyhow::ensure!(!lock_path.exists()||sessions::plain_file_for_ui(&lock_path),"Invalid instance lock path");
    let lock=fs::OpenOptions::new().read(true).write(true).create(true).open(&lock_path)?;
    if fs2::FileExt::try_lock_exclusive(&lock).is_err(){anyhow::bail!("TunnelDeck is already running");}
    if post_update.is_none()&&replace_app::helper_active(&root){anyhow::bail!("An update helper is still active; do not start a second instance");}
    platform::secure_private_tree(&root)?;platform::secure_private_tree(&portable.join("logs"))?;
    replace_app::cleanup_helpers(&root);
    let config=Config::load(&root.join("config.json"))?;
    if require_intent{let nonce=post_update.as_deref().ok_or_else(||anyhow::anyhow!("Missing update nonce"))?;anyhow::ensure!(replace_app::helper_active(&root)&&mcp_tunnel_deck::update_resume::Plan::read(&root,&config,nonce)?.is_some(),"Approved update transaction is not active");}
    if smoke{anyhow::ensure!(!config.relay_enabled&&!config.profiles.iter().any(|p|p.auto_start),"Smoke requires no managed autostart");}
    if !root.join("config.json").exists(){config.save(&root.join("config.json"))?;}
    let interrupted=post_update.is_none()&&replace_app::interrupted(&root);
    let controller=Controller::launch(config.clone(),root.clone(),post_update.is_some()||interrupted)?;
    let bounds=fs::read(root.join("window.json")).ok().and_then(|b|serde_json::from_slice::<[f32;4]>(&b).ok()).filter(|v|v.iter().all(|n|n.is_finite())&&v[0].abs()<30000.&&v[1].abs()<30000.&&v[2]>=640.&&v[3]>=460.&&v[2]<5000.&&v[3]<5000.);
    let mut viewport=egui::ViewportBuilder::default().with_inner_size([1120.,760.]).with_min_inner_size([640.,460.]).with_icon(egui::IconData{rgba:ui_design::icon_rgba(0),width:32,height:32});
    if let Some(v)=bounds{viewport=viewport.with_inner_size([v[2],v[3]]).with_position([v[0],v[1]]);}
    let options=eframe::NativeOptions{viewport,renderer,..Default::default()};
    eframe::run_native("TunnelDeck",options,Box::new(move|cc|Ok(Box::new(Deck::new(config,controller,root,portable,lock,cc,autostart,post_update,require_intent,smoke))))).map_err(|e|anyhow::anyhow!("GUI failed: {e}"))?;
    Ok(())
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Page {Overview,Profiles,Discovery,Recommended,Sessions,Settings,Relay,Diagnostics,Updates}
struct Deck {
    config:Config, controller:Controller,root:PathBuf,portable:PathBuf,_lock:fs::File,
    page:Page,cached_snapshot:mcp_tunnel_deck::controller::Snapshot,bounds_writer:Option<ui_io::LatestWriter>,json_drafts:Vec<ui_draft::ProfileDraft>,sent_draft_keys:Vec<(String,mcp_tunnel_deck::mcp_health::Key)>,applied_dark:Option<bool>,applied_locale:String, catalog:Catalog, ip_input:String, message:String, secret_id:String,secret_value:Zeroizing<String>,target_alias:String,
    checkpoint:checkpoint::Checkpoint,saved_checkpoint:checkpoint::Checkpoint,session_id:String,session_list:Vec<(String,String)>,runner_report:Option<sessions::RunnerReport>,runner_settings:runner::Settings,saved_runner_settings:runner::Settings,runner_args_draft:ui_draft::JsonDraft,runner_confirm:bool,codex_exe:String,codex_thread:String,backend:handoff_backend::Settings,saved_backend:handoff_backend::Settings,summary_preview:Option<(handoff_backend::Settings,String)>,recommendations:Vec<recommended::Recommendation>,adapters:Vec<adapter::Adapter>,rec_search:String,docker_confirm:Option<String>,rec_endpoints:std::collections::BTreeMap<String,String>,asset_checks:std::collections::BTreeMap<String,std::sync::mpsc::Receiver<anyhow::Result<Option<String>>>>,asset_results:std::collections::BTreeMap<String,anyhow::Result<Option<String>>>,imports:Vec<tunnel::ImportedProfile>,last_bounds:Option<[f32;4]>,seen_revision:u64,exit:Arc<AtomicBool>,hide_first:bool,post_update:Option<String>,require_intent:bool,post_update_frames:u8,post_update_ready:bool,post_update_started:std::time::Instant,smoke_frames:Option<u32>,smoke_requested:bool,smoke_quit_requested:bool,smoke_delay_injected:bool,
    #[cfg(windows)] shell:Option<native_shell::Shell>,
}
impl Deck {
    fn new(config:Config,controller:Controller,root:PathBuf,portable:PathBuf,lock:fs::File,cc:&eframe::CreationContext<'_>,autostart:bool,post_update:Option<String>,require_intent:bool,smoke:bool)->Self {
        let locale=if config.locale=="system"{system_locale()}else{config.locale.clone()};
        let (locale,catalog)=match Catalog::load_portable(&locale,&portable,&root){Ok(c)=>(locale,c),Err(_)=>(String::new(),Catalog::builtin("en").expect("embedded English"))};
        let ip_input=config.ip.allowed.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        let exit=Arc::new(AtomicBool::new(false));
        #[cfg(windows)]let (shell,shell_error)={
            use raw_window_handle::{HasWindowHandle,RawWindowHandle};
            let result=cc.window_handle().map_err(|e|anyhow::anyhow!("Window handle unavailable: {e}")).and_then(|h|{
                let RawWindowHandle::Win32(w)=h.as_raw()else{anyhow::bail!("Expected native Windows handle");};
                native_shell::Shell::start(w.hwnd.get(),root.clone(),portable.clone(),config.clone(),controller.snapshot.clone(),controller.tx.clone(),controller.stopped.clone(),cc.egui_ctx.clone(),exit.clone())
            });
            match result{Ok(shell)=>(Some(shell),String::new()),Err(e)=>(None,format!("Native shell unavailable; main window stays visible: {e}"))}
        };
        #[cfg(not(windows))]let shell_error=String::new();
        let store=sessions::SessionStore::new(&root);let checkpoint=store.load(sessions::LEGACY).unwrap_or_default();let session_list=store.list().unwrap_or_default();let runner_settings=runner::Settings::load(&root,sessions::LEGACY).unwrap_or_default();let backend=handoff_backend::Settings::load(&root,sessions::LEGACY).unwrap_or_default();
        let (recommendations,catalog_error)=match recommended::load_extensions(&root.join("catalog")){Ok(rows)=>(rows,String::new()),Err(e)=>(recommended::bundled().unwrap_or_default(),format!("Catalog extension rejected: {e}"))};
        let adapters=adapter::portable_adapters(&portable,&root).unwrap_or_default();let bounds_writer=ui_io::LatestWriter::start(root.join("window.json")).ok();
        Self{config,controller,root,portable,_lock:lock,page:Page::Overview,cached_snapshot:Default::default(),bounds_writer,json_drafts:Vec::new(),sent_draft_keys:Vec::new(),applied_dark:None,applied_locale:locale,catalog,ip_input,message:if shell_error.is_empty(){catalog_error}else{shell_error},secret_id:String::new(),secret_value:Zeroizing::new(String::new()),target_alias:String::new(),saved_checkpoint:checkpoint.clone(),checkpoint,session_id:sessions::LEGACY.into(),session_list,runner_report:None,saved_runner_settings:runner_settings.clone(),runner_settings,runner_args_draft:Default::default(),runner_confirm:false,codex_exe:String::new(),codex_thread:String::new(),saved_backend:backend.clone(),backend,summary_preview:None,recommendations,adapters,rec_search:String::new(),docker_confirm:None,rec_endpoints:std::collections::BTreeMap::new(),asset_checks:Default::default(),asset_results:Default::default(),imports:vec![],last_bounds:None,seen_revision:0,exit,hide_first:autostart,post_update,require_intent,post_update_frames:0,post_update_ready:false,post_update_started:std::time::Instant::now(),smoke_frames:if smoke{Some(0)}else{None},smoke_requested:false,smoke_quit_requested:false,smoke_delay_injected:false,#[cfg(windows)] shell}
    }
    fn tray_available(&self)->bool{#[cfg(windows)] {return self.shell.as_ref().is_some_and(|s|s.alive());} #[cfg(not(windows))] {false}}
    fn save(&mut self){
        let blocked=self.controller.snapshot.try_lock().map(|s|s.startup_pending||s.updates.busy||s.updates.exit_for_update).unwrap_or(true);
        if blocked{self.message=self.catalog.get("save_blocked").into();return;}
        match mcp_tunnel_deck::config::parse_ip_list(&self.ip_input).and_then(|ips|{self.config.ip.allowed=ips;self.config.validate()}) {
            Ok(())=>{match self.controller.tx.send(Action::Apply(self.config.clone())){Ok(())=>self.message=self.catalog.get("save_requested").into(),Err(_)=>self.message=self.catalog.get("controller_unavailable").into()}}
            Err(e)=>self.message=e.to_string()
        }
    }
}
fn system_locale()->String{platform::system_locale()}
fn language_label(code:&str,catalog:&Catalog)->String{match code{"system"=>format!("{} ({})",catalog.get("system_language"),system_locale()),"en"=>"English".into(),"ru"=>"Русский".into(),other=>other.to_owned()}}
impl Drop for Deck{fn drop(&mut self){self.exit.store(true,Ordering::Release);#[cfg(windows)]if let Some(shell)=&self.shell{let _=shell.send(native_shell::Request::Shutdown);}}}
impl eframe::App for Deck {
    fn clear_color(&self,_:&egui::Visuals)->[f32;4]{if self.config.dark{[0.07,0.07,0.07,1.]}else{[0.98,0.98,0.98,1.]}}
    fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame){
        if let Ok(s)=self.controller.snapshot.try_lock(){self.cached_snapshot=s.clone();}
        let snapshot=self.cached_snapshot.clone();
        #[cfg(windows)]if self.smoke_frames.is_some()&&!self.smoke_delay_injected&&self.shell.as_ref().is_some_and(|s|s.view()==native_shell::View::Restoring){self.smoke_delay_injected=true;std::thread::sleep(Duration::from_millis(1800));}
        if snapshot.config_revision!=self.seen_revision{self.seen_revision=snapshot.config_revision;if let Some(c)=&snapshot.saved_config{self.config=c.clone();self.json_drafts.clear();self.ip_input=c.ip.allowed.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");let locale=if c.locale=="system"{system_locale()}else{c.locale.clone()};match Catalog::load_portable(&locale,&self.portable,&self.root){Ok(catalog)=>{self.catalog=catalog;self.applied_locale=locale;self.message.clear();},Err(e)=>self.message=e.to_string()}}}
        if snapshot.updates.exit_for_update{self.exit.store(true,Ordering::SeqCst);ctx.send_viewport_cmd(egui::ViewportCommand::Close);}
        #[cfg(windows)]{
            if self.hide_first{self.hide_first=false;if let Some(shell)=&self.shell{let _=shell.send(native_shell::Request::Hide);}}
            if ctx.input(|i|i.viewport().close_requested())&&self.config.close_to_tray&&!self.exit.load(Ordering::SeqCst){
                if self.shell.as_ref().is_some_and(|s|s.send(native_shell::Request::Hide)){ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);}
            }
        }
        #[cfg(windows)]if self.post_update.is_none()&&(self.smoke_frames.is_none()||self.smoke_requested)&&!self.exit.load(Ordering::Acquire)&&self.shell.as_ref().is_some_and(|s|s.alive()&&matches!(s.view(),native_shell::View::Mini|native_shell::View::Hidden)){ctx.request_repaint_after(Duration::from_secs(1));return;}
        let effective_locale=if self.config.locale=="system"{system_locale()}else{self.config.locale.clone()};
        if effective_locale!=self.applied_locale{match Catalog::load_portable(&effective_locale,&self.portable,&self.root){Ok(cat)=>{self.catalog=cat;self.applied_locale=effective_locale;},Err(e)=>self.message=e.to_string()}}
        if self.applied_dark!=Some(self.config.dark){ui_design::style(ctx,self.config.dark);self.applied_dark=Some(self.config.dark);}
        ctx.request_repaint_after(Duration::from_millis(700));
        if let Some(frames)=self.smoke_frames{self.page=if frames==0{Page::Profiles}else{Page::Settings};}
        self.json_drafts.resize_with(self.config.profiles.len(),Default::default);
        let mut save=false;
        let catalog=&self.catalog;
        let draft_dirty=self.json_drafts.iter().any(ui_draft::ProfileDraft::invalid)||snapshot.saved_config.as_ref().is_some_and(|saved|{
            let mut draft=self.config.clone();match mcp_tunnel_deck::config::parse_ip_list(&self.ip_input){Ok(ips)=>draft.ip.allowed=ips,Err(_)=>return true};serde_json::to_value(&draft).ok()!=serde_json::to_value(saved).ok()
        });
        let session_dirty=self.checkpoint!=self.saved_checkpoint||self.runner_settings!=self.saved_runner_settings||self.backend!=self.saved_backend||self.runner_args_draft.invalid();
        let mut discard_draft=false;
        egui::TopBottomPanel::top("top").frame(egui::Frame::new().fill(if self.config.dark{egui::Color32::from_gray(18)}else{egui::Color32::from_gray(250)}).inner_margin(egui::Margin::symmetric(20,10)).stroke(egui::Stroke::new(1_f32,if self.config.dark{egui::Color32::from_gray(32)}else{egui::Color32::from_gray(218)}))).show(ctx,|ui|{
            ui.add_space(5.);
            ui.horizontal(|ui|{
                ui.label(egui::RichText::new("TunnelDeck").size(21.).strong());
                ui.small(concat!("v",env!("CARGO_PKG_VERSION")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    #[cfg(windows)]if ui.add_enabled(self.tray_available(),egui::Button::new(catalog.get("show_widget"))).clicked(){if let Some(shell)=&self.shell{let _=shell.send(native_shell::Request::ToggleMini);}}
                });
            });ui.add_space(5.);
        });
        egui::SidePanel::left("nav").resizable(false).exact_width(178.).frame(egui::Frame::new().fill(if self.config.dark{egui::Color32::from_gray(18)}else{egui::Color32::from_gray(246)}).inner_margin(egui::Margin::same(12))).show(ctx,|ui|{
            ui.add_space(12.);
            for (p,key) in [(Page::Overview,"overview"),(Page::Profiles,"profiles"),(Page::Discovery,"discovery"),(Page::Recommended,"recommended"),(Page::Sessions,"sessions"),(Page::Relay,"relay"),(Page::Diagnostics,"diagnostics"),(Page::Settings,"settings"),(Page::Updates,"updates")] {
                let selected=self.page==p;if ui_design::navigation(ui,catalog.get(key),selected).clicked(){self.page=p;}
            }
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(if self.config.dark{egui::Color32::from_gray(18)}else{egui::Color32::from_gray(250)}).inner_margin(egui::Margin::same(22))).show(ctx,|ui|{
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|{
                ui.set_width(ui.available_width().min(920.).max(80.));
                match self.page{
                    Page::Overview=>{
                        ui.heading(catalog.get("overview"));ui.add_space(8.);ui_design::metrics(ui,&snapshot,catalog);
                        let gate_text=match &snapshot.gate{Gate::Disabled=>catalog.get("disabled").to_owned(),Gate::Allowed(ip)=>format!("{} · {ip}",catalog.get("ip_allowed")),Gate::Mismatch(ip)=>format!("{} · {ip}",catalog.get("ip_mismatch")),Gate::Unavailable=>catalog.get("ip_unavailable").into()};
                        ui.label(format!("{}: {gate_text}",catalog.get("ip_guard")));
                        ui.horizontal_wrapped(|ui|{if ui.button(catalog.get("start_all")).clicked(){let _=self.controller.tx.send(Action::StartAll);}if ui.button(catalog.get("stop_all")).clicked(){let _=self.controller.tx.send(Action::StopAll);}if ui.button(catalog.get("restart_all")).clicked(){let _=self.controller.tx.send(Action::RestartAll);}});
                        ui.separator();
                        for entry in &snapshot.entries{
                            ui_design::section(ui,&entry.name,"",|ui|{
                                if let Some(provider)=entry.provider{ui.small(provider.label());}
                                ui.label(egui::RichText::new(&entry.endpoint).size(12.).monospace());
                                ui.horizontal_wrapped(|ui|{
                                    ui.label(catalog.get(state_key(entry.state)));
                                    ui.label(format!("MCP: {}",catalog.get(entry.mcp_status.map(|s|s.key()).unwrap_or("health_unknown"))));
                                    if let Some(p)=snapshot.saved_config.as_ref().and_then(|c|c.profiles.iter().find(|p|p.id==entry.id)){
                                        let key=mcp_tunnel_deck::mcp_health::Key::of(p);
                                        let pending=key.as_ref().is_some_and(|k|snapshot.mcp_pending.contains(k));
                                        if ui.add_enabled(key.is_some()&&!pending,egui::Button::new(catalog.get("test_mcp"))).clicked(){let _=self.controller.tx.send(Action::TestMcp(p.clone(),true));}
                                        if pending{ui.spinner();}
                                        if let Some(record)=key.as_ref().and_then(|k|snapshot.mcp_records.get(k)){show_mcp_record(ui,catalog,record,&self.config.mcp_checks);}
                                    }
                                    if let Some(ready)=entry.tunnel_ready{ui.label(format!("{}: {}",catalog.get("provider_ready"),catalog.get(if ready{"reachable"}else{"unreachable"})));}
                                    if let Some(t)=snapshot.saved_config.as_ref().and_then(|c|c.profiles.iter().find(|p|p.id==entry.id)).and_then(|p|p.tunnel.as_ref()){if !t.provider.is_default(){show_remote_check(ui,catalog,&snapshot,&self.controller.tx,t);}else{ui.small(catalog.get("remote_openai_unavailable"));}}
                                });
                                if entry.mode!=LaunchMode::Observe{ui.horizontal_wrapped(|ui|{
                                    if ui.button(catalog.get(if entry.desired{"stop"}else{"start"})).clicked(){let _=self.controller.tx.send(if entry.desired{Action::Stop(entry.id.clone())}else{Action::Start(entry.id.clone())});}
                                    if entry.desired&&ui.button(catalog.get("restart_now")).clicked(){let _=self.controller.tx.send(Action::Restart(entry.id.clone()));}
                                });}
                                if !entry.detail.is_empty(){ui.small(&entry.detail);}
                                if !entry.endpoint.is_empty(){show_web_confirmations(ui,catalog,&snapshot,&self.controller.tx,&entry.id);}
                                if !snapshot.web_confirmation_error.is_empty(){ui.small(format!("{}: {}",catalog.get("web_store_error"),snapshot.web_confirmation_error));}
                            });
                        }
                        if snapshot.entries.is_empty(){ui.label(catalog.get("no_profiles"));}
                    }
                    Page::Profiles=>{
                        ui.heading(catalog.get("profiles"));ui.small(catalog.get("apply_hint"));
                        if draft_dirty{ui.horizontal_wrapped(|ui|{ui.small(catalog.get("unsaved_changes"));if ui.button(catalog.get("discard_draft")).clicked(){discard_draft=true;}});}
                        ui.horizontal_wrapped(|ui|{if ui.add_sized([144.,38.],ui_design::primary(ui,catalog.get("save"))).clicked(){save=true;}if ui.button(catalog.get("import_openai")).clicked(){match tunnel::default_inventory(){Ok(v)=>self.imports=v,Err(e)=>self.message=e.to_string()}}});
                        let mut remove=None;let mut add_for=None;
                        for (i,p) in self.config.profiles.iter_mut().enumerate(){
                            let draft=&mut self.json_drafts[i];
                            ui.push_id(("profile",i),|ui|{
                                let heading=p.name.clone();let kind=p.tunnel.as_ref().map(|t|t.provider.label()).unwrap_or("MCP");
                                ui_design::section(ui,&heading,kind,|ui|{
                                if !p.endpoint.is_empty(){ui.label(egui::RichText::new(&p.endpoint).size(12.).monospace());}
                                ui.small(catalog.get(mode_key(&p.mode)));
                                if snapshot.saved_config.as_ref().is_some_and(|c|c.profiles.iter().any(|saved|saved.id==p.id&&serde_json::to_value(saved).ok()==serde_json::to_value(&*p).ok()))&&!p.endpoint.is_empty(){show_web_confirmations(ui,catalog,&snapshot,&self.controller.tx,&p.id);}
                                egui::CollapsingHeader::new(catalog.get("edit_profile")).id_salt("profile").show(ui,|ui|{
                                    field(ui,catalog.get("id"),&mut p.id);field(ui,catalog.get("name"),&mut p.name);
                                    use mcp_tunnel_deck::discovery::Origin;
                                    draft.init_endpoint(p);
                                    let previous_origin=p.origin;
                                    egui::ComboBox::from_id_salt("mcp_origin").selected_text(catalog.get(if p.origin==Origin::Local{"origin_local"}else{"origin_lan"})).show_ui(ui,|ui|{
                                        ui.selectable_value(&mut p.origin,Origin::Local,catalog.get("origin_local"));
                                        ui.selectable_value(&mut p.origin,Origin::Lan,catalog.get("origin_lan"));
                                    });
                                    if p.origin!=previous_origin {p.lan_authorized=false;if let Some(t)=&mut p.tunnel{t.external_route_ack=false;}else if p.origin==Origin::Lan{p.mode=LaunchMode::Observe;p.auto_start=false;}}
                                    let address=field_response(ui,catalog.get("endpoint"),&mut p.endpoint);
                                    if address.changed(){p.lan_authorized=false;if let Some(t)=&mut p.tunnel{t.external_route_ack=false;}}
                                    let auth=field_response(ui,catalog.get("probe_auth"),&mut p.probe_auth_secret);
                                    if auth.changed(){p.lan_authorized=false;if let Some(t)=&mut p.tunnel{t.external_route_ack=false;}}
                                    let mut committed=address.lost_focus()||auth.lost_focus()||((address.has_focus()||auth.has_focus())&&ui.input(|i|i.key_pressed(egui::Key::Enter)));
                                    if p.origin==Origin::Lan {
                                        ui.small(catalog.get("lan_origin_hint"));
                                        committed|=ui.checkbox(&mut p.lan_authorized,catalog.get("lan_origin_ack")).changed();
                                        if p.tunnel.as_ref().is_some_and(|t|t.provider.is_default()){ui.small(catalog.get("lan_openai_guarded"));}
                                    }
                                    if !p.endpoint.is_empty(){if let Err(e)=p.endpoint_url(){ui.small(e.to_string());}}
                                    if committed&&draft.commit_endpoint(p)&&self.config.mcp_checks.enabled{let _=self.controller.tx.send(Action::TestMcp(p.clone(),false));}
                                    let key=mcp_tunnel_deck::mcp_health::Key::of(p);
                                    ui.horizontal_wrapped(|ui|{
                                        let pending=key.as_ref().is_some_and(|k|snapshot.mcp_pending.contains(k));
                                        if ui.add_enabled(key.is_some()&&!pending,egui::Button::new(catalog.get("test_mcp"))).clicked(){let _=self.controller.tx.send(Action::TestMcp(p.clone(),true));}
                                        if pending{ui.spinner();ui.small(catalog.get("checking_mcp"));}
                                        if let Some(record)=key.as_ref().and_then(|k|snapshot.mcp_records.get(k)){show_mcp_record(ui,catalog,record,&self.config.mcp_checks);}
                                        else if !pending{ui.small(catalog.get("health_unknown"));if !self.config.mcp_checks.enabled{ui.small(catalog.get("checks_manual_only"));}}
                                    });if ui.button(catalog.get("inspect_saved")).clicked(){let _=self.controller.tx.send(Action::InspectProfile(p.id.clone()));self.page=Page::Discovery;}
                                    ui.label(catalog.get("launch_mode"));egui::ComboBox::from_id_salt("mode").width(ui.available_width().min(340.)).selected_text(catalog.get(mode_key(&p.mode))).show_ui(ui,|ui|{for mode in [LaunchMode::Observe,LaunchMode::Direct,LaunchMode::Cmd,LaunchMode::PowerShell]{if p.tunnel.is_some()&&!matches!(mode,LaunchMode::Observe|LaunchMode::Direct){continue;}if p.origin==Origin::Lan&&p.tunnel.is_none()&&mode!=LaunchMode::Observe{continue;}let label=catalog.get(mode_key(&mode));ui.selectable_value(&mut p.mode,mode,label);}});
                                    if let Some(t)=&mut p.tunnel{
                                        use mcp_tunnel_deck::tunnel_provider::Kind;
                                        let previous=t.provider;
                                        egui::ComboBox::from_id_salt("provider").width(ui.available_width().min(360.)).selected_text(t.provider.label()).show_ui(ui,|ui|{for kind in Kind::ALL{ui.selectable_value(&mut t.provider,kind,kind.label());}});
                                        if previous!=t.provider{
                                            let kind=t.provider;let port=t.health_port;
                                            *t=tunnel::Binding{provider:kind,health_port:port,ready_path:if kind==Kind::Custom{"/ready".into()}else{String::new()},..Default::default()};
                                            p.mode=LaunchMode::Observe;p.auto_start=false;p.executable.clear();p.args.clear();p.env.clear();p.secret_env.clear();*draft=Default::default();
                                            self.message=catalog.get("provider_switched").into();
                                        }
                                        ui.hyperlink_to(catalog.get("official_install"),t.provider.docs());
                                        if p.mode==LaunchMode::Direct&&!t.provider.is_default(){ui.small(catalog.get(if Path::new(&p.executable).is_absolute()&&Path::new(&p.executable).is_file(){"provider_exe_found"}else{"provider_exe_missing"}));}
                                        ui.collapsing(catalog.get("provider_setup"),|ui|{
                                            let (key,cmd)=match t.provider{Kind::OpenAi=>("provider_setup_openai","tunnel-client --help"),Kind::Cloudflare=>("provider_setup_cf","cloudflared tunnel --help"),Kind::Ngrok=>("provider_setup_ngrok","ngrok config check"),Kind::Custom=>("provider_setup_custom","{endpoint} / {health_address}")};
                                            ui.small(catalog.get(key));if ui.button(catalog.get("copy_command")).clicked(){ctx.copy_text(cmd.to_owned());}
                                        });
                                        ui.collapsing(catalog.get("web_setup_title"),|ui|{
                                            use mcp_tunnel_deck::web_confirmation::Consumer;
                                            ui.small(catalog.get(if t.provider.is_default(){"web_openai_route_hint"}else{"web_https_route_hint"}));
                                            for consumer in Consumer::ALL{ui.horizontal_wrapped(|ui|{ui.strong(consumer.label());ui.hyperlink_to(catalog.get("official_install"),consumer.docs());});ui.small(catalog.get(consumer.guidance()));}
                                            ui.small(catalog.get("web_grok_unverified"));
                                        });
                                        if p.origin==Origin::Lan {
                                            ui.small(catalog.get("lan_relay_hint"));
                                            if ui.checkbox(&mut t.lan_forward_auth,catalog.get("lan_forward_auth")).changed(){t.external_route_ack=false;}
                                            if !t.provider.is_default()&&p.mode==LaunchMode::Direct {
                                                let mut port=t.lan_forward_port.unwrap_or(10080);
                                                ui.label(catalog.get("lan_relay_port"));
                                                if ui.add(egui::DragValue::new(&mut port).range(1024..=65535)).changed()||t.lan_forward_port.is_none(){t.lan_forward_port=Some(port);t.external_route_ack=false;}
                                                ui.horizontal_wrapped(|ui|{
                                                    if ui.button(catalog.get("lan_generate_route")).clicked(){
                                                        let id=format!("lan-route-{}",uuid::Uuid::new_v4().simple());
                                                        let token=mcp_tunnel_deck::lan_forwarder::new_capability();
                                                        match DpapiVault::new(self.root.join("secrets")).put(&id,token.as_bytes()){Ok(())=>{t.lan_forward_secret=id;t.external_route_ack=false;self.message=catalog.get("secret_saved").into();},Err(e)=>self.message=e.to_string()}
                                                    }
                                                    if ui.add_enabled(!t.lan_forward_secret.is_empty(),egui::Button::new(catalog.get("lan_copy_route"))).clicked(){
                                                        let result=DpapiVault::new(self.root.join("secrets")).get(&t.lan_forward_secret).and_then(|token|mcp_tunnel_deck::lan_forwarder::route_url(port,std::str::from_utf8(&token)?));
                                                        match result{Ok(url)=>ctx.copy_text(url),Err(e)=>self.message=e.to_string()}
                                                    }
                                                });
                                                ui.small(catalog.get("lan_external_mapping"));
                                            }
                                        }
                                        if !t.provider.is_default(){
                                            field(ui,catalog.get("remote_url"),&mut t.remote_url);
                                            field(ui,catalog.get("remote_probe_secret"),&mut t.remote_probe_secret);
                                            if !t.remote_url.is_empty(){if let Err(e)=mcp_tunnel_deck::discovery::validate_remote(&t.remote_url){ui.small(e.to_string());}}
                                            if !t.remote_probe_secret.is_empty()&&t.remote_probe_secret.eq_ignore_ascii_case(&p.probe_auth_secret){ui.small(catalog.get("remote_separate_secret"));}else{show_remote_check(ui,catalog,&snapshot,&self.controller.tx,t);}
                                        }else{ui.small(catalog.get("remote_openai_unavailable"));}
                                        ui.label(catalog.get("health_port"));if ui.add(egui::DragValue::new(&mut t.health_port).range(1024..=65535)).changed(){t.external_route_ack=false;}
                                        if t.provider==Kind::OpenAi||t.provider==Kind::Ngrok{
                                            let mut file=t.profile_file.as_ref().map(|p|p.to_string_lossy().to_string()).unwrap_or_default();
                                            if field(ui,catalog.get("profile_file"),&mut file){t.profile_file=if file.is_empty(){None}else{Some(PathBuf::from(file))};t.external_route_ack=false;}
                                        }
                                        if t.provider==Kind::OpenAi{
                                            if p.mode==LaunchMode::Direct{ui.small(catalog.get("handover_hint"));field(ui,catalog.get("tunnel_id_ref"),&mut t.tunnel_id_secret);field(ui,catalog.get("api_key_ref"),&mut t.api_key_secret);}
                                        }else{
                                            ui.small(catalog.get("provider_external_hint"));
                                            if t.provider==Kind::Ngrok{if field(ui,catalog.get("provider_name"),&mut t.provider_name){t.external_route_ack=false;}}
                                            if matches!(t.provider,Kind::Cloudflare|Kind::Ngrok){if field(ui,catalog.get("provider_secret"),&mut t.provider_secret){t.external_route_ack=false;}}
                                            if t.provider==Kind::Custom{if field(ui,catalog.get("provider_ready_path"),&mut t.ready_path){t.external_route_ack=false;}ui.small(catalog.get("provider_custom_hint"));}
                                            if p.mode==LaunchMode::Direct{
                                                if field(ui,catalog.get("executable"),&mut p.executable){t.external_route_ack=false;}
                                                if t.provider==Kind::Custom{let old=p.args.clone();json_field(ui,catalog.get("args"),catalog.get("invalid_json"),&mut p.args,&mut draft.args);if old!=p.args{t.external_route_ack=false;}}
                                            }
                                        }
                                    }else{
                                        if p.mode==LaunchMode::Direct{field(ui,catalog.get("executable"),&mut p.executable);json_field(ui,catalog.get("args"),catalog.get("invalid_json"),&mut p.args,&mut draft.args);}
                                        if !p.endpoint.is_empty()&&ui.button(catalog.get("add_tunnel_for_mcp")).clicked(){add_for=Some(p.id.clone());}
                                        if !p.endpoint.is_empty()&&ui.button(catalog.get("gemini_export")).clicked(){match mcp_tunnel_deck::tunnel_provider::gemini_config(p){Ok(s)=>{ctx.copy_text(s);self.message=catalog.get("gemini_copied").into();},Err(e)=>self.message=e.to_string()}}
                                        ui.hyperlink_to("Gemini CLI MCP","https://geminicli.com/docs/tools/mcp-server/");
                                    }
                                    if matches!(p.mode,LaunchMode::Cmd|LaunchMode::PowerShell){field(ui,catalog.get("shell_command"),&mut p.shell_command);}
                                    if p.mode!=LaunchMode::Observe{
                                        let mut cwd=p.cwd.as_ref().map(|p|p.to_string_lossy().to_string()).unwrap_or_default();
                                        if field(ui,catalog.get("cwd"),&mut cwd){p.cwd=if cwd.is_empty(){None}else{Some(PathBuf::from(cwd))};}
                                        let old_env=p.env.clone();let old_secrets=p.secret_env.clone();json_field(ui,catalog.get("environment"),catalog.get("invalid_json"),&mut p.env,&mut draft.env);json_field(ui,catalog.get("secret_environment"),catalog.get("invalid_json"),&mut p.secret_env,&mut draft.secret_env);if old_env!=p.env||old_secrets!=p.secret_env{if let Some(t)=&mut p.tunnel{t.external_route_ack=false;}}
                                        let mut deps=p.depends_on.join(", ");if field(ui,catalog.get("deps"),&mut deps){p.depends_on=deps.split(',').map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned).collect();}
                                        ui.checkbox(&mut p.auto_start,catalog.get("autostart"));ui.checkbox(&mut p.restart,catalog.get("restart"));ui.checkbox(&mut p.hide_console,catalog.get("hide_console"));
                                    }
                                    if p.mode==LaunchMode::Direct{if let Some(t)=&mut p.tunnel{if !t.provider.is_default(){ui.checkbox(&mut t.external_route_ack,catalog.get("provider_ack"));}}}
                                    if ui.button(catalog.get("remove")).clicked(){remove=Some(i);}
                                });
                                });
                            });
                        }
                        if let Some(i)=remove{self.config.profiles.remove(i);self.json_drafts.remove(i);}
                        if let Some(id)=add_for{match tunnel::new_binding(&self.config,Some(&id)){Ok(p)=>self.config.profiles.push(p),Err(e)=>self.message=e.to_string()}}
                        if ui.button(catalog.get("add")).clicked(){self.config.profiles.push(Profile{id:format!("profile-{}",uuid::Uuid::new_v4().simple()),name:"MCP".into(),..Profile::default()});}
                        if ui.button(catalog.get("add_tunnel")).clicked(){match tunnel::new_binding(&self.config,None){Ok(p)=>self.config.profiles.push(p),Err(e)=>self.message=e.to_string()}}
                        if !self.imports.is_empty(){
                            ui.small(catalog.get("import_observe_hint"));
                            if ui.button(catalog.get("import_all_observe")).clicked(){let mut n=0;let mut failures=0;for item in &self.imports{match tunnel::add_observed(&mut self.config,item){Ok(true)=>n+=1,Ok(false)=>{},Err(_)=>failures+=1}}self.message=format!("{}: {n} · {}: {failures}",catalog.get("import_added"),catalog.get("import_skipped"));}
                        }
                        for (index,imported) in self.imports.iter().enumerate(){ui.push_id(("import",index),|ui|{ui_design::section(ui,&imported.name,"",|ui|{
                            ui.small(imported.endpoint.as_deref().unwrap_or("—"));ui.small(imported.health_address.as_deref().unwrap_or("—"));
                            if ui.button(catalog.get("import_observe")).clicked(){match tunnel::add_observed(&mut self.config,imported){Ok(true)=>self.message=catalog.get("import_added").into(),Ok(false)=>self.message=catalog.get("import_exists").into(),Err(e)=>self.message=e.to_string()}}
                        });});}
                        ui.separator();
                        if ui.button(catalog.get("refresh")).clicked(){match adapter::portable_adapters(&self.portable,&self.root){Ok(a)=>self.adapters=a,Err(e)=>self.message=e.to_string()}}
                        {
                            for a in &self.adapters{if !self.config.profiles.iter().any(|p|p.id==a.id){ui.horizontal_wrapped(|ui|{if ui.button(format!("{}: {}",catalog.get("adapter"),a.name)).clicked(){if let Ok(p)=a.build_profile(){self.config.profiles.push(p);}}if !a.setup_hint.is_empty(){ui.small(&a.setup_hint);}});}}
                        }
                        if ui.button(catalog.get("save")).clicked(){save=true;}
                    }
                    Page::Settings=>{
                        ui.heading(catalog.get("settings"));ui.small(catalog.get("settings_intro"));
                        if draft_dirty{ui.horizontal_wrapped(|ui|{ui.small(catalog.get("unsaved_changes"));if ui.button(catalog.get("discard_draft")).clicked(){discard_draft=true;}});}
                        ui_design::section(ui,catalog.get("appearance"),catalog.get("appearance_hint"),|ui|{
                            ui.horizontal_wrapped(|ui|{ui.label(catalog.get("theme"));ui.selectable_value(&mut self.config.dark,true,catalog.get("dark_theme"));ui.selectable_value(&mut self.config.dark,false,catalog.get("light_theme"));});
                            ui.label(catalog.get("language"));
                            egui::ComboBox::from_id_salt("language").width(ui.available_width().min(340.)).selected_text(language_label(&self.config.locale,catalog)).show_ui(ui,|ui|{let mut choices=i18n::available_portable(&self.portable,&self.root);choices.sort_by_key(|s|if s=="system"{0}else if s=="ru"{1}else if s=="en"{2}else{3});for code in choices{let label=language_label(&code,catalog);ui.selectable_value(&mut self.config.locale,code,label);}});ui.small(catalog.get("language_hint"));ui.small(catalog.get("appearance_save_hint"));
                        });
                        ui_design::section(ui,catalog.get("windows_behavior"),"",|ui|{
                            ui.checkbox(&mut self.config.start_with_windows,catalog.get("windows_start"));
                            ui.checkbox(&mut self.config.close_to_tray,catalog.get("close_tray"));
                            ui.checkbox(&mut self.config.widget_always_on_top,catalog.get("always_top"));
                        });
                        ui_design::section(ui,catalog.get("checks_title"),catalog.get("checks_hint"),|ui|{
                            use mcp_tunnel_deck::mcp_health::{Interval,Unit};
                            let policy=&mut self.config.mcp_checks;
                            ui.checkbox(&mut policy.enabled,catalog.get("checks_auto"));
                            ui.add_enabled_ui(policy.enabled,|ui|{
                                egui::ComboBox::from_id_salt("mcp_check_interval").selected_text(catalog.get(policy.interval.key())).show_ui(ui,|ui|{
                                    for value in Interval::ALL{ui.selectable_value(&mut policy.interval,value,catalog.get(value.key()));}
                                });
                                if policy.interval==Interval::Custom{ui.horizontal_wrapped(|ui|{
                                    ui.add(egui::DragValue::new(&mut policy.custom_value).range(1..=525600));
                                    egui::ComboBox::from_id_salt("mcp_check_unit").selected_text(catalog.get(policy.custom_unit.key())).show_ui(ui,|ui|{for value in Unit::ALL{ui.selectable_value(&mut policy.custom_unit,value,catalog.get(value.key()));}});
                                });if policy.validate().is_err(){ui.small(catalog.get("checks_bounds"));}}
                                ui.checkbox(&mut policy.on_startup,catalog.get("checks_startup"));
                                ui.checkbox(&mut policy.on_start,catalog.get("checks_process"));
                                ui.checkbox(&mut policy.on_config,catalog.get("checks_config"));
                                ui.checkbox(&mut policy.on_network,catalog.get("checks_network"));
                            });
                            ui.small(catalog.get("checks_bounds"));
                        });
                        ui_design::section(ui,catalog.get("ip_guard"),catalog.get("ip_guard_hint"),|ui|{
                            ui.checkbox(&mut self.config.ip.enabled,catalog.get("ip_guard"));
                            field(ui,catalog.get("allowed_ips"),&mut self.ip_input);field(ui,catalog.get("lookup_url"),&mut self.config.ip.lookup_url);
                            ui.checkbox(&mut self.config.ip.stop_on_mismatch,catalog.get("stop_mismatch"));
                        });
                        ui_design::section(ui,"OpenAI tunnel-client",catalog.get("provider_update_hint"),|ui|{
                            ui.horizontal_wrapped(|ui|{ui.selectable_value(&mut self.config.tunnel_client.mode,tunnel::ClientMode::External,catalog.get("external"));ui.selectable_value(&mut self.config.tunnel_client.mode,tunnel::ClientMode::Managed,catalog.get("managed"));});
                            if self.config.tunnel_client.mode==tunnel::ClientMode::External{let mut exe=self.config.tunnel_client.external_exe.to_string_lossy().into_owned();if field(ui,catalog.get("executable"),&mut exe){self.config.tunnel_client.external_exe=PathBuf::from(exe);}}
                            else{field(ui,catalog.get("managed_version"),&mut self.config.tunnel_client.managed_version);}
                        });
                        ui_design::section(ui,catalog.get("app_update_settings"),"",|ui|{ui.small(catalog.get("public_updates_hint"));});
                        if ui.add_sized([180.,38.],ui_design::primary(ui,catalog.get("save"))).clicked(){save=true;}
                        ui_design::section(ui,catalog.get("vault_title"),catalog.get("vault_hint"),|ui|{
                            field(ui,catalog.get("secret_name"),&mut self.secret_id);
                            ui.label(catalog.get("secret_value"));ui.add_sized([ui.available_width().min(600.).max(40.),34.],egui::TextEdit::singleline(&mut *self.secret_value).password(true));
                            if ui.button(catalog.get("save_secret")).clicked(){let result=DpapiVault::new(self.root.join("secrets")).put(&self.secret_id,self.secret_value.as_bytes());self.secret_value=Zeroizing::new(String::new());self.message=match result{Ok(())=>{let _=self.controller.tx.send(Action::SecretChanged(self.secret_id.clone()));catalog.get("secret_saved").into()},Err(e)=>e.to_string()};}
                        });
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
                                ui.horizontal_wrapped(|ui|{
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
                                    field(ui,catalog.get("target_url"),&mut target.url);ui.label(catalog.get("target_message"));let width=ui.available_width().min(680.).max(40.);ui.add(egui::TextEdit::multiline(&mut target.message).desired_width(width).desired_rows(3));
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
                    Page::Sessions=>{
                        ui.heading(catalog.get("sessions"));ui.small(catalog.get("session_intro"));
                        let store=sessions::SessionStore::new(&self.root);
                        let mut load_id=None;let mut create=false;
                        let session_dirty=self.checkpoint!=self.saved_checkpoint||self.runner_settings!=self.saved_runner_settings||self.backend!=self.saved_backend||self.runner_args_draft.invalid();
                        if session_dirty{ui.horizontal_wrapped(|ui|{ui.small(catalog.get("session_unsaved"));if ui.button(catalog.get("discard_draft")).clicked(){self.checkpoint=self.saved_checkpoint.clone();self.runner_settings=self.saved_runner_settings.clone();self.backend=self.saved_backend.clone();self.runner_args_draft=Default::default();self.runner_confirm=false;self.summary_preview=None;}});}
                        let switch_allowed=!snapshot.handoff_busy&&snapshot.runner_active.is_none()&&!session_dirty;
                        ui.horizontal_wrapped(|ui|{
                            if ui.add_enabled(switch_allowed,egui::Button::new(catalog.get("session_new"))).clicked(){create=true;}
                            if ui.button(catalog.get("refresh")).clicked(){match store.list(){Ok(v)=>self.session_list=v,Err(e)=>self.message=e.to_string()}}
                        });
                        for (id,name) in &self.session_list{
                            ui.horizontal_wrapped(|ui|{ui.label(name);if id==&self.session_id{ui.small(catalog.get("session_selected"));}else if ui.add_enabled(switch_allowed,egui::Button::new(catalog.get("session_load"))).clicked(){load_id=Some(id.clone());}});
                        }
                        if create{self.session_id=uuid::Uuid::new_v4().simple().to_string();self.checkpoint=Default::default();self.saved_checkpoint=self.checkpoint.clone();self.runner_settings=Default::default();self.saved_runner_settings=self.runner_settings.clone();self.runner_args_draft=Default::default();self.summary_preview=None;self.runner_report=None;self.runner_confirm=false;self.codex_thread.clear();self.backend=Default::default();self.saved_backend=self.backend.clone();}
                        else if let Some(id)=load_id{match store.load(&id){Ok(cp)=>{self.session_id=id;self.checkpoint=cp;self.saved_checkpoint=self.checkpoint.clone();self.runner_settings=match runner::Settings::load(&self.root,&self.session_id){Ok(v)=>v,Err(e)=>{self.message=e.to_string();Default::default()}};self.saved_runner_settings=self.runner_settings.clone();self.runner_args_draft=Default::default();self.summary_preview=None;self.runner_report=None;self.runner_confirm=false;self.codex_thread.clear();self.backend=match handoff_backend::Settings::load(&self.root,&self.session_id){Ok(v)=>v,Err(e)=>{self.message=e.to_string();Default::default()}};self.saved_backend=self.backend.clone();},Err(e)=>self.message=e.to_string()}}
                        ui.small(format!("ID: {}",self.session_id));
                        let cp=&mut self.checkpoint;
                        let checkpoint_before=cp.clone();
                        field(ui,catalog.get("session_project"),&mut cp.project);
                        field(ui,catalog.get("session_branch"),&mut cp.branch);
                        field(ui,catalog.get("session_commit"),&mut cp.commit);
                        for (key,value) in [("session_goal",&mut cp.goal),("session_constraints",&mut cp.constraints),("session_completed_steps",&mut cp.completed),("session_remaining",&mut cp.remaining),("session_verification",&mut cp.verification),("session_next",&mut cp.next_action)]{ui.label(catalog.get(key));let width=ui.available_width().min(680.).max(40.);ui.add(egui::TextEdit::multiline(value).desired_width(width).desired_rows(3));}
                        egui::ComboBox::from_id_salt("session_status").selected_text(catalog.get(cp.outcome.key())).show_ui(ui,|ui|{for outcome in checkpoint::Outcome::ALL{ui.selectable_value(&mut cp.outcome,outcome,catalog.get(outcome.key()));}});
                        if *cp!=checkpoint_before{self.runner_confirm=false;self.summary_preview=None;}
                        ui.label(format!("{}: {:?}",catalog.get("session_decision"),cp.decision()));
                        ui.horizontal_wrapped(|ui|{
                            if ui.add_enabled(snapshot.runner_active.as_deref()!=Some(self.session_id.as_str()),egui::Button::new(catalog.get("save"))).clicked(){self.message=match store.save(&self.session_id,cp){Ok(())=>{self.saved_checkpoint=cp.clone();self.session_list=store.list().unwrap_or_default();catalog.get("session_saved").into()},Err(e)=>e.to_string()};}
                            if ui.button(catalog.get("session_export")).clicked(){self.message=match store.handoff(&self.session_id,cp){Ok(path)=>format!("{}: {}",catalog.get("session_export"),path.display()),Err(e)=>e.to_string()};}
                        });
                        ui.separator();ui.heading(catalog.get("runner_report"));
                        ui.small(catalog.get("runner_report_hint"));
                        if ui.button(catalog.get("runner_report_read")).clicked(){match store.report(&self.session_id){Ok(report)=>self.runner_report=Some(report),Err(e)=>{self.runner_report=None;self.message=e.to_string();}}}
                        if let Some(report)=&self.runner_report{if report.validate(&self.session_id,mcp_tunnel_deck::relay::now()).is_ok(){ui.label(format!("{} · #{} · {:?}",catalog.get(report.outcome.key()),report.sequence,report.proposed_decision(cp)));}else{ui.small(catalog.get("runner_report_stale"));}}
                        ui.separator();ui.heading(catalog.get("local_runner"));
                        ui.small(catalog.get("local_runner_hint"));
                        ui.collapsing("Codex CLI",|ui|{
                            ui.small(catalog.get("codex_hint"));
                            field(ui,catalog.get("codex_executable"),&mut self.codex_exe);
                            field(ui,catalog.get("codex_thread"),&mut self.codex_thread);
                            ui.horizontal_wrapped(|ui|{
                                if ui.button(catalog.get("codex_saved")).clicked(){match mcp_tunnel_deck::codex_adapter::load_thread(&self.root,&self.session_id){Ok(Some(id))=>self.codex_thread=id,Ok(None)=>self.message=catalog.get("codex_no_thread").into(),Err(e)=>self.message=e.to_string()}}
                                if ui.button(catalog.get("codex_new")).clicked(){self.codex_thread="new".into();}
                            });
                            let valid_mode=self.codex_thread=="new"||uuid::Uuid::parse_str(&self.codex_thread).is_ok();
                            let path=PathBuf::from(&self.codex_exe);
                            if ui.add_enabled(snapshot.runner_active.is_none()&&valid_mode&&path.is_absolute()&&path.is_file(),egui::Button::new(catalog.get("codex_configure"))).clicked(){
                                match std::env::current_exe(){Ok(exe)=>{self.runner_settings.executable=exe;self.runner_settings.args=vec!["--codex-runner".into(),self.codex_exe.clone(),self.codex_thread.clone()];self.runner_settings.retry_limit=0;self.runner_settings.heartbeat_seconds=30;self.runner_args_draft=Default::default();self.runner_confirm=false;},Err(e)=>self.message=e.to_string()}
                            }
                        });
                        let mut exe=self.runner_settings.executable.to_string_lossy().to_string();if field(ui,catalog.get("executable"),&mut exe){self.runner_settings.executable=PathBuf::from(exe);self.runner_confirm=false;}
                        let mut cwd=self.runner_settings.cwd.to_string_lossy().to_string();if field(ui,catalog.get("cwd"),&mut cwd){self.runner_settings.cwd=PathBuf::from(cwd);self.runner_confirm=false;}
                        let before_args=self.runner_settings.args.clone();ui.push_id(&self.session_id,|ui|json_field(ui,catalog.get("args"),catalog.get("invalid_json"),&mut self.runner_settings.args,&mut self.runner_args_draft));let args_valid=!self.runner_args_draft.invalid();if !args_valid||before_args!=self.runner_settings.args{self.runner_confirm=false;}
                        ui.label(catalog.get("runner_timeout"));if ui.add(egui::DragValue::new(&mut self.runner_settings.timeout_seconds).range(5..=86400)).changed(){self.runner_confirm=false;}
                        ui.label(catalog.get("runner_retries"));if ui.add(egui::DragValue::new(&mut self.runner_settings.retry_limit).range(0..=5)).changed(){self.runner_confirm=false;}
                        ui.label(catalog.get("runner_heartbeat"));if ui.add(egui::DragValue::new(&mut self.runner_settings.heartbeat_seconds).range(0..=300)).changed(){self.runner_confirm=false;}
                        if let Ok(Some(state))=runner::state(&self.root,&self.session_id){
                            ui.small(format!("{} · #{}",state.status,state.attempt+1));
                            if (state.uncertain()||matches!(state.status.as_str(),"quota_limited"|"approval_required"|"context_full"|"completed"|"stopped"|"transient_failure"))&&snapshot.runner_active.is_none()&&ui.button(catalog.get("runner_ack")).clicked(){self.message=match runner::acknowledge(&self.root,&self.session_id){Ok(())=>catalog.get("session_saved").into(),Err(e)=>e.to_string()};}
                        }
                        if let Some(id)=&snapshot.runner_active{ui.small(format!("{}: {id}",catalog.get("running")));if ui.button(catalog.get(if snapshot.runner_pause_requested{"runner_resume"}else{"runner_pause"})).clicked(){let _=self.controller.tx.send(Action::PauseRunner(!snapshot.runner_pause_requested));}if ui.button(catalog.get("stop")).clicked(){let _=self.controller.tx.send(Action::StopRunner);}}
                        else{
                            let checkpoint_exists=self.session_list.iter().any(|(id,_)|id==&self.session_id);
                            if !checkpoint_exists{ui.small(catalog.get("session_save_checkpoint_first"));}
                            if ui.add_enabled(args_valid&&checkpoint_exists,egui::Button::new(catalog.get("runner_save"))).clicked(){self.message=match self.runner_settings.save(&self.root,&self.session_id){Ok(())=>{self.saved_runner_settings=self.runner_settings.clone();catalog.get("session_saved").into()},Err(e)=>e.to_string()};}
                            if ui.add_enabled(args_valid&&checkpoint_exists&&!session_dirty,egui::Button::new(catalog.get("runner_dry_run"))).clicked(){self.message=match runner::dry_run(&self.root,&self.session_id,&self.runner_settings){Ok(())=>catalog.get("runner_dry_ok").into(),Err(e)=>e.to_string()};}
                            ui.checkbox(&mut self.runner_confirm,catalog.get("runner_confirm"));
                            if ui.add_enabled(self.runner_confirm&&args_valid,egui::Button::new(catalog.get("runner_start"))).clicked(){
                                self.runner_confirm=false;
                                match self.runner_settings.validate().and_then(|_|store.save(&self.session_id,cp)).and_then(|_|{self.saved_checkpoint=cp.clone();self.session_list=store.list().unwrap_or_default();self.runner_settings.save(&self.root,&self.session_id)}){
                                    Ok(())=>{self.saved_runner_settings=self.runner_settings.clone();let _=self.controller.tx.send(Action::StartRunner(self.session_id.clone(),self.runner_settings.clone()));},
                                    Err(e)=>self.message=e.to_string()
                                }
                            }
                        }
                        if !snapshot.runner_message.is_empty(){ui.small(&snapshot.runner_message);}
                        ui.collapsing(catalog.get("runner_history"),|ui|{match runner::history(&self.root,&self.session_id){Ok(rows)=>{for row in rows.iter().rev().take(50){ui.small(format!("{} · #{} · {}",row.at,row.attempt+1,row.status));}},Err(e)=>{ui.small(e.to_string());}}});
                        ui.separator();ui.heading(catalog.get("handoff_backend"));let before_backend=self.backend.clone();
                        egui::ComboBox::from_id_salt("handoff_backend").selected_text(catalog.get(self.backend.provider.key())).show_ui(ui,|ui|{for p in handoff_backend::Provider::ALL{ui.selectable_value(&mut self.backend.provider,p,catalog.get(p.key()));}});
                        if self.backend.provider!=handoff_backend::Provider::Script{
                            field(ui,catalog.get("backend_model"),&mut self.backend.model);
                            if self.backend.provider!=handoff_backend::Provider::Local{field(ui,catalog.get("backend_secret"),&mut self.backend.secret_ref);}
                            ui.label(catalog.get("backend_input_limit"));ui.add(egui::DragValue::new(&mut self.backend.input_limit).range(1024..=262144));
                            ui.label(catalog.get("backend_output_limit"));ui.add(egui::DragValue::new(&mut self.backend.output_limit).range(64..=8192));
                            if self.backend.provider!=handoff_backend::Provider::Local{
                                ui.small(catalog.get("backend_price_hint"));
                                for (key,value) in [("backend_input_price",&mut self.backend.input_price_microusd_per_million),("backend_output_price",&mut self.backend.output_price_microusd_per_million),("backend_cost_limit",&mut self.backend.max_cost_microusd)]{ui.label(catalog.get(key));ui.add(egui::DragValue::new(value).range(0..=1_000_000_000u64));}
                            }
                            if self.backend.provider==handoff_backend::Provider::OpenAi{field(ui,catalog.get("backend_previous_response"),&mut self.backend.previous_response_id);ui.checkbox(&mut self.backend.store_response,catalog.get("backend_store_response"));ui.small(catalog.get("backend_response_hint"));}
                            else{self.backend.previous_response_id.clear();self.backend.store_response=false;}
                        }
                        if before_backend!=self.backend{self.summary_preview=None;}
                        if ui.add_enabled(!snapshot.handoff_busy&&self.session_list.iter().any(|(id,_)|id==&self.session_id),egui::Button::new(catalog.get("backend_save"))).clicked(){self.message=match self.backend.save(&self.root,&self.session_id){Ok(())=>{self.saved_backend=self.backend.clone();catalog.get("session_saved").into()},Err(e)=>e.to_string()};}
                        ui.small(catalog.get("backend_privacy"));
                        if ui.add_enabled(!snapshot.handoff_busy,egui::Button::new(catalog.get("backend_preview"))).clicked(){
                            self.summary_preview=None;
                            match self.backend.validate().and_then(|_|cp.handoff()).and_then(|s|{self.backend.preview_budget(&s)?;Ok(s)}){
                                Ok(s)=>self.summary_preview=Some((self.backend.clone(),s)),Err(e)=>self.message=e.to_string(),
                            }
                        }
                        let mut send=false;let mut discard=false;
                        if let Some((settings,input))=&self.summary_preview{
                            ui.group(|ui|{ui.strong(catalog.get(settings.provider.key()));ui.label(&settings.model);if !settings.previous_response_id.is_empty(){ui.label(&settings.previous_response_id);}if let Ok(budget)=settings.preview_budget(input){ui.small(budget);}ui.label(catalog.get("backend_review"));egui::ScrollArea::vertical().id_salt("backend_preview").max_height(240.).show(ui,|ui|{ui.label(input);});
                                ui.horizontal(|ui|{if ui.add_enabled(!snapshot.handoff_busy,egui::Button::new(catalog.get("backend_send"))).clicked(){send=true;}if ui.button(catalog.get("cancel")).clicked(){discard=true;}});
                            });
                        }
                        if send{if let Some((settings,input))=self.summary_preview.take(){let _=self.controller.tx.send(Action::Summarize(self.session_id.clone(),settings,input));}}else if discard{self.summary_preview=None;}
                        if snapshot.handoff_busy{ui.spinner();}if snapshot.handoff_owner==self.session_id&&!snapshot.handoff_error.is_empty(){ui.label(&snapshot.handoff_error);}
                        if let Some(result)=snapshot.handoff_result.as_ref().filter(|_|snapshot.handoff_owner==self.session_id){ui.group(|ui|{ui.strong(catalog.get("backend_draft"));ui.label(result);if ui.button(catalog.get("backend_copy")).clicked(){ctx.copy_text(result.clone());}});}
                    }
                    Page::Recommended=>{
                        ui.heading(catalog.get("recommended"));
                        ui.small(catalog.get("rec_intro"));ui.small(catalog.get("rec_extensions"));
                        if ui.button(catalog.get("refresh")).clicked(){match recommended::load_extensions(&self.root.join("catalog")){Ok(rows)=>self.recommendations=rows,Err(e)=>self.message=e.to_string()}}
                        ui.text_edit_singleline(&mut self.rec_search);
                        let query=self.rec_search.to_lowercase();
                        for rec in &self.recommendations{
                            if !format!("{} {} {}",rec.name,rec.category,rec.id).to_lowercase().contains(&query){continue;}
                            ui.separator();
                            ui.push_id(&rec.id,|ui|{
                                ui.heading(&rec.name);
                                ui.small(format!("{} · {}",rec.category,rec.transport));
                                ui.horizontal_wrapped(|ui|{ui.hyperlink_to(catalog.get("official_install"),&rec.install);ui.hyperlink_to("GitHub",&rec.source);ui.hyperlink_to(catalog.get("releases"),&rec.releases);});
                                if cfg!(windows)&&recommended::asset_repo(&rec.id).is_some(){
                                    if let Some(rx)=self.asset_checks.get(&rec.id){match rx.try_recv(){Ok(result)=>{self.asset_results.insert(rec.id.clone(),result);self.asset_checks.remove(&rec.id);},Err(std::sync::mpsc::TryRecvError::Disconnected)=>{self.asset_checks.remove(&rec.id);},Err(std::sync::mpsc::TryRecvError::Empty)=>{ui.small(catalog.get("asset_busy"));ctx.request_repaint_after(Duration::from_millis(250));}}}
                                    if ui.add_enabled(!self.asset_checks.contains_key(&rec.id),egui::Button::new(catalog.get("resolve_asset"))).clicked(){let (tx,rx)=std::sync::mpsc::channel();let id=rec.id.clone();self.asset_results.remove(&id);self.asset_checks.insert(id.clone(),rx);std::thread::spawn(move||{let result=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(anyhow::Error::from).and_then(|rt|rt.block_on(recommended::resolve_windows_asset(&id)));let _=tx.send(result);});}
                                    if let Some(result)=self.asset_results.get(&rec.id){match result{Ok(Some(url))=>{ui.hyperlink_to(catalog.get("download_windows"),url);},Ok(None)=>{ui.small(catalog.get("asset_missing"));},Err(e)=>{ui.small(e.to_string());}}}
                                }
                                ui.label(rec.platform_hint());ui.small(&rec.hint);
                                if rec.transport=="gateway"{if ui.button(catalog.get("docker_inventory")).clicked(){let _=self.controller.tx.send(Action::DockerInventory);}if !snapshot.docker_status.is_empty(){ui.small(&snapshot.docker_status);}if let Some(inv)=&snapshot.docker_inventory{if rec.id=="docker-hub"{ui.small(catalog.get(if inv.contains("dockerhub"){"docker_configured"}else{"docker_not_detected"}));}else{for profile in &inv.profiles{ui.collapsing(&profile.id,|ui|{for server in &profile.servers{ui.small(format!("{} · {}",server.name.as_deref().unwrap_or(catalog.get("unknown_server")),&server.kind));}if ui.add_enabled(!snapshot.docker_probe_busy,egui::Button::new(catalog.get("docker_probe"))).clicked(){self.docker_confirm=Some(profile.id.clone());}});}}}}
                                if rec.id=="docker-gateway"{
                                    let mut execute=false;let mut cancel=false;
                                    if let Some(id)=&self.docker_confirm{ui.group(|ui|{ui.strong(id);ui.small(catalog.get("docker_probe_warn"));ui.horizontal(|ui|{if ui.add_enabled(!snapshot.docker_probe_busy,egui::Button::new(catalog.get("docker_probe_confirm"))).clicked(){execute=true;}if ui.button(catalog.get("cancel")).clicked(){cancel=true;}});});}
                                    if execute{if let Some(id)=self.docker_confirm.take(){let _=self.controller.tx.send(Action::DockerProbe(id));}}else if cancel{self.docker_confirm=None;}
                                    if snapshot.docker_probe_busy{ui.spinner();}if !snapshot.docker_probe_error.is_empty(){ui.small(&snapshot.docker_probe_error);}
                                    if let Some(probe)=&snapshot.docker_probe{ui.group(|ui|{ui.strong(format!("{} · {}",probe.profile,probe.server));ui.small(catalog.get("docker_probe_ok"));ui.collapsing(catalog.get("tools"),|ui|{for tool in &probe.tools{ui.small(tool);}});});}
                                }
                                if !rec.prerequisites.is_empty(){
                                    ui.horizontal_wrapped(|ui|{for p in &rec.prerequisites{ui.small(format!("{}: {}",p,catalog.get(if recommended::prerequisite_on_path(p){"path_found"}else{"path_missing"})));}});
                                }
                                if !rec.command.is_empty(){ui.monospace(&rec.command);}
                                let endpoint=self.rec_endpoints.entry(rec.id.clone()).or_insert_with(||rec.endpoint.clone());
                                field(ui,catalog.get("endpoint"),endpoint);
                                let valid=mcp_tunnel_deck::discovery::validate_endpoint(endpoint).is_ok();
                                if valid{if let Some(profile)=self.config.profiles.iter().find(|p|p.endpoint==*endpoint&&p.tunnel.is_none()){ui.small(catalog.get("rec_configured"));if !profile.executable.is_empty(){ui.small(catalog.get(if recommended::executable_evidence(&profile.executable){"rec_executable_found"}else{"rec_executable_missing"}));}}else{ui.small(catalog.get("rec_not_configured"));}}
                                ui.horizontal_wrapped(|ui|{
                                    if ui.add_enabled(valid,egui::Button::new(catalog.get("verify_mcp"))).clicked(){let _=self.controller.tx.send(Action::Inspect(endpoint.clone()));self.page=Page::Discovery;}
                                    if ui.add_enabled(valid&&!self.config.profiles.iter().any(|p|p.endpoint==*endpoint&&p.tunnel.is_none()),egui::Button::new(catalog.get("observe_add"))).clicked(){
                                        self.config.profiles.push(Profile{id:format!("mcp-{}",uuid::Uuid::new_v4().simple()),name:rec.name.clone(),endpoint:endpoint.clone(),..Default::default()});self.page=Page::Profiles;
                                    }
                                });
                                if let Some(entry)=snapshot.entries.iter().find(|e|e.endpoint==*endpoint){ui.small(catalog.get(entry.mcp_status.map(|s|s.key()).unwrap_or("health_unknown")));if entry.provider.is_some(){ui.small(format!("{}: {}",catalog.get("tunnel_client"),catalog.get(match entry.tunnel_ready{Some(true)=>"reachable",Some(false)=>"unreachable",None=>"health_unknown"})));}}
                                else if snapshot.inspector_endpoint==*endpoint{ui.small(catalog.get(snapshot.inspector_status.map(|s|s.key()).unwrap_or("health_unknown")));}else if let Some(found)=snapshot.found.iter().find(|f|f.endpoint==*endpoint){ui.small(catalog.get(found.status.key()));}else{ui.small(catalog.get("health_unknown"));}
                            });
                        }
                    }
                    Page::Discovery=>{
                        ui.heading(catalog.get("discovery"));if ui.add_enabled(!snapshot.scanning,egui::Button::new(catalog.get("scan"))).clicked(){let _=self.controller.tx.send(Action::Scan);}
                        if snapshot.scanning{ui.spinner();}
                        for found in &snapshot.found{ui.separator();ui.strong(found.info.as_ref().map(|i|i.name.as_str()).unwrap_or(catalog.get(found.status.key())));ui.small(format!("{} · {} · {}{}",found.endpoint,catalog.get(found.status.key()),found.process,found.pid.map(|pid|format!(" · PID {pid}")).unwrap_or_default()));ui.horizontal(|ui|{
                            if ui.button(catalog.get("inspect")).clicked(){let _=self.controller.tx.send(Action::Inspect(found.endpoint.clone()));}
                            if ui.add_enabled(matches!(found.status,mcp_tunnel_deck::discovery::ProbeStatus::Reachable|mcp_tunnel_deck::discovery::ProbeStatus::AuthRequired)&&!self.config.profiles.iter().any(|p|p.endpoint==found.endpoint&&p.tunnel.is_none()),egui::Button::new(catalog.get("add"))).clicked(){self.config.profiles.push(Profile{id:format!("mcp-{}",uuid::Uuid::new_v4().simple()),name:found.info.as_ref().map(|i|i.name.clone()).unwrap_or_else(||found.endpoint.clone()),endpoint:found.endpoint.clone(),..Default::default()});self.page=Page::Profiles;}
                        });}
                        if let Some(status)=snapshot.inspector_status{ui.separator();ui.label(format!("{} · {}",snapshot.inspector_endpoint,catalog.get(status.key())));}
                        if let Some(info)=&snapshot.inspector{ui.separator();ui.heading(&info.name);ui.label(format!("{} · MCP {} · {:?}",info.version,info.protocol_version,info.transport));ui.collapsing("Capabilities",|ui|{ui.monospace(serde_json::to_string_pretty(&info.capabilities).unwrap_or_default());});if !info.metadata_complete{ui.small(catalog.get("metadata_partial"));}for (key,items) in [("tools",&info.tools),("resources",&info.resources),("prompts",&info.prompts)]{ui.collapsing(catalog.get(key),|ui|{for item in items{ui.label(item);}});}}
                    }
                    Page::Updates=>{
                        ui.heading(catalog.get("updates"));ui.small(catalog.get("apply_hint"));
                        ui.heading(catalog.get("tunnel_client"));ui.label(format!("{}: {}",catalog.get("installed"),snapshot.updates.version));
                        ui.horizontal(|ui|{
                            if ui.add_enabled(!snapshot.updates.busy,egui::Button::new(catalog.get("check_version"))).clicked(){let _=self.controller.tx.send(Action::CheckClientVersion);}
                            if ui.add_enabled(!snapshot.updates.busy,egui::Button::new(catalog.get("check_updates"))).clicked(){let _=self.controller.tx.send(Action::CheckClient);}
                        });
                        if let Some(release)=&snapshot.updates.latest_client{ui.label(&release.tag_name);if ui.add_enabled(!draft_dirty&&!snapshot.updates.busy&&self.config.tunnel_client.mode==tunnel::ClientMode::Managed,egui::Button::new(catalog.get("install_client"))).clicked(){let _=self.controller.tx.send(Action::InstallClient);}}
                        ui.separator();ui.heading("TunnelDeck");ui.small(catalog.get("private_token_hint"));
                        if ui.add_enabled(!snapshot.updates.busy,egui::Button::new(catalog.get("check_updates"))).clicked(){let _=self.controller.tx.send(Action::CheckApp);}
                        if let Some(release)=&snapshot.updates.latest_app{ui.label(&release.tag_name);if let Some(body)=&release.body{ui.collapsing(catalog.get("release_notes"),|ui|{ui.label(body.chars().take(4000).collect::<String>());});}if ui.add_enabled(!snapshot.updates.busy&&mcp_tunnel_deck::updates::parse_tag(&release.tag_name).ok().zip(semver::Version::parse(env!("CARGO_PKG_VERSION")).ok()).is_some_and(|(new,current)|new>current),egui::Button::new(catalog.get("stage_update"))).clicked(){let _=self.controller.tx.send(Action::StageApp);}}
                        if draft_dirty{ui.small(catalog.get("update_save_first"));if ui.button(catalog.get("discard_draft")).clicked(){discard_draft=true;}}
                        if session_dirty{ui.small(catalog.get("session_unsaved"));if ui.button(catalog.get("sessions")).clicked(){self.page=Page::Sessions;}}
                        if snapshot.updates.staged{ui.strong(format!("{} {}",catalog.get("staged_version"),snapshot.updates.staged_version));ui.small(catalog.get("update_restart_hint"));if ui.add_enabled(!draft_dirty&&!session_dirty&&!snapshot.startup_pending&&!snapshot.updates.busy&&!snapshot.relay.desired&&!snapshot.relay.alive&&snapshot.runner_active.is_none()&&!snapshot.docker_probe_busy&&!snapshot.handoff_busy&&!snapshot.doctor_busy,egui::Button::new(catalog.get("apply_update"))).clicked(){let _=self.controller.tx.send(Action::ApplyStaged);}}
                        if self.post_update.is_none()&&(snapshot.startup_pending||replace_app::interrupted(&self.root)){ui.label(catalog.get("update_interrupted"));if ui.button(catalog.get("update_discard")).clicked(){let _=self.controller.tx.send(Action::DiscardUpdateIntent);}}
                        if snapshot.updates.busy{ui.spinner();}ui.label(&snapshot.updates.message);
                    }
                    Page::Diagnostics=>{
                        ui.heading(catalog.get("diagnostics"));
                        if ui.button(catalog.get("export_diagnostics")).clicked(){let _=self.controller.tx.send(Action::ExportDiagnostics);}
                        for entry in &snapshot.entries{ui.strong(&entry.name);ui.label(format!("PID: {} · {}: {}",entry.pid.map(|v|v.to_string()).unwrap_or_else(||"—".into()),catalog.get("failures"),entry.failures));ui.label(catalog.get(state_key(entry.state)));if !entry.detail.is_empty(){ui.label(&entry.detail);}if entry.provider.is_some()&&entry.mode==LaunchMode::Direct&&ui.add_enabled(!snapshot.doctor_busy&&!snapshot.updates.busy&&!snapshot.startup_pending,egui::Button::new(catalog.get("doctor"))).clicked(){let _=self.controller.tx.send(Action::Doctor(entry.id.clone()));}ui.separator();}
                        ui.heading(catalog.get("events"));for event in snapshot.events.iter().rev(){let date=chrono::DateTime::from_timestamp(event.at,0).map(|d|d.format("%Y-%m-%d %H:%M:%S UTC").to_string()).unwrap_or_default();ui.small(format!("{} · {} · {}",date,event.profile,event.state));}
                    }
                }
                if !snapshot.message.is_empty(){ui.label(&snapshot.message);}if !self.message.is_empty(){ui.label(&self.message);}
            });
        });
        #[cfg(windows)]let main_view=self.shell.as_ref().filter(|s|s.alive()).map(|s|s.view()==native_shell::View::Main).unwrap_or(true);
        #[cfg(not(windows))]let main_view=true;
        if main_view{if let Some(rect)=ctx.input(|i|if i.viewport().minimized==Some(true){None}else{i.viewport().inner_rect}){let bounds=[rect.min.x,rect.min.y,rect.width(),rect.height()];if bounds.iter().all(|n|n.is_finite())&&bounds[0].abs()<30000.&&bounds[1].abs()<30000.&&bounds[2]>=640.&&bounds[3]>=460.&&self.last_bounds!=Some(bounds){self.last_bounds=Some(bounds);if let Ok(bytes)=serde_json::to_vec(&bounds){if let Some(writer)=&self.bounds_writer{writer.submit(bytes);}}}}}
        if let Some(frames)=self.smoke_frames.as_mut(){
            *frames+=1;
            #[cfg(windows)]{
                if *frames>=3&&!self.smoke_requested{self.smoke_requested=true;if !self.shell.as_ref().is_some_and(|s|s.send(native_shell::Request::Smoke)){self.exit.store(true,Ordering::SeqCst);ctx.send_viewport_cmd(egui::ViewportCommand::Close);}}
                match self.shell.as_ref().filter(|s|s.alive()).map(|s|s.smoke_status()).unwrap_or(2){
                    1=>{if !self.smoke_quit_requested{self.smoke_quit_requested=true;if self.smoke_delay_injected&&mcp_tunnel_deck::config::atomic_write(&self.root.join("gui-smoke-ok"),b"three native hidden-root cycles, delayed root update, captured drag, canceled input, tray actions and main recovery").is_ok(){if !self.shell.as_ref().is_some_and(|s|s.send(native_shell::Request::SmokeQuit)){let _=fs::remove_file(self.root.join("gui-smoke-ok"));self.exit.store(true,Ordering::SeqCst);ctx.send_viewport_cmd(egui::ViewportCommand::Close);}}else{self.exit.store(true,Ordering::SeqCst);ctx.send_viewport_cmd(egui::ViewportCommand::Close);}}},
                    2=>{self.exit.store(true,Ordering::SeqCst);ctx.send_viewport_cmd(egui::ViewportCommand::Close);},
                    _=>{ctx.request_repaint_after(Duration::from_millis(100));}
                }
            }
            #[cfg(not(windows))]if *frames>=3{let _=mcp_tunnel_deck::config::atomic_write(&self.root.join("gui-smoke-ok"),b"root frames");self.exit.store(true,Ordering::SeqCst);ctx.send_viewport_cmd(egui::ViewportCommand::Close);}
        }
        if self.post_update.is_some(){self.post_update_frames=self.post_update_frames.saturating_add(1);}
        if self.post_update.is_some()&&self.post_update_frames>=3{
            if !self.post_update_ready{
                if let Some(nonce)=self.post_update.as_ref(){match replace_app::mark_started(&self.root,nonce){Ok(())=>self.post_update_ready=true,Err(e)=>self.message=e.to_string()}}
            }
            // The updater must finish committing the binary before any owned child is started.
            if self.post_update_ready&&!replace_app::helper_active(&self.root)&&self.post_update.as_deref().is_some_and(|nonce|!replace_app::marker_pending(&self.root,nonce)){
                if let Some(nonce)=self.post_update.take(){
                    if self.root.join("update-transaction.json").exists(){self.message=catalog.get("update_interrupted").into();}
                    else{match Config::load(&self.root.join("config.json")).and_then(|saved|mcp_tunnel_deck::update_resume::Plan::take(&self.root,&saved,&nonce)){
                        Ok(Some(plan))=>{let _=self.controller.tx.send(Action::ResumeStartup(Some(plan.profiles)));},
                        Ok(None) if !self.require_intent=>{let _=self.controller.tx.send(Action::ResumeStartup(None));},
                        Ok(None)=>self.message="Approved update intent missing; automatic startup blocked".into(),
                        Err(e)=>self.message=format!("Update started; automatic resume blocked: {e}")
                    }}
                }
            }
        }
        if self.post_update.is_some()&&self.post_update_started.elapsed()>Duration::from_secs(60){self.post_update=None;self.message="Update verification timed out; automatic startup blocked. Review Updates and backups.".into();}
        // Finish borrowing catalog and drawing before mutating the entire application.
        if discard_draft{if let Some(saved)=snapshot.saved_config{self.ip_input=saved.ip.allowed.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");self.config=saved;self.json_drafts.clear();self.message=self.catalog.get("draft_discarded").into();}}else if save{if self.json_drafts.iter().any(ui_draft::ProfileDraft::invalid){self.message=self.catalog.get("invalid_json").into();}else{self.save();}}
         let draft_keys:Vec<_>=self.config.profiles.iter().filter_map(|p|mcp_tunnel_deck::mcp_health::Key::of(p).map(|k|(p.id.clone(),k))).collect();if draft_keys!=self.sent_draft_keys{self.sent_draft_keys=draft_keys.clone();let _=self.controller.tx.send(Action::DraftKeys(draft_keys));}
         #[cfg(windows)]if let Some(shell)=&self.shell{shell.frame_completed();}
    }
}
fn state_key(state:State)->&'static str{match state{State::Observed=>"external",State::Stopped=>"stopped",State::WaitingForIp=>"waiting",State::WaitingForDependency=>"dependency",State::Running=>"running",State::Backoff=>"backoff",State::Failed=>"failed"}}
fn mode_key(mode:&LaunchMode)->&'static str{match mode{LaunchMode::Observe=>"external",LaunchMode::Direct=>"direct",LaunchMode::Cmd=>"cmd",LaunchMode::PowerShell=>"powershell"}}
fn field_response(ui:&mut egui::Ui,label:&str,value:&mut String)->egui::Response{ui.add_space(6.);ui.add(egui::Label::new(egui::RichText::new(label).size(13.).color(ui.visuals().weak_text_color())).wrap());let width=ui.available_width().min(680.).max(40.);ui.add_sized([width,36.],egui::TextEdit::singleline(value).desired_width(width-12.).margin(egui::Margin::symmetric(10,8)))}
fn field(ui:&mut egui::Ui,label:&str,value:&mut String)->bool{field_response(ui,label,value).changed()}
fn show_web_confirmations(ui:&mut egui::Ui,catalog:&Catalog,snapshot:&mcp_tunnel_deck::controller::Snapshot,tx:&tokio::sync::mpsc::UnboundedSender<Action>,id:&str){
    use mcp_tunnel_deck::web_confirmation::Consumer;
    let Some(store)=&snapshot.web_confirmations else{return;};
    ui.separator();ui.strong(catalog.get("web_confirm_title"));ui.small(catalog.get("web_confirm_hint"));
    for consumer in Consumer::ALL{ui.push_id(consumer.label(),|ui|{
        let mark=store.get(id,consumer);let mut checked=mark.is_some();
        ui.horizontal_wrapped(|ui|{
            if ui.checkbox(&mut checked,consumer.label()).changed(){let _=tx.send(Action::ConfirmWeb(id.into(),consumer,checked));}
            if let Some(mark)=mark{
                if let Some(reason)=mark.stale{
                    ui.strong(catalog.get("web_needs_recheck"));ui.small(catalog.get(reason.key()));
                    if ui.button(catalog.get("web_reconfirm")).clicked(){let _=tx.send(Action::ConfirmWeb(id.into(),consumer,true));}
                    if ui.button(catalog.get("web_not_working")).clicked(){let _=tx.send(Action::ConfirmWeb(id.into(),consumer,false));}
                }else{ui.small(catalog.get("web_confirmed"));}
                if let Some(at)=chrono::DateTime::from_timestamp(i64::try_from(mark.confirmed_at).unwrap_or(0),0){ui.small(at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string());}
            }else{ui.small(catalog.get("web_not_confirmed"));}
            ui.hyperlink_to(catalog.get("official_install"),consumer.docs());
        });
    });}
}
fn show_remote_check(ui:&mut egui::Ui,catalog:&Catalog,snapshot:&mcp_tunnel_deck::controller::Snapshot,tx:&tokio::sync::mpsc::UnboundedSender<Action>,t:&tunnel::Binding){
    let key=(t.remote_url.clone(),t.remote_probe_secret.to_ascii_lowercase());
    let valid=mcp_tunnel_deck::discovery::validate_remote(&key.0).is_ok();
    ui.horizontal_wrapped(|ui|{
        if ui.add_enabled(valid&&snapshot.remote_pending.is_none(),egui::Button::new(catalog.get("remote_test"))).clicked(){let _=tx.send(Action::TestRemote(key.0.clone(),key.1.clone()));}
        if snapshot.remote_pending.as_ref()==Some(&key){ui.spinner();}
        if let Some((status,at))=snapshot.remote_records.get(&key){let date:chrono::DateTime<chrono::Local>=(*at).into();ui.small(format!("{} · {}",catalog.get(status.key()),date.format("%Y-%m-%d %H:%M")));}
    });
    ui.small(catalog.get("remote_test_hint"));
}
fn show_mcp_record(ui:&mut egui::Ui,catalog:&Catalog,record:&mcp_tunnel_deck::mcp_health::Record,policy:&mcp_tunnel_deck::mcp_health::Policy){
    let checked:chrono::DateTime<chrono::Local>=record.checked_at().into();
    ui.small(format!("{} · {} {}",catalog.get(record.status.key()),catalog.get("checks_last"),checked.format("%Y-%m-%d %H:%M")));
    if let Some(at)=record.last_success{let date:chrono::DateTime<chrono::Local>=at.into();ui.small(format!("{} {}",catalog.get("checks_last_success"),date.format("%Y-%m-%d %H:%M")));}
    if !record.fresh(policy.stale_after()){ui.small(catalog.get("checks_stale"));}
    if !policy.enabled{ui.small(catalog.get("checks_manual_only"));}
}
fn json_field<T:serde::Serialize+serde::de::DeserializeOwned>(ui:&mut egui::Ui,label:&str,error:&str,value:&mut T,draft:&mut ui_draft::JsonDraft){
    ui.label(label);
    let width=ui.available_width().min(680.).max(40.);
    if ui.add(egui::TextEdit::multiline(draft.edit(value)).desired_width(width).desired_rows(3).font(egui::TextStyle::Monospace)).changed(){draft.apply(value);}
    if draft.invalid(){ui.small(error);}
}

