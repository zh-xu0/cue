//! Caption list, the customising panel and the tap-to-time strip.
use super::effect_list::{self, Of};
use super::*;
use crate::app::{App, Naming, Scope, Tab, TypedTime};
use crate::font::Lacks;
use crate::model::Style;
use crate::{tools, transcript};
use eframe::egui::{Align2, StrokeKind, Widget};
use std::borrow::Cow;

pub fn captions(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(bold("Captions", 15.0));
        let (n, fix) = (app.doc.captions.len(), app.to_fix());
        let wide = ui.available_width() > 150.0;
        if n > 0 && (wide || fix == 0) {
            ui.label(RichText::new(n.to_string()).color(muted()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, Icon::Plus, "Add a caption at the playhead (N)").clicked() {
                app.add_caption();
            }
            if fix > 0 {
                ui.spacing_mut().button_padding.x = 10.0;
                let long = format!("{fix} to fix");
                let b = named(ui.add(soft(if wide { &long } else { long.split(' ').next().unwrap() })), &long);
                if b.on_hover_text("Go to the next caption that has no time, has no words or says \"check\" (Ctrl+Down)").clicked() {
                    app.fix_next(false);
                }
            }
        });
    });
    if app.doc.captions.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.35).max(8.0));
            if ui.add(soft("Add captions")).clicked() {
                app.open_script();
            }
        });
        return;
    }
    find(app, ui);
    const H: f32 = 52.0;
    let reveal = std::mem::take(&mut app.reveal);
    let at = app.in_view().and_then(|id| app.doc.captions.iter().position(|c| c.id == id));
    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
    let place = ui.scope_id().with("place");
    if let (true, Some(i)) = (reveal, at) {
        // Stays still while the row can be seen already.
        let (y, tall) = (i as f32 * H, ui.available_height());
        let from = ui.data(|d| d.get_temp::<f32>(place)).unwrap_or(0.0);
        if y < from || y + H > from + tall {
            area = area.vertical_scroll_offset((y - tall * 0.4).max(0.0));
        }
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let (mut click, mut edit, mut more) = (None, None, None);
    let chosen = app.chosen();
    app.rows.clear();
    let filter = app.filter();
    let mut rows = Vec::new();
    let seen = area.show_rows(ui, H, app.doc.captions.len(), |ui, range| {
        for i in range {
            let c = &app.doc.captions[i];
            let s = &app.doc.speakers[c.speaker];
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::click());
            rows.push((c.id, r));
            let on = chosen.contains(&c.id);
            let showing = c.span().is_some_and(|(a, b)| a <= app.t && app.t < b);
            let box_ = r.shrink2(vec2(0.0, 2.0));
            let p = ui.painter_at(r);
            if resp.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                app.pointed = Some(c.id);
            }
            if on || resp.hovered() {
                p.rect_filled(box_, 12.0, if on { picked() } else { card_fill() });
            }
            if on && is_light() {
                p.rect_stroke(box_, 12.0, Stroke::new(1.5, mark()), StrokeKind::Inside);
            }
            let bar = Rect::from_center_size(pos2(r.left() + 11.0, r.center().y), vec2(if showing { 6.0 } else { 4.0 }, 28.0));
            p.rect_filled(bar, 3.0, rgb(s.color));
            p.rect_stroke(bar, 3.0, edge(s.color), StrokeKind::Outside);
            focus_ring(ui, &resp, box_.shrink(2.0), 10.0);
            let (when, col) = match (c.span(), c.check) {
                (Some((a, _)), true) => (format!("{}  check", clock(a)), warn()),
                (Some((a, _)), false) if c.unsure => (format!("{}  who?", clock(a)), warn()),
                (Some((a, _)), false) => (clock(a), muted()),
                (None, _) => ("no time".into(), warn()),
            };
            let time = p.text(r.right_top() + vec2(-10.0, 9.0), Align2::RIGHT_TOP, when, FontId::proportional(11.0), col);
            let (left, small) = (r.left() + 22.0, FontId::proportional(11.0));
            short_text(&p, pos2(left, r.top() + 9.0), &s.name, small, muted(), time.left() - 8.0 - left);
            let big = FontId::new(13.5, FontFamily::Name("bold".into()));
            let said = filter.hide(&c.text);
            let (text, col) = if said.trim().is_empty() { ("no words".into(), muted()) } else { (said.replace('\n', " "), super::text()) };
            short_text(&p, pos2(left, r.top() + 24.0), &text, big, col, r.right() - 10.0 - left);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{}: {said}", s.name)));
            if resp.clicked() {
                click = Some(c.id);
            }
            if resp.double_clicked() {
                edit = Some(c.id);
            }
            if resp.secondary_clicked() {
                more = Some(c.id);
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(place, seen.state.clamped_offset().y));
    app.rows = rows;
    if let Some(id) = click {
        if !app.choose(id, ui.input(|i| i.modifiers)) {
            app.select(id, true);
        }
    }
    if let Some(id) = edit {
        app.edit(id);
    }
    if let Some(id) = more {
        open_menu(app, ui, id);
    }
}

fn menu_id() -> egui::Id {
    egui::Id::unique("caption-menu")
}

pub fn menu_open(ctx: &egui::Context) -> bool {
    egui::Popup::is_id_open(ctx, menu_id())
}

/// Opens the menu of a caption that was right-clicked.
pub fn open_menu(app: &mut App, ui: &egui::Ui, id: u64) {
    app.aim_here();
    if !app.chosen().contains(&id) {
        app.select_only(Some(id));
        app.reveal = true;
    }
    let at = ui.input(|i| i.pointer.interact_pos()).unwrap_or_default();
    app.menu = Some((id, at));
    egui::Popup::open_id(ui.ctx(), menu_id());
}

/// What can be done with a caption, and the keys that do the same.
pub fn caption_menu(app: &mut App, root: &egui::Ui) {
    let ctx = root.ctx().clone();
    let Some((id, at)) = app.menu.filter(|m| menu_open(&ctx) && app.caption(m.0).is_some()) else {
        app.menu = None;
        return;
    };
    let many = app.chosen().len();
    let popup = egui::Popup::new(menu_id(), ctx, at, root.layer_id()).kind(egui::PopupKind::Menu).open_memory(None);
    popup.layout(egui::Layout::top_down_justified(egui::Align::Min)).gap(2.0).show(|ui| {
        ui.set_width(250.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        menu_heading(ui, &if many > 1 { format!("Give {many} captions to") } else { "Give to".into() }, true);
        let now = app.caption(id).map(|c| c.speaker).filter(|_| many < 2);
        let mut to = None;
        // In a low window the lines below need the room.
        let room = (ui.ctx().content_rect().height() - 398.0).clamp(70.0, 180.0);
        egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
            for (k, s) in app.doc.speakers.iter().enumerate() {
                let key = if k < 9 { (k + 1).to_string() } else { String::new() };
                if person_item(ui, s, &key, now == Some(k), &format!("Give to {}", s.name)).clicked() {
                    to = Some(k);
                }
            }
        });
        if let Some(k) = to {
            app.give(k);
        }
        ui.add_space(4.0);
        if many < 2 {
            let timed = app.caption(id).is_some_and(|c| c.span().is_some());
            if menu_item(ui, Icon::Play, "Hear it once", "R", timed) {
                app.play_once(id);
            }
            if menu_item(ui, Icon::Edit, "Type in it", "Enter", true) {
                app.edit(id);
            }
            let here = app.split_point().is_some_and(|s| app.doc.captions[s.0].id == id);
            if menu_item(ui, Icon::Split, "Split at the playhead", "S", here) {
                app.split();
            }
            if menu_item(ui, Icon::Merge, "Join with their next one", "M", app.merge_pair().is_some()) {
                app.merge();
            }
        } else if menu_item(ui, Icon::Merge, "Join them", "M", app.one_person()) {
            app.merge();
        }
        if menu_item(ui, Icon::Bigger, if app.shouted() { "Usual size" } else { "Bigger, for shouting" }, "H", true) {
            app.shout();
        }
        if menu_item(ui, Icon::Effect, if app.shaking() { "Stop shaking" } else { "Shake" }, "E", true) {
            app.shake();
        }
        let all = |what: &str| if many > 1 { format!("{what} {many} captions") } else { what.to_string() };
        if menu_item(ui, Icon::Cut, &all("Cut"), "Ctrl+X", true) {
            app.copy(true);
        }
        if menu_item(ui, Icon::Copy, &all("Copy"), "Ctrl+C", true) {
            app.copy(false);
        }
        if menu_item(ui, Icon::Paste, "Paste at the playhead", "Ctrl+V", app.copies.is_some()) {
            app.paste();
        }
        if menu_item(ui, Icon::Bin, &all("Delete"), "Delete", true) {
            app.delete_selected();
        }
    });
}

