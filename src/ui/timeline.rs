//! Transport controls and the caption blocks, one row per person.
use super::icons::Icon;
use super::{accent, clock, edge, icon_button, icons, ink, is_light, line, muted, name_colour, on_colour, rgb};
use crate::app::App;
use eframe::egui::{self, pos2, vec2, Align2, FontId, PointerButton, Rect, Sense, Stroke, StrokeKind};

/// Height of a row to start with, and the most it grows to.
const ROW: f32 = 28.0;
const TALL: f32 = 64.0;
const RULER: f32 = 22.0;
const NAMES: f32 = 84.0;
/// Height of the scroll bar and the gap above it.
const BAR: f32 = 14.0;

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Start,
    End,
    Body,
}

struct Drag {
    id: u64,
    grip: Grip,
    from: (f64, f64),
    grab: f64,
}

pub struct Timeline {
    /// Points per second; 0 means fit the whole video.
    zoom: f32,
    scroll: f64,
    drag: Option<Drag>,
    /// Where each visible block was last drawn.
    blocks: Vec<(u64, Rect)>,
    /// Seconds in view, and the width they are drawn in.
    span: f64,
    width: f32,
    /// The handle of the scroll bar, and where on it the mouse took hold.
    handle: Rect,
    hold: Option<f32>,
    top: f32,
    /// The playhead and whether the video was playing, one frame ago.
    was: (f64, bool),
}

impl Timeline {
    pub fn block(&self, id: u64) -> Option<Rect> {
        self.blocks.iter().find(|b| b.0 == id).map(|b| b.1)
    }
    /// First and last second in view.
    pub fn view(&self) -> (f64, f64) {
        (self.scroll, self.scroll + self.span)
    }
    pub fn handle(&self) -> Rect {
        self.handle
    }
    /// Where the rows of blocks begin; the times are written just above.
    pub fn block_top(&self) -> f32 {
        self.top
    }
    fn shows(&self, t: f64) -> bool {
        (self.scroll..=self.scroll + self.span).contains(&t)
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Timeline {
            zoom: 0.0, scroll: 0.0, drag: None, blocks: Vec::new(), span: 0.0, width: 0.0,
            handle: Rect::ZERO, hold: None, top: 0.0, was: (0.0, false),
        }
    }
}

