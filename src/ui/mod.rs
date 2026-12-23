//! The window.
pub mod dialogs;
pub mod panels;
pub mod preview;
pub mod timeline;

use crate::app::{App, Dialog};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, RichText, Stroke};

/// The colours of one theme, by what they are used for.
struct Colours {
    panel: Color32,
    /// The deepest background: around the video, text boxes, the timeline.
    ink: Color32,
    raised: Color32,
    hover: Color32,
    press: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    /// The accent and warning colours, dark enough to read as small text.
    accent_text: Color32,
    warn: Color32,
    /// Behind selected things.
    picked: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

// Both themes are from Catppuccin (https://catppuccin.com), MIT, Copyright (c)
// 2021 Catppuccin. Values marked "mix" blend two of its colours.
const MACCHIATO: Colours = Colours {
    panel: hex(0x24273a),       // base
    ink: hex(0x181926),         // crust
    raised: hex(0x363a4f),      // surface0
    hover: hex(0x494d64),       // surface1
    press: hex(0x5b6078),       // surface2
    text: hex(0xcad3f5),        // text
    muted: hex(0xa5adcb),       // subtext0
    accent: hex(0xf5bde6),      // pink
    accent_text: hex(0xf5bde6), // pink
    warn: hex(0xf5a97f),        // peach
    picked: hex(0x584d65),      // mix: pink and base
};
const LATTE: Colours = Colours {
    panel: hex(0xeff1f5),       // base
    ink: hex(0xdce0e8),         // crust
    raised: hex(0xccd0da),      // surface0
    hover: hex(0xbcc0cc),       // surface1
    press: hex(0xacb0be),       // surface2
    text: hex(0x4c4f69),        // text
    muted: hex(0x5c5f77),       // subtext1
    accent: hex(0xea76cb),      // pink
    accent_text: hex(0x8b5f90), // mix: pink and text
    warn: hex(0x935743),        // mix: peach and text
    picked: hex(0xeecce8),      // mix: pink and base
};
/// Text on top of the accent or a speaker's colour, in both themes.
pub const ON_ACCENT: Color32 = MACCHIATO.ink;

thread_local! {
    static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn colours() -> &'static Colours {
    if is_light() { &LATTE } else { &MACCHIATO }
}
pub fn is_light() -> bool {
    LIGHT.get()
}
pub fn accent() -> Color32 {
    colours().accent
}
pub fn accent_text() -> Color32 {
    colours().accent_text
}
pub fn ink() -> Color32 {
    colours().ink
}
pub fn panel() -> Color32 {
    colours().panel
}
pub fn raised() -> Color32 {
    colours().raised
}
pub fn text() -> Color32 {
    colours().text
}
pub fn muted() -> Color32 {
    colours().muted
}
pub fn warn() -> Color32 {
    colours().warn
}

/// A speaker's name. White or neon names would vanish on the light theme, so
/// there the colour is shown beside the name instead.
pub fn name_colour(c: [u8; 3]) -> Color32 {
    if is_light() { text() } else { rgb(c) }
}

/// Edge for patches of speaker colour, so white shows up on the light theme.
pub fn edge() -> Stroke {
    if is_light() { Stroke::new(1.0, colours().press) } else { Stroke::NONE }
}

pub fn clock(t: f64) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let anton = egui::FontData::from_static(include_bytes!("../../assets/Anton-Regular.ttf"));
    fonts.font_data.insert("anton".into(), anton.into());
    fonts.families.insert(FontFamily::Name("title".into()), vec!["anton".into()]);
    ctx.set_fonts(fonts);
}

pub fn theme(ctx: &egui::Context, light: bool) {
    LIGHT.set(light);
    let c = colours();
    let which = if light { egui::Theme::Light } else { egui::Theme::Dark };
    ctx.set_theme(which);
    ctx.style_mut_of(which, |s| {
        let v = &mut s.visuals;
        v.panel_fill = c.panel;
        v.window_fill = c.panel;
        v.extreme_bg_color = c.ink;
        v.faint_bg_color = c.raised;
        v.window_stroke = Stroke::new(1.0, c.hover);
        v.selection.bg_fill = c.picked;
        v.selection.stroke = Stroke::new(1.0, c.accent_text);
        v.hyperlink_color = c.accent_text;
        v.warn_fg_color = c.warn;
        v.widgets.noninteractive.fg_stroke.color = c.text;
        v.widgets.noninteractive.bg_stroke.color = c.raised;
        for (w, fill) in [
            (&mut v.widgets.inactive, c.raised),
            (&mut v.widgets.hovered, c.hover),
            (&mut v.widgets.active, c.press),
            (&mut v.widgets.open, c.hover),
        ] {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.fg_stroke.color = c.text;
            w.corner_radius = CornerRadius::same(5);
        }
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, c.accent);
        v.widgets.active.bg_stroke = Stroke::new(1.0, c.accent);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.interact_size.y = 26.0;
    });
}

fn theme_button(app: &mut App, ui: &mut egui::Ui) {
    let (label, tip) = if app.light { ("Dark", "Catppuccin Macchiato") } else { ("Light", "Catppuccin Latte") };
    if ui.button(label).on_hover_text(format!("Switch to {tip}")).clicked() {
        app.set_light(!app.light);
    }
}

pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(15.0).strong());
}

pub fn note(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text).color(muted()).size(12.5)).wrap());
}

pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(ON_ACCENT).strong()).fill(accent())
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
        let frame = egui::Frame::new().fill(ink()).inner_margin(12);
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
    ui.label(RichText::new("CUE").font(FontId::new(size, FontFamily::Name("title".into()))).color(accent()));
}

fn welcome(app: &mut App, ui: &mut egui::Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(20.0));
        title(ui, 84.0);
        ui.label(RichText::new("Captioning Utility Engine").color(muted()));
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
        ui.add_space(10.0);
        theme_button(app, ui);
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
            theme_button(app, ui);
            let keys = ui.add_enabled(!locked && app.tap.is_none(), egui::Button::new("Shortcuts"));
            if keys.on_hover_text("See every keyboard shortcut (F1)").clicked() {
                app.stop();
                app.dialog = Some(Dialog::Shortcuts);
            }
            if ui.add_enabled(!locked && app.tap.is_none(), egui::Button::new("Credits")).clicked() {
                app.stop();
                app.dialog = Some(Dialog::Credits);
            }
            ui.add(egui::Label::new(RichText::new(&app.message).color(muted())).truncate());
        });
    });
}
