//! The window.
pub mod dialogs;
pub mod panels;
pub mod preview;
pub mod timeline;

use crate::app::{App, Dialog};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, RichText, Stroke};

pub const ACCENT: Color32 = Color32::from_rgb(255, 207, 51);
pub const INK: Color32 = Color32::from_rgb(20, 20, 23);
pub const PANEL: Color32 = Color32::from_rgb(29, 29, 33);
pub const RAISED: Color32 = Color32::from_rgb(44, 44, 50);
pub const TEXT: Color32 = Color32::from_rgb(228, 228, 232);
pub const MUTED: Color32 = Color32::from_rgb(152, 152, 162);
pub const WARN: Color32 = Color32::from_rgb(255, 160, 90);

pub fn clock(t: f64) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let anton = egui::FontData::from_static(include_bytes!("../../assets/Anton-Regular.ttf"));
    fonts.font_data.insert("anton".into(), anton.into());
    fonts.families.insert(FontFamily::Name("title".into()), vec!["anton".into()]);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = INK;
        v.window_stroke = Stroke::new(1.0, Color32::from_rgb(62, 62, 70));
        v.selection.bg_fill = Color32::from_rgb(92, 76, 22);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.widgets.noninteractive.fg_stroke.color = TEXT;
        v.widgets.noninteractive.bg_stroke.color = Color32::from_rgb(50, 50, 57);
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.inactive.fg_stroke.color = TEXT;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(5);
        }
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.interact_size.y = 26.0;
    });
}

pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(15.0).strong());
}

pub fn note(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text).color(MUTED).size(12.5)).wrap());
}

pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(INK).strong()).fill(ACCENT)
}

pub fn draw(app: &mut App, root: &mut egui::Ui) {
    if app.info.is_none() {
        egui::CentralPanel::default().show(root, |ui| welcome(app, ui));
    } else {
        let locked = app.exporting() || app.listener.is_some();
        egui::Panel::top("bar").exact_size(48.0).show(root, |ui| top_bar(app, ui, locked));
        egui::Panel::bottom("timeline").exact_size(timeline::height(app)).show(root, |ui| {
            ui.add_enabled_ui(!locked, |ui| timeline::show(app, ui));
        });
        egui::Panel::left("captions").default_size(300.0).show(root, |ui| {
            ui.add_enabled_ui(!locked && app.tap.is_none(), |ui| panels::captions(app, ui));
        });
        egui::Panel::right("inspector").default_size(300.0).show(root, |ui| {
            ui.add_enabled_ui(!locked && app.tap.is_none(), |ui| panels::inspector(app, ui));
        });
        let frame = egui::Frame::new().fill(INK).inner_margin(12);
        egui::CentralPanel::default().frame(frame).show(root, |ui| {
            if app.tap.is_some() {
                egui::Panel::bottom("tap").show(ui, |ui| panels::tap(app, ui));
            }
            preview::show(app, ui, !locked);
        });
    }
    dialogs::show(app, root);
}

fn title(ui: &mut egui::Ui, size: f32) {
    ui.label(RichText::new("CUE").font(FontId::new(size, FontFamily::Name("title".into()))).color(ACCENT));
}

fn welcome(app: &mut App, ui: &mut egui::Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(20.0));
        title(ui, 84.0);
        ui.label(RichText::new("Captioning Utility Engine").color(MUTED));
        ui.add_space(26.0);
        if ui.add(primary("Open a video").min_size(egui::vec2(190.0, 40.0))).clicked() {
            app.pick_video();
        }
        ui.add_space(6.0);
        note(ui, "or drop a video here. You will add the transcript next.");
    });
}

fn top_bar(app: &mut App, ui: &mut egui::Ui, locked: bool) {
    ui.horizontal_centered(|ui| {
        title(ui, 24.0);
        ui.add_space(6.0);
        ui.add_enabled_ui(!locked && app.tap.is_none(), |ui| {
            if ui.button("Open video").clicked() {
                app.pick_video();
            }
            if ui.button("Transcript").on_hover_text("Paste or open who said what").clicked() {
                app.stop();
                app.dialog = Some(Dialog::Transcript);
            }
            let left = app.doc.untimed();
            let label = if left > 0 { format!("Timing ({left} to do)") } else { "Timing".into() };
            if ui.add_enabled(!app.doc.captions.is_empty(), egui::Button::new(label)).clicked() {
                app.stop();
                app.dialog = Some(Dialog::Timing);
            }
            ui.separator();
            if ui.add_enabled(app.history.can_undo(), egui::Button::new("Undo")).on_hover_text("Ctrl+Z").clicked() {
                app.undo(false);
            }
            if ui.add_enabled(app.history.can_redo(), egui::Button::new("Redo")).on_hover_text("Ctrl+Shift+Z").clicked() {
                app.undo(true);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let ready = !locked && app.tap.is_none() && app.doc.captions.iter().any(|c| c.span().is_some());
            if ui.add_enabled(ready, primary("Export")).clicked() {
                app.stop();
                app.job = None;
                app.check_nvenc();
                app.dialog = Some(Dialog::Export);
            }
            ui.add(egui::Label::new(RichText::new(&app.message).color(MUTED)).truncate());
        });
    });
}