pub fn height(app: &App) -> f32 {
    RULER + 72.0 + BAR + ROW * app.doc.speakers.len().clamp(2, 6) as f32
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    transport(app, ui);
    let rows = app.doc.speakers.len().max(1);
    let visible = ui.available_height() - RULER - BAR - 4.0;
    let row = (visible / rows as f32).clamp(9.0, TALL);
    let (rect, resp) = ui.allocate_exact_size(ui.available_size() - vec2(0.0, BAR), Sense::click_and_drag());
    let lane = Rect::from_min_max(pos2(rect.left() + NAMES, rect.bottom() + 4.0), pos2(rect.right(), rect.bottom() + BAR));
    let bar = ui.interact(lane, ui.scope_id().with("scroll"), Sense::click_and_drag());
    let paint = ui.painter_at(rect);
    paint.rect_filled(rect, 12.0, ink());
    let track = Rect::from_min_max(pos2(rect.left() + NAMES, rect.top()), rect.max);
    let total = app.duration().max(0.1);
    let fit = track.width() / total as f32;
    let mut pps = if app.timeline.zoom <= 0.0 { fit } else { app.timeline.zoom.max(fit) };

    let playing = app.player.is_some();
    let seen = app.timeline.shows(app.timeline.was.0);
    if resp.hovered() || bar.hovered() {
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
        if zoom != 1.0 {
            let m = resp.hover_pos().or(bar.hover_pos()).map_or(track.left(), |p| p.x.max(track.left()));
            let at = app.timeline.scroll + ((m - track.left()) / pps) as f64;
            pps = (pps * zoom).clamp(fit, 600.0f32.max(fit));
            app.timeline.zoom = pps;
            app.timeline.scroll = at - ((m - track.left()) / pps) as f64;
        }
        app.timeline.scroll -= ((scroll.x + scroll.y * WHEEL) / pps) as f64;
        // The middle button takes hold of the timeline itself.
        let pull = ui.input(|i| if i.pointer.middle_down() { i.pointer.delta().x } else { 0.0 });
        app.timeline.scroll -= (pull / pps) as f64;
    }
    let span = (track.width() / pps) as f64;
    let room = (total - span).max(0.0);
    (app.timeline.span, app.timeline.width) = (span, track.width());
    app.timeline.scroll = app.timeline.scroll.clamp(0.0, room);
    follow(app, ui, playing, seen);
    app.timeline.scroll = app.timeline.scroll.clamp(0.0, room);
    scroll_bar(app, ui, &bar, room, total);
    let scroll = app.timeline.scroll;
    let x_of = |t: f64| track.left() + ((t - scroll) * pps as f64) as f32;
    let t_of = |x: f32| (scroll + ((x - track.left()) / pps) as f64).clamp(0.0, total);

    // Ruler
    let step = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0]
        .into_iter()
        .find(|s| *s as f32 * pps > 70.0)
        .unwrap_or(1800.0);
    let mut n = (scroll / step).floor();
    while n * step <= scroll + span {
        let x = x_of(n * step);
        if x >= track.left() {
            paint.line_segment([pos2(x, rect.top() + 14.0), pos2(x, rect.bottom())], Stroke::new(1.0, line()));
            let label = clock(n * step);
            let label = if step >= 1.0 { &label[..label.len() - 3] } else { &label };
            paint.text(pos2(x + 3.0, rect.top() + 4.0), Align2::LEFT_TOP, label, FontId::proportional(10.5), muted());
        }
        n += 1.0;
    }

    // Blocks
    let top = rect.top() + RULER;
    app.timeline.top = top;
    let mouse = resp.hover_pos();
    let mut over = None;
    let clip = ui.painter_at(track);
    for (i, s) in app.doc.speakers.iter().enumerate() {
        let y = top + row * i as f32;
        ui.painter_at(Rect::from_min_max(rect.min, pos2(track.left() - 4.0, rect.bottom()))).text(
            pos2(rect.left() + if is_light() { 16.0 } else { 12.0 }, y + row / 2.0),
            Align2::LEFT_CENTER,
            &s.name,
            FontId::proportional((row * 0.55).min(13.0)),
            name_colour(s.color),
        );
        if is_light() {
            let dot = Rect::from_min_size(pos2(rect.left() + 7.0, y + row * 0.25), vec2(5.0, row * 0.5));
            paint.rect_filled(dot, 1.5, rgb(s.color));
            paint.rect_stroke(dot, 1.5, edge(), StrokeKind::Outside);
        }
    }
    app.timeline.blocks.clear();
    for c in &app.doc.captions {
        let Some((a, b)) = c.span() else { continue };
        let y = top + row * c.speaker as f32;
        let r = Rect::from_min_max(pos2(x_of(a), y + 2.0), pos2(x_of(b).max(x_of(a) + 3.0), y + row - 2.0));
        if r.right() < track.left() || r.left() > track.right() {
            continue;
        }
        app.timeline.blocks.push((c.id, r));
        let col = rgb(app.doc.speakers[c.speaker].color);
        let sel = app.selected == Some(c.id);
        clip.rect_filled(r, 7.0, col.gamma_multiply(if sel { 1.0 } else { 0.72 }));
        clip.rect_stroke(r, 7.0, edge(), StrokeKind::Inside);
        if sel {
            clip.rect_stroke(r, 7.0, Stroke::new(2.0, accent()), StrokeKind::Outside);
        }
        if r.width() > 24.0 && row > 14.0 {
            let ink = on_colour(app.doc.speakers[c.speaker].color);
            clip.with_clip_rect(r.shrink(3.0).intersect(track)).text(
                r.left_center() + vec2(8.0, 0.0),
                Align2::LEFT_CENTER,
                &c.text,
                FontId::proportional((row * 0.42).clamp(11.5, 15.0)),
                ink,
            );
        }
        if let Some(m) = mouse.filter(|m| track.contains(*m) && r.expand2(vec2(3.0, 0.0)).contains(*m)) {
            let edge = (r.width() / 4.0).min(7.0);
            let grip = if m.x < r.left() + edge {
                Grip::Start
            } else if m.x > r.right() - edge {
                Grip::End
            } else {
                Grip::Body
            };
            over = Some((c.id, grip, (a, b)));
        }
    }
    let x = x_of(app.t);
    clip.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(2.0, accent()));
    clip.rect_filled(Rect::from_center_size(pos2(x, rect.top() + 5.0), vec2(10.0, 10.0)), 4.0, accent());

    if app.tap.is_some() {
        return;
    }
    let icon = app.timeline.drag.as_ref().map(|d| d.grip).or(over.map(|o| o.1));
    match icon {
        Some(Grip::Body) => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
        Some(_) => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
        None => {}
    }
    if resp.dragged_by(PointerButton::Primary) {
        // Held at either end, the timeline keeps moving that way.
        if let Some(m) = ui.input(|i| i.pointer.interact_pos()) {
            let past = (m.x - (track.right() - EDGE)).max(0.0) - (track.left() + EDGE - m.x).max(0.0);
            if past != 0.0 && room > 0.0 {
                let dt = ui.input(|i| i.stable_dt).min(0.05);
                app.timeline.scroll += (past.clamp(-60.0, 60.0) * 14.0 * dt / pps) as f64;
                ui.ctx().request_repaint();
            }
        }
    }
    // Decide on the press itself, before the pointer has moved off a thin edge.
    let pressed = resp.contains_pointer() && ui.input(|i| i.pointer.primary_pressed());
    if pressed {
        app.timeline.drag = None;
        if let (Some((id, grip, from)), Some(m)) = (over, mouse) {
            app.selected = Some(id);
            app.reveal = true;
            app.timeline.drag = Some(Drag { id, grip, from, grab: t_of(m.x) });
        }
    }
    if resp.double_clicked() {
        if let Some((id, ..)) = over {
            app.edit(id);
        }
    }
    let at = ui.input(|i| i.pointer.interact_pos());
    if let Some(d) = &app.timeline.drag {
        if let (true, Some(m)) = (resp.dragged_by(PointerButton::Primary), at) {
            let by = t_of(m.x) - d.grab;
            let (id, grip, from) = (d.id, d.grip, d.from);
            drag_block(app, id, grip, from, by, 7.0 / pps as f64, total);
        }
    } else if (resp.dragged_by(PointerButton::Primary) || pressed) && at.is_some() {
        let t = t_of(at.unwrap().x);
        if (t - app.t).abs() > 1e-6 {
            app.stop();
            app.seek(t);
        }
    }
    if !ui.input(|i| i.pointer.any_down()) {
        app.timeline.drag = None;
    }
}

