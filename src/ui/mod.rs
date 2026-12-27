//! The window.
pub mod dialogs;
pub mod effect_list;
pub mod font_list;
pub mod icons;
pub mod panels;
pub mod preview;
pub mod timeline;
pub mod typing;
pub mod widgets;

use crate::app::{App, Dialog};
use crate::censor::Level;
use crate::update::{self, State};
use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id, Rect, RichText, Sense, Stroke, TextStyle};
use icons::Icon;
pub use widgets::*;

/// The colours of one theme, by what they are used for.
struct Colours {
    /// Behind everything.
    back: Color32,
    panel: Color32,
    /// A group of controls on a panel, and its outline.
    card: Color32,
    line: Color32,
    /// The deepest background: around the video, text boxes, the timeline.
    ink: Color32,
    raised: Color32,
    hover: Color32,
    press: Color32,
    /// The empty part of a slider, and the edge of a switch that is off.
    rail: Color32,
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
    back: hex(0x1a1b29),        // mix: mantle and crust
    panel: hex(0x24273a),       // base
    card: hex(0x2c2f44),        // mix: base and surface0
    line: hex(0x3a3e54),        // mix: surface0 and surface1
    ink: hex(0x181926),         // crust
    raised: hex(0x363a4f),      // surface0
    hover: hex(0x494d64),       // surface1
    press: hex(0x5b6078),       // surface2
    rail: hex(0x777d98),        // mix: overlay0 and overlay1
    text: hex(0xcad3f5),        // text
    muted: hex(0xa5adcb),       // subtext0
    accent: hex(0xf5bde6),      // pink
    accent_text: hex(0xf5bde6), // pink
    warn: hex(0xf5a97f),        // peach
    picked: hex(0x433e54),      // mix: pink and base
};
const LATTE: Colours = Colours {
    back: hex(0xdfe2ea),        // mix: mantle and crust
    panel: hex(0xeff1f5),       // base
    card: hex(0xf8f9fb),        // mix: base and white
    line: hex(0xbcc0cc),        // surface1
    ink: hex(0xdce0e8),         // crust
    raised: hex(0xccd0da),      // surface0
    hover: hex(0xbcc0cc),       // surface1
    press: hex(0xc4c8d3),       // mix: surface0 and surface1
    rail: hex(0x84879a),        // mix: overlay1 and overlay2
    text: hex(0x4c4f69),        // text
    muted: hex(0x5c5f77),       // subtext1
    accent: hex(0xea76cb),      // pink
    accent_text: hex(0x7a4a80), // mix: pink and text
    warn: hex(0x824a3a),        // mix: peach and text
    picked: hex(0xeed8ed),      // mix: pink and base
};
/// Text on top of the accent or a speaker's colour, in both themes.
pub const ON_ACCENT: Color32 = MACCHIATO.ink;

