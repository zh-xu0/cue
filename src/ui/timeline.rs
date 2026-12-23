//! Transport controls and the caption blocks, one row per person.
use super::{edge, is_light, name_colour, clock, rgb, accent, ink, muted, raised};
use crate::app::App;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind};

const ROW: f32 = 26.0;
const RULER: f32 = 20.0;
const NAMES: f32 = 84.0;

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
}

impl Timeline {
    pub fn block(&self, id: u64) -> Option<Rect> {
        self.blocks.iter().find(|b| b.0 == id).map(|b| b.1)
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Timeline { zoom: 0.0, scroll: 0.0, drag: None, blocks: Vec::new() }
    }
}

pub fn height(app: &App) -> f32 {
    72.0 + ROW * app.doc.speakers.len().clamp(2, 6) as f32
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    transport(app, ui);
    let rows = app.doc.speakers.len().max(1);
    let visible = ui.available_height() - RULER - 4.0;
    let row = (visible / rows as f32).clamp(9.0, ROW);
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let paint = ui.painter_at(rect);
    paint.rect_filled(rect, 4.0, ink());
    let track = Rect::from_min_max(pos2(rect.left() + NAMES, rect.top()), rect.max);
    let total = app.duration().max(0.1);
    let fit = track.width() / total as f32;
    let mut pps = if app.timeline.zoom <= 0.0 { fit } else { app.timeline.zoom.max(fit) };

    if resp.hovered() {
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
        if zoom != 1.0 {
            let m = resp.hover_pos().map_or(track.left(), |p| p.x.max(track.left()));
            let at = app.timeline.scroll + ((m - track.left()) / pps) as f64;
            pps = (pps * zoom).clamp(fit, 600.0f32.max(fit));
            app.timeline.zoom = pps;
            app.timeline.scroll = at - ((m - track.left()) / pps) as f64;
        }
        app.timeline.scroll -= ((scroll.x + scroll.y) / pps) as f64;
    }
    let span = (track.width() / pps) as f64;
    if app.player.is_some() && !(app.timeline.scroll..app.timeline.scroll + span * 0.95).contains(&app.t) {
        app.timeline.scroll = app.t - span * 0.1;
    }
    app.timeline.scroll = app.timeline.scroll.clamp(0.0, (total - span).max(0.0));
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
            paint.line_segment([pos2(x, rect.top() + 14.0), pos2(x, rect.bottom())], Stroke::new(1.0, raised()));
            let label = clock(n * step);
            let label = if step >= 1.0 { &label[..label.len() - 3] } else { &label };
            paint.text(pos2(x + 3.0, rect.top() + 2.0), Align2::LEFT_TOP, label, FontId::proportional(10.5), muted());
        }
        n += 1.0;
    }

    // Blocks
    let top = rect.top() + RULER;
    let mouse = resp.hover_pos();
    let mut over = None;
    let clip = ui.painter_at(track);
    for (i, s) in app.doc.speakers.iter().enumerate() {
        let y = top + row * i as f32;
        ui.painter_at(Rect::from_min_max(rect.min, pos2(track.left() - 4.0, rect.bottom()))).text(
            pos2(rect.left() + if is_light() { 13.0 } else { 8.0 }, y + row / 2.0),
            Align2::LEFT_CENTER,
            &s.name,
            FontId::proportional((row * 0.55).min(12.5)),
            name_colour(s.color),
        );
        if is_light() {
            let dot = Rect::from_min_size(pos2(rect.left() + 3.0, y + row * 0.25), vec2(5.0, row * 0.5));
            paint.rect_filled(dot, 1.5, rgb(s.color));
            paint.rect_stroke(dot, 1.5, edge(), StrokeKind::Outside);
        }
    }
    app.timeline.blocks.clear();
    for c in &app.doc.captions {
        let Some((a, b)) = c.span() else { continue };
        let y = top + row * c.speaker as f32;
        let r = Rect::from_min_max(pos2(x_of(a), y + 1.5), pos2(x_of(b).max(x_of(a) + 3.0), y + row - 1.5));
        if r.right() < track.left() || r.left() > track.right() {
            continue;
        }
        app.timeline.blocks.push((c.id, r));
        let col = rgb(app.doc.speakers[c.speaker].color);
        let sel = app.selected == Some(c.id);
        clip.rect_filled(r, 3.0, col.gamma_multiply(if sel { 1.0 } else { 0.72 }));
        clip.rect_stroke(r, 3.0, edge(), StrokeKind::Inside);
        if sel {
            clip.rect_stroke(r, 3.0, Stroke::new(2.0, accent()), StrokeKind::Outside);
        }
        if r.width() > 24.0 && row > 14.0 {
            let lum = 0.3 * col.r() as f32 + 0.59 * col.g() as f32 + 0.11 * col.b() as f32;
            let ink = if lum > 110.0 { Color32::BLACK } else { Color32::WHITE };
            clip.with_clip_rect(r.shrink(3.0).intersect(track)).text(
                r.left_center() + vec2(5.0, 0.0),
                Align2::LEFT_CENTER,
                &c.text,
                FontId::proportional(11.5),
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
    clip.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.5, accent()));

    if app.tap.is_some() {
        return;
    }
    let icon = app.timeline.drag.as_ref().map(|d| d.grip).or(over.map(|o| o.1));
    match icon {
        Some(Grip::Body) => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
        Some(_) => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
        None => {}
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
            app.select(id, true);
        }
    }
    let at = ui.input(|i| i.pointer.interact_pos());
    if let Some(d) = &app.timeline.drag {
        if let (true, Some(m)) = (resp.dragged(), at) {
            let by = t_of(m.x) - d.grab;
            let (id, grip, from) = (d.id, d.grip, d.from);
            drag_block(app, id, grip, from, by, 7.0 / pps as f64, total);
        }
    } else if (resp.dragged() || pressed) && at.is_some() {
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
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let label = if app.player.is_some() { "Pause" } else { "Play" };
        if ui.add(egui::Button::new(label).min_size(vec2(84.0, 0.0))).on_hover_text("Space").clicked() {
            app.toggle_play();
        }
        ui.monospace(format!("{} / {}", clock(app.t), clock(app.duration())));
        ui.separator();
        for (s, label) in [(0.5, "0.5x"), (0.75, "0.75x"), (1.0, "1x")] {
            if ui.selectable_label(app.speed == s, label).clicked() && app.speed != s {
                app.speed = s;
                if app.player.is_some() {
                    app.play();
                }
            }
        }
        ui.separator();
        ui.label("Volume");
        let r = ui.add(egui::Slider::new(&mut app.volume, 0.0..=1.0).show_value(false));
        if (r.drag_stopped() || (r.changed() && !r.dragged())) && app.player.is_some() {
            app.play();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if app.tap.is_some() {
                return;
            }
            if ui.button("+ Add caption here").clicked() {
                app.add_caption();
            }
            if ui.button("Fit").on_hover_text("Show the whole video. Ctrl+scroll zooms.").clicked() {
                app.timeline.zoom = 0.0;
            }
            for (label, f) in [("+", 1.6f32), ("–", 1.0 / 1.6)] {
                if ui.button(label).on_hover_text("Zoom the timeline").clicked() {
                    let fit = ((ui.ctx().content_rect().width() - NAMES - 20.0) / app.duration().max(0.1) as f32).max(0.01);
                    let old = app.timeline.zoom.max(fit);
                    let new = (old * f).clamp(fit, 600.0f32.max(fit));
                    // Keep the playhead where it is on screen.
                    let x = (app.t - app.timeline.scroll) * old as f64;
                    app.timeline.scroll = app.t - x / new as f64;
                    app.timeline.zoom = new;
                }
            }
        });
    });
}