/// Points moved for each point of the mouse wheel.
const WHEEL: f32 = 2.5;
/// How close to the ends a drag starts moving the timeline.
const EDGE: f32 = 24.0;

/// Keeps the playhead in view, unless the timeline was scrolled away from it.
fn follow(app: &mut App, ui: &egui::Ui, playing: bool, seen: bool) {
    let (t, tl) = (app.t, &mut app.timeline);
    let was = std::mem::replace(&mut tl.was, (t, playing));
    if tl.shows(t) || ui.input(|i| i.pointer.any_down()) {
        return;
    }
    if playing && was.1 {
        // It ran off the end of what is showing: turn the page.
        if seen && t > was.0 {
            tl.scroll = t - tl.span * 0.1;
        }
    } else if playing || t != was.0 {
        // The video was started, or a caption elsewhere was chosen.
        tl.scroll = t - tl.span * 0.3;
    }
}

/// `room` is how many seconds the timeline can scroll.
fn scroll_bar(app: &mut App, ui: &egui::Ui, bar: &egui::Response, room: f64, total: f64) {
    let (lane, tl) = (bar.rect, &mut app.timeline);
    let len = (lane.width() * (tl.span / total).min(1.0) as f32).max(36.0).min(lane.width());
    let free = lane.width() - len;
    let place = |scroll: f64| {
        let x = if room > 0.0 { free * (scroll / room) as f32 } else { 0.0 };
        Rect::from_min_size(lane.min + vec2(x, 0.0), vec2(len, lane.height()))
    };
    if room > 0.0 {
        if let Some(m) = ui.input(|i| i.pointer.interact_pos()) {
            if bar.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) {
                // Beside the handle, the handle jumps to the mouse.
                let now = place(tl.scroll);
                tl.hold = Some(if now.contains(m) { m.x - now.left() } else { len / 2.0 });
            }
            if let (Some(hold), true) = (tl.hold, free > 0.0) {
                tl.scroll = (((m.x - hold - lane.left()) / free) as f64 * room).clamp(0.0, room);
            }
        }
    }
    if !ui.input(|i| i.pointer.primary_down()) {
        tl.hold = None;
    }
    tl.handle = place(tl.scroll);
    let paint = ui.painter_at(lane);
    let round = lane.height() / 2.0;
    paint.rect_filled(lane, round, ink());
    if room > 0.0 {
        let fill = match (tl.hold, bar.hovered()) {
            (Some(_), _) => accent(),
            (None, true) => muted(),
            _ => muted().gamma_multiply(0.6),
        };
        paint.rect_filled(tl.handle, round, fill);
    }
}

