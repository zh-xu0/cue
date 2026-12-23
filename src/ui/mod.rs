//! The window.
pub mod dialogs;
pub mod panels;
pub mod preview;
pub mod timeline;

use crate::app::{App, Dialog};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, RichText, Stroke};

/// Catppuccin Macchiato (https://catppuccin.com), MIT, Copyright (c) 2021 Catppuccin.
mod macchiato {
    use eframe::egui::Color32;
    pub const PINK: Color32 = Color32::from_rgb(0xf5, 0xbd, 0xe6);
    pub const PEACH: Color32 = Color32::from_rgb(0xf5, 0xa9, 0x7f);
    pub const TEXT: Color32 = Color32::from_rgb(0xca, 0xd3, 0xf5);
    pub const SUBTEXT0: Color32 = Color32::from_rgb(0xa5, 0xad, 0xcb);
    pub const SURFACE2: Color32 = Color32::from_rgb(0x5b, 0x60, 0x78);
    pub const SURFACE1: Color32 = Color32::from_rgb(0x49, 0x4d, 0x64);
    pub const SURFACE0: Color32 = Color32::from_rgb(0x36, 0x3a, 0x4f);
    pub const BASE: Color32 = Color32::from_rgb(0x24, 0x27, 0x3a);
    pub const CRUST: Color32 = Color32::from_rgb(0x18, 0x19, 0x26);
}

pub const ACCENT: Color32 = macchiato::PINK;
pub const INK: Color32 = macchiato::CRUST;
pub const PANEL: Color32 = macchiato::BASE;
pub const RAISED: Color32 = macchiato::SURFACE0;
pub const TEXT: Color32 = macchiato::TEXT;
pub const MUTED: Color32 = macchiato::SUBTEXT0;
pub const WARN: Color32 = macchiato::PEACH;
/// Pink at a quarter strength over the panel colour, behind selected things.
const PICKED: Color32 = Color32::from_rgb(0x58, 0x4d, 0x65);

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
        v.faint_bg_color = macchiato::SURFACE0;
        v.window_stroke = Stroke::new(1.0, macchiato::SURFACE1);
        v.selection.bg_fill = PICKED;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = WARN;
        v.widgets.noninteractive.fg_stroke.color = TEXT;
        v.widgets.noninteractive.bg_stroke.color = macchiato::SURFACE0;
        for (w, fill) in [
            (&mut v.widgets.inactive, macchiato::SURFACE0),
            (&mut v.widgets.hovered, macchiato::SURFACE1),
            (&mut v.widgets.active, macchiato::SURFACE2),
            (&mut v.widgets.open, macchiato::SURFACE1),
        ] {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.fg_stroke.color = TEXT;
        }
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
        v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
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
        ui.add_space(22.0);
        if ui.link("Credits and licences").clicked() {
            app.dialog = Some(Dialog::Credits);
        }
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
            if ui.add_enabled(!locked && app.tap.is_none(), egui::Button::new("Credits")).clicked() {
                app.stop();
                app.dialog = Some(Dialog::Credits);
            }
            ui.add(egui::Label::new(RichText::new(&app.message).color(MUTED)).truncate());
        });
    });
}
