//! Caption list, the customising panel and the tap-to-time strip.
use super::*;
use crate::app::{App, Scope, Tab};
use crate::model::Style;
use crate::transcript;
use eframe::egui::{Align2, StrokeKind, Widget};

pub fn captions(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(bold("Captions", 15.0));
        let n = app.doc.captions.len();
        if n > 0 {
            ui.label(RichText::new(n.to_string()).color(muted()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, Icon::Plus, "Add a caption at the playhead").clicked() {
                app.add_caption();
            }
        });
    });
    if app.doc.captions.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.35).max(8.0));
            if ui.add(soft("Add transcript")).clicked() {
                app.dialog = Some(Dialog::Transcript);
            }
        });
        return;
    }
    const H: f32 = 52.0;
    let reveal = std::mem::take(&mut app.reveal);
    let at = app.selected.and_then(|id| app.doc.captions.iter().position(|c| c.id == id));
    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
    if let (true, Some(i)) = (reveal, at) {
        let y = i as f32 * H;
        area = area.vertical_scroll_offset((y - ui.available_height() * 0.4).max(0.0));
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let (mut click, mut edit) = (None, None);
    app.rows.clear();
    let mut rows = Vec::new();
    area.show_rows(ui, H, app.doc.captions.len(), |ui, range| {
        for i in range {
            let c = &app.doc.captions[i];
            let s = &app.doc.speakers[c.speaker];
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::click());
            rows.push((c.id, r));
            let on = app.selected == Some(c.id);
            let showing = c.span().is_some_and(|(a, b)| a <= app.t && app.t < b);
            let box_ = r.shrink2(vec2(0.0, 2.0));
            let p = ui.painter_at(r);
            if on || resp.hovered() {
                p.rect_filled(box_, 12.0, if on { picked() } else { card_fill() });
            }
            let bar = Rect::from_center_size(pos2(r.left() + 11.0, r.center().y), vec2(if showing { 6.0 } else { 4.0 }, 28.0));
            p.rect_filled(bar, 3.0, rgb(s.color));
            p.rect_stroke(bar, 3.0, edge(), StrokeKind::Outside);
            let (when, col) = match (c.span(), c.check) {
                (Some((a, _)), false) => (clock(a), muted()),
                (Some((a, _)), true) => (format!("{}  check", clock(a)), warn()),
                (None, _) => ("no time".into(), warn()),
            };
            let time = p.text(r.right_top() + vec2(-10.0, 9.0), Align2::RIGHT_TOP, when, FontId::proportional(11.0), col);
            let name = Rect::from_min_max(r.min, pos2(time.left() - 6.0, r.bottom()));
            p.with_clip_rect(name.intersect(p.clip_rect())).text(
                r.min + vec2(22.0, 9.0), Align2::LEFT_TOP, &s.name, FontId::proportional(11.0), muted(),
            );
            p.with_clip_rect(r.shrink2(vec2(10.0, 0.0)).intersect(p.clip_rect())).text(
                r.min + vec2(22.0, 24.0),
                Align2::LEFT_TOP,
                c.text.replace('\n', " "),
                FontId::new(13.5, FontFamily::Name("bold".into())),
                super::text(),
            );
            if resp.clicked() {
                click = Some(c.id);
            }
            if resp.double_clicked() {
                edit = Some(c.id);
            }
        }
    });
    app.rows = rows;
    if let Some(id) = click {
        app.select(id, true);
    }
    if let Some(id) = edit {
        app.edit(id);
    }
}

