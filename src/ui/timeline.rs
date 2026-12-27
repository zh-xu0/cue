//! Transport controls and the caption blocks, one row per person.
use super::icons::Icon;
use super::{accent, at_right, clock, edge, end_typing, icon_button, icons, ink, is_light, line, mark, muted, name_colour, on_colour, rgb, short_line};
use crate::app::App;
use eframe::egui::emath::GuiRounding;
use eframe::egui::{self, pos2, vec2, FontId, PointerButton, Rect, Sense, Stroke, StrokeKind};

/// Height of a row to start with, and the most it grows to.
const ROW: f32 = 28.0;
/// With more people than fit at this height, the rows scroll.
const LOW: f32 = 18.0;
const TALL: f32 = 110.0;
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
    /// Other captions that change as well, and where they were: the rest of a
    /// group, or the one that touches this end.
    rest: Vec<(u64, f64, f64)>,
    /// Holding still is not dragging, however long it lasts.
    moved: bool,
    /// Whether it may stick to the place where it was. After a split the playhead
    /// stands there, and small changes would do nothing.
    returns: bool,
    check: bool,
}

pub struct Timeline {
    /// Points per second; 0 means fit the whole video.
    zoom: f32,
    scroll: f64,
    /// How far the rows are scrolled up, in points.
    down: f32,
    drag: Option<Drag>,
    /// The mouse holds the playhead.
    scrubbing: bool,
    /// Esc was pressed, so the mouse does nothing until it is let go.
    ignore: bool,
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
    pub fn scrubbing(&self) -> bool {
        self.scrubbing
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
    /// Shows the whole video.
    pub fn fit(&mut self) {
        self.zoom = 0.0;
    }
    fn shows(&self, t: f64) -> bool {
        (self.scroll..=self.scroll + self.span).contains(&t)
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Timeline {
            zoom: 0.0,
            scroll: 0.0,
            down: 0.0,
            drag: None,
            scrubbing: false,
            ignore: false,
            blocks: Vec::new(),
            span: 0.0,
            width: 0.0,
            handle: Rect::ZERO,
            hold: None,
            top: 0.0,
            was: (0.0, false),
        }
    }
}

/// Which part of its row each caption gets: number and count. Usually all of
/// it, but captions of one person at the same time share it, so that none of
/// them is hidden behind another.
fn lanes(spans: &[Option<(usize, f64, f64)>]) -> Vec<(usize, usize)> {
    let mut place = vec![(0, 1); spans.len()];
    let mut order: Vec<_> = spans.iter().enumerate().filter_map(|(i, s)| s.map(|(who, a, b)| (who, a, b, i))).collect();
    order.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
    let mut group: Vec<usize> = Vec::new();
    let mut ends: Vec<f64> = Vec::new(); // of the last caption in each lane
    let mut before = usize::MAX;
    for (who, a, b, i) in order {
        // A few pictures too many hide nothing.
        let free = |end: f64| end <= a + 0.05;
        if who != before || ends.iter().all(|e| free(*e)) {
            group.clear();
            ends.clear();
        }
        before = who;
        let lane = match ends.iter().position(|e| free(*e)) {
            Some(k) => k,
            None if ends.len() < 3 => ends.len(),
            None => 2,
        };
        ends.resize(ends.len().max(lane + 1), b);
        ends[lane] = b;
        place[i].0 = lane;
        group.push(i);
        for k in &group {
            place[*k].1 = ends.len();
        }
    }
    place
}

fn put(app: &mut App, id: u64, a: f64, b: f64) {
    if let Some(c) = app.caption_mut(id) {
        (c.start, c.end) = (Some(a), Some(b));
    }
}

/// Puts captions that are being dragged back. Returns false if none are.
pub fn cancel(app: &mut App) -> bool {
    let Some(d) = app.timeline.drag.take() else { return false };
    app.timeline.ignore = true;
    if d.moved {
        for (id, a, b) in d.rest.into_iter().chain([(d.id, d.from.0, d.from.1)]) {
            put(app, id, a, b);
        }
        if let Some(c) = app.caption_mut(d.id) {
            c.check = d.check;
        }
    }
    true
}

pub fn height(app: &App) -> f32 {
    RULER + 72.0 + BAR + ROW * app.doc.speakers.len().clamp(2, 6) as f32
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    transport(app, ui);
    let rows = app.doc.speakers.len().max(1);
    let visible = ui.available_height() - RULER - BAR - 4.0;
    // Whole rows, also when there are more of them than fit.
    let fit = (visible / LOW).floor().max(1.0);
    let row = (visible / (rows as f32).min(fit)).clamp(LOW, TALL);
    let hidden = (row * rows as f32 - visible).max(0.0);
    let (rect, resp) = ui.allocate_exact_size(ui.available_size() - vec2(0.0, BAR), Sense::CLICK | Sense::DRAG);
    let lane = Rect::from_min_max(pos2(rect.left() + NAMES, rect.bottom() + 4.0), pos2(rect.right(), rect.bottom() + BAR));
    let bar = ui.interact(lane, ui.scope_id().with("scroll"), Sense::CLICK | Sense::DRAG);
    let names = Rect::from_min_max(pos2(rect.left(), rect.top() + RULER), pos2(lane.left(), rect.bottom()));
    if app.reveal {
        // Brings the row of the selected caption into view.
        if let Some(k) = app.selected.and_then(|id| app.caption(id)).map(|c| c.speaker as f32) {
            app.timeline.down = app.timeline.down.clamp((row * (k + 1.0) - visible).max(0.0), row * k);
        }
    }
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
        if hidden > 0.0 && resp.hover_pos().is_some_and(|m| names.contains(m)) {
            app.timeline.down -= scroll.y;
        } else {
            app.timeline.scroll -= ((scroll.x + scroll.y * WHEEL) / pps) as f64;
        }
        // The middle button takes hold of the timeline itself.
        let pull = ui.input(|i| if i.pointer.middle_down() { i.pointer.delta().x } else { 0.0 });
        app.timeline.scroll -= (pull / pps) as f64;
    }
    app.timeline.down = app.timeline.down.clamp(0.0, hidden);
    let down = app.timeline.down;
    let span = (track.width() / pps) as f64;
    // Less than one point comes from rounding, and is nothing to scroll.
    let room = if (total - span) * pps as f64 >= 1.0 { total - span } else { 0.0 };
    (app.timeline.span, app.timeline.width) = (span, track.width());
    app.timeline.scroll = app.timeline.scroll.clamp(0.0, room);
    follow(app, ui, playing, seen);
    app.timeline.scroll = app.timeline.scroll.clamp(0.0, room);
    scroll_bar(app, ui, &bar, room, total);
    let scroll = app.timeline.scroll;
    let x_of = |t: f64| track.left() + ((t - scroll) * pps as f64) as f32;
    let t_of = |x: f32| (scroll + ((x - track.left()) / pps) as f64).clamp(0.0, total);