thread_local! {
    static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn colours() -> &'static Colours {
    if is_light() {
        &LATTE
    } else {
        &MACCHIATO
    }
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
/// For thin lines that must be seen: the accent, or a darker one on white.
pub fn mark() -> Color32 {
    if is_light() {
        accent_text()
    } else {
        accent()
    }
}
pub fn ink() -> Color32 {
    colours().ink
}
pub fn panel() -> Color32 {
    colours().panel
}
pub fn card_fill() -> Color32 {
    colours().card
}
pub fn line() -> Color32 {
    colours().line
}
pub fn hover() -> Color32 {
    colours().hover
}
pub fn picked() -> Color32 {
    colours().picked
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
    if is_light() {
        return text();
    }
    // Deep colours, such as red, are lightened until they can be read.
    let bright = |t: f32| rgb(c.map(|v| (v as f32 + (255.0 - v as f32) * t) as u8));
    (0..=10).map(|i| bright(i as f32 / 10.0)).find(|b| contrast(*b, card_fill()) >= 4.5).unwrap_or(Color32::WHITE)
}

/// How well two colours stand apart, from 1 to 21. Small text needs 4.5.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// Edge for patches of speaker colour, so that white shows up on the light
/// theme, and black on the dark one.
pub fn edge(c: [u8; 3]) -> Stroke {
    let lost = [panel(), ink()].iter().any(|back| contrast(rgb(c), *back) < 1.6);
    if is_light() {
        Stroke::new(1.0, Color32::from_rgb(0x6c, 0x6f, 0x85))
    } else if lost {
        Stroke::new(1.0, colours().rail)
    } else {
        Stroke::NONE
    }
}

pub fn clock(t: f64) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

/// The same without the hundredths, for lengths.
pub fn short_clock(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // Kept as spares, for symbols that Noto Sans does not have.
    let mut spare = fonts.families[&FontFamily::Proportional].clone();
    spare.insert(0, "emoji".into());
    fonts.font_data.insert("emoji".into(), egui::FontData::from_static(crate::emoji::DATA).into());
    let title = FontFamily::Name("title".into());
    for (name, data, family) in [
        ("noto", &include_bytes!("../../assets/NotoSans-Medium.ttf")[..], FontFamily::Proportional),
        ("noto-bold", &include_bytes!("../../assets/NotoSans-Bold.ttf")[..], bold_family()),
        ("anton", &include_bytes!("../../assets/Anton-Regular.ttf")[..], title),
    ] {
        fonts.font_data.insert(name.into(), egui::FontData::from_static(data).into());
        fonts.families.insert(family, [vec![name.to_string()], spare.clone()].concat());
    }
    // All digits of Noto Sans are equally wide, so times do not jump about.
    fonts.families.insert(FontFamily::Monospace, [vec!["noto".to_string()], spare].concat());
    ctx.set_fonts(fonts);
}

fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, bold_family()))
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
        v.weak_text_color = Some(c.muted);
        v.widgets.noninteractive.fg_stroke.color = c.text;
        v.widgets.noninteractive.bg_stroke.color = c.raised;
        for (w, fill) in
            [(&mut v.widgets.inactive, c.raised), (&mut v.widgets.hovered, c.hover), (&mut v.widgets.active, c.press), (&mut v.widgets.open, c.hover)]
        {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.fg_stroke.color = c.text;
            w.corner_radius = CornerRadius::same(10);
        }
        // Where the keyboard is.
        v.widgets.active.bg_stroke = Stroke::new(2.0, c.text);
        // Ticks and slider rails, which must show up on a card too.
        v.widgets.inactive.bg_fill = c.rail;
        v.widgets.hovered.bg_fill = c.muted;
        v.menu_corner_radius = CornerRadius::same(14);
        v.window_corner_radius = CornerRadius::same(18);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        s.spacing.button_padding = vec2(14.0, 6.0);
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.slider_rail_height = 5.0;
        // Room for the scroll bar, so that it does not cover anything.
        s.spacing.scroll.floating_allocated_width = 8.0;
        s.visuals.disabled_alpha = 0.6;
        s.spacing.menu_margin = egui::Margin::same(8);
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(11.0)),
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Monospace, FontId::monospace(13.5)),
            (TextStyle::Heading, FontId::new(18.0, bold_family())),
        ]
        .into();
    });
}

/// The size of the window to start with, and the smallest one.
pub const USUAL: [f32; 2] = [1360.0, 860.0];
pub const LEAST: [f32; 2] = [960.0, 480.0];
pub const GAP: f32 = 10.0;
const BAR: f32 = 56.0;

/// A rounded panel. Its contents get their own area inside it.
fn sheet(root: &mut egui::Ui, name: &str, area: Rect, fill: Color32, pad: f32, add: impl FnOnce(&mut egui::Ui)) {
    root.painter().rect_filled(area, 16.0, fill);
    let inner = area.shrink(pad);
    let mut ui = root.new_child(egui::UiBuilder::new().id_salt(name).max_rect(inner));
    ui.set_clip_rect(inner.expand(3.0).intersect(root.clip_rect()));
    add(&mut ui);
}

