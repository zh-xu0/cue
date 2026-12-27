//! The controls the panels and windows are built from.
use super::icons::{self, Icon};
use super::*;
use eframe::egui::{Align2, Response, Role, StrokeKind, WidgetInfo};

pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(bold(text, 18.0));
}

pub fn small_heading(ui: &mut egui::Ui, text: &str) {
    ui.label(bold(text, 14.0));
}

pub fn note(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text).color(muted()).size(12.5)).wrap());
}

/// The main button of a view.
pub fn primary(text: &str) -> Primary {
    Primary(egui::Button::new(bold(text, 13.5).color(ON_ACCENT)).corner_radius(18))
}

pub struct Primary(egui::Button<'static>);

impl Primary {
    pub fn min_size(self, size: egui::Vec2) -> Self {
        Primary(self.0.min_size(size))
    }
}

impl egui::Widget for Primary {
    fn ui(self, ui: &mut egui::Ui) -> Response {
        let before = ui.style().clone();
        let w = &mut ui.visuals_mut().widgets;
        // Clearly different under the mouse, and again when it is pressed.
        for (state, t) in [(&mut w.inactive, 0.0), (&mut w.hovered, 0.35), (&mut w.active, 0.5)] {
            state.weak_bg_fill = accent().lerp_to_gamma(if is_light() { Color32::BLACK } else { Color32::WHITE }, if is_light() { t * 0.4 } else { t });
        }
        let r = ui.add(self.0);
        ui.set_style(before);
        r
    }
}

/// Controls at the right end of the room that is left. The Tab key goes through
/// them from left to right, unlike in a layout that begins at the right.
pub fn at_right(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui)) {
    let (id, room) = (ui.scope_id().with(name), ui.available_rect_before_wrap());
    let was = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(room.width());
    let area = room.with_min_x(room.right() - was);
    let place = egui::UiBuilder::new().max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Center));
    let now = ui.scope_builder(place, add).response.rect.width();
    // How wide they are is only known afterwards.
    if (now - was).abs() > 0.1 {
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_discard("the controls at the right have another size");
    }
}

/// Shows which control the keyboard is on.
pub fn focus_ring(ui: &egui::Ui, r: &Response, area: Rect, round: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(area, round, Stroke::new(2.0, super::text()), StrokeKind::Outside);
    }
}

/// A quieter button in the accent colour.
pub fn soft(text: &str) -> egui::Button<'static> {
    egui::Button::new(bold(text, 12.5).color(accent_text())).fill(picked()).corner_radius(18)
}

/// Any other button.
pub fn plain(text: &str) -> egui::Button<'static> {
    egui::Button::new(bold(text, 13.0).color(super::text())).corner_radius(18)
}

fn dim(ui: &egui::Ui, c: Color32) -> Color32 {
    if ui.is_enabled() {
        c
    } else {
        c.gamma_multiply(0.5)
    }
}

/// Draws an icon, fainter if it cannot be used. Its parts lie over each other,
/// which shows if they are see-through, so it is then drawn in a solid colour.
fn icon_in(ui: &egui::Ui, at: egui::Pos2, size: f32, icon: Icon, col: Color32, on: bool) {
    let mut p = ui.painter().clone();
    p.set_opacity(1.0);
    icons::draw(&p, at, size, icon, if on { col } else { panel().lerp_to_gamma(col, 0.45) });
}

/// Scrolls to what the Tab key has just reached. For the end of a scroll area.
pub fn follow_focus(ui: &egui::Ui) {
    let (ctx, key) = (ui.ctx(), ui.scope_id().with("was on"));
    let now = ctx.memory(|m| m.focused());
    let was = ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or(key, now), now));
    // The mouse only reaches what can be seen already.
    if now == was || ctx.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
        return;
    }
    if let Some(r) = now.and_then(|id| ctx.read_response(id)).filter(|r| ui.min_rect().intersects(r.rect) && r.layer_id == ui.layer_id()) {
        ui.scroll_to_rect(r.rect.expand(6.0), None);
    }
}

