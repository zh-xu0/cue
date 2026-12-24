//! The video with live captions that can be dragged.
use super::{rgb, accent};
use crate::app::{App, Scope};
use crate::layout::{pop_scale, Placed};
use crate::raster::{self, Mask};
use eframe::egui::emath::GuiRounding;
use eframe::egui::{self, pos2, vec2, Color32, Rect, Sense, Stroke, StrokeKind, TextureHandle};

#[derive(PartialEq, Eq, Hash, Clone)]
pub struct MaskKey {
    lines: Vec<String>,
    /// Quarter pixels.
    size: u32,
    blur: u32,
    outline: u32,
}

pub struct Masks {
    text: TextureHandle,
    outline: Option<TextureHandle>,
    shadow: TextureHandle,
    emoji: Option<TextureHandle>,
    size: egui::Vec2,
    used: u64,
}

pub struct Drag {
    id: u64,
    grab: egui::Pos2,
    /// Position being changed, as it was when the drag began.
    from: [f32; 2],
    /// Other chosen captions, which move along, and where they were.
    rest: Vec<(u64, [f32; 2])>,
}

pub fn upload(ctx: &egui::Context, m: &Mask) -> TextureHandle {
    let pixels = m.a.iter().map(|&a| Color32::from_rgba_premultiplied(a, a, a, a)).collect();
    ctx.load_texture("caption", egui::ColorImage::new([m.w, m.h], pixels), egui::TextureOptions::LINEAR)
}

fn masks<'a>(app: &'a mut App, p: &Placed, px: f32) -> &'a Masks {
    let fs = p.fs * px;
    let sigma = app.doc.style.shadow_blur * fs;
    let st = &app.doc.style;
    let border = if st.outline { st.outline_width * fs } else { 0.0 };
    let key = MaskKey { lines: p.lines.clone(), size: (fs * 4.0) as u32, blur: (sigma * 8.0) as u32, outline: (border * 8.0) as u32 };
    let now = app.ctx.cumulative_pass_nr();
    if app.masks.len() > 64 {
        app.masks.retain(|_, m| m.used + 2 >= now);
    }
    let (ctx, font) = (&app.ctx, &app.font);
    let m = app.masks.entry(key).or_insert_with(|| {
        let text = raster::text(font, &p.lines, fs, sigma * 3.0 + border + 2.0);
        let mut all = Mask { w: text.w, h: text.h, a: text.a.clone() };
        let emoji = raster::emoji(&font.emoji(&p.lines, fs), text.w, text.h).map(|colours| {
            for (a, c) in all.a.iter_mut().zip(&colours) {
                *a = (*a).max(c[3]);
            }
            let pixels = colours.iter().map(|&[r, g, b, a]| Color32::from_rgba_premultiplied(r, g, b, a)).collect();
            ctx.load_texture("emoji", egui::ColorImage::new([text.w, text.h], pixels), egui::TextureOptions::LINEAR)
        });
        let thick = (border > 0.0).then(|| raster::grow(&all, border));
        let shadow = raster::blur(thick.as_ref().unwrap_or(&all), sigma);
        Masks {
            size: vec2(text.w as f32, text.h as f32),
            text: upload(ctx, &text),
            outline: thick.map(|t| upload(ctx, &t)),
            shadow: upload(ctx, &shadow),
            emoji,
            used: now,
        }
    });
    m.used = now;
    m
}