/// Name and colour for every person. `wide` has room for the quick colours.
pub fn speakers(app: &mut App, ui: &mut egui::Ui, wide: bool) {
    let mut remove = None;
    for i in 0..app.doc.speakers.len() {
        ui.push_id(i, |ui| {
            let unused = app.doc.speakers.len() > 1 && !app.doc.captions.iter().any(|c| c.speaker == i);
            ui.horizontal(|ui| {
                let s = &mut app.doc.speakers[i];
                // The number is the key that picks this person.
                let key = if i < 9 { (i + 1).to_string() } else { String::new() };
                colour_dot(ui, &mut s.color, &key, "Change colour");
                let extra = if wide { 270.0 } else { 40.0 };
                let width = (ui.available_width() - extra).max(80.0);
                ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(width).margin(vec2(10.0, 6.0)));
                if wide {
                    swatches(ui, &mut s.color);
                }
                if unused && icon_button(ui, Icon::Bin, "Remove").clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(k) = remove {
        app.remove_speaker(k);
    }
}

pub fn add_person(app: &mut App, ui: &mut egui::Ui) {
    if ui.add(plain("Add person")).clicked() {
        let n = app.doc.speakers.len() + 1;
        app.doc.speaker_index(&format!("Speaker {n}"));
    }
}

pub fn inspector(app: &mut App, ui: &mut egui::Ui) {
    tabs(ui, &mut app.tab, &[(Tab::Caption, "Caption"), (Tab::People, "People"), (Tab::Style, "Style")]);
    ui.add_space(4.0);
    let chosen = app.selected.and_then(|id| app.doc.captions.iter().position(|c| c.id == id));
    if chosen.is_none() {
        app.edit_text = false;
    }
    let area = egui::ScrollArea::vertical().id_salt(app.tab as u8).auto_shrink([false, false]);
    area.show(ui, |ui| match app.tab {
        Tab::Caption => match chosen {
            Some(i) => selected(app, ui, i),
            None => {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.35).max(8.0));
                    note(ui, "Click a caption to change it");
                });
            }
        },
        Tab::People => {
            card(ui, |ui| {
                speakers(app, ui, false);
                add_person(app, ui);
            });
            if app.doc.speakers.len() > 1 {
                note(ui, "Press a person's number to give them the selected caption.");
            }
        }
        Tab::Style => style(app, ui),
    });
}