/// Names a control for screen readers, where the name is not part of it.
pub fn named(r: Response, name: &str) -> Response {
    r.ctx.accesskit_node_builder(r.id, |node| node.set_label(name.to_string()));
    r
}

/// The same, with the middle of its left side at `at`.
pub fn short_line(p: &egui::Painter, at: egui::Pos2, text: &str, font: FontId, col: Color32, width: f32) {
    let tall = p.layout_no_wrap("A".into(), font.clone(), col).size().y;
    short_text(p, at - vec2(0.0, tall / 2.0), text, font, col, width);
}

/// Writes one line, with "…" where it runs out of room.
pub fn short_text(p: &egui::Painter, at: egui::Pos2, text: &str, font: FontId, col: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, col);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    let galley = p.layout_job(job);
    p.galley(at, galley, col);
}

/// Forgets what Ctrl+Z would bring back in a text box, when typing begins in
/// it. The same box is used for other captions, people and videos, and words
/// from there must not come back here.
pub fn forget_undo(ctx: &egui::Context, id: Id) {
    if let Some(mut s) = egui::text_edit::TextEditState::load(ctx, id) {
        s.clear_undoer();
        s.store(ctx, id);
    }
}

/// Ends typing when something is taken hold of with the mouse, as a click does.
/// Otherwise the next key would still be for the text box.
pub fn end_typing(ui: &egui::Ui) {
    ui.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
}

/// Selects everything in a text box, so that the next letter replaces it.
pub fn select_all(ctx: &egui::Context, id: Id, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut s = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
    s.store(ctx, id);
}

/// A button with only a picture. `tip` names it on hover and for screen readers.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let on = ui.is_enabled();
    // The shortcut in brackets is for the eye only.
    let name = tip.split(" (").next().unwrap_or(tip).to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, on, &name));
    if resp.hovered() || resp.has_focus() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp)) {
        ui.painter().rect_filled(r, 10.0, if resp.is_pointer_button_down_on() { hover() } else { raised() });
    }
    icon_in(ui, r.center(), 19.0, icon, super::text(), on);
    focus_ring(ui, &resp, r.shrink(1.0), 10.0);
    resp.on_hover_text(tip)
}

/// A name to press, with a cross after it that takes it away. Returns both.
pub fn name_button(ui: &mut egui::Ui, name: &str, tip: &str, cross: &str) -> (Response, Response) {
    const CROSS: f32 = 26.0;
    let mut job = egui::text::LayoutJob::simple_singleline(name.into(), FontId::new(12.5, super::bold_family()), accent_text());
    job.wrap = egui::text::TextWrapping::truncate_at_width((ui.max_rect().width() - CROSS - 12.0).clamp(20.0, 180.0));
    let galley = ui.painter().layout_job(job);
    // In one piece, so that the cross never goes to the next line by itself.
    let size = vec2(12.0 + galley.size().x + CROSS, ui.spacing().interact_size.y.max(26.0));
    let (r, whole) = ui.allocate_exact_size(size, Sense::hover());
    let (left, right) = r.split_left_right_at_x(r.right() - CROSS);
    let a = ui.interact(left, whole.id.with("name"), Sense::click());
    let b = ui.interact(right, whole.id.with("cross"), Sense::click());
    a.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    b.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), cross));
    ui.painter().rect_filled(r, 18.0, if a.hovered() { hover() } else { picked() });
    ui.painter().galley(egui::pos2(r.left() + 12.0, r.center().y - galley.size().y / 2.0), galley, accent_text());
    let at = right.center() - vec2(2.0, 0.0);
    if b.hovered() {
        ui.painter().circle_filled(at, 10.0, hover());
    }
    icons::draw(ui.painter(), at, 13.0, Icon::Close, if b.hovered() { super::text() } else { accent_text() });
    focus_ring(ui, &a, r, 18.0);
    focus_ring(ui, &b, Rect::from_center_size(at, vec2(20.0, 20.0)), 10.0);
    (a.on_hover_text(tip), b.on_hover_text(cross))
}