/// The gap between two panels, which can be dragged. Returns how far it moved
/// along `x` or `y`, and whether it was double-clicked to go back to normal.
fn splitter(root: &mut egui::Ui, name: &str, area: Rect, sideways: bool) -> (f32, bool) {
    let r = root.interact(area, root.scope_id().with(name), Sense::CLICK | Sense::DRAG);
    let hot = r.hovered() || r.dragged();
    if hot {
        root.ctx().set_cursor_icon(if sideways { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical });
    }
    let grip = if sideways { vec2(4.0, 36.0) } else { vec2(48.0, 4.0) };
    root.painter().rect_filled(Rect::from_center_size(area.center(), grip), 2.0, if hot { mark() } else { hover() });
    let d = r.drag_delta();
    (if sideways { d.x } else { d.y }, r.double_clicked())
}

/// Where each panel goes.
pub struct Places {
    pub left: Rect,
    pub middle: Rect,
    pub right: Rect,
    pub timeline: Rect,
}

pub fn places(app: &App, all: Rect) -> Places {
    let s = &app.settings.sizes;
    let room = Rect::from_min_max(pos2(all.left() + GAP, all.top() + BAR), all.max - vec2(GAP, GAP));
    // The video keeps some room, and so does the strip for tapping along.
    let above = 230.0 + if app.tap.is_some() { panels::tap_height(all.height()) - 30.0 } else { 0.0 };
    let tall = s.timeline.unwrap_or(timeline::height(app)).clamp(130.0, (room.height() - above).max(130.0));
    let bottom = room.bottom() - tall - GAP;
    let wide = room.width() - 2.0 * GAP - 280.0;
    let left = s.left.unwrap_or(270.0).clamp(180.0, (wide - 270.0).max(180.0));
    let right = s.right.unwrap_or(310.0).clamp(270.0, (wide - left).max(270.0));
    let column = |a: f32, b: f32| Rect::from_min_max(pos2(a, room.top()), pos2(b, bottom));
    Places {
        left: column(room.left(), room.left() + left),
        middle: column(room.left() + left + GAP, room.right() - right - GAP),
        right: column(room.right() - right, room.right()),
        timeline: Rect::from_min_max(pos2(room.left(), bottom + GAP), room.max),
    }
}

/// Shown while a file is held over the window.
fn drop_here(app: &App, ui: &egui::Ui) {
    if app.locked() || ui.input(|i| i.raw.hovered_files.is_empty()) {
        return;
    }
    let (p, all) = (ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("drop"))), ui.max_rect());
    p.rect_filled(all, 0.0, colours().back);
    p.rect_stroke(all.shrink(16.0), 20.0, Stroke::new(3.0, mark()), egui::StrokeKind::Inside);
    let (text, small) =
        if app.info.is_some() { ("Drop it here", "A video, or a transcript for this one") } else { ("Drop it here", "A video or a transcript") };
    p.text(all.center() - vec2(0.0, 12.0), egui::Align2::CENTER_CENTER, text, FontId::new(28.0, bold_family()), self::text());
    p.text(all.center() + vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, small, FontId::proportional(14.0), muted());
}