fn selected(app: &mut App, ui: &mut egui::Ui, i: usize) {
    let id = app.doc.captions[i].id;
    ui.push_id(id, |ui| {
        card(ui, |ui| {
            let text = ui.add(
                egui::TextEdit::multiline(&mut app.doc.captions[i].text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .margin(vec2(10.0, 8.0))
                    .hint_text("What they said"),
            );
            if std::mem::take(&mut app.edit_text) {
                text.request_focus();
                text.scroll_to_me(None);
            }
            let missing = {
                let face = app.font.face();
                app.doc.captions[i].text.chars().any(|c| !c.is_whitespace() && face.glyph_index(c).is_none())
            };
            if missing {
                note(ui, "This font is missing some of these characters. The export will borrow them from another font, so they will look different from the preview.");
            }
            ui.horizontal(|ui| {
                let doc = &mut app.doc;
                let width = ui.available_width() - 40.0;
                egui::ComboBox::from_id_salt("who")
                    .selected_text(doc.speakers[doc.captions[i].speaker].name.clone())
                    .width(width)
                    .show_ui(ui, |ui| {
                        for (k, s) in doc.speakers.iter().enumerate() {
                            let name = RichText::new(&s.name).color(name_colour(s.color));
                            ui.selectable_value(&mut doc.captions[i].speaker, k, name);
                        }
                    });
                if icon_button(ui, Icon::Bin, "Delete (Del)").clicked() {
                    app.delete_selected();
                }
            });
            if app.doc.captions.get(i).is_none_or(|c| c.id != id) {
                return;
            }
            ui.horizontal(|ui| {
                if icon_button(ui, Icon::Start, "Start at the playhead (I)").clicked() {
                    app.set_edge(true);
                }
                let max = app.duration();
                let c = &mut app.doc.captions[i];
                if let (Some(a), Some(b)) = (&mut c.start, &mut c.end) {
                    let width = (ui.available_width() - 64.0) / 2.0;
                    let mut drag = |v: &mut f64, lo: f64, hi: f64| {
                        ui.spacing_mut().interact_size.x = width.max(50.0);
                        egui::DragValue::new(v)
                            .speed(0.01)
                            .range(lo..=hi.max(lo))
                            .custom_formatter(|v, _| clock(v))
                            .custom_parser(|s| transcript::parse_time(s).or_else(|| s.parse().ok()))
                            .ui(ui)
                    };
                    drag(a, 0.0, *b - 0.05);
                    let lo = *a + 0.05;
                    drag(b, lo, max);
                } else {
                    ui.label(RichText::new("No time yet").color(warn()));
                }
                if icon_button(ui, Icon::End, "End at the playhead (O)").clicked() {
                    app.set_edge(false);
                }
            });
        });
    });
    let Some(i) = app.doc.captions.iter().position(|c| c.id == id) else { return };
    card(ui, |ui| {
        small_heading(ui, "Move and resize");
        let k = app.doc.captions[i].speaker;
        let who = app.doc.speakers[k].name.clone();
        tabs(ui, &mut app.scope, &[(Scope::Caption, "This one"), (Scope::Speaker, &who), (Scope::All, "Everyone")]);
        size(app, ui, i);
        let (c, s) = (&app.doc.captions[i], &app.doc.speakers[k]);
        let moved = c.pos.is_some() || c.scale.is_some() || s.pos.is_some() || s.scale.is_some();
        if moved && ui.add(plain("Reset")).on_hover_text("Go back to the position and size everyone uses").clicked() {
            let (all, one) = (app.scope != Scope::Caption, &mut app.doc.captions[i]);
            let had = one.pos.take().is_some() | one.scale.take().is_some();
            if all || !had {
                (app.doc.speakers[k].pos, app.doc.speakers[k].scale) = (None, None);
            }
        }
    });
}

fn size(app: &mut App, ui: &mut egui::Ui, i: usize) {
    let k = app.doc.captions[i].speaker;
    let base = app.doc.style.size;
    let now = base * app.doc.captions[i].scale.or(app.doc.speakers[k].scale).unwrap_or(1.0);
    labelled(ui, "Size", |ui| {
        if let Some(v) = whole(ui, now * 1000.0, 30.0, 300.0, "") {
            let size = v / 1000.0;
            match app.scope {
                Scope::Caption => app.doc.captions[i].scale = Some(size / base),
                Scope::Speaker => {
                    app.doc.captions[i].scale = None;
                    app.doc.speakers[k].scale = Some(size / base);
                }
                Scope::All => {
                    app.doc.captions[i].scale = None;
                    app.doc.speakers[k].scale = None;
                    app.doc.style.size = size;
                }
            }
        }
    });
}

fn style(app: &mut App, ui: &mut egui::Ui) {
    let slider = |ui: &mut egui::Ui, label: &str, v: &mut f32, lo: f32, hi: f32, unit: f32, sign: &str| {
        labelled(ui, label, |ui| {
            if let Some(x) = whole(ui, *v * unit, lo, hi, sign) {
                *v = x / unit;
            }
        });
    };
    section(ui, "Text", None, |ui| {
        labelled(ui, "Font", |ui| {
            let name: String = app.font.family.chars().take(18).collect();
            if ui.button(name).on_hover_text("Choose a .ttf or .otf file").clicked() {
                app.pick_font();
            }
            if app.doc.style.font.is_some() && icon_button(ui, Icon::Undo, "Use the default font").clicked() {
                app.doc.style.font = None;
            }
        });
        if let Some(n) = &app.font_note {
            ui.add(egui::Label::new(RichText::new(n).color(warn()).size(12.5)).wrap());
        }
        let s = &mut app.doc.style;
        slider(ui, "Size", &mut s.size, 30.0, 300.0, 1000.0, "");
        slider(ui, "Height", &mut s.pos[1], 5.0, 97.0, 100.0, "%");
        slider(ui, "Line width", &mut s.max_width, 30.0, 100.0, 100.0, "%");
    });
    let s = &mut app.doc.style;
    let mut on = s.shadow;
    section(ui, "Shadow", Some(&mut on), |ui| {
        slider(ui, "Strength", &mut s.shadow_opacity, 0.0, 100.0, 100.0, "%");
        slider(ui, "Distance", &mut s.shadow_offset, 0.0, 200.0, 1000.0, "");
        slider(ui, "Softness", &mut s.shadow_blur, 0.0, 200.0, 1000.0, "");
    });
    s.shadow = on;
    let mut on = s.back;
    section(ui, "Background", Some(&mut on), |ui| {
        labelled(ui, "Colour", |ui| colour_dot(ui, &mut s.back_color, "", "Background colour"));
        slider(ui, "Opacity", &mut s.back_opacity, 0.0, 100.0, 100.0, "%");
        slider(ui, "Padding", &mut s.back_pad, 0.0, 60.0, 100.0, "");
        slider(ui, "Corners", &mut s.back_round, 0.0, 100.0, 100.0, "%");
    });
    s.back = on;
    let mut on = s.pop;
    section(ui, "Pop-in", Some(&mut on), |ui| {
        slider(ui, "Bounce", &mut s.overshoot, 100.0, 160.0, 100.0, "%");
        let ms = (s.grow_ms + s.settle_ms) as f32;
        labelled(ui, "Length", |ui| {
            if let Some(ms) = whole(ui, ms, 40.0, 600.0, " ms") {
                s.grow_ms = (ms * 67.0 / 117.0).round() as u32;
                s.settle_ms = ms.round() as u32 - s.grow_ms;
            }
        });
    });
    s.pop = on;
    if let Some(i) = &app.info {
        let default = Style { font: app.doc.style.font.clone(), ..Style::for_frame(i.width, i.height) };
        if app.doc.style != default && ui.add(plain("Reset style")).clicked() {
            app.doc.style = default;
        }
    }
}

/// Height of the tap-to-time strip.
pub const TAP: f32 = 158.0;

pub fn tap(app: &mut App, ui: &mut egui::Ui) {
    let Some(tap) = &app.tap else { return };
    let line = |k: usize| {
        let c = tap.queue.get(k).and_then(|id| app.caption(*id))?;
        let s = &app.doc.speakers[c.speaker];
        Some((s.name.clone(), c.text.clone(), s.color))
    };
    let (now, next) = (line(tap.done), line(tap.done + 1));
    let (held, done, total) = (tap.pressed.is_some(), tap.done, tap.queue.len());
    let playing = app.player.is_some();
    let (mut key, mut back, mut end) = (None, false, false);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        if let Some((name, text, col)) = now {
            ui.label(RichText::new(name).color(name_colour(col)));
            let t = bold(text, 24.0).color(if held { on_colour(col) } else { name_colour(col) });
            ui.add(egui::Label::new(if held { t.background_color(rgb(col)) } else { t }).truncate());
        }
        let after = next.map_or("Last line".into(), |(n, t, _)| format!("Next: {n}: {t}"));
        ui.add(egui::Label::new(RichText::new(after).color(muted())).truncate());
        let hint = if playing { "Hold Space while this line is spoken" } else { "Press Space to start" };
        ui.label(bold(hint, 13.0).color(accent_text()));
    });
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{done} of {total}")).color(muted()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                end = ui.add(primary("Finish")).on_hover_text("Esc").clicked();
                back = ui.add_enabled(done > 0, plain("Redo last")).on_hover_text("Backspace").clicked();
                let r = ui.add(plain("Hold here").sense(Sense::click_and_drag())).on_hover_text("Same as Space");
                let down = r.is_pointer_button_down_on();
                if down != held && (down || r.drag_stopped() || r.clicked()) {
                    key = Some(down);
                }
            });
        });
    });
    if let Some(k) = key {
        app.tap_key(k);
    }
    if back {
        app.tap_back();
    }
    if end {
        app.end_tap();
    }
}