/// A word and how many there are of it, in one piece.
pub fn tally(ui: &mut egui::Ui, word: &str, n: usize) -> Response {
    let mut job = egui::text::LayoutJob::default();
    let font = FontId::new(12.5, super::bold_family());
    job.append(word, 0.0, egui::TextFormat::simple(font.clone(), super::text()));
    job.append(&n.to_string(), 8.0, egui::TextFormat::simple(font, accent_text()));
    let galley = ui.painter().layout_job(job);
    let (r, resp) = ui.allocate_exact_size(galley.size() + vec2(22.0, 10.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{word}: {n}")));
    ui.painter().rect_filled(r, 18.0, raised());
    ui.painter().galley(r.center() - galley.size() / 2.0, galley, super::text());
    resp
}

/// A line in a menu. `key` does the same and is shown at its end.
pub fn menu_item(ui: &mut egui::Ui, icon: Icon, label: &str, key: &str, on: bool) -> bool {
    ui.add_enabled_ui(on, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, on, label));
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, 10.0, raised());
        }
        focus_ring(ui, &resp, r.shrink(2.0), 9.0);
        icon_in(ui, r.left_center() + vec2(20.0, 0.0), 18.0, icon, accent_text(), on);
        ui.painter().text(r.left_center() + vec2(42.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(13.5), dim(ui, super::text()));
        ui.painter().text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, key, FontId::proportional(12.0), dim(ui, muted()));
        resp.clicked()
    })
    .inner
}

/// One person in a list or menu, with their colour in front.
pub fn person_item(ui: &mut egui::Ui, s: &crate::model::Speaker, key: &str, on: bool, name: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    if resp.hovered() || resp.has_focus() || on {
        ui.painter().rect_filled(r, 10.0, if on { picked() } else { raised() });
    }
    focus_ring(ui, &resp, r.shrink(2.0), 9.0);
    ui.painter().circle(r.left_center() + vec2(20.0, 0.0), 6.0, rgb(s.color), edge(s.color));
    short_line(ui.painter(), r.left_center() + vec2(42.0, 0.0), &s.name, FontId::proportional(13.5), super::text(), r.width() - 70.0);
    ui.painter().text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, key, FontId::proportional(12.0), muted());
    resp
}

/// The name of the lines below it in a menu, with a line above unless it is the first.
pub fn menu_heading(ui: &mut egui::Ui, text: &str, first: bool) {
    if !first {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 11.0), Sense::hover());
        ui.painter().hline(r.shrink(10.0).x_range(), r.center().y, Stroke::new(1.0, line()));
    }
    ui.horizontal(|ui| {
        ui.add_space(11.0);
        ui.label(RichText::new(text).color(muted()).size(12.5));
    });
}

/// A rounded group of controls.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(card_fill())
        .stroke(Stroke::new(1.0, line()))
        .corner_radius(14)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn switch(ui: &mut egui::Ui, on: &mut bool, label: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    switch_at(ui, r, resp, on, label)
}

/// A switch with the words that belong to it, which can be pressed as well.
pub fn switch_row(ui: &mut egui::Ui, on: &mut bool, label: &str) -> Response {
    let words = ui.painter().layout_no_wrap(label.into(), FontId::proportional(13.5), super::text());
    let (r, resp) = ui.allocate_exact_size(vec2(46.0 + words.size().x, 24.0), Sense::click());
    ui.painter().galley(pos2(r.left() + 46.0, r.center().y - words.size().y / 2.0), words, super::text());
    let at = Rect::from_center_size(r.left_center() + vec2(19.0, 0.0), vec2(38.0, 22.0));
    switch_at(ui, at, resp, on, label).on_hover_cursor(CursorIcon::PointingHand)
}

