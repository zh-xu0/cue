//! Caption list, the customising panel and the tap-to-time strip.
use super::*;
use crate::app::{App, Scope, Tab};
use crate::model::Style;
use crate::{tools, transcript};
use eframe::egui::{Align2, StrokeKind, Widget};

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
            if ui.add(soft("Add transcript")).clicked() {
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
            let (left, small) = (r.left() + 22.0, FontId::proportional(11.0));
            short_text(&p, pos2(left, r.top() + 9.0), &s.name, small, muted(), time.left() - 8.0 - left);
            let big = FontId::new(13.5, FontFamily::Name("bold".into()));
            let (text, col) = if c.text.trim().is_empty() { ("no text".into(), muted()) } else { (c.text.replace('\n', " "), super::text()) };
            short_text(&p, pos2(left, r.top() + 24.0), &text, big, col, r.right() - 10.0 - left);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{}: {}", s.name, c.text)));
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

/// Opens the menu of a caption that was right-clicked.
pub fn open_menu(app: &mut App, ui: &egui::Ui, id: u64) {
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
    let Some((id, at)) = app.menu.filter(|m| egui::Popup::is_id_open(&ctx, menu_id()) && app.caption(m.0).is_some()) else {
        app.menu = None;
        return;
    };
    let many = app.chosen().len();
    let popup = egui::Popup::new(menu_id(), ctx, at, root.layer_id()).kind(egui::PopupKind::Menu).open_memory(None);
    popup.layout(egui::Layout::top_down_justified(egui::Align::Min)).gap(2.0).show(|ui| {
        ui.set_width(230.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(2.0);
        ui.label(RichText::new(if many > 1 { format!("Give {many} captions to") } else { "Give to".into() }).color(muted()).size(12.5));
        let now = app.caption(id).map(|c| c.speaker).filter(|_| many < 2);
        let mut to = None;
        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
            for (k, s) in app.doc.speakers.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, now == Some(k), format!("Give to {}", s.name)));
                if resp.hovered() || resp.has_focus() || now == Some(k) {
                    ui.painter().rect_filled(r, 10.0, if now == Some(k) { picked() } else { raised() });
                }
                focus_ring(ui, &resp, r.shrink(2.0), 9.0);
                ui.painter().circle(r.left_center() + vec2(20.0, 0.0), 6.0, rgb(s.color), edge());
                short_line(ui.painter(), r.left_center() + vec2(42.0, 0.0), &s.name, FontId::proportional(13.5), super::text(), r.width() - 70.0);
                if k < 9 {
                    ui.painter().text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, k + 1, FontId::proportional(12.0), muted());
                }
                if resp.clicked() {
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
            if menu_item(ui, Icon::Play, "Play", "", timed) {
                app.play_once(id);
            }
            if menu_item(ui, Icon::Edit, "Edit", "Enter", true) {
                app.edit(id);
            }
            let here = app.split_point().is_some_and(|s| app.doc.captions[s.0].id == id);
            if menu_item(ui, Icon::Split, "Split at the playhead", "S", here) {
                app.split();
            }
            if menu_item(ui, Icon::Merge, "Join with the next", "M", app.merge_pair().is_some()) {
                app.merge();
            }
        }
        let label = if many > 1 { format!("Delete {many} captions") } else { "Delete".into() };
        if menu_item(ui, Icon::Bin, &label, "Del", true) {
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
        ui.horizontal(|ui| {
            let width = ui.available_width() - 72.0;
            if named(ui.add(edit(&mut f.with, "Replace with").desired_width(width)), "Replace with").changed() {
                f.changed = None;
            }
            all = ui.add_enabled(found > 0, plain("All")).on_hover_text("Replace all").clicked();
        });
        if !f.what.is_empty() {
            note(ui, match (f.changed, found) {
                (Some(n), _) => format!("{} made", tools::count(n, "change")),
                (None, 0) => "Not found".into(),
                _ => format!("{found} found. Enter or F3 goes to the next."),
            });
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

/// Name and colour for every person. `wide` has room for the quick colours.
pub fn speakers(app: &mut App, ui: &mut egui::Ui, wide: bool) {
    let (mut remove, mut typing) = (None, None);
    let spare = |app: &App, i: usize| app.doc.speakers.len() > 1 && !app.doc.captions.iter().any(|c| c.speaker == i);
    // Every row leaves room for the bin if any row has one.
    let bins = (0..app.doc.speakers.len()).any(|i| spare(app, i));
    for i in 0..app.doc.speakers.len() {
        ui.push_id(i, |ui| {
            let unused = spare(app, i);
            ui.horizontal(|ui| {
                let s = &mut app.doc.speakers[i];
                // The number is the key that picks this person.
                let key = if i < 9 { (i + 1).to_string() } else { String::new() };
                colour_dot(ui, &mut s.color, &key, "Change colour");
                let extra = if wide { 230.0 } else { 0.0 } + if bins { 40.0 } else { 0.0 };
                let width = (ui.available_width() - extra).max(80.0);
                let name = named(ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(width).margin(vec2(10.0, 6.0))), "Name");
                if name.has_focus() {
                    typing = Some((i, name.id));
                }
                if wide {
                    swatches(ui, &mut s.color);
                }
                if unused && icon_button(ui, Icon::Bin, "Remove").clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if typing.is_some() && typing != app.naming {
        // From one box straight to another.
        if let Some((i, _)) = std::mem::replace(&mut app.naming, typing) {
            app.finish_name(i);
        }
    }
    app.finish_naming();
    if let Some(k) = remove {
        app.remove_speaker(k);
    }
}

pub fn add_person(app: &mut App, ui: &mut egui::Ui) {
    if ui.add(plain("Add person")).clicked() {
        app.add_person();
    }
    let friends = app.absent_friends();
    if !friends.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for f in &friends {
                if ui.add(soft(&f.name)).on_hover_text("From an earlier video").clicked() {
                    app.add_friend(f);
                }
            }
        });
    }
}

pub fn inspector(app: &mut App, ui: &mut egui::Ui) {
    tabs(ui, &mut app.tab, &[(Tab::Caption, "Caption"), (Tab::People, "People"), (Tab::Style, "Style")]);
    ui.add_space(4.0);
    let chosen = app.selected.and_then(|id| app.doc.captions.iter().position(|c| c.id == id));
    if chosen.is_none() {
        app.edit_text = false;
    }
    if app.tab == Tab::Style && app.fonts.open {
        return super::font_list::show(app, ui);
    }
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
                note(ui, "Press a person's number to give them the selected caption. Give two people the same name to make them one.");
            }
        }
        Tab::Style => style(app, ui),
    }
    });
}