fn find(app: &mut App, ui: &mut egui::Ui) {
    if app.find.is_none() {
        return;
    }
    let found = app.found();
    let (mut next, mut all, mut close) = (false, false, false);
    let f = app.find.as_mut().unwrap();
    card(ui, |ui| {
        let edit = |text, hint| egui::TextEdit::singleline(text).hint_text(hint).margin(vec2(10.0, 6.0));
        ui.horizontal(|ui| {
            let width = ui.available_width() - 40.0;
            let what = named(ui.add(edit(&mut f.what, "Find").desired_width(width)), "Find");
            if what.changed() {
                f.changed = None;
            }
            if std::mem::take(&mut f.focus) {
                what.request_focus();
            }
            if what.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                (next, f.changed) = (true, None);
                what.request_focus();
            }
            close = icon_button(ui, Icon::Close, "Close (Esc)").clicked();
        });
        if named(ui.add(edit(&mut f.with, "Replace with").desired_width(f32::INFINITY)), "Replace with").changed() {
            f.changed = None;
        }
        all = ui.add_enabled(found > 0, plain("Replace all")).clicked();
        if !f.what.is_empty() {
            note(
                ui,
                match (f.changed, found) {
                    (Some(n), _) => format!("{} made", tools::count(n, "change")),
                    (None, 0) => "Not found".into(),
                    _ => format!("{found} found. Enter or F3 goes to the next."),
                },
            );
        }
    });
    ui.add_space(4.0);
    if next {
        app.find_next(false);
    }
    if all {
        app.replace_all();
    }
    if close {
        app.find = None;
    }
}