fn switch_at(ui: &egui::Ui, r: Rect, mut resp: Response, on: &mut bool, label: &str) -> Response {
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, label));
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let off = if resp.hovered() { colours().press } else { hover() };
    let p = ui.painter();
    p.rect(r, 11.0, dim(ui, off.lerp_to_gamma(accent(), t)), Stroke::new(1.0, dim(ui, colours().rail.lerp_to_gamma(accent(), t))), StrokeKind::Inside);
    focus_ring(ui, &resp, r.expand(1.0), 12.0);
    let x = egui::lerp(r.left() + 11.0..=r.right() - 11.0, t);
    p.circle_filled(pos2(x, r.center().y), 8.0, dim(ui, if *on { ON_ACCENT } else { panel() }));
    resp
}

/// A row of choices of which one is on.
pub fn tabs<T: PartialEq + Copy>(ui: &mut egui::Ui, now: &mut T, choices: &[(T, &str)]) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter().rect_filled(r, 12.0, ink());
    let w = (r.width() - 6.0) / choices.len() as f32;
    for (i, (v, label)) in choices.iter().enumerate() {
        let one = Rect::from_min_size(r.min + vec2(3.0 + w * i as f32, 3.0), vec2(w, r.height() - 6.0));
        let resp = ui.interact(one, ui.scope_id().with(("tab", i, choices.len())), Sense::click());
        let on = *now == *v;
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, *label));
        if on || resp.hovered() {
            ui.painter().rect_filled(one, 10.0, if on { picked() } else { raised() });
        }
        if on && is_light() {
            ui.painter().rect_stroke(one, 10.0, Stroke::new(1.5, mark()), StrokeKind::Inside);
        }
        focus_ring(ui, &resp, one.shrink(1.0), 9.0);
        let font = FontId::new(12.5, super::bold_family());
        let col = dim(ui, if on { accent_text() } else { muted() });
        let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), font, col);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w - 10.0);
        let text = ui.painter().layout_job(job);
        ui.painter().galley(one.center() - text.size() / 2.0, text, col);
        if resp.clicked() {
            *now = *v;
        }
    }
}

/// A card whose contents can be folded away, with a switch if it can be off.
pub fn section(ui: &mut egui::Ui, title: &str, mut on: Option<&mut bool>, add: impl FnOnce(&mut egui::Ui)) {
    card(ui, |ui| {
        let id = ui.scope_id().with(("section", title));
        let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(on.is_none());
        let (r, head) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
        focus_ring(ui, &head, r.expand(2.0), 8.0);
        let usable = on.as_ref().is_none_or(|b| **b);
        head.widget_info(|| WidgetInfo::labeled(Role::Button, usable, format!("{title} settings")));
        if head.clicked() && usable {
            open = !open;
        }
        if let Some(b) = on.as_mut() {
            let at = Rect::from_min_size(pos2(r.right() - 38.0, r.top() + 1.0), vec2(38.0, 22.0));
            let hit = ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| switch(ui, b, title)).inner;
            if hit.changed() {
                open = **b;
            }
        }
        let usable = on.as_ref().is_none_or(|b| **b);
        let icon = if open && usable { Icon::Down } else { Icon::Right };
        icon_in(ui, r.left_center() + vec2(7.0, 0.0), 16.0, icon, muted(), usable && ui.is_enabled());
        let font = FontId::new(13.5, super::bold_family());
        ui.painter().text(r.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, title, font, dim(ui, super::text()));
        ui.data_mut(|d| d.insert_temp(id, open));
        if open && usable {
            ui.add_space(2.0);
            add(ui);
        }
    });
}

/// A name on the left and a control beside it.
pub fn labelled(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        // As tall as the boxes in it, or the name sits higher than they do.
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(78.0, 30.0), Sense::hover());
            ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(13.0), dim(ui, muted()));
            add(ui);
        });
    });
}