pub fn draw(app: &mut App, root: &mut egui::Ui) {
    let all = root.max_rect();
    drop_here(app, root);
    root.painter().rect_filled(all, 0.0, colours().back);
    if app.info.is_none() {
        root.scope_builder(egui::UiBuilder::new().max_rect(all), |ui| welcome(app, ui));
        dialogs::show(app, root);
        return;
    }
    let locked = app.exporting() || app.listener.is_some();
    let tapping = app.tap.is_some();

    let p = places(app, all);
    let gap = |a: Rect, b: Rect| Rect::from_min_max(pos2(a.right(), a.top()), pos2(b.left(), b.bottom()));
    let above = Rect::from_min_max(pos2(p.timeline.left(), p.timeline.top() - GAP), p.timeline.right_top());
    let (by, reset) = splitter(root, "split-timeline", above, false);
    if by != 0.0 {
        app.settings.sizes.timeline = Some(p.timeline.height() - by);
    }
    if reset {
        app.settings.sizes.timeline = None;
    }
    let (by, reset) = splitter(root, "split-left", gap(p.left, p.middle), true);
    if by != 0.0 {
        app.settings.sizes.left = Some(p.left.width() + by);
    }
    if reset {
        app.settings.sizes.left = None;
    }
    let (by, reset) = splitter(root, "split-right", gap(p.middle, p.right), true);
    if by != 0.0 {
        app.settings.sizes.right = Some(p.right.width() - by);
    }
    if reset {
        app.settings.sizes.right = None;
    }

    let p = places(app, all);
    let bar = Rect::from_min_max(all.min + vec2(GAP + 4.0, 0.0), pos2(all.right() - GAP, all.top() + BAR));
    sheet(root, "bar", bar, Color32::TRANSPARENT, 0.0, |ui| top_bar(app, ui, locked));
    sheet(root, "timeline", p.timeline, panel(), 10.0, |ui| {
        ui.add_enabled_ui(!locked, |ui| timeline::show(app, ui));
    });
    sheet(root, "captions", p.left, panel(), 10.0, |ui| {
        ui.add_enabled_ui(!locked && !tapping, |ui| panels::captions(app, ui));
    });
    sheet(root, "inspector", p.right, panel(), 12.0, |ui| {
        ui.add_enabled_ui(!locked && !tapping, |ui| panels::inspector(app, ui));
    });
    let mut stage = p.middle;
    if tapping {
        stage.max.y -= panels::tap_height(all.height()) + GAP;
        let strip = Rect::from_min_max(pos2(stage.left(), stage.bottom() + GAP), p.middle.max);
        sheet(root, "tap", strip, panel(), 12.0, |ui| panels::tap(app, ui));
    }
    sheet(root, "stage", stage, ink(), 10.0, |ui| preview::show(app, ui, !locked));
    panels::caption_menu(app, root);
    dialogs::show(app, root);
}

/// The icon and the name side by side, as tall as each other.
fn big_title(ui: &mut egui::Ui) {
    let font = FontId::new(96.0, FontFamily::Name("title".into()));
    let name = ui.painter().layout_no_wrap("CUE".into(), font, accent());
    let ink = name.mesh_bounds;
    let (icon, gap) = (ink.height(), ink.height() * 0.2);
    let (r, resp) = ui.allocate_exact_size(vec2(icon + gap + ink.width(), name.size().y), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "CUE"));
    let top = r.min + vec2(0.0, ink.top());
    icons::logo(ui.painter(), Rect::from_min_size(top, vec2(icon, icon)));
    ui.painter().galley(top + vec2(icon + gap, 0.0) - ink.min.to_vec2(), name, accent());
}

fn logo(ui: &mut egui::Ui, size: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    icons::logo(ui.painter(), r);
}

fn title(ui: &mut egui::Ui, size: f32) {
    ui.label(RichText::new("CUE").font(FontId::new(size, FontFamily::Name("title".into()))).color(accent()));
}