/// The text box for a person's name, in the window for the colours (`wide`) or
/// in the panel.
pub fn name_box(who: usize, wide: bool) -> egui::Id {
    egui::Id::unique("person").with((who, wide))
}

/// Name and colour for every person. `wide` has room for the quick colours.
pub fn speakers(app: &mut App, ui: &mut egui::Ui, wide: bool) {
    let (mut remove, mut typing, mut hear, mut call) = (None, None, None, None);
    // CUE heard these people, so one can listen to them, and say who they are.
    let voices = wide && app.found_voices();
    let spare = |app: &App, i: usize| app.doc.speakers.len() > 1 && !app.doc.captions.iter().any(|c| c.speaker == i);
    let all = Id::unique("whole name").with(wide);
    let mut whole_name = ui.data(|d| d.get_temp::<Option<usize>>(all)).flatten();
    let bins = app.doc.speakers.len() > 1;
    for i in 0..app.doc.speakers.len() {
        ui.push_id(i, |ui| {
            let unused = spare(app, i);
            ui.horizontal(|ui| {
                let s = &mut app.doc.speakers[i];
                // The number is the key that picks this person.
                let key = if i < 9 { (i + 1).to_string() } else { String::new() };
                let of = format!("Colour of {}", s.name);
                colour_dot(ui, &mut s.color, &key, &of);
                if voices {
                    let spoken = app.doc.captions.iter().any(|c| c.speaker == i && c.span().is_some());
                    let tip = format!("Hear {} (once more: another caption)", s.name);
                    if ui.add_enabled_ui(spoken, |ui| icon_button(ui, Icon::Play, &tip)).inner.clicked() {
                        hear = Some(i);
                    }
                }
                let known = if voices { app.who_it_may_be(i) } else { Vec::new() };
                let s = &mut app.doc.speakers[i];
                let extra = if wide { 216.0 } else { 0.0 } + if bins { 40.0 } else { 0.0 } + if known.is_empty() { 0.0 } else { 40.0 };
                let width = (ui.available_width() - extra).max(80.0);
                let old = s.name.clone();
                let name = egui::TextEdit::singleline(&mut s.name).id(name_box(i, wide)).desired_width(width).margin(vec2(10.0, 6.0));
                let name = named(ui.add(name), &format!("Name of person {}", i + 1));
                if name.has_focus() && app.naming.as_ref().is_none_or(|n| (n.who, n.wide) != (i, wide)) {
                    forget_undo(ui.ctx(), name.id);
                    // A name that CUE made up is there to be typed over.
                    if crate::settings::made_up(&old) {
                        whole_name = Some(i);
                    }
                }
                if name.has_focus() {
                    typing = Some(Naming { who: i, wide, old });
                }
                if !known.is_empty() {
                    let list = icon_button(ui, Icon::Down, &format!("Who is {}?", s.name));
                    egui::Popup::menu(&list).gap(4.0).show(|ui| {
                        ui.set_width(200.0);
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            for f in &known {
                                let person = crate::model::Speaker { name: f.name.clone(), color: f.color, pos: None, scale: None };
                                if person_item(ui, &person, "", false, &f.name).clicked() {
                                    call = Some((i, f.name.clone()));
                                }
                            }
                        });
                    });
                }
                if wide {
                    swatches(ui, &mut s.color, &of);
                }
                if bins {
                    let tip = format!("Remove {}", app.doc.speakers[i].name);
                    let bin = ui.add_enabled_ui(unused, |ui| icon_button(ui, Icon::Bin, &tip)).inner;
                    if bin.on_disabled_hover_text("Somebody with captions cannot be removed. Give the captions to another person first.").clicked() {
                        remove = Some(i);
                    }
                }
            });
        });
    }
    // Once the mouse is up, or it would put the cursor somewhere in the name.
    if let Some(i) = whole_name.filter(|_| !ui.input(|i| i.pointer.any_down())) {
        select_all(ui.ctx(), name_box(i, wide), &app.doc.speakers.get(i).map_or(String::new(), |s| s.name.clone()));
        whole_name = None;
    }
    ui.data_mut(|d| d.insert_temp(all, whole_name));
    // Before a name is finished: that can make two people one, and then the
    // numbers of these rows are no longer right.
    if let Some(k) = remove {
        app.remove_speaker(k);
    }
    if let Some(k) = hear {
        app.hear_person(k);
    }
    if let Some((k, name)) = call {
        app.name_person(k, &name);
        return;
    }
    // While the mouse is down no row may move, or it would let go over another.
    let down = ui.input(|i| i.pointer.any_down());
    if let Some(new) = typing.filter(|t| !down && app.naming.as_ref().is_none_or(|n| (n.who, n.wide) != (t.who, t.wide))) {
        // From one box straight to another.
        if let Some(n) = app.naming.replace(new) {
            app.finish_name(n);
        }
    }
    let (row, before) = (app.naming.as_ref().map(|n| n.who), app.doc.speakers.len());
    app.finish_naming();
    // Two people became one, and the rows below moved up. The Tab key goes on
    // to the one that is there now, instead of the one after.
    if let Some(k) = row.filter(|k| app.doc.speakers.len() < before && *k < app.doc.speakers.len()) {
        if ui.input(|i| i.key_pressed(egui::Key::Tab)) {
            ui.memory_mut(|m| m.request_focus(name_box(k, wide)));
        }
    }
}