/// More than one caption is chosen.
fn several(app: &mut App, ui: &mut egui::Ui) {
    let ids = app.chosen();
    card(ui, |ui| {
        small_heading(ui, &tools::count(ids.len(), "caption"));
        ui.horizontal(|ui| {
            let mut to = None;
            let list = egui::ComboBox::from_id_salt("who").selected_text("Give to").width(ui.available_width() - 40.0).show_ui(ui, |ui| {
                for (k, s) in app.doc.speakers.iter().enumerate() {
                    if ui.selectable_label(false, RichText::new(&s.name).color(name_colour(s.color))).clicked() {
                        to = Some(k);
                    }
                }
            });
            named(list.response, "Give these captions to");
            if let Some(k) = to {
                app.assign(k);
            }
            if icon_button(ui, Icon::Bin, "Delete (Del)").clicked() {
                app.delete_selected();
            }
        });
        note(ui, "Drag one of them on the timeline or on the video to move them all.");
    });
}

fn selected(app: &mut App, ui: &mut egui::Ui, i: usize) {
    let id = app.doc.captions[i].id;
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
            if std::mem::take(&mut app.edit_text) {
                text.request_focus();
                text.scroll_to_me(None);
            }
            if text.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
                text.surrender_focus();
                next = ui.input(|i| i.modifiers.command);
            }
            let missing = {
                let face = app.font.face();
                crate::emoji::units(&app.doc.captions[i].text)
                    .filter(|u| u.emoji.is_none())
                    .filter_map(|u| u.text.chars().next())
                    .any(|c| !c.is_whitespace() && face.glyph_index(c).is_none())
            };
            if missing {
                note(ui, "This font is missing some of these characters. The export will borrow them from another font, so they will look different from the preview.");
            }
            if app.doc.captions[i].text.chars().any(crate::font::joins) {
                note(ui, "CUE shows the letters of this language one by one. The exported video joins and orders them properly.");
            }
            ui.horizontal(|ui| {
                let doc = &mut app.doc;
                let width = ui.available_width() - 40.0;
                let list = egui::ComboBox::from_id_salt("who")
                    .selected_text(doc.speakers[doc.captions[i].speaker].name.clone())
                    .width(width)
                    .show_ui(ui, |ui| {
                        for (k, s) in doc.speakers.iter().enumerate() {
                            let name = RichText::new(&s.name).color(name_colour(s.color));
                            ui.selectable_value(&mut doc.captions[i].speaker, k, name);
                        }
                    });
                named(list.response, "Who says it");
                if icon_button(ui, Icon::Bin, "Delete (Del)").clicked() {
                    app.delete_selected();
                }
            });
            if app.doc.captions.get(i).is_none_or(|c| c.id != id) {
                return;
            }
            let max = app.duration();
            let c = &mut app.doc.captions[i];
            if let (Some(a), Some(b)) = (&mut c.start, &mut c.end) {
                ui.columns(2, |col| {
                    // Returns whether it was dragged rather than typed.
                    let time = |ui: &mut egui::Ui, name: &str, v: &mut f64| {
                        ui.spacing_mut().interact_size.x = ui.available_width();
                        // A time outside the range stays until it is changed by hand.
                        let edit = egui::DragValue::new(v)
                            .speed(0.01)
                            .range(0.0..=max)
                            .clamp_existing_to_range(false)
                            .update_while_editing(false)
                            .custom_formatter(|v, _| clock(v))
                            .custom_parser(|s| transcript::parse_time(s).or_else(|| s.parse().ok()).filter(|v| v.is_finite()));
                        named(edit.ui(ui), name).on_hover_text(name).dragged()
                    };
                    const MIN: f64 = 0.05;
                    let (from, to) = (*a, *b);
                    let pulled = time(&mut col[0], "Start time", a);
                    if *a != from && *a > to - MIN {
                        if pulled {
                            *a = (to - MIN).max(0.0);
                        } else {
                            // A time typed after the end moves the whole caption.
                            *a = a.min((max - (to - from)).max(0.0));
                            *b = *a + (to - from);
                        }
                    }
                    let end = *b;
                    let pulled = time(&mut col[1], "End time", b);
                    if *b != end && *b < *a + MIN {
                        if !pulled {
                            *a = (*b - (to - from)).max(0.0);
                        }
                        *b = b.max(*a + MIN);
                    }
                    c.check &= (*a, *b) == (from, to);
                });
                if c.check {
                    ui.label(RichText::new("CUE was not sure about this time.").color(warn()).size(12.5));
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
                let tip = if app.looping.is_some() { "Stop (L)" } else { "Play this caption over and over (L)" };
                let icon = if app.looping.is_some() { Icon::Pause } else { Icon::Loop };
                if ui.add_enabled_ui(timed, |ui| icon_button(ui, icon, tip)).inner.clicked() {
                    app.toggle_loop();
                }
                let split = ui.add_enabled_ui(app.split_point().is_some(), |ui| icon_button(ui, Icon::Split, "Split at the playhead (S)")).inner;
                if split.on_disabled_hover_text(app.why_no_split()).clicked() {
                    app.split();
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
        if let Some(v) = whole(ui, "Size", now * 1000.0, 30.0, 300.0, "") {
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
            if let Some(x) = whole(ui, label, *v * unit, lo, hi, sign) {
                *v = x / unit;
            }
        });
    };
    section(ui, "Text", None, |ui| {
        super::font_list::button(app, ui);
        if let Some(n) = &app.font_note {
            ui.add(egui::Label::new(RichText::new(n).color(warn()).size(12.5)).wrap());
        }
        let s = &mut app.doc.style;
        slider(ui, "Size", &mut s.size, 30.0, 300.0, 1000.0, "");
        slider(ui, "Up / down", &mut s.pos[1], 5.0, 97.0, 100.0, "%");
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
    let mut on = s.pop;
    section(ui, "Pop-in", Some(&mut on), |ui| {
        slider(ui, "Bounce", &mut s.overshoot, 100.0, 160.0, 100.0, "%");
        let ms = (s.grow_ms + s.settle_ms) as f32;
        labelled(ui, "Length", |ui| {
            if let Some(ms) = whole(ui, "Length", ms, 40.0, 600.0, " ms") {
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
pub const TAP: f32 = 172.0;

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
    let over = !playing && app.t >= app.duration() - 0.05;
    let (mut key, mut back, mut skip, mut end) = (None, false, false, false);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        if let Some((name, text, col)) = now {
            let mut top = egui::text::LayoutJob::default();
            let plain = |c| egui::TextFormat::simple(FontId::proportional(13.5), c);
            top.append(&name, 0.0, plain(name_colour(col)));
            top.append(&format!("{} of {total}", done + 1), 10.0, plain(muted()));
            ui.add(egui::Label::new(top).truncate());
            // Two smaller lines if it does not fit on one.
            let ink = if held { on_colour(col) } else { name_colour(col) };
            let (text, bold) = (text.replace('\n', " "), FontFamily::Name("bold".into()));
            let wide = ui.painter().layout_no_wrap(text.clone(), FontId::new(24.0, bold.clone()), ink).size().x;
            let font = FontId::new(if wide > ui.available_width() { 17.0 } else { 24.0 }, bold);
            let mut line = egui::text::LayoutJob::simple(text, font, ink, 0.0);
            line.wrap.max_rows = 2;
            if held {
                line.sections[0].format.background = rgb(col);
            }
            ui.add(egui::Label::new(line).wrap());
        }
        let after = next.map_or("Last caption".into(), |(n, t, _)| format!("Next: {n}: {t}"));
        ui.add(egui::Label::new(RichText::new(after).color(muted())).truncate());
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
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                end = ui.add(primary("Finish")).on_hover_text("Esc").clicked();
                back = ui.add_enabled(done > 0, plain("Redo last")).on_hover_text("Backspace").clicked();
                skip = ui.add(plain("Skip")).on_hover_text("Leave this caption as it is (Down)").clicked();
                let r = ui.add(plain("Hold here").sense(Sense::click_and_drag())).on_hover_text("Same as Space");
                let down = r.is_pointer_button_down_on();
                // Only a change counts: the press that starts the video times nothing.
                if down != app.holding {
                    app.holding = down;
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
    if skip {
        app.tap_skip();
    }
    if end {
        app.end_tap();
    }
}