fn welcome(app: &mut App, ui: &mut egui::Ui) {
    ui.vertical_centered(|ui| {
        // A little above the middle, or higher if the recent videos need the room.
        let room = ui.available_height();
        // In a low window there are fewer of those.
        let recent = app.recent.len().min(((room - 372.0) / 38.0).max(1.0) as usize);
        ui.add_space((room * 0.28).min(room - 362.0 - 38.0 * recent as f32).max(10.0));
        big_title(ui);
        ui.label(bold("Captioning Utility Engine", 16.0).color(muted()));
        ui.add_space(28.0);
        if ui.add(primary("Open a video").min_size(vec2(190.0, 44.0))).on_hover_text("Ctrl+O").clicked() {
            app.pick_video();
        }
        ui.add_space(4.0);
        if app.is_opening() {
            note(ui, app.message());
        } else if app.doc.captions.is_empty() {
            note(ui, if app.drops { "or drop a video here" } else { "MP4, MOV, MKV and most others" });
        } else {
            ui.label(RichText::new("The transcript is ready. Now open its video.").color(accent_text()));
        }
        if !app.recent.is_empty() {
            ui.add_space(26.0);
            ui.label(RichText::new("Recent").color(muted()).size(12.5));
            let mut open = None;
            for p in app.recent.iter().take(recent) {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                let b = egui::Button::new(RichText::new(name).color(text())).frame(false).truncate();
                let r = ui.scope(|ui| {
                    ui.set_max_width(420.0);
                    ui.add(b)
                });
                focus_ring(ui, &r.inner, r.inner.rect.expand(3.0), 8.0);
                if r.inner.on_hover_text(p.to_string_lossy()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    open = Some(p.clone());
                }
            }
            if let Some(p) = open {
                app.open_path(&p);
            }
        }
    });
    let corner = Rect::from_min_size(ui.max_rect().right_top() + vec2(-90.0, 12.0), vec2(78.0, 36.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(corner).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        let (icon, tip) = theme_choice(app);
        if icon_button(ui, icon, tip).clicked() {
            app.set_light(!app.settings.light);
        }
        if icon_button(ui, Icon::Heart, "Credits and licences").clicked() {
            app.dialog = Some(Dialog::Credits);
        }
    });
    version(app, ui);
}

/// The version, in the bottom right corner of the first screen.
fn version(app: &mut App, ui: &mut egui::Ui) {
    let max = ui.max_rect().max - vec2(16.0, 12.0);
    let corner = Rect::from_min_max(max - vec2(440.0, 32.0), max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(corner).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        let b = egui::Button::new(RichText::new(format!("Version {}", update::label())).color(muted()).size(12.5)).frame(false);
        let r = ui.add(b);
        focus_ring(ui, &r, r.rect.expand(3.0), 8.0);
        if r.on_hover_text("Look for updates").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            app.dialog = Some(Dialog::Update);
        }
        update_button(app, ui);
    });
}

fn theme_choice(app: &App) -> (Icon, &'static str) {
    if app.settings.light {
        (Icon::Moon, "Dark theme")
    } else {
        (Icon::Sun, "Light theme")
    }
}