pub fn add_person(app: &mut App, ui: &mut egui::Ui, wide: bool) {
    if ui.add(plain("Add person")).clicked() {
        let i = app.add_person();
        // Ready to be typed over at once.
        ui.memory_mut(|m| m.request_focus(name_box(i, wide)));
    }
    // With voices, every person has a list of their own.
    let friends = if wide && app.found_voices() { Vec::new() } else { app.absent_friends() };
    if !friends.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for f in &friends {
                let (name, cross) = name_button(ui, &f.name, "From an earlier video", &format!("Forget {}", f.name));
                if name.clicked() {
                    app.add_friend(f);
                }
                if cross.clicked() {
                    app.forget_friend(&f.name);
                }
            }
        });
    }
}

pub fn inspector(app: &mut App, ui: &mut egui::Ui) {
    tabs(ui, &mut app.tab, &[(Tab::Caption, "Caption"), (Tab::People, "People"), (Tab::Style, "Style")]);
    ui.add_space(4.0);
    // Another caption was clicked while a time was typed for this one.
    if app.typed_time.is_some_and(|t| app.tab != Tab::Caption || app.chosen() != [t.id]) {
        app.finish_typed_time();
    }
    let chosen = app.selected.and_then(|id| app.doc.captions.iter().position(|c| c.id == id));
    if chosen.is_none() {
        app.edit_text = false;
    }
    if app.tab == Tab::Style && app.fonts.open {
        return super::font_list::show(app, ui);
    }
    if app.effect_list.as_ref().is_some_and(|p| p.fits(app)) {
        return effect_list::show(app, ui);
    }
    app.effect_list = None;
    // The scroll bar goes in the margin, so that nothing moves when it appears.
    let mut room = ui.available_rect_before_wrap();
    let width = room.width();
    room.max.x += 9.0;
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room));
    ui.set_clip_rect(ui.clip_rect().expand2(vec2(7.0, 0.0)));
    ui.spacing_mut().scroll.floating_allocated_width = 0.0;
    let area = egui::ScrollArea::vertical().id_salt(app.tab as u8).auto_shrink([false, false]);
    area.show(&mut ui, |ui| {
        ui.set_max_width(width);
        match app.tab {
            Tab::Caption if app.chosen().len() > 1 => several(app, ui),
            Tab::Caption => match chosen {
                Some(i) => selected(app, ui, i),
                None => {
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() * 0.35).max(8.0));
                        note(ui, "Click a caption to change it.");
                    });
                }
            },
            Tab::People => {
                card(ui, |ui| {
                    speakers(app, ui, false);
                    add_person(app, ui, false);
                });
                if app.doc.speakers.len() > 1 {
                    note(
                        ui,
                        "The fastest way: play the video, and press each person's number while they talk. Give two people the same name to make them one.",
                    );
                }
            }
            Tab::Style => style(app, ui),
        }
        follow_focus(ui);
    });
    // Something was done for this caption, so the next key is for it as well.
    if app.tab == Tab::Caption && ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(room) {
        app.aim_here();
    }
}

