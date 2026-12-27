//! Choosing a font, in the panel on the right so that the video stays in view.
//! A few suitable ones come first; the rest are found by typing or on request.
use super::icons::Icon;
use super::widgets::*;
use super::*;
use crate::font::{Font, INCLUDED};
use crate::fonts::{self, Family};
use crate::raster::Mask;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

type Sample = (PathBuf, Option<Mask>);

#[derive(Default)]
pub struct FontList {
    pub open: bool,
    pub search: String,
    pub all: bool,
    focus: bool,
    /// The font used when none is chosen: its name and where it is.
    usual: Option<(String, PathBuf)>,
    /// None until they have been looked up.
    pub families: Option<Vec<Family>>,
    looking: Option<Receiver<Vec<Family>>>,
    /// Names drawn in their own font. None while waiting, or if it cannot be.
    samples: HashMap<PathBuf, Option<egui::TextureHandle>>,
    artist: Option<Artist>,
}

/// Where to ask for a name in its own font, and where it arrives.
type Artist = (Sender<(PathBuf, String)>, Receiver<Sample>);

const ROW: f32 = 38.0;
/// Height of capital letters in the list.
const CAPITALS: f32 = 12.0;

impl FontList {
    pub fn show(&mut self) {
        (self.open, self.focus) = (true, true);
        self.search.clear();
        self.all = false;
    }

    /// Looks up the installed fonts once, in the background.
    pub fn look(&mut self, ctx: &egui::Context) {
        if let Some(found) = self.looking.as_ref().and_then(|r| r.try_recv().ok()) {
            (self.families, self.looking) = (Some(found), None);
        }
        if self.families.is_none() && self.looking.is_none() {
            let ((tx, rx), ctx) = (channel(), ctx.clone());
            self.looking = Some(rx);
            std::thread::spawn(move || {
                // A broken font must not stop the others, or leave the list waiting.
                let found = std::panic::catch_unwind(fonts::installed).unwrap_or_default();
                let _ = tx.send(found);
                ctx.request_repaint();
            });
        }
    }

    /// The installed family that a font belongs to.
    pub fn family(&self, font: &std::path::Path) -> Option<&Family> {
        self.families.as_ref()?.iter().find(|f| f.faces.iter().any(|x| x.font == font))
    }

    fn sample(&mut self, ctx: &egui::Context, font: &PathBuf, name: &str) -> Option<egui::TextureHandle> {
        let ppp = ctx.pixels_per_point();
        let (ask, _) = self.artist.get_or_insert_with(|| {
            let (ask, asked) = channel::<(PathBuf, String)>();
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let mut todo = Vec::new();
                while let Some((font, name)) = todo.pop().or_else(|| asked.recv().ok()) {
                    // The newest first: older ones may have been scrolled past.
                    let draw = std::panic::AssertUnwindSafe(|| fonts::sample(&font, &name, CAPITALS * ppp));
                    let mask = std::panic::catch_unwind(draw).unwrap_or_default();
                    if tx.send((font, mask)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                    todo.extend(asked.try_iter());
                }
            });
            (ask, rx)
        });
        if !self.samples.contains_key(font) {
            let _ = ask.send((font.clone(), name.into()));
            self.samples.insert(font.clone(), None);
        }
        self.samples[font].clone()
    }

    fn collect_samples(&mut self, ctx: &egui::Context) {
        if self.samples.len() > 400 {
            self.samples.clear();
        }
        for (font, mask) in self.artist.iter().flat_map(|a| a.1.try_iter()) {
            self.samples.insert(font, mask.map(|m| super::preview::upload(ctx, &m)));
        }
    }
}