fn top_bar(app: &mut App, ui: &mut egui::Ui, locked: bool) {
    let free = !locked && app.tap.is_none();
    ui.horizontal_centered(|ui| {
        ui.add_enabled_ui(free, |ui| {
            menu(app, ui);
            ui.scope(|ui| {
                // Not something that can be switched off.
                ui.set_opacity(1.0);
                logo(ui, 30.0);
                title(ui, 26.0);
            });
            ui.add_space(6.0);
            let (undo, redo) = (app.history.can_undo(), app.history.can_redo());
            if ui.add_enabled_ui(undo, |ui| icon_button(ui, Icon::Undo, "Undo (Ctrl+Z)")).inner.clicked() {
                app.undo(false);
            }
            if ui.add_enabled_ui(redo, |ui| icon_button(ui, Icon::Redo, "Redo (Ctrl+Y)")).inner.clicked() {
                app.undo(true);
            }
            ui.add_space(6.0);
            if ui.add(plain("Transcript")).clicked() {
                app.open_script();
            }
            // Stands out while something is left to do.
            let left = app.doc.untimed();
            let button = if left > 0 { soft(&format!("{left} without a time")) } else { plain("Timing") };
            let timing = ui.add_enabled(!app.doc.captions.is_empty(), button);
            let tip = if left > 0 { "Set the missing times" } else { "Set when each caption is spoken" };
            if timing.on_hover_text(tip).on_disabled_hover_text("Needs captions first").clicked() {
                app.stop();
                app.dialog = Some(Dialog::Timing);
            }
            // Says so while it is on, as the text box still has the real words.
            let wide = ui.ctx().content_rect().width() > 1100.0;
            let censor = match app.doc.censor.level {
                Level::Low if wide => "Censor: Low",
                Level::Medium if wide => "Censor: Medium",
                Level::High if wide => "Censor: High",
                _ if app.doc.censor.on() => "Censor: On",
                _ => "Censor",
            };
            if ui.add(plain(censor)).on_hover_text("Put stars in swear words, or in words of your own").clicked() {
                app.stop();
                app.word_list = None;
                app.dialog = Some(Dialog::Censor);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            at_right(ui, "right", |ui| {
                ui.add_enabled_ui(free, |ui| update_button(app, ui));
                ui.add_enabled_ui(free, |ui| {
                    if icon_button(ui, Icon::Keyboard, "Keyboard shortcuts (F1)").clicked() {
                        app.stop();
                        app.dialog = Some(Dialog::Shortcuts);
                    }
                });
                let ready = free && app.doc.captions.iter().any(|c| c.span().is_some());
                let export = ui.add_enabled(ready, primary("Export").min_size(vec2(92.0, 34.0)));
                let export = export.on_hover_text("Export the video, the captions or a transcript (Ctrl+E)");
                if export.on_disabled_hover_text("Needs at least one caption with a time").clicked() {
                    app.open_export();
                }
            });
            if let Some(e) = &app.unsaved {
                let warning = egui::Label::new(bold("Not saved", 12.5).color(warn())).sense(Sense::hover());
                ui.add(warning).on_hover_text(format!("CUE keeps trying. Is the drive full or unplugged?\n{e}"));
            }
            // A long one takes two lines if there is little room. Without any
            // it is left out.
            if ui.available_width() > 40.0 {
                let mut said = egui::text::LayoutJob::simple(app.message(), TextStyle::Body.resolve(ui.style()), muted(), 0.0);
                said.wrap.max_rows = 2;
                ui.add(egui::Label::new(said).wrap());
            }
        });
    });
}

/// Only there when a newer version is. It also shows how far the download is.
fn update_button(app: &mut App, ui: &mut egui::Ui) {
    let text = match app.updates.state() {
        State::Found(_) | State::Failed(..) => "Update".to_string(),
        State::Fetching(_, d) => format!("Updating {:.0}%", d.map_or(0.0, |d| d.fraction() * 100.0).floor()),
        State::Unpacking(_) => "Updating 100%".into(),
        State::Ready(_) => "Restart to update".into(),
        State::Unknown | State::Looking | State::Newest | State::NoAnswer => return,
    };
    if ui.add(soft(&text)).clicked() {
        app.stop();
        app.dialog = Some(Dialog::Update);
    }
}

fn menu(app: &mut App, ui: &mut egui::Ui) {
    let button = icon_button(ui, Icon::Menu, "Menu");
    egui::Popup::menu(&button).gap(6.0).show(|ui| {
        ui.set_width(250.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        menu_heading(ui, "Video", true);
        if menu_item(ui, Icon::Folder, "Open video", "Ctrl+O", true) {
            app.pick_video();
        }
        // Only for recordings with more than one, such as a game and a microphone.
        if let Some((i, n)) = app.info.as_ref().map(|i| (i, i.sounds().count())).filter(|i| i.1 > 1) {
            let at = i.sounds().position(|t| t.0 == i.sound).unwrap_or(0) + 1;
            if menu_item(ui, Icon::Sound, "Next sound track", &format!("{at} of {n}"), true) {
                app.next_sound();
            }
        }
        menu_heading(ui, "Captions", false);
        if menu_item(ui, Icon::Find, "Find and replace", "Ctrl+F", !app.doc.captions.is_empty()) {
            app.find.get_or_insert_default().focus = true;
        }
        menu_heading(ui, "Settings", false);
        let (icon, label) = theme_choice(app);
        if menu_item(ui, icon, label, "", true) {
            app.set_light(!app.settings.light);
        }
        // Only large videos use it, so only then can it be in the way.
        if app.info.as_ref().is_some_and(|i| i.heavy()) {
            let now = if app.settings.no_card_playback { "Off" } else { "On" };
            if menu_item(ui, Icon::Play, "Play with graphics card", now, true) {
                app.stop();
                app.settings.no_card_playback ^= true;
                app.keep_settings();
            }
        }
        if menu_item(ui, Icon::Reset, "Reset all settings", "", true) {
            app.stop();
            app.ask.get_or_insert(crate::app::Ask::Reset);
        }
        menu_heading(ui, "About", false);
        if menu_item(ui, Icon::Keyboard, "Keyboard shortcuts", "F1", true) {
            app.stop();
            app.dialog = Some(Dialog::Shortcuts);
        }
        if menu_item(ui, Icon::Update, "Updates", "", true) {
            app.stop();
            app.dialog = Some(Dialog::Update);
        }
        if menu_item(ui, Icon::Heart, "Credits", "", true) {
            app.stop();
            app.dialog = Some(Dialog::Credits);
        }
        ui.add_space(4.0);
        ui.vertical_centered(|ui| note(ui, format!("Version {}", update::label())));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_chosen_can_be_seen_on_the_light_theme() {
        LIGHT.set(true);
        for back in [picked(), panel(), ink()] {
            assert!(contrast(mark(), back) >= 3.0, "{back:?}");
        }
        for c in crate::model::PALETTE {
            assert!(contrast(edge(c).color, ink()) >= 3.0);
        }
        // The words on a button that is pressed, or has the keyboard.
        assert!(contrast(text(), colours().press) >= 4.5);
        LIGHT.set(false);
    }

    #[test]
    fn the_words_on_the_timeline_can_be_read() {
        for light in [false, true] {
            LIGHT.set(light);
            for c in crate::model::PALETTE {
                let pale = timeline::pale(c);
                assert!(contrast(on_colour(c), ink().blend(pale)) >= 4.45, "{c:?}, light: {light}");
                assert!(pale.a() < 220, "the sound behind it can be seen");
            }
        }
        LIGHT.set(false);
    }

    #[test]
    fn small_text_can_be_read() {
        for c in [&MACCHIATO, &LATTE] {
            for back in [c.back, c.panel, c.card, c.ink, c.picked] {
                for text in [c.text, c.muted, c.accent_text, c.warn] {
                    assert!(contrast(text, back) >= 4.5, "{text:?} on {back:?}: {}", contrast(text, back));
                }
            }
            assert!(contrast(ON_ACCENT, c.accent) >= 4.5);
            assert!(contrast(c.rail, c.card) >= 3.0 && contrast(c.rail, c.panel) >= 3.0, "sliders and switches");
        }
        for c in crate::model::PALETTE {
            assert!(contrast(name_colour(c), panel()) >= 4.5 && contrast(name_colour(c), ink()) >= 4.5);
        }
        // Whatever colour somebody is given.
        for c in (0..4096u32).map(|i| [(i >> 8) as u8 * 17, (i >> 4 & 15) as u8 * 17, (i & 15) as u8 * 17]) {
            assert!(contrast(on_colour(c), rgb(c)) >= 4.0, "{c:?}");
        }
        assert!(edge([0, 0, 0]) != Stroke::NONE && edge([0x1e, 0x1e, 0x2e]) != Stroke::NONE, "black can be told from the background of the dark theme");
        assert!(crate::model::PALETTE.iter().all(|c| edge(*c) == Stroke::NONE));
    }
}
