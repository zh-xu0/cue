//! Caption list, inspector and the tap-to-time strip.
use super::{accent_text, edge, name_colour, ON_ACCENT, clock, heading, note, primary, rgb, accent, ink, muted, warn};
use crate::app::{App, Scope};
use crate::model::{Style, PALETTE};
use crate::transcript;
use eframe::egui::{self, vec2, Align2, FontId, RichText, Sense, Stroke, StrokeKind, Widget};

pub fn captions(app: &mut App, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    heading(ui, &format!("Captions ({})", app.doc.captions.len()));
    if app.doc.captions.is_empty() {
        note(ui, "Nothing yet. Add a transcript, or place captions by hand with \"Add caption here\".");
        return;
    }
    const H: f32 = 46.0;
    let reveal = std::mem::take(&mut app.reveal);
    let at = app.selected.and_then(|id| app.doc.captions.iter().position(|c| c.id == id));
    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
    if let (true, Some(i)) = (reveal, at) {
        let y = i as f32 * H;
        area = area.vertical_scroll_offset((y - ui.available_height() * 0.4).max(0.0));
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let (mut click, mut edit) = (None, None);
    area.show_rows(ui, H, app.doc.captions.len(), |ui, range| {
        for i in range {
            let c = &app.doc.captions[i];
            let s = &app.doc.speakers[c.speaker];
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::click());
            let on = app.selected == Some(c.id);
            let showing = c.span().is_some_and(|(a, b)| a <= app.t && app.t < b);
            let p = ui.painter_at(r);
            if on || resp.hovered() {
                p.rect_filled(r.shrink2(vec2(0.0, 1.0)), 4.0, if on { super::raised() } else { ink() });
            }
            let bar = egui::Rect::from_min_size(r.min + vec2(3.0, 7.0), vec2(if showing { 6.0 } else { 3.0 }, H - 14.0));
            p.rect_filled(bar, 1.5, rgb(s.color));
            p.rect_stroke(bar, 1.5, edge(), StrokeKind::Outside);
            let (when, col) = match (c.span(), c.check) {
                (Some((a, _)), false) => (clock(a), muted()),
                (Some((a, _)), true) => (format!("{}  check", clock(a)), warn()),
                (None, _) => ("no time yet".into(), warn()),
            };
            p.text(r.min + vec2(16.0, 6.0), Align2::LEFT_TOP, &s.name, FontId::proportional(11.5), name_colour(s.color));
            p.text(r.right_top() + vec2(-8.0, 6.0), Align2::RIGHT_TOP, when, FontId::proportional(11.5), col);
            p.with_clip_rect(r.shrink2(vec2(8.0, 0.0))).text(
                r.min + vec2(16.0, 22.0),
                Align2::LEFT_TOP,
                c.text.replace('\n', " "),
                FontId::proportional(14.0),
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
    if let Some(id) = click {
        app.select(id, true);
    }
    if let Some(id) = edit {
        app.edit(id);
    }
}

fn swatches(ui: &mut egui::Ui, color: &mut [u8; 3]) {
    ui.spacing_mut().item_spacing.x = 4.0;
    for c in PALETTE {
        let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
        ui.painter().rect_filled(r, 4.0, rgb(c));
        ui.painter().rect_stroke(r, 4.0, edge(), StrokeKind::Inside);
        if *color == c {
            ui.painter().rect_stroke(r.expand(1.5), 5.0, Stroke::new(1.5, accent()), StrokeKind::Outside);
        }
        if resp.clicked() {
            *color = c;
        }
    }
}

/// Name, picker and quick colours for every person.
pub fn speakers(app: &mut App, ui: &mut egui::Ui, wide: bool) {
    let mut remove = None;
    for i in 0..app.doc.speakers.len() {
        ui.push_id(i, |ui| {
            let unused = app.doc.speakers.len() > 1 && !app.doc.captions.iter().any(|c| c.speaker == i);
            let mut row = |ui: &mut egui::Ui, app: &mut App| {
                if i < 9 {
                    let tip = format!("Press {} to give the selected caption to this person", i + 1);
                    ui.label(RichText::new((i + 1).to_string()).color(muted())).on_hover_text(tip);
                }
                let s = &mut app.doc.speakers[i];
                ui.color_edit_button_srgb(&mut s.color).on_hover_text("Pick any colour");
                ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(110.0));
                if unused && ui.button("Remove").on_hover_text("This person has no captions").clicked() {
                    remove = Some(i);
                }
            };
            if wide {
                ui.horizontal(|ui| {
                    row(ui, app);
                    ui.add_space(6.0);
                    swatches(ui, &mut app.doc.speakers[i].color);
                });
            } else {
                ui.horizontal(|ui| row(ui, app));
                ui.horizontal(|ui| swatches(ui, &mut app.doc.speakers[i].color));
                ui.add_space(4.0);
            }
        });
    }
    if let Some(k) = remove {
        app.remove_speaker(k);
    }
}

pub fn add_person(app: &mut App, ui: &mut egui::Ui) {
    if ui.button("+ Add person").clicked() {
        let n = app.doc.speakers.len() + 1;
        app.doc.speaker_index(&format!("Speaker {n}"));
    }
}

pub fn inspector(app: &mut App, ui: &mut egui::Ui) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(6.0);
        if let Some(i) = app.selected.and_then(|id| app.doc.captions.iter().position(|c| c.id == id)) {
            selected(app, ui, i);
        } else {
            app.edit_text = false;
            heading(ui, "Selected caption");
            note(ui, "Click a caption in the list, the video or the timeline. Double-click it to change its text.");
        }
        ui.separator();
        heading(ui, "People");
        speakers(app, ui, false);
        add_person(app, ui);
        if app.doc.speakers.len() > 1 {
            note(ui, "Press 1, 2, 3 and so on to give the selected caption to that person and move to the next.");
        }
        ui.separator();
        style(app, ui);
    });
}