/// A whole-number slider. Returns the new value only when it was moved: the
/// widget rounds what it shows, and that must not alter the project by itself.
pub fn whole(ui: &mut egui::Ui, name: &str, value: f32, lo: f32, hi: f32, unit: &str) -> Option<f32> {
    let shown = value.round().clamp(lo, hi);
    let mut v = shown;
    ui.spacing_mut().button_padding.x = 6.0;
    ui.spacing_mut().interact_size.x = 64.0;
    ui.spacing_mut().slider_width = (ui.available_width() - 64.0 - ui.spacing().item_spacing.x).max(40.0);
    ui.visuals_mut().selection.bg_fill = accent();
    named(ui.add(egui::Slider::new(&mut v, lo..=hi).fixed_decimals(0).suffix(unit)), name);
    (v != shown).then_some(v)
}

/// A round patch of colour. Clicking it offers the quick colours and a picker.
pub fn colour_dot(ui: &mut egui::Ui, color: &mut [u8; 3], inside: &str, tip: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), tip));
    let p = ui.painter();
    p.circle_filled(r.center(), 13.0, rgb(*color));
    p.circle_stroke(r.center(), 13.0, if resp.hovered() { Stroke::new(2.0, mark()) } else { Stroke::new(1.0, line()) });
    focus_ring(ui, &resp, r, 14.0);
    p.text(r.center(), Align2::CENTER_CENTER, inside, FontId::new(12.5, super::bold_family()), on_colour(*color));
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).gap(6.0).show(|ui| {
        ui.horizontal(|ui| swatches(ui, color, tip));
        ui.add_space(4.0);
        picker(ui, color);
    });
    resp.on_hover_text(tip);
}

/// Black or white, whichever can be read on this colour.
pub fn on_colour(c: [u8; 3]) -> Color32 {
    let on = |ink| contrast(ink, rgb(c));
    if on(ON_ACCENT) >= on(Color32::WHITE) {
        ON_ACCENT
    } else {
        Color32::WHITE
    }
}

/// The quick colours. `of` says what they colour, for screen readers.
pub fn swatches(ui: &mut egui::Ui, color: &mut [u8; 3], of: &str) {
    const NAMES: [&str; 8] = ["White", "Green", "Light blue", "Red", "Yellow", "Pink", "Orange", "Purple"];
    ui.spacing_mut().item_spacing.x = 5.0;
    for (c, name) in crate::model::PALETTE.into_iter().zip(NAMES) {
        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), *color == c, format!("{of}: {name}")));
        ui.painter().circle_filled(r.center(), 9.0, rgb(c));
        ui.painter().circle_stroke(r.center(), 9.0, edge(c));
        if *color == c {
            ui.painter().circle_stroke(r.center(), 11.0, Stroke::new(2.0, mark()));
        }
        focus_ring(ui, &resp, r.expand(1.0), 12.0);
        if resp.clicked() {
            *color = c;
        }
    }
}

