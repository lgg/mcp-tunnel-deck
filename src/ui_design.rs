//! Monochrome shared UI and HomeRun-inspired compact surfaces.
use eframe::egui::{self,Color32,Stroke,CornerRadius,Margin,RichText};
use mcp_tunnel_deck::{controller::Snapshot,supervisor::State,gate::Gate,i18n::Catalog};
pub fn style(ctx:&egui::Context,dark:bool){
 let mut s=(*ctx.style()).clone();let mut v=if dark{egui::Visuals::dark()}else{egui::Visuals::light()};
 let gray=|d,l|Color32::from_gray(if dark{d}else{l});
 v.panel_fill=gray(0,250);v.window_fill=gray(12,255);v.extreme_bg_color=gray(22,245);v.faint_bg_color=gray(12,242);v.code_bg_color=gray(22,240);
 v.override_text_color=None;v.warn_fg_color=gray(210,55);v.error_fg_color=gray(235,20);v.hyperlink_color=gray(220,35);v.selection.bg_fill=gray(56,212);v.selection.stroke=Stroke::new(1_f32,gray(235,25));
 for (w,fill,border) in [(&mut v.widgets.noninteractive,12,35),(&mut v.widgets.inactive,22,48),(&mut v.widgets.hovered,35,75),(&mut v.widgets.active,50,100),(&mut v.widgets.open,28,65)]{
  w.bg_fill=gray(fill,245);w.weak_bg_fill=gray(fill,245);w.bg_stroke=Stroke::new(1_f32,gray(border,212));w.fg_stroke=Stroke::new(1_f32,gray(224,40));w.corner_radius=CornerRadius::same(7);w.expansion=0.;
 }
 v.window_corner_radius=CornerRadius::same(12);v.menu_corner_radius=CornerRadius::same(9);
 s.visuals=v;s.spacing.item_spacing=egui::vec2(10.,9.);s.spacing.button_padding=egui::vec2(12.,7.);s.spacing.interact_size=egui::vec2(40.,32.);s.spacing.text_edit_width=400.;s.spacing.combo_width=220.;
 s.text_styles.insert(egui::TextStyle::Heading,egui::FontId::proportional(24.));s.text_styles.insert(egui::TextStyle::Body,egui::FontId::proportional(14.));s.text_styles.insert(egui::TextStyle::Button,egui::FontId::proportional(14.));s.text_styles.insert(egui::TextStyle::Small,egui::FontId::proportional(12.));
 ctx.set_style(s);
}
pub fn section(ui:&mut egui::Ui,title:&str,hint:&str,body:impl FnOnce(&mut egui::Ui)){
 ui.add_space(8.);
 let fill=if ui.visuals().dark_mode{Color32::from_gray(11)}else{Color32::WHITE};
 egui::Frame::new().fill(fill).stroke(Stroke::new(1_f32,ui.visuals().widgets.noninteractive.bg_stroke.color)).corner_radius(12).inner_margin(Margin::same(16)).show(ui,|ui|{
  ui.set_width(ui.available_width());ui.label(RichText::new(title).size(17.).strong());if !hint.is_empty(){ui.small(hint);}
  ui.add_space(7.);body(ui);
 });
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Counts{pub local:usize,pub tunnels:usize,pub waiting:usize,pub offline:usize,pub total:usize}
pub fn counts(s:&Snapshot)->Counts{
 let mut c=Counts::default();for e in &s.entries{c.total+=1;if e.provider.is_some(){if e.tunnel_ready==Some(true){c.tunnels+=1;}else if e.desired&&matches!(e.state,State::WaitingForIp|State::WaitingForDependency|State::Backoff|State::Running){c.waiting+=1;}else{c.offline+=1;}}else if e.reachable==Some(true){c.local+=1;}else if e.desired&&matches!(e.state,State::WaitingForIp|State::WaitingForDependency|State::Backoff|State::Running){c.waiting+=1;}else{c.offline+=1;}}
 c
}
pub fn state(s:&Snapshot)->u8{if s.entries.iter().any(|e|e.state==State::Failed)||matches!(s.gate,Gate::Mismatch(_)|Gate::Unavailable){2}else if counts(s).local+counts(s).tunnels>0{1}else{0}}
pub fn icon_rgba(state:u8)->Vec<u8>{
 let mut out=vec![0;32*32*4];for y in 0..32{for x in 0..32{let i=(y*32+x)*4;
 let edge=(6..26).contains(&x)&&(7..25).contains(&y)&&((6..9).contains(&x)||(23..26).contains(&x)||(7..10).contains(&y)||(22..25).contains(&y));
 let link=(10..22).contains(&x)&&(14..18).contains(&y);
 let dot=(x as i32-25).pow(2)+(y as i32-6).pow(2)<=9;
 if edge||link||dot{let v=if dot{match state{1=>255,2=>115,_=>170}}else if state==0{160}else{235};out[i..i+4].copy_from_slice(&[v,v,v,255]);}
 }}out
}
pub fn compact_frame(dark:bool)->egui::Frame{egui::Frame::new().fill(if dark{Color32::from_rgba_unmultiplied(0,0,0,224)}else{Color32::from_rgba_unmultiplied(255,255,255,234)}).stroke(Stroke::new(1_f32,Color32::from_gray(if dark{65}else{198}))).corner_radius(12).inner_margin(Margin::same(12))}
pub fn summary(ui:&mut egui::Ui,s:&Snapshot,catalog:&Catalog){
 let c=counts(s);
 ui.horizontal_wrapped(|ui|{
  for (n,key) in [(c.local,"widget_local"),(c.tunnels,"widget_tunnels"),(c.waiting,"widget_waiting"),(c.offline,"widget_offline")]{ui.label(RichText::new(format!("{n} {}",catalog.get(key))).size(12.));}
 });
}
#[cfg(windows)]
pub fn anchor(physical:[f64;2],width:f32,height:f32,above:bool)->egui::Pos2{
 use windows_sys::Win32::{Foundation::POINT,Graphics::Gdi::{MonitorFromPoint,GetMonitorInfoW,MONITORINFO,MONITOR_DEFAULTTONEAREST},UI::HiDpi::{GetDpiForMonitor,MDT_EFFECTIVE_DPI}};
 unsafe{
  let point=POINT{x:physical[0].round() as i32,y:physical[1].round() as i32};
  let monitor=MonitorFromPoint(point,MONITOR_DEFAULTTONEAREST);
  let mut info:MONITORINFO=std::mem::zeroed();info.cbSize=std::mem::size_of::<MONITORINFO>() as u32;
  let mut dx=96;let mut dy=96;let _=GetDpiForMonitor(monitor,MDT_EFFECTIVE_DPI,&mut dx,&mut dy);let scale=(dx as f32/96.).max(1.);
  if GetMonitorInfoW(monitor,&mut info)!=0{
   let area=info.rcWork;let l=area.left as f32/scale;let r=area.right as f32/scale;let t=area.top as f32/scale;let b=area.bottom as f32/scale;
   let x=(physical[0] as f32/scale-width/2.).clamp(l+8.,(r-width-8.).max(l+8.));
   let wanted=if above{physical[1] as f32/scale-height-8.}else{physical[1] as f32/scale+8.};
   let y=wanted.clamp(t+8.,(b-height-8.).max(t+8.));return egui::pos2(x,y);
  }
  egui::pos2(physical[0] as f32/scale,physical[1] as f32/scale)
 }
}
#[cfg(not(windows))]
pub fn anchor(physical:[f64;2],_:f32,_:f32,_:bool)->egui::Pos2{egui::pos2(physical[0] as f32,physical[1] as f32)}
#[cfg(test)]mod tests{use super::*;#[test]fn empty_summary_is_zero(){assert_eq!(counts(&Snapshot::default()),Counts::default());assert_eq!(icon_rgba(1).len(),4096);assert_ne!(icon_rgba(1),icon_rgba(2));}}

#[cfg(windows)]
pub fn widget_anchor(saved:Option<egui::Pos2>)->egui::Pos2{
 use windows_sys::Win32::{Foundation::POINT,Graphics::Gdi::{MonitorFromPoint,GetMonitorInfoW,MONITORINFO,MONITOR_DEFAULTTONULL,MONITOR_DEFAULTTOPRIMARY},UI::HiDpi::{GetDpiForMonitor,MDT_EFFECTIVE_DPI}};
 unsafe{
  let point=saved.map(|p|POINT{x:p.x.round() as i32,y:p.y.round() as i32}).unwrap_or(POINT{x:0,y:0});
  let mut monitor=MonitorFromPoint(point,MONITOR_DEFAULTTONULL);
  let usable=saved.is_some()&&!monitor.is_null();
  if !usable{monitor=MonitorFromPoint(POINT{x:0,y:0},MONITOR_DEFAULTTOPRIMARY);}
  let mut info:MONITORINFO=std::mem::zeroed();info.cbSize=std::mem::size_of::<MONITORINFO>() as u32;
  let mut dx=96;let mut dy=96;let _=GetDpiForMonitor(monitor,MDT_EFFECTIVE_DPI,&mut dx,&mut dy);let scale=(dx as f32/96.).max(1.);
  if GetMonitorInfoW(monitor,&mut info)!=0{
   let r=info.rcWork;let min_x=r.left as f32/scale+12.;let min_y=r.top as f32/scale+12.;
   let max_x=(r.right as f32/scale-322.).max(min_x);let max_y=(r.bottom as f32/scale-118.).max(min_y);
   return if usable{egui::pos2((point.x as f32/scale).clamp(min_x,max_x),(point.y as f32/scale).clamp(min_y,max_y))}else{egui::pos2(max_x,min_y)};
  }
  egui::pos2(20.,20.)
 }
}
#[cfg(not(windows))]
pub fn widget_anchor(saved:Option<egui::Pos2>)->egui::Pos2{saved.unwrap_or(egui::pos2(20.,20.))}
