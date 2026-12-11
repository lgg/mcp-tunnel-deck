//! Monochrome shared UI and HomeRun-inspired compact surfaces.
use eframe::egui::{self,Color32,Stroke,CornerRadius,Margin,RichText};
use mcp_tunnel_deck::{controller::Snapshot,supervisor::State,gate::Gate,i18n::Catalog};
pub fn style(ctx:&egui::Context,dark:bool){
 ctx.set_theme(if dark{egui::ThemePreference::Dark}else{egui::ThemePreference::Light});
 let mut s=(*ctx.style()).clone();let mut v=if dark{egui::Visuals::dark()}else{egui::Visuals::light()};
 let gray=|d,l|Color32::from_gray(if dark{d}else{l});
 v.panel_fill=gray(18,250);v.window_fill=gray(26,255);v.extreme_bg_color=gray(30,245);v.faint_bg_color=gray(26,242);v.code_bg_color=gray(30,240);
 v.override_text_color=None;v.warn_fg_color=gray(210,55);v.error_fg_color=gray(235,20);v.hyperlink_color=gray(220,35);v.selection.bg_fill=gray(56,212);v.selection.stroke=Stroke::new(1_f32,gray(235,25));
 for (w,fill,border) in [(&mut v.widgets.noninteractive,12,35),(&mut v.widgets.inactive,22,48),(&mut v.widgets.hovered,35,75),(&mut v.widgets.active,50,100),(&mut v.widgets.open,28,65)]{
  w.bg_fill=gray(fill,245);w.weak_bg_fill=gray(fill,245);w.bg_stroke=Stroke::new(1_f32,gray(border,212));w.fg_stroke=Stroke::new(1_f32,gray(224,40));w.corner_radius=CornerRadius::same(7);w.expansion=0.;
 }
 v.window_corner_radius=CornerRadius::same(12);v.menu_corner_radius=CornerRadius::same(9);
 s.visuals=v;s.spacing.item_spacing=egui::vec2(10.,10.);s.spacing.button_padding=egui::vec2(14.,8.);s.spacing.interact_size=egui::vec2(40.,36.);s.spacing.text_edit_width=400.;s.spacing.combo_width=260.;s.spacing.window_margin=Margin::same(16);s.spacing.menu_margin=Margin::same(8);s.spacing.indent=14.;s.spacing.icon_width=18.;s.spacing.icon_spacing=8.;
 s.text_styles.insert(egui::TextStyle::Heading,egui::FontId::proportional(26.));s.text_styles.insert(egui::TextStyle::Body,egui::FontId::proportional(15.));s.text_styles.insert(egui::TextStyle::Button,egui::FontId::proportional(14.));s.text_styles.insert(egui::TextStyle::Small,egui::FontId::proportional(12.));
 ctx.set_style(s);
}
pub fn primary(ui:&egui::Ui,label:&str)->egui::Button<'static>{let dark=ui.visuals().dark_mode;egui::Button::new(RichText::new(label.to_owned()).strong().color(if dark{Color32::BLACK}else{Color32::WHITE})).fill(if dark{Color32::from_gray(235)}else{Color32::from_gray(28)}).stroke(Stroke::NONE).corner_radius(8)}
pub fn navigation(ui:&mut egui::Ui,label:&str,selected:bool)->egui::Response{
 let dark=ui.visuals().dark_mode;let fg=Color32::from_gray(if selected{if dark{245}else{20}}else if dark{180}else{65});
 ui.scope(|ui|{
  let v=ui.visuals_mut();v.widgets.inactive.weak_bg_fill=Color32::TRANSPARENT;v.widgets.inactive.bg_stroke=Stroke::NONE;v.widgets.hovered.weak_bg_fill=Color32::from_gray(if dark{22}else{230});v.widgets.hovered.bg_stroke=Stroke::NONE;v.widgets.active.weak_bg_fill=Color32::from_gray(if dark{38}else{210});v.widgets.active.bg_stroke=Stroke::NONE;
  v.selection.bg_fill=Color32::from_gray(if dark{30}else{223});v.selection.stroke=Stroke::NONE;
  ui.with_layout(egui::Layout::top_down(egui::Align::Min),|ui|ui.add_sized([ui.available_width(),38.],egui::Button::new(RichText::new(label).color(fg).size(14.)).selected(selected).corner_radius(8))).inner
 }).inner
}
pub fn metrics(ui:&mut egui::Ui,s:&Snapshot,catalog:&Catalog){
 let c=counts(s);let values=[(c.local,"widget_local"),(c.tunnels,"widget_tunnels"),(c.waiting,"widget_waiting"),(c.offline,"widget_offline")];
 let cols=if ui.available_width()>=540.{4}else{2};
 for row in values.chunks(cols){ui.columns(row.len(),|uis|{for (ui,(n,key)) in uis.iter_mut().zip(row.iter()){
  let dark=ui.visuals().dark_mode;egui::Frame::new().fill(Color32::from_gray(if dark{26}else{255})).stroke(Stroke::new(1_f32,Color32::from_gray(if dark{34}else{220}))).corner_radius(10).inner_margin(Margin::same(12)).show(ui,|ui|{
   ui.set_min_width(ui.available_width());ui.label(RichText::new(n.to_string()).size(24.).strong());ui.small(catalog.get(key));
  });
 }});ui.add_space(4.);}
}
pub fn section(ui:&mut egui::Ui,title:&str,hint:&str,body:impl FnOnce(&mut egui::Ui)){
 ui.add_space(12.);
 let fill=if ui.visuals().dark_mode{Color32::from_gray(24)}else{Color32::WHITE};
 egui::Frame::new().fill(fill).stroke(Stroke::new(1_f32,ui.visuals().widgets.noninteractive.bg_stroke.color)).corner_radius(12).inner_margin(Margin::same(16)).show(ui,|ui|{
  ui.set_width(ui.available_width());ui.label(RichText::new(title).size(18.).strong());if !hint.is_empty(){ui.add(egui::Label::new(RichText::new(hint).size(13.).color(ui.visuals().weak_text_color())).wrap());}
  ui.add_space(10.);body(ui);
 });
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Counts{pub local:usize,pub tunnels:usize,pub waiting:usize,pub offline:usize,pub total:usize}
pub fn counts(s:&Snapshot)->Counts{
 let mut c=Counts::default();for e in &s.entries{c.total+=1;if e.provider.is_some(){if e.tunnel_ready==Some(true){c.tunnels+=1;}else if e.desired&&matches!(e.state,State::WaitingForIp|State::WaitingForDependency|State::Backoff|State::Running){c.waiting+=1;}else{c.offline+=1;}}else if e.reachable==Some(true){c.local+=1;}else if e.reachable.is_none(){c.waiting+=1;}else if e.desired&&matches!(e.state,State::WaitingForIp|State::WaitingForDependency|State::Backoff|State::Running){c.waiting+=1;}else{c.offline+=1;}}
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
#[cfg(test)]mod tests{use super::*;#[test]fn empty_summary_is_zero(){assert_eq!(counts(&Snapshot::default()),Counts::default());assert_eq!(icon_rgba(1).len(),4096);assert_ne!(icon_rgba(1),icon_rgba(2));}}

#[cfg(test)]#[test]fn localized_metric_and_navigation_layout_fits_minimum_width(){
 let ctx=egui::Context::default();
 for locale in ["en","ru"]{
  let cat=Catalog::builtin(locale).unwrap();
  for dark in [true,false]{
   style(&ctx,dark);let raw=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(640.,460.))),..Default::default()};
   let _=ctx.run(raw,|ctx|{
    egui::SidePanel::left("test-nav").exact_width(180.).show(ctx,|ui|{
     for key in ["overview","profiles","discovery","recommended","sessions","settings","relay","diagnostics","updates"]{let rect=navigation(ui,cat.get(key),false).rect;assert!(rect.width()<=200.&&rect.height()<=60.);}
    });
    egui::CentralPanel::default().show(ctx,|ui|{metrics(ui,&Snapshot::default(),&cat);assert!(ui.min_rect().right()<=640.);});
   });
  }
 }
}