pub fn show(app: &mut App, ui: &mut egui::Ui, enabled: bool) {
    let Some(info) = app.info.clone() else { return };
    let (vw, vh) = (info.width as f32, info.height as f32);
    let room = ui.available_rect_before_wrap();
    let k = (room.width() / vw).min(room.height() / vh).max(0.01);
    // On whole pixels, or a thin black line shows beside the picture.
    let view = Rect::from_center_size(room.center(), vec2(vw, vh) * k).round_to_pixels(ui.ctx().pixels_per_point());
    app.stage = view;
    let paint = ui.painter_at(view);
    paint.rect_filled(view, 0.0, Color32::BLACK);
    if let Some(t) = &app.picture {
        paint.image(t.id(), view, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }

    let ppp = ui.ctx().pixels_per_point();
    let st = app.doc.style.clone();
    let t = app.t;
    let now: Vec<Placed> = app.layout().iter().filter(|p| p.start <= t && t < p.end).cloned().collect();
    let to_screen = |x: f32, y: f32| view.min + vec2(x, y) * k;
    // Boxes sit beneath everything else.
    for p in &now {
        let s = pop_scale(&st, t - p.start);
        if let (true, Some((w, h, r))) = (s > 0.0, p.back(&st)) {
            let [cr, cg, cb] = st.back_color;
            let fill = Color32::from_rgba_unmultiplied(cr, cg, cb, (st.back_opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
            let area = Rect::from_center_size(to_screen(p.x, p.y), vec2(w, h) * k * s);
            paint.rect_filled(area, (r * k * s).min(255.0), fill);
        }
    }
    // All shadows sit beneath all text, as in the export.
    for shadow in [true, false] {
        for p in &now {
            let s = pop_scale(&st, t - p.start);
            if s <= 0.0 || (shadow && !st.shadow) {
                continue;
            }
            let m = masks(app, p, k * ppp);
            let off = if shadow { st.shadow_offset * p.fs } else { 0.0 };
            let r = Rect::from_center_size(to_screen(p.x + off, p.y + off), m.size / ppp * s);
            let (tex, tint) = if shadow {
                (&m.shadow, Color32::from_black_alpha((st.shadow_opacity.clamp(0.0, 1.0) * 255.0) as u8))
            } else {
                (&m.text, rgb(p.color))
            };
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            if let (false, Some(o)) = (shadow, &m.outline) {
                paint.image(o.id(), r, whole, rgb(st.outline_color));
            }
            paint.image(tex.id(), r, whole, tint);
            if let (false, Some(e)) = (shadow, &m.emoji) {
                paint.image(e.id(), r, whole, Color32::WHITE);
            }
        }
    }
    if !enabled || app.tap.is_some() {
        return;
    }

    let resp = ui.interact(view, ui.scope_id().with("stage"), Sense::CLICK | Sense::DRAG);
    let area = |p: &Placed| {
        let (w, h) = p.back(&st).map_or((p.width, p.height()), |(w, h, _)| (w, h));
        Rect::from_center_size(to_screen(p.x, p.y), vec2(w, h) * k).expand(4.0)
    };
    let id_of = |p: &Placed| app.doc.captions[p.index].id;
    let hover = resp.hover_pos().and_then(|m| now.iter().rev().find(|p| area(p).contains(m)));
    let chosen = app.chosen();
    for p in now.iter().filter(|p| chosen.contains(&id_of(p))) {
        paint.rect_stroke(area(p), 3.0, Stroke::new(1.5, accent()), StrokeKind::Outside);
    }
    if let Some(p) = hover {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        if Some(id_of(p)) != app.selected {
            paint.rect_stroke(area(p), 3.0, Stroke::new(1.0, Color32::from_white_alpha(140)), StrokeKind::Outside);
        }
    }

    let edit = if resp.double_clicked() { hover.map(id_of) } else { None };
    let more = if resp.secondary_clicked() { hover.map(id_of) } else { None };
    if resp.clicked() {
        match hover.map(id_of) {
            Some(id) => {
                if !app.choose(id, ui.input(|i| i.modifiers)) {
                    app.selected = Some(id);
                }
                app.reveal = true;
            }
            None => app.select_only(None),
        }
    }
    if let Some(id) = edit {
        app.edit(id);
        return;
    }
    if let Some(id) = more {
        super::panels::open_menu(app, ui, id);
        return;
    }
    if resp.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin());
        let hit = origin.and_then(|m| now.iter().rev().find(|p| area(p).contains(m)).map(|p| (m, p)));
        if let Some((grab, p)) = hit {
            app.stop();
            let c = &app.doc.captions[p.index];
            let from = match app.scope {
                Scope::Caption => [p.x / vw, p.y / vh],
                _ if c.pos.is_some() => [p.x / vw, (p.y + (p.height() - p.fs) / 2.0) / vh],
                Scope::Speaker | Scope::All => app.doc.speakers[c.speaker].pos.unwrap_or(st.pos),
            };
            let id = c.id;
            let mut rest = Vec::new();
            if app.scope == Scope::Caption && chosen.len() > 1 && chosen.contains(&id) {
                let all = app.layout();
                let others = all.iter().map(|p| (app.doc.captions[p.index].id, [p.x / vw, p.y / vh]));
                rest = others.filter(|o| o.0 != id && chosen.contains(&o.0)).collect();
            } else {
                app.group.clear();
            }
            app.selected = Some(id);
            app.reveal = true;
            app.drag = Some(Drag { id, grab, from, rest });
        }
    }
    if let (Some(d), Some(m)) = (&app.drag, ui.input(|i| i.pointer.interact_pos())) {
        let by = (m - d.grab) / k;
        let mut x = (d.from[0] + by.x / vw).clamp(0.0, 1.0);
        let y = (d.from[1] + by.y / vh).clamp(0.0, 1.0);
        if (x - 0.5).abs() < 0.012 {
            x = 0.5;
            let line = [pos2(view.center().x, view.top()), pos2(view.center().x, view.bottom())];
            paint.line_segment(line, Stroke::new(1.0, accent()));
        }
        if vh > vw {
            phone_guide(&paint, view);
        }
        let (id, scope) = (d.id, app.scope);
        if by.length() > 0.0 {
            let (dx, dy) = (x - d.from[0], y - d.from[1]);
            let rest: Vec<_> = d.rest.iter().map(|&(id, [x, y])| (id, [(x + dx).clamp(0.0, 1.0), (y + dy).clamp(0.0, 1.0)])).collect();
            set_position(app, id, scope, [x, y]);
            for (id, pos) in rest {
                set_position(app, id, scope, pos);
            }
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if !ui.input(|i| i.pointer.any_down()) {
        app.drag = None;
    }
}

/// Shades what TikTok, Shorts and Reels cover with their own buttons and text.
fn phone_guide(paint: &egui::Painter, view: Rect) {
    let at = |x: f32, y: f32| view.min + vec2(view.width() * x, view.height() * y);
    let free = Rect::from_min_max(at(0.05, 0.115), at(0.87, 0.78));
    let shade = Color32::from_black_alpha(110);
    for r in [
        Rect::from_min_max(view.min, pos2(view.right(), free.top())),
        Rect::from_min_max(pos2(view.left(), free.bottom()), view.max),
        Rect::from_min_max(pos2(view.left(), free.top()), free.left_bottom()),
        Rect::from_min_max(free.right_top(), pos2(view.right(), free.bottom())),
    ] {
        paint.rect_filled(r, 0.0, shade);
    }
    paint.rect_stroke(free, 0.0, Stroke::new(1.0, Color32::from_white_alpha(90)), StrokeKind::Inside);
    let font = egui::FontId::proportional(11.5);
    paint.text(at(0.5, 0.89), egui::Align2::CENTER_CENTER, "Phone apps cover this", font, Color32::from_white_alpha(200));
}

/// Moves a caption, its speaker, or everyone, clearing any narrower setting
/// on that caption that would hide the change.
pub fn set_position(app: &mut App, id: u64, scope: Scope, pos: [f32; 2]) {
    let Some(i) = app.doc.captions.iter().position(|c| c.id == id) else { return };
    let s = app.doc.captions[i].speaker;
    match scope {
        Scope::Caption => app.doc.captions[i].pos = Some(pos),
        Scope::Speaker => {
            app.doc.captions[i].pos = None;
            app.doc.speakers[s].pos = Some(pos);
        }
        Scope::All => {
            app.doc.captions[i].pos = None;
            app.doc.speakers[s].pos = None;
            app.doc.style.pos = pos;
        }
    }
}