/// A square of shades, a bar of hues, and the colour's code to copy or type.
fn picker(ui: &mut egui::Ui, color: &mut [u8; 3]) {
    use egui::ecolor::{Hsva, HsvaGamma};
    let id = ui.scope_id().with("shade");
    let to_hsv = |c: [u8; 3]| HsvaGamma::from(Hsva::from_srgb(c));
    let to_rgb = |h: f32, s: f32, v: f32| Hsva::from(HsvaGamma { h, s, v, a: 1.0 }).to_srgb();
    // Greys have no hue of their own, so remember the one that was chosen.
    let mut c = match ui.data(|d| d.get_temp::<([u8; 3], HsvaGamma)>(id)) {
        Some((of, c)) if of == *color => c,
        _ => to_hsv(*color),
    };
    let wide = 8.0 * 22.0 + 7.0 * 5.0;
    // For the mouse. With the keyboard, the code below does the same.
    let (square, a) = ui.allocate_exact_size(vec2(wide, 130.0), Sense::CLICK | Sense::DRAG);
    let (bar, b) = ui.allocate_exact_size(vec2(wide, 16.0), Sense::CLICK | Sense::DRAG);
    let mut moved = false;
    if let Some(m) = a.interact_pointer_pos() {
        c.s = ((m.x - square.left()) / square.width()).clamp(0.0, 1.0);
        c.v = 1.0 - ((m.y - square.top()) / square.height()).clamp(0.0, 1.0);
        moved = true;
    }
    if let Some(m) = b.interact_pointer_pos() {
        c.h = ((m.x - bar.left()) / bar.width()).clamp(0.0, 0.999);
        moved = true;
    }
    let mesh = |area: Rect, nx: usize, ny: usize, at: &dyn Fn(f32, f32) -> [u8; 3]| {
        let mut m = egui::Mesh::default();
        for y in 0..=ny {
            for x in 0..=nx {
                let (u, v) = (x as f32 / nx as f32, y as f32 / ny as f32);
                m.colored_vertex(area.min + vec2(u * area.width(), v * area.height()), rgb(at(u, v)));
                if x < nx && y < ny {
                    let (i, w) = ((y * (nx + 1) + x) as u32, nx as u32 + 1);
                    m.add_triangle(i, i + 1, i + w);
                    m.add_triangle(i + 1, i + w, i + w + 1);
                }
            }
        }
        ui.painter().add(m);
    };
    mesh(square, 16, 16, &|u, v| to_rgb(c.h, u, 1.0 - v));
    mesh(bar, 36, 1, &|u, _| to_rgb(u, 1.0, 1.0));
    let ring = |at: egui::Pos2, fill: [u8; 3]| {
        ui.painter().circle(at, 7.0, rgb(fill), Stroke::new(2.0, Color32::WHITE));
        ui.painter().circle_stroke(at, 8.5, Stroke::new(1.0, Color32::from_black_alpha(160)));
    };
    ring(square.min + vec2(c.s * square.width(), (1.0 - c.v) * square.height()), to_rgb(c.h, c.s, c.v));
    ring(pos2(bar.left() + c.h * bar.width(), bar.center().y), to_rgb(c.h, 1.0, 1.0));
    if moved {
        *color = to_rgb(c.h, c.s, c.v);
        ui.data_mut(|d| d.insert_temp(id, (*color, c)));
    }

    let typed = id.with("code");
    let code = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
    let mut text = ui.data(|d| d.get_temp::<String>(typed)).unwrap_or(code);
    // Nothing happens while this is not a code.
    let good = parse_code(&text).is_some();
    let col = if good { super::text() } else { super::warn() };
    let edit = ui.horizontal(|ui| {
        let edit = ui.add(egui::TextEdit::singleline(&mut text).text_color(col).desired_width(90.0).margin(vec2(10.0, 5.0)));
        if !good {
            ui.label(RichText::new("Not a colour").color(super::warn()));
        }
        edit
    });
    let edit = named(edit.inner, "Colour code");
    if edit.has_focus() {
        if let Some(c) = parse_code(&text) {
            *color = c;
        }
        ui.data_mut(|d| d.insert_temp(typed, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(typed));
    }
}

/// Reads a colour such as "#12ab9f", or "#f80" for "#ff8800".
fn parse_code(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    let long: String = s.chars().flat_map(|c| [c, c]).collect();
    let s = if s.len() == 3 { &long } else { s };
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_codes() {
        assert_eq!(parse_code(" #12aB9f "), Some([0x12, 0xab, 0x9f]));
        assert_eq!(parse_code("00ff00"), Some([0, 255, 0]));
        assert_eq!(parse_code("#f80"), Some([0xff, 0x88, 0]));
        assert!(parse_code("#ff").is_none() && parse_code("#+12345").is_none() && parse_code("éé12").is_none());
    }
}
