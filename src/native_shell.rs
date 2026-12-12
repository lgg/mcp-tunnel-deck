//! Independent native Windows shell. No egui/WGPU child viewport or root rendering dependency.
#![cfg(windows)]
use anyhow::{bail,Context,Result};
use eframe::egui;
use mcp_tunnel_deck::{config::Config,controller::{Action,Snapshot},gate::Gate,i18n::Catalog,supervisor::State};
use std::{cell::{Cell,RefCell},path::{Path,PathBuf},ptr::{null,null_mut},sync::{Arc,Mutex,mpsc,atomic::{AtomicBool,AtomicU8,AtomicU64,Ordering}},time::{Duration,Instant}};
use windows_sys::Win32::{Foundation::*,Graphics::Gdi::*,UI::{WindowsAndMessaging::*,HiDpi::*,Input::KeyboardAndMouse::{GetCapture,SetCapture,ReleaseCapture,GetKeyState,VK_SHIFT,VK_TAB,VK_RETURN,VK_SPACE,VK_LEFT,VK_RIGHT,VK_UP,VK_DOWN}},System::LibraryLoader::GetModuleHandleW};
use tray_icon::{TrayIconBuilder,TrayIconEvent,Icon,MouseButton,MouseButtonState};
const MINI_W:i32=350;const MINI_H:i32=116;const PANEL_W:i32=350;const PANEL_H:i32=368;
const MINI:isize=1;const PANEL:isize=2;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Request{Main,ToggleMini,Hide,Quit,Start,Stop,MiniClose,PanelClose,PanelBlur,SavePosition,DisplayChange,Smoke,SmokeQuit,Shutdown}
#[derive(Clone,Copy,PartialEq,Eq)]
#[repr(u8)]pub enum View{Main=0,Mini=1,Hidden=2,Restoring=3}
pub struct Shell{tx:mpsc::SyncSender<Request>,alive:Arc<AtomicBool>,view:Arc<AtomicU8>,smoke:Arc<AtomicU8>,frames:Arc<AtomicU64>,thread:Option<std::thread::JoinHandle<()>>}
impl Shell{
 pub fn start(root_hwnd:isize,root:PathBuf,portable:PathBuf,config:Config,snapshot:Arc<Mutex<Snapshot>>,controller:tokio::sync::mpsc::UnboundedSender<Action>,controller_stopped:Arc<AtomicBool>,ctx:egui::Context,exit:Arc<AtomicBool>)->Result<Self>{
  let (tx,rx)=mpsc::sync_channel(64);let (ready_tx,ready_rx)=mpsc::sync_channel(1);
  let alive=Arc::new(AtomicBool::new(false));let view=Arc::new(AtomicU8::new(View::Main as u8));let smoke=Arc::new(AtomicU8::new(0));
  let frames=Arc::new(AtomicU64::new(0));let heartbeat=Arc::new(AtomicU64::new(0));let a=alive.clone();let v=view.clone();let s=smoke.clone();let f=frames.clone();let h=heartbeat.clone();let watchdog_exit=exit.clone();
  let thread=std::thread::Builder::new().name("tunneldeck-native-shell".into()).spawn(move||{
   let error_file=root.join("native-shell-error.txt");let result=run(root_hwnd as HWND,root,portable,config,snapshot,controller,controller_stopped,ctx,exit,rx,ready_tx,a.clone(),v,s,f,h);
   a.store(false,Ordering::Release);
   if let Err(e)=result{let _=std::fs::write(error_file,format!("Native shell stopped: {e}"));}
  })?;
  ready_rx.recv_timeout(Duration::from_secs(5)).context("Native shell did not initialize")??;
  let watchdog_alive=alive.clone();
  // Never wait on the shell message thread to recover a hidden root.
  std::thread::Builder::new().name("tunneldeck-shell-watchdog".into()).spawn(move||{
   let mut seen=heartbeat.load(Ordering::Acquire);let mut changed=Instant::now();
   while watchdog_alive.load(Ordering::Acquire)&&!watchdog_exit.load(Ordering::Acquire){
    std::thread::sleep(Duration::from_millis(500));let value=heartbeat.load(Ordering::Acquire);
    if value!=seen{seen=value;changed=Instant::now();}else if changed.elapsed()>=Duration::from_secs(8){
     watchdog_alive.store(false,Ordering::Release);
     if !watchdog_exit.load(Ordering::Acquire){unsafe{let hwnd=root_hwnd as HWND;if IsWindow(hwnd)!=0{ShowWindowAsync(hwnd,SW_RESTORE);PostMessageW(hwnd,WM_NULL,0,0);}}}
     break;
    }
   }
  })?;
  Ok(Self{tx,alive,view,smoke,frames,thread:Some(thread)})
 }
 pub fn send(&self,r:Request)->bool{self.alive()&&self.tx.try_send(r).is_ok()}
 pub fn alive(&self)->bool{self.alive.load(Ordering::Acquire)}
 pub fn view(&self)->View{match self.view.load(Ordering::Acquire){1=>View::Mini,2=>View::Hidden,3=>View::Restoring,_=>View::Main}}
 pub fn frame_completed(&self){self.frames.fetch_add(1,Ordering::Release);}
 pub fn smoke_status(&self)->u8{self.smoke.load(Ordering::Acquire)}
}
impl Drop for Shell{fn drop(&mut self){let _=self.tx.try_send(Request::Shutdown);self.alive.store(false,Ordering::Release);if let Some(thread)=self.thread.take(){let start=Instant::now();while !thread.is_finished()&&start.elapsed()<Duration::from_millis(300){std::thread::sleep(Duration::from_millis(10));}if thread.is_finished(){let _=thread.join();}}}}
struct OwnedAux(HWND);
impl Drop for OwnedAux{fn drop(&mut self){unsafe{if IsWindow(self.0)!=0{DestroyWindow(self.0);}}}}
struct Recover{main:HWND,exit:Arc<AtomicBool>,alive:Arc<AtomicBool>}
impl Drop for Recover{fn drop(&mut self){self.alive.store(false,Ordering::Release);if !self.exit.load(Ordering::Acquire){unsafe{if IsWindow(self.main)!=0{ShowWindowAsync(self.main,SW_RESTORE);}}}}}
#[derive(Clone,Default,PartialEq,Eq)]
struct Model{dark:bool,counts:[usize;4],metrics:[String;4],status:String,rows:Vec<(String,String,bool)>,actions:[String;6]}
fn locale(c:&Config)->String{if c.locale=="system"{mcp_tunnel_deck::platform::system_locale()}else{c.locale.clone()}}
fn labels(c:&Catalog)->[String;6]{["open_window","toggle_widget","hide_view","start_all","stop_all","exit"].map(|k|c.get(k).to_owned())}
fn model(s:&Snapshot,c:&Config,cat:&Catalog)->Model{
 let count=crate::ui_design::counts(s);let rows=s.entries.iter().take(100).map(|e|{
  let health=if e.provider.is_some(){e.tunnel_ready}else{e.reachable};
  let ok=health==Some(true);
  let key=if ok{"reachable"}else if health==Some(false)&&matches!(e.state,State::Observed|State::Running){"unreachable"}else{match e.state{State::Observed=>"health_unknown",State::Stopped=>"stopped",State::WaitingForIp=>"waiting",State::WaitingForDependency=>"dependency",State::Running=>"running",State::Backoff=>"backoff",State::Failed=>"failed"}};
  let mut label=cat.get(key).to_owned();
  if e.provider.is_some(){label=format!("{}: {} · MCP: {}",cat.get("provider_ready"),cat.get(key),cat.get(e.mcp_status.map(|s|s.key()).unwrap_or("health_unknown")));}
  if let Some(store)=&s.web_confirmations{
      let marks=mcp_tunnel_deck::web_confirmation::Consumer::ALL.iter().filter_map(|v|store.get(&e.id,*v)).collect::<Vec<_>>();
      if marks.iter().any(|m|m.stale.is_some()){label.push_str(" · ");label.push_str(cat.get("web_needs_recheck"));}else if !marks.is_empty(){label.push_str(" · ");label.push_str(cat.get("web_confirmed"));}
  }
  (e.name.chars().take(90).collect(),label,ok)
 }).collect();
 let status=match &s.gate{Gate::Disabled=>cat.get("disabled"),Gate::Allowed(_)=>cat.get("ip_allowed"),Gate::Mismatch(_)=>cat.get("ip_mismatch"),Gate::Unavailable=>cat.get("ip_unavailable")};
 Model{dark:c.dark,counts:[count.local,count.tunnels,count.waiting,count.offline],metrics:["widget_local","widget_tunnels","widget_waiting","widget_offline"].map(|k|cat.get(k).to_owned()),status:format!("{}: {status}",cat.get("ip_guard")),rows,actions:labels(cat)}
}
thread_local!{static MODEL:RefCell<Model>=RefCell::new(Model::default());static EVENTS:RefCell<Vec<Request>>=const{RefCell::new(Vec::new())};static DOWN:Cell<Option<(isize,Request)>>=const{Cell::new(None)};static DRAG:Cell<Option<(i32,i32,i32,i32)>>=const{Cell::new(None)};static MOVE:Cell<Option<[i32;2]>>=const{Cell::new(None)};static HOVER:Cell<Option<(isize,Request)>>=const{Cell::new(None)};static SCROLL:Cell<usize>=const{Cell::new(0)};static KEY_FOCUS:Cell<Option<(isize,usize)>>=const{Cell::new(None)};}
fn event(r:Request){EVENTS.with(|q|{if let Ok(mut q)=q.try_borrow_mut(){if q.len()<64&&!q.contains(&r){q.push(r);}}})}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().filter(|n|*n!=0).chain(Some(0)).collect()}
fn xy(l:LPARAM)->(i32,i32){((l as u16 as i16) as i32,((l>>16) as u16 as i16) as i32)}
fn px(v:i32,dpi:u32)->i32{((v as i64*dpi.max(96) as i64+48)/96) as i32}
fn logical(v:i32,dpi:u32)->i32{(v as i64*96/dpi.max(96) as i64) as i32}
fn clamp_axis(pos:i32,size:i32,start:i32,end:i32,margin:i32)->i32{let low=start.saturating_add(margin);let high=end.saturating_sub(size).saturating_sub(margin);if high<low{start}else{pos.clamp(low,high)}}
fn inside(x:i32,y:i32,r:[i32;4])->bool{x>=r[0]&&x<r[2]&&y>=r[1]&&y<r[3]}
const MINI_BUTTONS:[([i32;4],Request);3]=[([266,9,302,39],Request::Main),([306,9,340,39],Request::MiniClose),([226,9,262,39],Request::Quit)];
const PANEL_BUTTONS:[([i32;4],Request);6]=[([12,198,338,226],Request::Main),([12,230,338,258],Request::ToggleMini),([12,262,338,290],Request::Hide),([12,294,173,322],Request::Start),([177,294,338,322],Request::Stop),([12,326,338,354],Request::Quit)];
fn buttons(kind:isize)->&'static [([i32;4],Request)]{if kind==MINI{&MINI_BUTTONS}else{&PANEL_BUTTONS}}
fn hit(kind:isize,x:i32,y:i32)->Option<Request>{buttons(kind).iter().find(|(r,_)|inside(x,y,*r)).map(|(_,a)|*a)}
fn next_focus(kind:isize,previous:Option<(isize,usize)>,back:bool)->usize{let len=buttons(kind).len();match previous{Some((k,i)) if k==kind&&i<len=>if back{(i+len-1)%len}else{(i+1)%len},_=>if back{len-1}else{0}}}
fn clear_press(kind:isize){DOWN.with(|a|{if a.get().is_some_and(|(k,_)|k==kind){a.set(None);}});}
fn clear_focus(kind:isize){KEY_FOCUS.with(|a|{if a.get().is_some_and(|(k,_)|k==kind){a.set(None);}});}
unsafe fn cancel_press(hwnd:HWND){clear_press(GetWindowLongPtrW(hwnd,GWLP_USERDATA));DRAG.with(|d|d.set(None));if GetCapture()==hwnd{ReleaseCapture();}}
unsafe fn dpi(hwnd:HWND)->u32{GetDpiForWindow(hwnd).max(96)}
unsafe fn rect(hwnd:HWND)->RECT{let mut r:RECT=std::mem::zeroed();GetWindowRect(hwnd,&mut r);r}
unsafe fn resize_region(hwnd:HWND){let mut r:RECT=std::mem::zeroed();if GetClientRect(hwnd,&mut r)!=0{let radius=px(20,dpi(hwnd));let reg=CreateRoundRectRgn(0,0,r.right+1,r.bottom+1,radius,radius);if !reg.is_null()&&SetWindowRgn(hwnd,reg,1)==0{DeleteObject(reg);}}}
unsafe extern "system" fn wndproc(hwnd:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
 let kind=GetWindowLongPtrW(hwnd,GWLP_USERDATA);
 match msg{
  WM_ERASEBKGND=>1,
  WM_PAINT=>{paint(hwnd,kind);0},
  WM_NCHITTEST if kind==MINI=>HTCLIENT as LRESULT,
  WM_LBUTTONDOWN=>{let(x,y)=xy(l);let d=dpi(hwnd);let target=hit(kind,logical(x,d),logical(y,d));if target.is_some(){SetCapture(hwnd);}else if kind==MINI&&(0..43).contains(&logical(y,d)){let r=rect(hwnd);DRAG.with(|v|v.set(Some((r.left+x,r.top+y,r.left,r.top))));SetCapture(hwnd);}DOWN.with(|a|a.set(target.map(|r|(kind,r))));clear_focus(kind);InvalidateRect(hwnd,null(),0);0},
  WM_LBUTTONUP=>{let(x,y)=xy(l);let d=dpi(hwnd);let up=hit(kind,logical(x,d),logical(y,d));let dragged=DRAG.with(|v|v.take().is_some());if dragged{event(Request::SavePosition);}let down=DOWN.with(|a|{let v=a.get();if v.is_some_and(|(k,_)|k==kind){a.set(None);v}else{None}});if GetCapture()==hwnd{ReleaseCapture();}if let Some(action)=up{if down==Some((kind,action)){event(action);}}0},
  WM_CANCELMODE=>{cancel_press(hwnd);DefWindowProcW(hwnd,msg,w,l)},
  WM_CAPTURECHANGED=>{clear_press(kind);DRAG.with(|v|v.set(None));DefWindowProcW(hwnd,msg,w,l)},
  WM_SHOWWINDOW if w==0=>{cancel_press(hwnd);clear_focus(kind);DefWindowProcW(hwnd,msg,w,l)},
  WM_MOUSEMOVE=>{let(x,y)=xy(l);let d=dpi(hwnd);if w&1==0{cancel_press(hwnd);}else if kind==MINI&&DRAG.with(|v|v.get().is_some()){if let Some((sx,sy,ox,oy))=DRAG.with(|v|v.get()){let r=rect(hwnd);MOVE.with(|v|v.set(Some([ox+r.left+x-sx,oy+r.top+y-sy])));}}else if DOWN.with(|a|a.get().is_some_and(|(k,r)|k==kind&&hit(kind,logical(x,d),logical(y,d))!=Some(r))){clear_press(kind);}let hover=hit(kind,logical(x,d),logical(y,d)).map(|r|(kind,r));if HOVER.with(|v|v.replace(hover)!=hover){InvalidateRect(hwnd,null(),0);}0},
  WM_MOUSEWHEEL if kind==PANEL=>{let delta=((w>>16) as u16 as i16) as i32;let max=MODEL.with(|m|m.try_borrow().map(|m|m.rows.len().saturating_sub(4)).unwrap_or(0));SCROLL.with(|s|s.set(if delta>0{s.get().saturating_sub(1)}else{(s.get()+1).min(max)}));InvalidateRect(hwnd,null(),0);0},
  WM_ACTIVATE=>{if w as u16==WA_INACTIVE as u16{cancel_press(hwnd);clear_focus(kind);InvalidateRect(hwnd,null(),0);if kind==PANEL{event(Request::PanelBlur);}}DefWindowProcW(hwnd,msg,w,l)},
  WM_KILLFOCUS=>{clear_focus(kind);InvalidateRect(hwnd,null(),0);DefWindowProcW(hwnd,msg,w,l)},
  WM_KEYDOWN if w==27=>{cancel_press(hwnd);event(if kind==MINI{Request::MiniClose}else{Request::PanelClose});0},
  WM_KEYDOWN if matches!(w as u16,VK_TAB|VK_LEFT|VK_RIGHT|VK_UP|VK_DOWN)=>{let key=w as u16;let back=matches!(key,VK_LEFT|VK_UP)||(key==VK_TAB&&GetKeyState(VK_SHIFT as i32)<0);KEY_FOCUS.with(|a|a.set(Some((kind,next_focus(kind,a.get(),back)))));InvalidateRect(hwnd,null(),0);0},
  WM_KEYDOWN if matches!(w as u16,VK_RETURN|VK_SPACE)=>{if l&(1<<30)==0{if let Some(action)=KEY_FOCUS.with(|a|a.get()).filter(|(k,_)|*k==kind).and_then(|(_,i)|buttons(kind).get(i).map(|(_,r)|*r)){event(action);}}0},
  WM_CLOSE=>{event(if kind==MINI{Request::MiniClose}else{Request::PanelClose});0},
  WM_EXITSIZEMOVE if kind==MINI=>{event(Request::SavePosition);0},
  WM_DISPLAYCHANGE=>{event(Request::DisplayChange);0},
  WM_DPICHANGED=>{if l!=0{let r=*(l as *const RECT);let d=(w as u16 as u32).max(96);let (width,height)=if kind==MINI{(MINI_W,MINI_H)}else{(PANEL_W,PANEL_H)};SetWindowPos(hwnd,null_mut(),r.left,r.top,px(width,d),px(height,d),SWP_NOZORDER|SWP_NOACTIVATE);resize_region(hwnd);}0},
  _=>DefWindowProcW(hwnd,msg,w,l)
 }
}
unsafe fn apply_move(hwnd:HWND){if let Some([x,y])=MOVE.with(|v|v.take()){SetWindowPos(hwnd,null_mut(),x,y,0,0,SWP_NOSIZE|SWP_NOZORDER|SWP_NOACTIVATE|SWP_NOOWNERZORDER);}}
unsafe fn show_aux(hwnd:HWND,visible:bool)->bool{if !visible{cancel_press(hwnd);clear_focus(GetWindowLongPtrW(hwnd,GWLP_USERDATA));}SetWindowPos(hwnd,null_mut(),0,0,0,0,SWP_NOMOVE|SWP_NOSIZE|SWP_NOZORDER|SWP_NOOWNERZORDER|SWP_NOACTIVATE|if visible{SWP_SHOWWINDOW}else{SWP_HIDEWINDOW})!=0}
fn restored_frame(baseline:u64,current:u64,visible:bool)->bool{visible&&baseline!=current}
fn gray(v:u8)->u32{let n=v as u32;n|(n<<8)|(n<<16)}
unsafe fn fill(dc:HDC,r:[i32;4],d:u32,color:u32){let r=RECT{left:px(r[0],d),top:px(r[1],d),right:px(r[2],d),bottom:px(r[3],d)};let b=CreateSolidBrush(color);if !b.is_null(){FillRect(dc,&r,b);DeleteObject(b);}}
unsafe fn text(dc:HDC,r:[i32;4],d:u32,s:&str,size:i32,bold:bool,color:u32,center:bool){
 let font=CreateFontW(-px(size,d),0,0,0,if bold{600}else{400},0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr());
 let previous=if font.is_null(){null_mut()}else{SelectObject(dc,font)};
 SetTextColor(dc,color);SetBkMode(dc,TRANSPARENT as i32);
 let mut r=RECT{left:px(r[0],d),top:px(r[1],d),right:px(r[2],d),bottom:px(r[3],d)};
 let w=wide(s);DrawTextW(dc,w.as_ptr(),(w.len()-1) as i32,&mut r,DT_SINGLELINE|DT_VCENTER|DT_END_ELLIPSIS|DT_NOPREFIX|if center{DT_CENTER}else{DT_LEFT});
 if !font.is_null(){if !previous.is_null()&&previous as isize != -1{SelectObject(dc,previous);}DeleteObject(font);}
}
unsafe fn paint(hwnd:HWND,kind:isize){
 let mut ps:PAINTSTRUCT=std::mem::zeroed();let paint_dc=BeginPaint(hwnd,&mut ps);if paint_dc.is_null(){EndPaint(hwnd,&ps);return;}
 let m=MODEL.with(|m|m.try_borrow().map(|m|m.clone()).unwrap_or_default());let d=dpi(hwnd);
 let (width,height)=if kind==MINI{(MINI_W,MINI_H)}else{(PANEL_W,PANEL_H)};
 let buffer=CreateCompatibleDC(paint_dc);let bitmap=if buffer.is_null(){null_mut()}else{CreateCompatibleBitmap(paint_dc,px(width,d),px(height,d))};let old=if bitmap.is_null(){null_mut()}else{SelectObject(buffer,bitmap)};
 let dc=if bitmap.is_null()||old.is_null()||old as isize == -1{paint_dc}else{buffer};
 let bg=gray(if m.dark{18}else{250});let fg=gray(if m.dark{235}else{25});let muted=gray(if m.dark{165}else{90});let border=gray(if m.dark{53}else{205});
 fill(dc,[0,0,width,height],d,border);fill(dc,[1,1,width-1,height-1],d,bg);
 let mut mouse:POINT=std::mem::zeroed();GetCursorPos(&mut mouse);let r=rect(hwnd);let cursor=(logical(mouse.x-r.left,d),logical(mouse.y-r.top,d));
 let focused=KEY_FOCUS.with(|a|a.get()).filter(|(k,_)|*k==kind).and_then(|(_,i)|buttons(kind).get(i).map(|(r,_)|*r));
 let button=|r:[i32;4],label:&str|{let color=gray(if inside(cursor.0,cursor.1,r){if m.dark{44}else{218}}else if m.dark{23}else{235});if focused==Some(r){fill(dc,r,d,fg);fill(dc,[r[0]+2,r[1]+2,r[2]-2,r[3]-2],d,color);}else{fill(dc,r,d,color);}text(dc,r,d,label,13,false,fg,true);};
 if kind==MINI{
  fill(dc,[13,19,21,27],d,if m.counts[0]+m.counts[1]>0{fg}else{muted});text(dc,[29,9,222,39],d,"TUNNELDECK",13,true,fg,false);
  button(MINI_BUTTONS[0].0,"↗");button(MINI_BUTTONS[1].0,"×");button(MINI_BUTTONS[2].0,"⏻");
  for i in 0..4{let x=12+i as i32*82;text(dc,[x,43,x+78,65],d,&m.counts[i].to_string(),17,true,fg,true);text(dc,[x,66,x+78,84],d,&m.metrics[i],11,false,muted,true);}
  fill(dc,[12,90,338,91],d,border);text(dc,[12,94,338,111],d,&m.status,12,false,muted,false);
 }else{
  text(dc,[14,8,338,35],d,"TunnelDeck",18,true,fg,false);
  for i in 0..4{let x=12+i as i32*82;text(dc,[x,38,x+80,58],d,&format!("{} {}",m.counts[i],m.metrics[i]),12,true,fg,true);}
  fill(dc,[12,64,338,65],d,border);
  let offset=SCROLL.with(|s|s.get().min(m.rows.len().saturating_sub(4)));
  for(i,(name,status,ok))in m.rows.iter().skip(offset).take(4).enumerate(){let y=70+i as i32*28;fill(dc,[14,y+11,21,y+18],d,if *ok{fg}else{muted});text(dc,[29,y,205,y+26],d,name,13,false,fg,false);text(dc,[210,y,338,y+26],d,status,12,false,muted,false);}
  if m.rows.len()>4{text(dc,[14,179,338,194],d,&format!("{}–{} / {}  ↑↓",offset+1,(offset+4).min(m.rows.len()),m.rows.len()),11,false,muted,false);}
  for(i,(r,_))in PANEL_BUTTONS.iter().enumerate(){button(*r,&m.actions[i]);}
 }
 if dc==buffer{BitBlt(paint_dc,0,0,px(width,d),px(height,d),buffer,0,0,SRCCOPY);SelectObject(buffer,old);}
 if !bitmap.is_null(){DeleteObject(bitmap);}if !buffer.is_null(){DeleteDC(buffer);}EndPaint(hwnd,&ps);
}
unsafe fn create(class:&[u16],instance:HINSTANCE,kind:isize)->Result<HWND>{
 let title=wide(if kind==MINI{"TunnelDeck Mini"}else{"TunnelDeck Tray"});
 let (w,h)=if kind==MINI{(MINI_W,MINI_H)}else{(PANEL_W,PANEL_H)};
 let hwnd=CreateWindowExW(WS_EX_TOOLWINDOW|WS_EX_LAYERED|WS_EX_TOPMOST,class.as_ptr(),title.as_ptr(),WS_POPUP,0,0,w,h,null_mut(),null_mut(),instance,null());
 if hwnd.is_null(){bail!("Cannot create native auxiliary window");}
 SetWindowLongPtrW(hwnd,GWLP_USERDATA,kind as isize);
 if SetLayeredWindowAttributes(hwnd,0,if kind==MINI{239}else{251},LWA_ALPHA)==0{DestroyWindow(hwnd);bail!("Cannot enable native translucent window");}Ok(hwnd)
}
unsafe fn work(point:POINT)->(RECT,u32,bool){
 let exact=MonitorFromPoint(point,MONITOR_DEFAULTTONULL);let found=!exact.is_null();
 let monitor=if found{exact}else{MonitorFromPoint(POINT{x:0,y:0},MONITOR_DEFAULTTOPRIMARY)};
 let mut info:MONITORINFO=std::mem::zeroed();info.cbSize=std::mem::size_of::<MONITORINFO>() as u32;let(mut dx,mut dy)=(96,96);
 if !monitor.is_null(){let _=GetDpiForMonitor(monitor,MDT_EFFECTIVE_DPI,&mut dx,&mut dy);if GetMonitorInfoW(monitor,&mut info)!=0{return(info.rcWork,dx.max(96),found);}}
 (RECT{left:0,top:0,right:1280,bottom:720},96,false)
}
unsafe fn place_mini(hwnd:HWND,saved:Option<[i32;2]>,top:bool)->bool{
 let point=saved.map(|p|POINT{x:p[0],y:p[1]}).unwrap_or(POINT{x:0,y:0});let(r,d,found)=work(point);let(w,h,margin)=(px(MINI_W,d),px(MINI_H,d),px(12,d));
 let(x,y)=if saved.is_some()&&found{(point.x,point.y)}else{(r.right-w-margin,r.top+margin)};
 if SetWindowPos(hwnd,if top{HWND_TOPMOST}else{HWND_NOTOPMOST},clamp_axis(x,w,r.left,r.right,margin),clamp_axis(y,h,r.top,r.bottom,margin),w,h,SWP_NOACTIVATE)==0{return false;}resize_region(hwnd);true
}
unsafe fn place_panel(hwnd:HWND,x:i32,top:i32,bottom:i32)->bool{
 let(r,d,_)=work(POINT{x,y:top});let(w,h,margin)=(px(PANEL_W,d),px(PANEL_H,d),px(8,d));
 let wanted=if top>r.top+(r.bottom-r.top)/2{top-h-margin}else{bottom+margin};
 if SetWindowPos(hwnd,HWND_TOPMOST,clamp_axis(x-w/2,w,r.left,r.right,margin),clamp_axis(wanted,h,r.top,r.bottom,margin),w,h,SWP_NOACTIVATE)==0{return false;}resize_region(hwnd);true
}
fn load_position(root:&Path)->Option<[i32;2]>{
 let path=root.join("widget-position.json");let meta=std::fs::metadata(&path).ok()?;if meta.len()>1024{return None;}
 let p: [f64;2]=serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;p.iter().all(|n|n.is_finite()&&n.abs()<100000.).then(||[p[0].round() as i32,p[1].round() as i32])
}
unsafe fn save_position(writer:&crate::ui_io::LatestWriter,hwnd:HWND)->Option<[i32;2]>{
 let r=rect(hwnd);let p=[r.left,r.top];if let Ok(bytes)=serde_json::to_vec(&p){writer.submit(bytes);}Some(p)
}
unsafe fn main_visible(hwnd:HWND)->bool{IsWindowVisible(hwnd)!=0&&IsIconic(hwnd)==0}
unsafe fn show_main(main:HWND,_mini:HWND,_panel:HWND,wake:&mpsc::SyncSender<()>,view:&AtomicU8){
 // Keep auxiliary controls reachable until the root thread has processed its asynchronous show.
 view.store(View::Restoring as u8,Ordering::Release);ShowWindowAsync(main,if IsIconic(main)!=0{SW_RESTORE}else{SW_SHOW});
 PostMessageW(main,WM_NULL,0,0);let _=wake.try_send(());
}
unsafe fn toggle_mini(main:HWND,mini:HWND,panel:HWND,wake:&mpsc::SyncSender<()>,view:&AtomicU8,saved:Option<[i32;2]>,top:bool){
 if IsWindowVisible(mini)!=0&&view.load(Ordering::Acquire)==View::Mini as u8{
  let r=rect(mini);let(_,_,on_screen)=work(POINT{x:r.left,y:r.top});
  if on_screen{show_main(main,mini,panel,wake,view);return;}
 }
 if !place_mini(mini,saved,top){show_main(main,mini,panel,wake,view);return;}show_aux(mini,true);InvalidateRect(mini,null(),0);
 if IsWindowVisible(mini)!=0{if ShowWindowAsync(main,SW_HIDE)!=0{show_aux(panel,false);view.store(View::Mini as u8,Ordering::Release);}else{show_main(main,mini,panel,wake,view);}}
}
unsafe fn toggle_panel(panel:HWND,x:i32,top:i32,bottom:i32){if IsWindowVisible(panel)!=0{show_aux(panel,false);}else if place_panel(panel,x,top,bottom){SCROLL.with(|s|s.set(0));show_aux(panel,true);InvalidateRect(panel,null(),0);}}
unsafe fn button_point(hwnd:HWND,x:i32,y:i32)->LPARAM{let d=dpi(hwnd);((px(y,d) as isize)<<16)|(px(x,d) as isize&0xffff)}
unsafe fn click(hwnd:HWND,x:i32,y:i32){let l=button_point(hwnd,x,y);PostMessageW(hwnd,WM_LBUTTONDOWN,1,l);PostMessageW(hwnd,WM_LBUTTONUP,0,l);}
#[allow(clippy::too_many_arguments)]
fn run(main:HWND,root:PathBuf,portable:PathBuf,mut config:Config,snapshot:Arc<Mutex<Snapshot>>,controller:tokio::sync::mpsc::UnboundedSender<Action>,controller_stopped:Arc<AtomicBool>,ctx:egui::Context,exit:Arc<AtomicBool>,rx:mpsc::Receiver<Request>,ready:mpsc::SyncSender<Result<()>>,alive:Arc<AtomicBool>,view:Arc<AtomicU8>,smoke:Arc<AtomicU8>,frames:Arc<AtomicU64>,heartbeat:Arc<AtomicU64>)->Result<()>{
 let _recover=Recover{main,exit:exit.clone(),alive:alive.clone()};let position_writer=crate::ui_io::LatestWriter::start(root.join("widget-position.json"))?;
 let (wake,wake_rx)=mpsc::sync_channel::<()>(1);
 // The shell never waits for egui or the renderer, even if a repaint callback stalls.
 std::thread::Builder::new().name("tunneldeck-root-wake".into()).spawn(move||{while wake_rx.recv().is_ok(){ctx.request_repaint_of(egui::ViewportId::ROOT);}})?;
 unsafe{
 SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
 let instance=GetModuleHandleW(null());let class=wide("TunnelDeckNativeAuxV1");let mut wc:WNDCLASSW=std::mem::zeroed();wc.lpfnWndProc=Some(wndproc);wc.hInstance=instance;wc.hCursor=LoadCursorW(null_mut(),IDC_ARROW);wc.lpszClassName=class.as_ptr();
 if RegisterClassW(&wc)==0{let _=ready.send(Err(anyhow::anyhow!("Cannot register native auxiliary class")));return Ok(());}
 let mini_owner=OwnedAux(create(&class,instance,MINI)?);let mini=mini_owner.0;
 let panel_owner=OwnedAux(create(&class,instance,PANEL)?);let panel=panel_owner.0;
 let requested_locale=locale(&config);let(mut current_locale,mut cat)=match Catalog::load_portable(&requested_locale,&portable,&root){Ok(c)=>(requested_locale,c),Err(_)=>(String::new(),Catalog::builtin("en")?)};
 let(tray_tx,tray_alive,tray_heartbeat)=start_tray()?;let mut tray_seen=tray_heartbeat.load(Ordering::Acquire);let mut tray_changed=Instant::now();
 let mut saved=load_position(&root);let mut refresh=Instant::now()-Duration::from_secs(2);let mut last_state=255;let mut last_count=None;
 let mut smoke_phase=0u8;let mut reported_phase=0u8;let mut smoke_at=Instant::now();let mut blur_at=None;let mut latest_config=config.clone();let mut moved:Option<[i32;2]>=None;
 alive.store(true,Ordering::Release);if ready.send(Ok(())).is_err(){return Ok(());}
 let mut running=true;let mut restore_visible_since:Option<Instant>=None;let mut restore_baseline:Option<u64>=None;let mut restore_retry=Instant::now();let mut restoring_since:Option<Instant>=None;let mut quit_at:Option<Instant>=None;let mut quit_sent=false;let mut drag_started:Option<Instant>=None;let mut smoke_cycles=0u8;let mut smoke_saw_unacknowledged=false;
 while running&&alive.load(Ordering::Acquire)&&tray_alive.load(Ordering::Acquire)&&IsWindow(main)!=0{
  heartbeat.fetch_add(1,Ordering::Release);let current_tray=tray_heartbeat.load(Ordering::Acquire);if current_tray!=tray_seen{tray_seen=current_tray;tray_changed=Instant::now();}else if tray_changed.elapsed()>=Duration::from_secs(8)&&view.load(Ordering::Acquire)==View::Hidden as u8{show_main(main,mini,panel,&wake,&view);}
  // Bound each batch so sustained mouse/paint messages cannot starve lifecycle requests.
  let mut msg:MSG=std::mem::zeroed();for _ in 0..128{if PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)==0{break;}if msg.message==WM_QUIT{running=false;break;}TranslateMessage(&msg);DispatchMessageW(&msg);}
  if !running{break;}
  apply_move(mini);
  let mut requests=EVENTS.with(|q|std::mem::take(&mut *q.borrow_mut()));
  for _ in 0..128{match rx.try_recv(){Ok(r)=>requests.push(r),Err(mpsc::TryRecvError::Empty)=>break,Err(mpsc::TryRecvError::Disconnected)=>{running=false;break;}}}
  if !running{break;}
  // Both tray mouse buttons open the nonmodal native panel; no menu loop on the mini thread.
  for e in TrayIconEvent::receiver().try_iter().take(128){if let TrayIconEvent::Click{button:MouseButton::Left|MouseButton::Right,button_state:MouseButtonState::Up,rect,..}=e{
   let x=(rect.position.x+rect.size.width as f64/2.) as i32;let y=rect.position.y as i32;let bottom=y+rect.size.height as i32;
   if IsWindowVisible(panel)!=0{show_aux(panel,false);}else if !blur_at.is_some_and(|t:Instant|t.elapsed()<Duration::from_millis(180)){toggle_panel(panel,x,y,bottom);}
  }}
  for r in requests{if quit_at.is_some()&&!matches!(r,Request::Shutdown){continue;}match r{
   Request::Main=>{if IsWindowVisible(mini)!=0{saved=save_position(&position_writer,mini);}show_main(main,mini,panel,&wake,&view);},
   Request::ToggleMini=>{if IsWindowVisible(mini)!=0{saved=save_position(&position_writer,mini);}toggle_mini(main,mini,panel,&wake,&view,saved,config.widget_always_on_top);},
   Request::MiniClose=>{saved=save_position(&position_writer,mini);show_main(main,mini,panel,&wake,&view);},
   Request::Hide=>{if tray_changed.elapsed()>=Duration::from_secs(8){show_main(main,mini,panel,&wake,&view);continue;}if ShowWindowAsync(main,SW_HIDE)!=0{if IsWindowVisible(mini)!=0{saved=save_position(&position_writer,mini);}show_aux(panel,false);show_aux(mini,false);view.store(View::Hidden as u8,Ordering::Release);}else{show_main(main,mini,panel,&wake,&view);}},
   Request::PanelClose=>{if IsWindowVisible(panel)!=0{show_aux(panel,false);blur_at=Some(Instant::now());}},
   Request::PanelBlur=>{if IsWindowVisible(panel)!=0&&GetForegroundWindow()!=panel{show_aux(panel,false);blur_at=Some(Instant::now());}},
   Request::Start=>{let _=controller.send(Action::StartAll);},Request::Stop=>{let _=controller.send(Action::StopAll);},
   Request::SavePosition=>{saved=save_position(&position_writer,mini);},
   Request::DisplayChange=>{if IsWindowVisible(mini)!=0{let r=rect(mini);place_mini(mini,Some([r.left,r.top]),config.widget_always_on_top);saved=save_position(&position_writer,mini);}show_aux(panel,false);},
   Request::Quit=>{if !snapshot.try_lock().is_ok_and(|s|!s.updates.busy&&!s.startup_pending&&!s.updates.exit_for_update){show_main(main,mini,panel,&wake,&view);continue;}quit_at=Some(Instant::now());let marker=root.join("gui-smoke-quit");let marked=smoke.load(Ordering::Acquire)==1&&mcp_tunnel_deck::config::atomic_write(&marker,b"native tray panel quit action").is_ok();let old_exit=exit.swap(true,Ordering::SeqCst);ShowWindowAsync(main,SW_RESTORE);if PostMessageW(main,WM_CLOSE,0,0)==0{exit.store(old_exit,Ordering::SeqCst);quit_at=None;if marked{let _=std::fs::remove_file(marker);}}PostMessageW(main,WM_NULL,0,0);let _=wake.try_send(());},
   Request::Shutdown=>{running=false;break;},
   Request::Smoke=>{if smoke_phase==0{smoke_phase=1;smoke_at=Instant::now();toggle_mini(main,mini,panel,&wake,&view,saved,config.widget_always_on_top);}},
   Request::SmokeQuit=>{if smoke_phase==9&&smoke.load(Ordering::Acquire)==1{let r=rect(main);toggle_panel(panel,r.left+100,r.bottom,r.bottom);if IsWindowVisible(panel)!=0{click(panel,100,340);}}}
  }}
  if !running{break;}
  if let Some(at)=quit_at{if at.elapsed()>=Duration::from_secs(5)&&!quit_sent&&smoke_phase==0{
   // Explicit Quit remains usable if the renderer has stopped processing WM_CLOSE.
   quit_sent=controller.send(Action::Shutdown).is_ok();
  }if quit_sent&&controller_stopped.load(Ordering::Acquire){show_aux(mini,false);show_aux(panel,false);std::process::exit(0);}}
  let current=frames.load(Ordering::Acquire);
  if view.load(Ordering::Acquire)==View::Restoring as u8{restore_baseline.get_or_insert(current);restoring_since.get_or_insert_with(Instant::now);}else{restore_baseline=None;restoring_since=None;}
  if smoke_phase==3&&restore_baseline.is_some_and(|base|base==current)&&main_visible(main)&&IsWindowVisible(mini)!=0{smoke_saw_unacknowledged=true;}
  if restore_baseline.is_some_and(|base|restored_frame(base,current,main_visible(main))){
   // Two or more observations spanning 100ms avoid dismissing the mini while an earlier Hide is queued.
   let since=restore_visible_since.get_or_insert_with(Instant::now);
   if since.elapsed()>=Duration::from_millis(100){show_aux(mini,false);show_aux(panel,false);view.store(View::Main as u8,Ordering::Release);restore_visible_since=None;PostMessageW(main,WM_NULL,0,0);let _=wake.try_send(());}
  }else{restore_visible_since=None;if view.load(Ordering::Acquire)==View::Restoring as u8&&restore_retry.elapsed()>=Duration::from_secs(2){restore_retry=Instant::now();show_main(main,mini,panel,&wake,&view);}}
  if refresh.elapsed()>=Duration::from_millis(500){
   refresh=Instant::now();if let Ok(s)=snapshot.try_lock(){if let Some(c)=&s.saved_config{latest_config=c.clone();}}
   let new_locale=locale(&latest_config);if new_locale!=current_locale{if let Ok(new)=Catalog::load_portable(&new_locale,&portable,&root){cat=new;current_locale=new_locale;last_count=None;}}
    if config.widget_always_on_top!=latest_config.widget_always_on_top{SetWindowPos(mini,if latest_config.widget_always_on_top{HWND_TOPMOST}else{HWND_NOTOPMOST},0,0,0,0,SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE);}
    config=latest_config.clone();let model_data=snapshot.try_lock().ok().map(|s|(model(&s,&config,&cat),crate::ui_design::state(&s),crate::ui_design::counts(&s)));
   let mut changed=false;if let Some((mut m,state,count))=model_data{if quit_at.is_some(){m.status=cat.get("shell_quitting").into();}else if restoring_since.is_some_and(|at|at.elapsed()>=Duration::from_secs(3)){m.status=cat.get("shell_root_unresponsive").into();}changed=MODEL.with(|x|{let mut old=x.borrow_mut();if *old==m{false}else{*old=m;true}});
    if state!=last_state||last_count!=Some(count){if tray_tx.try_send((state,format!("TunnelDeck · {} MCP · {} {} · {} {}",count.local,count.tunnels,cat.get("widget_tunnels"),count.offline,cat.get("widget_offline")))).is_ok(){last_state=state;last_count=Some(count);}}
   }
   if changed{if IsWindowVisible(mini)!=0{InvalidateRect(mini,null(),0);}if IsWindowVisible(panel)!=0{InvalidateRect(panel,null(),0);}}
  }
  // Real hidden-root regression: native message delivery, captured drag, main recovery and tray panel actions.
  if smoke_phase>0&&smoke_phase<9{
   if smoke_at.elapsed()>Duration::from_secs(45){smoke.store(2,Ordering::Release);smoke_phase=9;show_main(main,mini,panel,&wake,&view);}
   else{match smoke_phase{
    1 if IsWindowVisible(mini)!=0&&IsWindowVisible(main)==0=>{
     let r=rect(mini);let d=dpi(mini);let l=((r.top+px(18,d)) as u16 as isize)<<16|((r.left+px(70,d)) as u16 as isize);
     if SendMessageW(mini,WM_NCHITTEST,0,l)!=HTCLIENT as LRESULT{smoke.store(2,Ordering::Release);smoke_phase=9;show_main(main,mini,panel,&wake,&view);}else{
      if drag_started.is_none(){SendMessageW(mini,WM_LBUTTONDOWN,1,button_point(mini,70,18));drag_started=Some(Instant::now());}
      if drag_started.is_some_and(|at|at.elapsed()>=Duration::from_millis(750)){SendMessageW(mini,WM_MOUSEMOVE,1,button_point(mini,60,28));SendMessageW(mini,WM_LBUTTONUP,0,button_point(mini,70,18));apply_move(mini);let actual=rect(mini);moved=Some([actual.left,actual.top]);if moved==Some([r.left,r.top]){smoke.store(2,Ordering::Release);smoke_phase=9;show_main(main,mini,panel,&wake,&view);}else{smoke_phase=2;}}
     }},
    2 if moved.is_some()&&load_position(&root)==moved=>{
     // A canceled native press must not emit a Main request on a later release.
     let l=button_point(mini,284,24);SendMessageW(mini,WM_LBUTTONDOWN,1,l);SendMessageW(mini,WM_CANCELMODE,0,0);SendMessageW(mini,WM_LBUTTONUP,0,l);
     if EVENTS.with(|q|q.borrow().contains(&Request::Main))||GetCapture()==mini{smoke.store(2,Ordering::Release);smoke_phase=9;show_main(main,mini,panel,&wake,&view);}else{click(mini,284,24);smoke_phase=3;}
    },
    3 if main_visible(main)&&IsWindowVisible(mini)==0=>{let r=rect(main);toggle_panel(panel,r.left+100,r.bottom,r.bottom);smoke_phase=4;},
    4 if IsWindowVisible(panel)!=0=>{click(panel,100,244);smoke_phase=5;},
    5 if IsWindowVisible(mini)!=0&&IsWindowVisible(main)==0=>{let r=rect(mini);toggle_panel(panel,r.left+100,r.bottom,r.bottom);smoke_phase=6;},
    6 if IsWindowVisible(panel)!=0=>{KEY_FOCUS.with(|a|a.set(None));for _ in 0..3{SendMessageW(panel,WM_KEYDOWN,VK_RIGHT as WPARAM,0);}SendMessageW(panel,WM_KEYDOWN,VK_RETURN as WPARAM,0);smoke_phase=7;},
    7 if IsWindowVisible(main)==0&&IsWindowVisible(mini)==0&&IsWindowVisible(panel)==0=>{event(Request::Main);smoke_phase=8;},
    8 if main_visible(main)&&view.load(Ordering::Acquire)==View::Main as u8&&IsWindowVisible(mini)==0=>{smoke_cycles+=1;if smoke_cycles<3{drag_started=None;smoke_phase=1;toggle_mini(main,mini,panel,&wake,&view,saved,config.widget_always_on_top);}else{smoke.store(if smoke_saw_unacknowledged{1}else{2},Ordering::Release);smoke_phase=9;PostMessageW(main,WM_NULL,0,0);let _=wake.try_send(());}},
    _=>{}
   }}
  }
  if smoke_phase>0&&smoke_phase!=reported_phase{reported_phase=smoke_phase;let _=mcp_tunnel_deck::config::atomic_write(&root.join("native-shell-smoke-phase.txt"),smoke_phase.to_string().as_bytes());}
  // Wake immediately for native messages, and poll controller commands at a bounded interval.
  if MsgWaitForMultipleObjectsEx(0,null(),50,QS_ALLINPUT,MWMO_INPUTAVAILABLE)==u32::MAX{std::thread::sleep(Duration::from_millis(50));}
 }
 drop(tray_tx);Ok(())
 }
}
// Explorer's synchronous notification API is isolated from mini input and root rendering.
fn start_tray()->Result<(mpsc::SyncSender<(u8,String)>,Arc<AtomicBool>,Arc<AtomicU64>)>{
 let(tx,rx)=mpsc::sync_channel::<(u8,String)>(1);let(ready_tx,ready_rx)=mpsc::sync_channel(1);
 let alive=Arc::new(AtomicBool::new(false));let flag=alive.clone();let heartbeat=Arc::new(AtomicU64::new(0));let pulse=heartbeat.clone();
 std::thread::Builder::new().name("tunneldeck-tray-host".into()).spawn(move||{
  let result=(||->Result<()>{
   let tray=TrayIconBuilder::new().with_menu_on_left_click(false).with_tooltip("TunnelDeck").with_icon(Icon::from_rgba(crate::ui_design::icon_rgba(0),32,32)?).build()?;
   flag.store(true,Ordering::Release);if ready_tx.send(Ok(())).is_err(){return Ok(());}
   unsafe{loop{pulse.fetch_add(1,Ordering::Release);let mut msg:MSG=std::mem::zeroed();for _ in 0..64{if PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)==0{break;}if msg.message==WM_QUIT{return Ok(());}TranslateMessage(&msg);DispatchMessageW(&msg);}
    match rx.try_recv(){Ok((state,label))=>{if let Ok(icon)=Icon::from_rgba(crate::ui_design::icon_rgba(state),32,32){let _=tray.set_icon(Some(icon));}let _=tray.set_tooltip(Some(label));},Err(mpsc::TryRecvError::Disconnected)=>break,Err(mpsc::TryRecvError::Empty)=>{}}
    if MsgWaitForMultipleObjectsEx(0,null(),50,QS_ALLINPUT,MWMO_INPUTAVAILABLE)==u32::MAX{std::thread::sleep(Duration::from_millis(50));}
   }}Ok(())
  })();flag.store(false,Ordering::Release);if let Err(e)=result{let _=ready_tx.try_send(Err(e));}
 })?;
 ready_rx.recv_timeout(Duration::from_secs(3)).context("Tray host did not initialize")??;Ok((tx,alive,heartbeat))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn restore_requires_new_root_frame_and_visibility(){assert!(!restored_frame(8,8,true));assert!(!restored_frame(8,9,false));assert!(restored_frame(8,9,true));assert!(restored_frame(u64::MAX,0,true));}

 #[test]fn negative_monitor_coordinates_and_hit_regions(){assert_eq!(clamp_axis(-1500,350,-1920,0,12),-1500);assert_eq!(clamp_axis(-2100,350,-1920,0,12),-1908);assert_eq!(hit(MINI,50,20),None);assert_eq!(hit(MINI,284,24),Some(Request::Main));assert_eq!(hit(PANEL,100,244),Some(Request::ToggleMini));assert_eq!(hit(PANEL,100,276),Some(Request::Hide));assert_eq!(hit(PANEL,100,340),Some(Request::Quit));}
 #[test]fn keyboard_focus_wraps_without_leaking_between_surfaces(){assert_eq!(next_focus(MINI,None,false),0);assert_eq!(next_focus(MINI,None,true),2);assert_eq!(next_focus(MINI,Some((MINI,1)),false),2);assert_eq!(next_focus(MINI,Some((MINI,2)),false),0);assert_eq!(next_focus(PANEL,Some((PANEL,0)),true),5);assert_eq!(next_focus(PANEL,Some((MINI,1)),false),0);}
}