fn selected(app: &mut App, ui: &mut egui::Ui, i: usize) {
    heading(ui, "Selected caption");
    let id = app.doc.captions[i].id;
    ui.push_id(id, |ui| {
        let label = ui.label("Text");
        let text = ui
            .add(egui::TextEdit::multiline(&mut app.doc.captions[i].text).desired_rows(2).desired_width(f32::INFINITY))
            .labelled_by(label.id);
        if std::mem::take(&mut app.edit_text) {
            text.request_focus();
            text.scroll_to_me(None);
        }
        if text.has_focus() {
            note(ui, "Enter starts a new line. Press Esc when you are done.");
        }
        let missing = {
            let face = app.font.face();
            app.doc.captions[i].text.chars().any(|c| !c.is_whitespace() && face.glyph_index(c).is_none())
        };
        if missing {
            note(ui, "This font is missing some of these characters. The export will borrow them from another font, so they will look different from the preview.");
        }
        let doc = &mut app.doc;
        egui::ComboBox::from_id_salt("who").selected_text(doc.speakers[doc.captions[i].speaker].name.clone()).show_ui(
            ui,
            |ui| {
                for (k, s) in doc.speakers.iter().enumerate() {
                    ui.selectable_value(&mut doc.captions[i].speaker, k, RichText::new(&s.name).color(name_colour(s.color)));
                }
            },
        );
        let max = app.duration();
        ui.horizontal(|ui| {
            let c = &mut app.doc.captions[i];
            if let (Some(a), Some(b)) = (&mut c.start, &mut c.end) {
                let mut drag = |v: &mut f64, lo: f64, hi: f64| {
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
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Start here").on_hover_text("Start this caption at the playhead (I)").clicked() {
                app.set_edge(true);
            }
            if ui.button("End here").on_hover_text("End this caption at the playhead (O)").clicked() {
                app.set_edge(false);
            }
            if ui.button("Delete").clicked() {
                app.delete_selected();
            }
        });
    });
    let Some(i) = app.doc.captions.iter().position(|c| c.id == id) else { return };
    ui.add_space(4.0);
    ui.label("Moving and resizing changes:");
    ui.horizontal(|ui| {
        let name = &app.doc.speakers[app.doc.captions[i].speaker].name;
        let who: String = name.chars().take(12).collect();
        ui.selectable_value(&mut app.scope, Scope::Caption, "This one");
        ui.selectable_value(&mut app.scope, Scope::Speaker, format!("All of {who}'s"));
        ui.selectable_value(&mut app.scope, Scope::All, "Everyone's");
    });
    size(app, ui, i);
    let (c, k) = (&app.doc.captions[i], app.doc.captions[i].speaker);
    let s = &app.doc.speakers[k];
    if (c.pos.is_some() || c.scale.is_some() || s.pos.is_some() || s.scale.is_some())
        && ui.button("Reset position and size").on_hover_text("Go back to the settings everyone uses").clicked()
    {
        let (all, one) = (app.scope != Scope::Caption, &mut app.doc.captions[i]);
        let had = one.pos.take().is_some() | one.scale.take().is_some();
        if all || !had {
            (app.doc.speakers[k].pos, app.doc.speakers[k].scale) = (None, None);
        }
    }
    note(ui, "Drag the caption on the video to move it.");
}

fn size(app: &mut App, ui: &mut egui::Ui, i: usize) {
    let k = app.doc.captions[i].speaker;
    let base = app.doc.style.size;
    let now = base * app.doc.captions[i].scale.or(app.doc.speakers[k].scale).unwrap_or(1.0);
    ui.horizontal(|ui| {
        ui.label("Size");
        if let Some(v) = whole(ui, now * 1000.0, 30.0, 300.0) {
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

/// A whole-number slider. Returns the new value only when it was moved: the
/// widget rounds what it shows, and that must not alter the project by itself.
fn whole(ui: &mut egui::Ui, value: f32, lo: f32, hi: f32) -> Option<f32> {
    let shown = value.round().clamp(lo, hi);
    let mut v = shown;
    ui.add(egui::Slider::new(&mut v, lo..=hi).fixed_decimals(0));
    (v != shown).then_some(v)
}

fn side_label(ui: &mut egui::Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(92.0, 20.0), Sense::hover());
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text, FontId::proportional(13.0), super::text());
}

fn style(app: &mut App, ui: &mut egui::Ui) {
    heading(ui, "Style for everyone");
    ui.horizontal(|ui| {
        ui.label("Font");
        if ui.button(&app.font.family).on_hover_text("Choose a .ttf or .otf file").clicked() {
            app.pick_font();
        }
        if app.doc.style.font.is_some() && ui.button("Default").clicked() {
            app.doc.style.font = None;
        }
    });
    if let Some(n) = &app.font_note {
        ui.add(egui::Label::new(RichText::new(n).color(warn()).size(12.5)).wrap());
    }
    let s = &mut app.doc.style;
    let slider = |ui: &mut egui::Ui, label: &str, v: &mut f32, lo: f32, hi: f32, unit: f32| {
        ui.horizontal(|ui| {
            side_label(ui, label);
            if let Some(x) = whole(ui, *v * unit, lo, hi) {
                *v = x / unit;
            }
        });
    };
    slider(ui, "Size", &mut s.size, 30.0, 300.0, 1000.0);
    slider(ui, "Height", &mut s.pos[1], 5.0, 97.0, 100.0);
    slider(ui, "Line width %", &mut s.max_width, 30.0, 100.0, 100.0);
    ui.checkbox(&mut s.shadow, "Shadow");
    if s.shadow {
        slider(ui, "Strength", &mut s.shadow_opacity, 0.0, 100.0, 100.0);
        slider(ui, "Distance", &mut s.shadow_offset, 0.0, 200.0, 1000.0);
        slider(ui, "Softness", &mut s.shadow_blur, 0.0, 200.0, 1000.0);
    }
    ui.checkbox(&mut s.back, "Background");
    if s.back {
        ui.horizontal(|ui| {
            side_label(ui, "Colour");
            ui.color_edit_button_srgb(&mut s.back_color).on_hover_text("Pick any colour");
        });
        slider(ui, "Opacity %", &mut s.back_opacity, 0.0, 100.0, 100.0);
        slider(ui, "Padding", &mut s.back_pad, 0.0, 60.0, 100.0);
        slider(ui, "Round corners", &mut s.back_round, 0.0, 100.0, 100.0);
    }
    ui.checkbox(&mut s.pop, "Pop-in animation");
    if s.pop {
        slider(ui, "Bounce %", &mut s.overshoot, 100.0, 160.0, 100.0);
        let ms = (s.grow_ms + s.settle_ms) as f32;
        ui.horizontal(|ui| {
            side_label(ui, "Length (ms)");
            if let Some(ms) = whole(ui, ms, 40.0, 600.0) {
                s.grow_ms = (ms * 67.0 / 117.0).round() as u32;
                s.settle_ms = ms.round() as u32 - s.grow_ms;
            }
        });
    }
    if let Some(i) = &app.info {
        let default = Style { font: app.doc.style.font.clone(), ..Style::for_frame(i.width, i.height) };
        if app.doc.style != default && ui.button("Reset style").clicked() {
            app.doc.style = default;
        }
    }
}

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
    ui.add_space(8.0);
    ui.vertical_centered(|ui| {
        if let Some((name, text, col)) = now {
            ui.label(RichText::new(name).color(name_colour(col)).size(13.0));
            let t = RichText::new(text).size(26.0).strong().color(if held { ON_ACCENT } else { name_colour(col) });
            ui.label(if held { t.background_color(rgb(col)) } else { t });
        }
        let after = next.map_or("last line".into(), |(n, t, _)| format!("next: {n}: {t}"));
        ui.label(RichText::new(after).color(muted()));
        ui.add_space(4.0);
        let hint = if playing { "Hold Space while this line is spoken, then let go" } else { "Press Space to start the video" };
        ui.label(RichText::new(hint).color(accent_text()));
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{done} of {total} done")).color(muted()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            end = ui.add(primary("Finish")).on_hover_text("Esc").clicked();
            back = ui.add_enabled(done > 0, egui::Button::new("Redo last line")).on_hover_text("Backspace").clicked();
            let r = ui.add(egui::Button::new("Hold here").sense(Sense::click_and_drag())).on_hover_text("Same as Space");
            let down = r.is_pointer_button_down_on();
            if down != held && (down || r.drag_stopped() || r.clicked()) {
                key = Some(down);
            }
        });
    });
    ui.add_space(6.0);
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