/// More than one caption is chosen.
fn several(app: &mut App, ui: &mut egui::Ui) {
    let ids = app.chosen();
    card(ui, |ui| {
        small_heading(ui, &tools::count(ids.len(), "caption"));
        ui.horizontal(|ui| {
            let mut to = None;
            let list = egui::ComboBox::from_id_salt("who").selected_text("Give to").width(ui.available_width() - 120.0).show_ui(ui, |ui| {
                for (k, s) in app.doc.speakers.iter().enumerate() {
                    if person_item(ui, s, "", false, &s.name).clicked() {
                        to = Some(k);
                    }
                }
            });
            named(list.response, "Give these captions to");
            if let Some(k) = to {
                app.assign(k);
            }
            let shout = if app.shouted() { "Usual size (H)" } else { "Bigger, for shouting (H)" };
            if icon_button(ui, Icon::Bigger, shout).clicked() {
                app.shout();
            }
            let join = ui.add_enabled_ui(app.one_person(), |ui| icon_button(ui, Icon::Merge, "Join them (M)")).inner;
            if join.on_disabled_hover_text("Only captions of the same person can be joined").clicked() {
                app.merge();
            }
            if icon_button(ui, Icon::Bin, "Delete them (Delete)").clicked() {
                app.delete_selected();
            }
        });
        // The size of the first one, which all of them get.
        let first = app.selected.and_then(|id| app.doc.captions.iter().position(|c| c.id == id));
        if let Some(i) = first {
            if let Some(size) = size(app, ui, i) {
                for id in &ids {
                    super::preview::set_size(app, *id, Scope::Caption, size);
                }
            }
        }
        let moved = app.doc.captions.iter().any(|c| ids.contains(&c.id) && (c.pos.is_some() || c.scale.is_some()));
        if moved && ui.add(plain("Reset")).on_hover_text("Go back to the position and size of each person").clicked() {
            app.doc.captions.iter_mut().filter(|c| ids.contains(&c.id)).for_each(|c| (c.pos, c.scale) = (None, None));
        }
        note(ui, "Drag one of them on the timeline or on the video to move them all.");
    });
    effects(app, ui);
}

/// How the chosen captions move.
fn effects(app: &mut App, ui: &mut egui::Ui) {
    card(ui, |ui| {
        small_heading(ui, if app.chosen().len() > 1 { "Effects of these" } else { "Effects of this one" });
        effect_list::cards(app, ui, Of::Chosen);
    });
}