    wave(app, &ui.painter_at(track.intersect(Rect::everything_below(rect.top() + RULER))), scroll, span);

    // Ruler
    let steps = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0];
    // A damaged file may say that it is hundreds of years long.
    let more = std::iter::successors(Some(1800.0), |s| Some(s * 2.0)).take(60);
    let step = steps.into_iter().chain(more).find(|s| *s as f32 * pps > 70.0).unwrap_or(1e30);
    let mut n = (scroll / step).floor();
    while n * step <= scroll + span {
        let x = x_of(n * step);
        if x >= track.left() {
            paint.line_segment([pos2(x, rect.top() + 14.0), pos2(x, rect.bottom())], Stroke::new(1.0, line()));
            let label = clock(n * step);
            let label = if step >= 1.0 { &label[..label.len() - 3] } else { &label };
            let label = paint.layout_no_wrap(label.into(), FontId::proportional(10.5), muted());
            if x + 3.0 + label.size().x <= track.right() {
                paint.galley(pos2(x + 3.0, rect.top() + 4.0), label, muted());
            }
        }
        n += 1.0;
    }

    // Blocks
    let top = rect.top() + RULER;
    app.timeline.top = top;
    let mouse = resp.hover_pos();
    let mut over = None;
    // No sliver of the next row below the last whole one.
    let bottom = if hidden > 0.0 { top + visible } else { rect.bottom() };
    let blocks = Rect::from_min_max(pos2(track.left(), top), pos2(track.right(), bottom));
    let names = names.with_max_y(bottom);
    let clip = ui.painter_at(blocks);
    let mut all_of = None;
    for (i, s) in app.doc.speakers.iter().enumerate() {
        let y = top + row * i as f32 - down;
        let side = Rect::from_min_size(pos2(rect.left(), y), vec2(NAMES - 4.0, row)).intersect(names);
        if !side.is_positive() {
            continue;
        }
        let paint = ui.painter_at(names);
        let left = rect.left() + if is_light() { 18.0 } else { 12.0 };
        short_line(&paint, pos2(left, y + row / 2.0), &s.name, FontId::proportional((row * 0.6).min(13.0)), name_colour(s.color), track.left() - 6.0 - left);
        let name = ui.interact(side, ui.scope_id().with(("name", i)), Sense::CLICK);
        name.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Choose all of {}", s.name)));
        if app.tap.is_none() && name.on_hover_text("Click to choose all of this person's captions").clicked() {
            all_of = Some(i);
        }
        if is_light() {
            let dot = Rect::from_min_size(pos2(rect.left() + 10.0, y + row * 0.25), vec2(5.0, row * 0.5));
            paint.rect_filled(dot, 1.5, rgb(s.color));
            paint.rect_stroke(dot, 1.5, edge(s.color), StrokeKind::Outside);
        }
    }
    if let Some(i) = all_of {
        app.choose_person(i);
    }
    app.timeline.blocks.clear();
    let chosen = app.chosen();
    let filter = app.filter();
    let spans: Vec<_> = app.doc.captions.iter().map(|c| c.span().map(|(a, b)| (c.speaker, a, b))).collect();
    for (c, (lane, of)) in app.doc.captions.iter().zip(lanes(&spans)) {
        let Some((a, b)) = c.span() else { continue };
        let high = (row - 3.0) / of as f32;
        let y = top + row * c.speaker as f32 - down + 2.0 + high * lane as f32;
        let r = Rect::from_min_max(pos2(x_of(a), y), pos2(x_of(b).max(x_of(a) + 3.0), y + high - 1.0));
        if !r.intersects(blocks) {
            continue;
        }
        app.timeline.blocks.push((c.id, r));
        let colour = app.doc.speakers[c.speaker].color;
        let col = rgb(colour);
        let sel = chosen.contains(&c.id);
        let round = if of > 1 { 4.0 } else { 7.0 };
        clip.rect_filled(r, round, if sel { col } else { pale(colour) });
        clip.rect_stroke(r, round, edge(colour), StrokeKind::Inside);
        if sel {
            clip.rect_stroke(r, round, Stroke::new(2.0, mark()), StrokeKind::Outside);
        }
        if r.width() > 24.0 && high > 10.0 {
            let ink = on_colour(colour);
            let size = if of > 1 { (high * 0.7).min(row * 0.42).clamp(8.0, 13.0) } else { (row * 0.42).clamp(10.5, 15.0) };
            let font = FontId::proportional(size);
            short_line(&clip, r.left_center() + vec2(8.0, 0.0), &filter.hide(&c.text).replace('\n', " "), font, ink, r.width() - 12.0);
        }
        // Beside a block is near enough, but not on another one.
        let near = |m: &egui::Pos2| r.contains(*m) || over.is_none() && r.expand2(vec2(3.0, 0.0)).contains(*m);
        if let Some(m) = mouse.filter(|m| blocks.contains(*m) && near(m)) {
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
    // Starts below the times, so that it does not cross them out.
    if (track.left() - 1.0..=track.right() + 1.0).contains(&x) {
        paint.line_segment([pos2(x, top - 4.0), pos2(x, rect.bottom())], Stroke::new(2.0, mark()));
        paint.rect_filled(Rect::from_center_size(pos2(x, top - 2.0), vec2(9.0, 9.0)), 3.0, mark());
    }
    if hidden > 0.0 {
        // Shows that there are more rows, and moves them.
        let lane = Rect::from_min_max(pos2(names.left() + 1.0, top), pos2(names.left() + 7.0, rect.bottom() - 4.0));
        let bar = ui.interact(lane, ui.scope_id().with("rows"), Sense::CLICK | Sense::DRAG);
        let len = (lane.height() * visible / (visible + hidden)).max(14.0).min(lane.height());
        let free = lane.height() - len;
        let handle = Rect::from_min_size(lane.min + vec2(1.0, free * down / hidden), vec2(4.0, len));
        paint.rect_filled(handle, 2.0, if bar.hovered() || bar.dragged() { accent() } else { muted().gamma_multiply(0.6) });
        if bar.dragged() && free > 0.0 {
            app.timeline.down += bar.drag_delta().y * hidden / free;
        }
    }

    if app.timeline.scrubbing && !ui.input(|i| i.pointer.any_down()) {
        app.timeline.scrubbing = false;
        ui.ctx().request_repaint();
    }
    // The names have clicks of their own.
    let beside = ui.input(|i| i.pointer.press_origin()).is_some_and(|o| o.x < track.left());
    if app.tap.is_some() || beside {
        return;
    }
    if app.timeline.ignore {
        app.timeline.ignore = ui.input(|i| i.pointer.any_down());
        return;
    }
    // Captions that touch share an edge, unless Alt is held.
    let alone = ui.input(|i| i.modifiers.alt);
    let beside = |app: &App, id: u64, grip: Grip| app.touching(id, grip == Grip::Start).filter(|_| grip != Grip::Body);
    let icon = app.timeline.drag.as_ref().map(|d| (d.id, d.grip)).or(over.map(|o| (o.0, o.1)));
    match icon {
        Some((_, Grip::Body)) => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
        Some((id, grip)) if !alone && beside(app, id, grip).is_some() => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn),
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
        end_typing(ui);
        app.timeline.drag = None;
        if let (Some((id, grip, from)), Some(m)) = (over, mouse) {
            let keys = ui.input(|i| i.modifiers);
            // Pressing one of a group takes hold of all of it.
            let together = chosen.len() > 1 && chosen.contains(&id) && !(keys.shift || keys.command);
            app.reveal = true;
            app.aim_here();
            if together || !app.choose(id, keys) {
                app.selected = Some(id);
                let group = app.chosen().into_iter().filter(|r| *r != id).filter_map(|r| app.caption(r)?.span().map(|(a, b)| (r, a, b)));
                let rest = if grip == Grip::Body { group.collect() } else { beside(app, id, grip).into_iter().collect() };
                let check = app.caption(id).is_some_and(|c| c.check);
                app.timeline.drag = Some(Drag { id, grip, from, grab: t_of(m.x), rest, moved: false, returns: grip == Grip::Body, check });
            }
        }
    }
    // A click without a drag chooses just that one.
    if resp.clicked() && app.timeline.drag.as_ref().is_some_and(|d| !d.moved) {
        app.group.clear();
    }
    if resp.double_clicked() {
        if let Some((id, ..)) = over {
            app.edit(id);
        }
    }
    if let Some((id, ..)) = over.filter(|_| resp.secondary_clicked()) {
        super::panels::open_menu(app, ui, id);
    }
    let at = ui.input(|i| i.pointer.interact_pos());
    let begun = ui.input(|i| i.pointer.press_origin());
    if let Some(d) = &mut app.timeline.drag {
        if let (true, Some(m), Some(o)) = (resp.dragged_by(PointerButton::Primary), at, begun) {
            d.moved |= (m.x - o.x).abs() > 3.0;
            if d.moved {
                let (by, reach) = (t_of(m.x) - d.grab, 7.0 / pps as f64);
                d.returns |= by.abs() > 4.0 * reach;
                let d = app.timeline.drag.take().unwrap();
                drag_block(app, &d, by, reach, total, alone);
                app.timeline.drag = Some(d);
            }
        }
    } else if let (true, Some(m)) = (resp.dragged_by(PointerButton::Primary) || pressed, at) {
        app.timeline.scrubbing = true;
        let (t, from) = (t_of(m.x), app.t);
        if (t - app.t).abs() > 1e-6 {
            if pressed {
                app.stop();
                app.seek(t);
            } else {
                app.scrub(t);
            }
            app.follow_scrub(from);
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

/// The loudness of the sound, behind the captions.
fn wave(app: &App, paint: &egui::Painter, scroll: f64, span: f64) {
    let (Some(w), area) = (&app.wave, paint.clip_rect()) else { return };
    // Bars and gaps of whole pixels, or they are thick and thin in turn.
    let dots = paint.pixels_per_point();
    let step = (2.0 * dots).round().max(2.0);
    let (wide, step) = ((step * 0.65).round().max(1.0) / dots, step / dots);
    let left = (area.left() * dots).round() / dots;
    let n = (area.width() / step).max(1.0) as usize;
    let mut mesh = egui::Mesh::default();
    let col = muted().gamma_multiply(if is_light() { 0.38 } else { 0.28 });
    for (i, v) in w.shape(scroll, scroll + span * (n as f32 * step / area.width()) as f64, n).into_iter().enumerate() {
        let h = (v * (area.height() - 8.0)).max(1.0);
        let at = pos2(left + i as f32 * step, area.center().y - h / 2.0);
        mesh.add_colored_rect(Rect::from_min_size(at, vec2(wide, h)), col);
    }
    paint.add(mesh);
}

/// `alone` leaves the caption that touches this end as it was.
fn drag_block(app: &mut App, d: &Drag, by: f64, reach: f64, total: f64, alone: bool) {
    let (id, (a, b)) = (d.id, d.from);
    let mut rest = &d.rest[..];
    if alone && d.grip != Grip::Body {
        rest.iter().for_each(|&(id, a, b)| put(app, id, a, b));
        rest = &[];
    }
    // Edges stick to the playhead and to other captions' edges.
    let mut marks = vec![app.t, 0.0, total];
    marks.extend(app.doc.captions.iter().filter(|c| c.id != id && !rest.iter().any(|r| r.0 == c.id)).filter_map(|c| c.span()).flat_map(|(a, b)| [a, b]));
    let snap = |was: f64| {
        let far = |m: f64| (m - was - by).abs();
        let near = |m: &f64| far(*m) < reach && (d.returns || far(*m) < (m - was).abs());
        marks.iter().copied().filter(near).min_by(|a, b| far(*a).total_cmp(&far(*b)))
    };
    if d.grip != Grip::Body {
        let start = d.grip == Grip::Start;
        let was = if start { a } else { b };
        return app.pull(id, start, snap(was).unwrap_or(was + by), rest.first().copied());
    }
    let shift = snap(a).map(|s| s - a).or(snap(b).map(|s| s - b)).unwrap_or(by);
    let first = rest.iter().fold(a, |m, r| m.min(r.1));
    let last = rest.iter().fold(b, |m, r| m.max(r.2));
    // One that ends after the video can be moved back, but not further.
    let shift = shift.clamp(-first, (total - last).max(0.0));
    for &(id, a, b) in rest.iter().chain(&[(id, a, b)]) {
        put(app, id, a + shift, b + shift);
    }
    if let Some(c) = app.caption_mut(id) {
        c.check = false;
    }
}

/// A caption that is not chosen is paler: the sound shines through, as far as
/// its words can still be read.
pub fn pale(colour: [u8; 3]) -> egui::Color32 {
    let seen = |a: f32| ink().lerp_to_gamma(rgb(colour), a);
    let readable = |a: &f32| super::contrast(on_colour(colour), seen(*a)) >= 4.5;
    rgb(colour).gamma_multiply([0.72, 0.76, 0.8, 0.84, 0.88, 0.92, 0.96].into_iter().find(readable).unwrap_or(1.0))
}

fn transport(app: &mut App, ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let whole = || egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center));
    // Play sits in the middle of the window, under the video.
    let middle = Rect::from_center_size(r.center(), vec2(40.0, 40.0));
    let play = ui.interact(middle, ui.scope_id().with("play"), Sense::click());
    let (icon, name) = if app.player.is_some() { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
    play.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    super::focus_ring(ui, &play, middle.expand(1.0), 21.0);
    let centre = middle.center().round_to_pixels(ui.pixels_per_point());
    ui.painter().circle_filled(centre, if play.hovered() { 20.0 } else { 18.5 }, accent());
    icons::draw(ui.painter(), centre, 21.0, icon, super::ON_ACCENT);
    if play.on_hover_text(format!("{name} ({})", if app.tap.is_some() { "P" } else { "Space" })).clicked() {
        app.toggle_play();
    }
    ui.scope_builder(whole(), |ui| {
        ui.add_space(4.0);
        ui.monospace(clock(app.t));
        ui.label(egui::RichText::new(format!("/ {}", clock(app.duration()))).color(muted()));
        ui.add_space(4.0);
        let now = app.speed;
        let list = egui::ComboBox::from_id_salt("speed").width(62.0).selected_text(format!("{now}×")).show_ui(ui, |ui| {
            for s in [0.5, 0.75, 1.0, 1.5, 2.0] {
                ui.selectable_value(&mut app.speed, s, format!("{s}×"));
            }
        });
        super::named(list.response, "Speed").on_hover_text("Speed");
        if app.speed != now && app.player.is_some() {
            app.play();
        }
    });
    let right = |ui: &mut egui::Ui| {
        let quiet = app.volume <= 0.0;
        if icon_button(ui, if quiet { Icon::Mute } else { Icon::Sound }, if quiet { "Sound on" } else { "Sound off" }).clicked() {
            app.mute();
        }
        ui.spacing_mut().slider_width = 80.0;
        ui.spacing_mut().interact_size.y = 24.0;
        ui.visuals_mut().selection.bg_fill = accent();
        let v = ui.add(egui::Slider::new(&mut app.volume, 0.0..=1.0).show_value(false));
        let v = super::named(v, "Volume").on_hover_text("Volume");
        if v.changed() {
            app.set_volume(app.volume);
        }
        if app.tap.is_none() {
            ui.add_space(8.0);
            for (icon, tip, f) in [(Icon::Minus, "Zoom out (Ctrl+Minus)", 1.0 / 1.6f32), (Icon::Plus, "Zoom in (Ctrl+Plus)", 1.6)] {
                if icon_button(ui, icon, tip).clicked() {
                    zoom(app, f);
                }
            }
            if icon_button(ui, Icon::Fit, "Show the whole video (Ctrl+0)").clicked() {
                app.timeline.fit();
            }
        }
    };
    ui.scope_builder(whole(), |ui| at_right(ui, "right", right));
}

pub fn zoom(app: &mut App, f: f32) {
    let fit = (app.timeline.width / app.duration().max(0.1) as f32).max(0.01);
    let old = app.timeline.zoom.max(fit);
    let new = (old * f).clamp(fit, 600.0f32.max(fit));
    // Keep the playhead still on screen, or the middle if it is out of view.
    let tl = &mut app.timeline;
    let still = if tl.shows(app.t) { app.t } else { tl.scroll + tl.span / 2.0 };
    tl.scroll = still - (still - tl.scroll) * (old / new) as f64;
    tl.zoom = new;
}