fn drag_block(app: &mut App, id: u64, grip: Grip, from: (f64, f64), by: f64, reach: f64, total: f64) {
    // Edges stick to the playhead and to other captions' edges.
    let mut marks = vec![app.t, 0.0, total];
    marks.extend(app.doc.captions.iter().filter(|c| c.id != id).filter_map(|c| c.span()).flat_map(|(a, b)| [a, b]));
    let snap = |t: f64| {
        marks
            .iter()
            .copied()
            .filter(|m| (m - t).abs() < reach)
            .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
    };
    let (a, b) = from;
    const MIN: f64 = 0.05;
    let (na, nb) = match grip {
        Grip::Start => (snap(a + by).unwrap_or(a + by).clamp(0.0, (b - MIN).max(0.0)), b),
        Grip::End => (a, snap(b + by).unwrap_or(b + by).clamp(a + MIN, total.max(a + MIN))),
        Grip::Body => {
            let shift = snap(a + by).map(|s| s - a).or(snap(b + by).map(|s| s - b)).unwrap_or(by);
            let shift = shift.clamp(-a, (total - b).max(-a));
            (a + shift, b + shift)
        }
    };
    if let Some(c) = app.caption_mut(id) {
        (c.start, c.end) = (Some(na), Some(nb));
        c.check = false;
    }
}

fn transport(app: &mut App, ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let layout = |right: bool| {
        let l = egui::Align::Center;
        egui::UiBuilder::new().max_rect(r).layout(if right { egui::Layout::right_to_left(l) } else { egui::Layout::left_to_right(l) })
    };
    // Play sits in the middle of the window, under the video.
    let middle = Rect::from_center_size(r.center(), vec2(40.0, 40.0));
    let play = ui.interact(middle, ui.scope_id().with("play"), Sense::click());
    let (icon, name) = if app.player.is_some() { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
    play.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    ui.painter().circle_filled(middle.center(), if play.hovered() { 20.0 } else { 18.5 }, accent());
    icons::draw(ui.painter(), middle.center(), 21.0, icon, super::ON_ACCENT);
    if play.on_hover_text("Space").clicked() {
        app.toggle_play();
    }
    ui.scope_builder(layout(false), |ui| {
        ui.add_space(4.0);
        ui.monospace(clock(app.t));
        ui.label(egui::RichText::new(format!("/ {}", clock(app.duration()))).color(muted()));
        ui.add_space(4.0);
        let now = app.speed;
        egui::ComboBox::from_id_salt("speed").width(62.0).selected_text(format!("{now}x")).show_ui(ui, |ui| {
            for s in [0.5, 0.75, 1.0] {
                ui.selectable_value(&mut app.speed, s, format!("{s}x"));
            }
        });
        if app.speed != now && app.player.is_some() {
            app.play();
        }
    });
    ui.scope_builder(layout(true), |ui| {
        if app.tap.is_none() {
            if icon_button(ui, Icon::Fit, "Show the whole video").clicked() {
                app.timeline.zoom = 0.0;
            }
            for (icon, tip, f) in [(Icon::Plus, "Zoom in (Ctrl+scroll)", 1.6f32), (Icon::Minus, "Zoom out (Ctrl+scroll)", 1.0 / 1.6)] {
                if icon_button(ui, icon, tip).clicked() {
                    zoom(app, f);
                }
            }
            ui.add_space(8.0);
        }
        ui.spacing_mut().slider_width = 80.0;
        ui.spacing_mut().interact_size.y = 24.0;
        ui.visuals_mut().selection.bg_fill = accent();
        let v = ui.add(egui::Slider::new(&mut app.volume, 0.0..=1.0).show_value(false)).on_hover_text("Volume");
        if (v.drag_stopped() || (v.changed() && !v.dragged())) && app.player.is_some() {
            app.play();
        }
        let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
        icons::draw(ui.painter(), r.center(), 18.0, Icon::Sound, muted());
    });
}

fn zoom(app: &mut App, f: f32) {
    let fit = (app.timeline.width / app.duration().max(0.1) as f32).max(0.01);
    let old = app.timeline.zoom.max(fit);
    let new = (old * f).clamp(fit, 600.0f32.max(fit));
    // Keep the playhead still on screen, or the middle if it is out of view.
    let tl = &mut app.timeline;
    let still = if tl.shows(app.t) { app.t } else { tl.scroll + tl.span / 2.0 };
    tl.scroll = still - (still - tl.scroll) * (old / new) as f64;
    tl.zoom = new;
}