fn selected(app: &mut App, ui: &mut egui::Ui, i: usize) {
    let id = app.doc.captions[i].id;
    let censored = matches!(app.filter().hide(&app.doc.captions[i].text), Cow::Owned(_));
    let mut next = false;
    ui.push_id(id, |ui| {
        card(ui, |ui| {
            // Enter is done, Shift+Enter starts a new line.
            let text = ui.add(
                egui::TextEdit::multiline(&mut app.doc.captions[i].text)
                    .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .margin(vec2(10.0, 8.0))
                    .hint_text("What they said"),
            );
            let text = named(text, "Caption text");
            if text.gained_focus() {
                forget_undo(ui.ctx(), text.id);
            }
            if std::mem::take(&mut app.edit_text) {
                forget_undo(ui.ctx(), text.id);
                text.request_focus();
                text.scroll_to_me(None);
            }
            if text.has_focus() {
                app.text_box = Some((text.id, id));
                app.aim_here();
            }
            if text.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
                text.surrender_focus();
                next = ui.input(|i| i.modifiers.command);
            }
            match app.font.lacks(&app.doc.captions[i].text) {
                Lacks::Nothing => {}
                Lacks::Some => note(ui, "This font does not have some of these letters, so they come from another font."),
                Lacks::All => {
                    note(ui, "No font on this computer was found for some of these characters. The exported video may look different from the preview.")
                }
            }
            if censored {
                note(ui, "The video shows stars in this one.");
            }
            ui.horizontal(|ui| {
                let doc = &mut app.doc;
                let width = ui.available_width() - 40.0;
                // A long name must not push the bin out of the panel.
                let list = ui.scope(|ui| {
                    ui.set_max_width(width);
                    egui::ComboBox::from_id_salt("who").selected_text(doc.speakers[doc.captions[i].speaker].name.clone()).width(width).truncate().show_ui(
                        ui,
                        |ui| {
                            for (k, s) in doc.speakers.iter().enumerate() {
                                let who = &mut doc.captions[i].speaker;
                                if person_item(ui, s, "", *who == k, &s.name).clicked() {
                                    *who = k;
                                    doc.captions[i].unsure = false;
                                }
                            }
                        },
                    )
                });
                named(list.inner.response, "Who says it");
                if icon_button(ui, Icon::Bin, "Delete this caption (Delete)").clicked() {
                    app.delete_selected();
                }
            });
            if app.doc.captions.get(i).is_none_or(|c| c.id != id) {
                return;
            }
            let c = &mut app.doc.captions[i];
            if c.unsure {
                ui.label(RichText::new("CUE was not sure who says this.").color(warn()));
                if ui.add(soft("Right person")).clicked() {
                    c.unsure = false;
                }
            }
            if app.doc.captions[i].start.is_some() && app.doc.captions[i].end.is_some() {
                ui.columns(2, |col| {
                    time_box(app, &mut col[0], id, true);
                    time_box(app, &mut col[1], id, false);
                });
                let c = &mut app.doc.captions[i];
                if c.check {
                    ui.label(RichText::new("CUE was not sure about this time.").color(warn()));
                    if ui.add(soft("Looks right")).clicked() {
                        c.check = false;
                    }
                }
            } else {
                ui.label(RichText::new("No time yet").color(warn()));
            }
            ui.columns(2, |col| {
                for (ui, start, label, key) in col.iter_mut().zip([(true, "Start here", "I"), (false, "End here", "O")]).map(|(ui, (s, l, k))| (ui, s, l, k)) {
                    let b = ui.vertical_centered_justified(|ui| ui.add(plain(label).min_size(vec2(0.0, 30.0)))).inner;
                    if b.on_hover_text(format!("Use the time of the playhead ({key})")).clicked() {
                        app.set_edge(start);
                    }
                }
            });
            ui.horizontal(|ui| {
                let timed = app.doc.captions[i].span().is_some();
                if ui.add_enabled_ui(timed, |ui| icon_button(ui, Icon::Play, "Hear it once (R, or Ctrl+Space while typing)")).inner.clicked() {
                    app.play_once(id);
                }
                let tip = if app.looping.is_some() { "Stop (L)" } else { "Play this caption over and over (L)" };
                let icon = if app.looping.is_some() { Icon::Pause } else { Icon::Loop };
                if ui.add_enabled_ui(timed, |ui| icon_button(ui, icon, tip)).inner.clicked() {
                    app.toggle_loop();
                }
                let split = ui
                    .add_enabled_ui(app.split_point().is_some(), |ui| {
                        icon_button(ui, Icon::Split, "Split at the playhead (S, or Ctrl+B while typing to split at the cursor)")
                    })
                    .inner;
                if split.on_disabled_hover_text(app.why_no_split()).clicked() {
                    app.split();
                }
                let shout = if app.shouted() { "Usual size (H)" } else { "Bigger, for shouting (H)" };
                if icon_button(ui, Icon::Bigger, shout).clicked() {
                    app.shout();
                }
                let join = ui.add_enabled_ui(app.merge_pair().is_some(), |ui| icon_button(ui, Icon::Merge, "Join with this person's next caption (M)")).inner;
                if join.on_disabled_hover_text("This person says nothing soon after this caption").clicked() {
                    app.merge();
                }
            });
        });
    });
    if next {
        return app.edit_next(id);
    }
    let Some(i) = app.doc.captions.iter().position(|c| c.id == id) else { return };
    card(ui, |ui| {
        small_heading(ui, "Move and resize");
        let k = app.doc.captions[i].speaker;
        let who = app.doc.speakers[k].name.clone();
        let before = app.scope;
        tabs(ui, &mut app.scope, &[(Scope::All, "Everyone"), (Scope::Speaker, &who), (Scope::Caption, "This one")]);
        if app.scope != before {
            app.wanted_scope = app.scope;
        }
        if let Some(v) = size(app, ui, i) {
            super::preview::set_size(app, id, app.scope, v);
        }
        let (c, s) = (&app.doc.captions[i], &app.doc.speakers[k]);
        let moved = c.pos.is_some() || c.scale.is_some() || s.pos.is_some() || s.scale.is_some();
        if moved && ui.add(plain("Reset")).on_hover_text("Go back to the position and size everyone uses").clicked() {
            let (all, one) = (app.scope != Scope::Caption, &mut app.doc.captions[i]);
            let had = one.pos.take().is_some() | one.scale.take().is_some();
            if all || !had {
                (app.doc.speakers[k].pos, app.doc.speakers[k].scale) = (None, None);
            }
            app.scope = app.scope_of(id);
        }
    });
    effects(app, ui);
}