enum Row {
    Title(&'static str),
    /// The name, and what `Style::font` becomes.
    Font(String, Option<PathBuf>),
    Note(String),
    ShowAll(usize),
}

fn rows(app: &App) -> Vec<Row> {
    let list = &app.fonts;
    let of = |f: &Family| Row::Font(f.name.clone(), Some(f.font().into()));
    let included = || INCLUDED.iter().map(|i| (i.0.to_string(), PathBuf::from(i.1)));
    // Fonts without English letters are only of use for a language they have.
    let need = app.doc.captions.iter().fold(0, |all, c| all | fonts::needed(&c.text));
    let all = list.families.as_deref().unwrap_or_default();
    let found: Vec<&Family> = all.iter().filter(|f| f.letters & (fonts::ENGLISH | need) != 0).collect();
    let found = &found[..];
    let typed = list.search.trim().to_lowercase();
    let mut out = Vec::new();
    if !typed.is_empty() {
        out.extend(included().filter(|i| i.0.to_lowercase().contains(&typed)).map(|(n, p)| Row::Font(n, Some(p))));
        out.extend(fonts::search(found, &typed).into_iter().map(|(n, p)| Row::Font(n, Some(p))));
        if out.is_empty() {
            out.push(Row::Note(if list.families.is_none() { "Looking for your fonts" } else { "No font has that name" }.into()));
        }
        return out;
    }
    let usual = list.usual.as_ref().map_or(String::new(), |u| u.0.clone());
    if !app.settings.fonts.is_empty() {
        out.push(Row::Title("Used before"));
        out.extend(app.settings.fonts.iter().map(|(n, p)| Row::Font(n.clone(), Some(p.clone()))));
    }
    let mut fit: Vec<&Family> = found.iter().copied().filter(|f| need != 0 && f.letters & need == need).collect();
    if !fit.is_empty() {
        out.push(Row::Title("For the language of these captions"));
        fit.sort_by_key(|f| std::cmp::Reverse(f.faces.len()));
        out.extend(fit.into_iter().take(6).map(of));
    }
    out.push(Row::Title("Suggested"));
    out.push(Row::Font(usual.clone(), None));
    out.extend(included().filter(|i| i.0 != usual).map(|(n, p)| Row::Font(n, Some(p))));
    out.extend(fonts::good(found).into_iter().filter(|f| f.0 != usual && f.0 != "Anton").map(|(n, p)| Row::Font(n, Some(p))));
    if list.families.is_none() {
        out.push(Row::Note("Looking for your fonts".into()));
    } else if list.all {
        out.push(Row::Title("All fonts"));
        out.extend(found.iter().copied().map(of));
    } else if !found.is_empty() {
        out.push(Row::ShowAll(found.len()));
    }
    out
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    app.fonts.look(&ctx);
    app.fonts.collect_samples(&ctx);
    let (mut close, mut enter) = (false, false);
    ui.horizontal(|ui| {
        let width = ui.available_width() - 40.0;
        let hint = "Search your fonts";
        let edit = egui::TextEdit::singleline(&mut app.fonts.search).hint_text(hint).desired_width(width).margin(vec2(10.0, 7.0));
        let edit = named(ui.add(edit), hint);
        if std::mem::take(&mut app.fonts.focus) {
            edit.request_focus();
        }
        enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !app.fonts.search.trim().is_empty();
        close = icon_button(ui, Icon::Close, "Close the font list (Esc)").clicked();
    });
    ui.add_space(4.0);
    app.fonts.usual.get_or_insert_with(|| {
        let f = Font::resolve(None).0;
        (f.family, f.path.unwrap_or_else(|| INCLUDED[0].1.into()))
    });
    let list = rows(app);
    let now = app.doc.style.font.clone();
    let family = now.as_ref().and_then(|p| app.fonts.family(p)).map(|f| f.font().to_path_buf());
    // Another weight of a family counts as the family, unless it has its own row.
    let own = list.iter().any(|r| matches!(r, Row::Font(_, p) if *p == now));
    let current = |p: &Option<PathBuf>| *p == now || (!own && p.is_some() && *p == family);
    let mut pick = list.iter().filter(|_| enter).find_map(|r| if let Row::Font(_, p) = r { Some(p.clone()) } else { None });
    ui.spacing_mut().item_spacing.y = 0.0;
    let area = egui::ScrollArea::vertical().id_salt(("fonts", app.fonts.search.is_empty())).auto_shrink([false, false]);
    area.max_height((ui.available_height() - 44.0).max(ROW)).show_rows(ui, ROW, list.len(), |ui, range| {
        for row in &list[range] {
            let (name, font) = match row {
                Row::Font(name, font) => (name, font),
                Row::Title(t) => {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    let at = r.left_bottom() + vec2(4.0, -7.0);
                    ui.painter().text(at, egui::Align2::LEFT_BOTTOM, t, FontId::new(12.5, bold_family()), accent_text());
                    continue;
                }
                Row::Note(t) => {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    ui.painter().text(r.left_center() + vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, t, FontId::proportional(13.0), muted());
                    continue;
                }
                Row::ShowAll(n) => {
                    if menu_item(ui, Icon::Down, &format!("Show all {n} fonts"), "", true) {
                        app.fonts.all = true;
                    }
                    continue;
                }
            };
            let on = current(font);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            let p = ui.painter_at(r.shrink2(vec2(2.0, 0.0)));
            if on || resp.hovered() || resp.has_focus() {
                p.rect_filled(r.shrink2(vec2(2.0, 1.0)), 10.0, if on { picked() } else { card_fill() });
            }
            let file = font.clone().or_else(|| app.fonts.usual.as_ref().map(|u| u.1.clone())).unwrap_or_default();
            let left = r.left_center() + vec2(12.0, 0.0);
            match app.fonts.sample(ui.ctx(), &file, name) {
                Some(t) => {
                    let size = t.resolution_vec2() / ui.ctx().pixels_per_point();
                    let at = Rect::from_min_size(left - vec2(CAPITALS * 0.3, size.y / 2.0), size);
                    let clip = p.with_clip_rect(r.shrink2(vec2(6.0, 1.0)));
                    clip.image(t.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), text());
                }
                None => short_text(&p, left - vec2(0.0, 9.0), name, FontId::proportional(13.5), text(), r.width() - 20.0),
            }
            // The plain name helps where the font itself is hard to read.
            if resp.on_hover_text(name).clicked() {
                pick = Some(font.clone());
            }
        }
    });
    ui.add_space(8.0);
    if ui.add(plain("Open a font file")).clicked() {
        app.pick_font();
    }
    if let Some(font) = pick {
        app.use_font(font);
    }
    if close {
        app.close_fonts();
    }
}

/// The button that opens the list, and the weights of the chosen family.
pub fn button(app: &mut App, ui: &mut egui::Ui) {
    app.fonts.look(&ui.ctx().clone());
    let now = app.doc.style.font.clone();
    let family = now.as_ref().and_then(|p| app.fonts.family(p)).cloned();
    labelled(ui, "Font", |ui| {
        let name = family.as_ref().map_or(app.font.family.clone(), |f| f.name.clone());
        let b = egui::Button::new(name).truncate().min_size(vec2(ui.available_width(), 26.0));
        if ui.add(b).on_hover_text("Choose a font").clicked() {
            app.fonts.show();
        }
    });
    let Some(family) = family.filter(|f| f.faces.len() > 1) else { return };
    labelled(ui, "Weight", |ui| {
        let face = family.faces.iter().find(|f| Some(&f.font) == now.as_ref());
        let list = egui::ComboBox::from_id_salt("weight").selected_text(face.map_or("", |f| f.name.as_str())).width(ui.available_width()).show_ui(ui, |ui| {
            for f in &family.faces {
                ui.selectable_value(&mut app.doc.style.font, Some(f.font.clone()), &f.name);
            }
        });
        named(list.response, "Weight");
    });
}