/// The start or the end of a caption, to drag or to type.
fn time_box(app: &mut App, ui: &mut egui::Ui, id: u64, start: bool) {
    let Some((a, b)) = app.caption(id).and_then(|c| c.start.zip(c.end)) else { return };
    let (now, max) = (if start { a } else { b }, app.duration());
    let name = if start { "Start time" } else { "End time" };
    let typed = app.typed_time.filter(|t| (t.id, t.start) == (id, start));
    let mut v = typed.map_or(now, |t| t.value);
    let good = std::cell::Cell::new(typed.is_none_or(|t| t.good));
    ui.spacing_mut().interact_size.x = ui.available_width();
    // A time outside the range stays until it is changed by hand.
    let edit = egui::DragValue::new(&mut v).speed(0.01).range(0.0..=max).clamp_existing_to_range(false).custom_formatter(|v, _| clock(v)).custom_parser(|s| {
        let t = transcript::parse_time(s).or_else(|| s.parse().ok()).filter(|v| v.is_finite());
        good.set(t.is_some());
        t
    });
    let r = named(edit.ui(ui), name).on_hover_text(name);
    if r.has_focus() {
        app.aim_here();
        app.typed_time = Some(TypedTime { id, start, value: v, good: good.get() });
    } else if typed.is_some() {
        // Esc leaves the time as it was.
        app.typed_time = Some(TypedTime { id, start, value: v, good: good.get() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) });
        app.finish_typed_time();
    } else if v != now && !r.lost_focus() {
        // Dragged, like an end on the timeline. The text that was in the box a
        // moment ago is not news.
        let beside = app.touching(id, start).filter(|_| !ui.input(|i| i.modifiers.alt));
        app.pull(id, start, v, beside);
    }
}

/// The size of a caption. Returns the new one when it is changed.
fn size(app: &App, ui: &mut egui::Ui, i: usize) -> Option<f32> {
    let k = app.doc.captions[i].speaker;
    let base = app.doc.style.size;
    let now = base * app.doc.captions[i].scale.or(app.doc.speakers[k].scale).unwrap_or(1.0);
    let mut new = None;
    labelled(ui, "Size", |ui| new = whole(ui, "Size", now * 1000.0, 30.0, 300.0, "").map(|v| v / 1000.0));
    new
}

fn style(app: &mut App, ui: &mut egui::Ui) {
    let slider = |ui: &mut egui::Ui, label: &str, v: &mut f32, lo: f32, hi: f32, unit: f32, sign: &str| {
        labelled(ui, label, |ui| {
            if let Some(x) = whole(ui, label, *v * unit, lo, hi, sign) {
                *v = x / unit;
            }
        });
    };
    section(ui, "Text", None, |ui| {
        super::font_list::button(app, ui);
        if let Some(n) = &app.font_note {
            ui.add(egui::Label::new(RichText::new(n).color(warn())).wrap());
        }
        let s = &mut app.doc.style;
        slider(ui, "Size", &mut s.size, 30.0, 300.0, 1000.0, "");
        slider(ui, "Line width", &mut s.max_width, 30.0, 100.0, 100.0, "%");
    });
    let s = &mut app.doc.style;
    let mut on = s.outline;
    section(ui, "Outline", Some(&mut on), |ui| {
        labelled(ui, "Colour", |ui| colour_dot(ui, &mut s.outline_color, "", "Outline colour"));
        slider(ui, "Thickness", &mut s.outline_width, 1.0, 15.0, 100.0, "");
    });
    s.outline = on;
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
    section(ui, "Effects", None, |ui| effect_list::cards(app, ui, Of::All));
    if app.info.as_ref().is_some_and(|i| i.height > i.width) {
        card(ui, |ui| {
            switch_row(ui, &mut app.settings.guide, "Show what phone apps cover").on_hover_text("G. It is never in the exported video.");
        });
    }
    if let Some(i) = &app.info {
        let default = Style { font: app.doc.style.font.clone(), ..Style::for_frame(i.width, i.height) };
        if app.doc.style != default && ui.add(plain("Reset style")).clicked() {
            app.doc.style = default;
        }
    }
}

/// Whether the window is so low that the video needs the room of every line.
fn low(window: f32) -> bool {
    window < 640.0
}

/// Height of the tap-to-time strip.
pub fn tap_height(window: f32) -> f32 {
    if low(window) {
        120.0
    } else {
        172.0
    }
}

pub fn tap(app: &mut App, ui: &mut egui::Ui) {
    let filter = app.filter();
    let Some(tap) = &app.tap else { return };
    let line = |k: usize| {
        let c = tap.queue.get(k).and_then(|id| app.caption(*id))?;
        let s = &app.doc.speakers[c.speaker];
        Some((s.name.clone(), filter.hide(&c.text).into_owned(), s.color))
    };
    let (now, next) = (line(tap.done), line(tap.done + 1));
    let (held, done, total) = (tap.pressed.is_some(), tap.done, tap.queue.len());
    let playing = app.player.is_some();
    let over = !playing && app.t >= app.duration() - 0.05;
    let low = low(ui.ctx().content_rect().height());
    let after = next.map_or("Last caption".into(), |(n, t, _)| format!("Next: {n}: {t}"));
    let (mut key, mut back, mut skip, mut end) = (None, false, false, false);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        if let Some((name, text, col)) = now {
            let mut top = egui::text::LayoutJob::default();
            let plain = |c| egui::TextFormat::simple(FontId::proportional(13.5), c);
            top.append(&name, 0.0, plain(name_colour(col)));
            top.append(&format!("{} of {total}", done + 1), 10.0, plain(muted()));
            if low {
                top.append(&after, 10.0, plain(muted()));
            }
            ui.add(egui::Label::new(top).truncate());
            // Two smaller lines if it does not fit on one.
            let ink = if held { on_colour(col) } else { name_colour(col) };
            let (text, bold) = (text.replace('\n', " "), FontFamily::Name("bold".into()));
            let wide = ui.painter().layout_no_wrap(text.clone(), FontId::new(24.0, bold.clone()), ink).size().x;
            let font = FontId::new(if low || wide > ui.available_width() { 17.0 } else { 24.0 }, bold);
            let mut line = egui::text::LayoutJob::simple(text, font, ink, 0.0);
            line.wrap.max_rows = if low { 1 } else { 2 };
            if held {
                line.sections[0].format.background = rgb(col);
            }
            ui.add(egui::Label::new(line).wrap());
        }
        if !low || total <= done {
            ui.add(egui::Label::new(RichText::new(after).color(muted())).truncate());
        }
        let hint = match (playing, over) {
            (true, _) => "Hold Space while this caption is spoken",
            (_, true) => "The video has ended. Redo a caption, or finish.",
            _ => "Press Space to start",
        };
        ui.label(bold(hint, 13.0).color(accent_text()));
    });
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        ui.horizontal(|ui| {
            if ui.available_width() < 420.0 {
                ui.spacing_mut().button_padding.x = 10.0;
            }
            at_right(ui, "tap", |ui| {
                let r = ui.add(plain("Hold here").sense(Sense::click_and_drag())).on_hover_text("Same as Space");
                let down = r.is_pointer_button_down_on();
                // Only a change counts: the press that starts the video times nothing.
                if down != app.holding {
                    app.holding = down;
                    key = Some(down);
                }
                skip = ui.add(plain("Skip")).on_hover_text("Leave this caption as it is (Down)").clicked();
                back = ui.add_enabled(done > 0, plain("Redo last")).on_hover_text("Backspace. The left arrow only goes 2 seconds back.").clicked();
                end = ui.add(primary("Finish")).on_hover_text("Esc").clicked();
            });
        });
    });
    if let Some(k) = key {
        app.tap_key(k);
    }
    if back {
        app.tap_back();
    }
    if skip {
        app.tap_skip();
    }
    if end {
        app.end_tap();
    }
}
