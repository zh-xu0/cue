//! The video with live captions that can be dragged.
use super::{accent, end_typing, rgb};
use crate::app::{App, Scope};
use crate::effect::{showing, Look, PIVOT};
use crate::layout::Placed;
use crate::model::Doc;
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
    /// And how large it is on the video, as it has fewer pixels.
    shadow: Option<(TextureHandle, egui::Vec2)>,
    emoji: Option<TextureHandle>,
    /// They look different while they fade: how far they are, and how that looks.
    faded: Option<(u8, TextureHandle)>,
    size: egui::Vec2,
    used: u64,
}

pub struct Drag {
    id: u64,
    grab: egui::Pos2,
    scope: Scope,
    /// Position being changed, as it was when the drag began.
    from: [f32; 2],
    /// The highest and the lowest place.
    room: (f32, f32),
    /// Other chosen captions, which move along, and where they were.
    rest: Vec<(u64, [f32; 2])>,
    before: Doc,
    moved: bool,
}

/// A corner of the selected caption is being dragged.
pub struct Resize {
    id: u64,
    grab: egui::Pos2,
    /// From the point that stays in its place to the corner.
    arm: egui::Vec2,
    /// The size as it was when the drag began.
    from: f32,
    before: Doc,
    changed: bool,
}

pub fn upload(ctx: &egui::Context, m: &Mask) -> TextureHandle {
    let pixels = m.a.iter().map(|&a| Color32::from_rgba_premultiplied(a, a, a, a)).collect();
    ctx.load_texture("caption", egui::ColorImage::new([m.w, m.h], pixels), egui::TextureOptions::LINEAR)
}

fn coloured(ctx: &egui::Context, colours: &[[u8; 4]], size: [usize; 2]) -> TextureHandle {
    let pixels = colours.iter().map(|&[r, g, b, a]| Color32::from_rgba_premultiplied(r, g, b, a)).collect();
    ctx.load_texture("emoji", egui::ColorImage::new(size, pixels), egui::TextureOptions::LINEAR)
}

fn masks<'a>(app: &'a mut App, p: &Placed, px: f32, opacity: f32) -> &'a Masks {
    let fs = p.fs * px;
    let sigma = app.doc.style.shadow_blur * fs;
    let st = &app.doc.style;
    let border = if st.outline { st.outline_width * fs } else { 0.0 };
    let key = MaskKey {
        lines: p.lines.clone(),
        size: (fs * 4.0) as u32,
        blur: if st.shadow { (sigma * 8.0) as u32 } else { u32::MAX },
        outline: (border * 8.0) as u32,
    };
    let now = app.ctx.cumulative_pass_nr();
    if app.masks.len() > 64 {
        app.masks.retain(|_, m| m.used + 2 >= now);
    }
    let (ctx, font, shadow) = (&app.ctx, &app.font, st.shadow);
    let m = app.masks.entry(key).or_insert_with(|| {
        let text = raster::text(font, &p.lines, fs, sigma * 3.0 + border + 2.0);
        let mut all = Mask { w: text.w, h: text.h, a: text.a.clone() };
        let emoji = raster::emoji(&font.emoji(&p.lines, fs), text.w, text.h).map(|colours| {
            for (a, c) in all.a.iter_mut().zip(&colours) {
                *a = (*a).max(c[3]);
            }
            coloured(ctx, &colours, [text.w, text.h])
        });
        let thick = (border > 0.0).then(|| raster::grow(&all, border));
        let shadow = shadow.then(|| {
            let (m, f) = raster::shadow(thick.as_ref().unwrap_or(&all), sigma);
            (upload(ctx, &m), vec2((m.w * f) as f32, (m.h * f) as f32))
        });
        let outline = thick.map(|t| upload(ctx, &raster::behind(&t, &text)));
        Masks { size: vec2(text.w as f32, text.h as f32), text: upload(ctx, &text), outline, shadow, emoji, faded: None, used: now }
    });
    m.used = now;
    let step = (opacity * 255.0) as u8;
    if m.emoji.is_some() && step < 255 && m.faded.as_ref().is_none_or(|f| f.0 != step) {
        let size = [m.size.x as usize, m.size.y as usize];
        let colours = raster::fading(&font.emoji(&p.lines, fs), size[0], size[1], opacity);
        m.faded = colours.map(|c| (step, coloured(ctx, &c, size)));
    }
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
    let mut now: Vec<Placed> = app.layout().iter().filter(|p| p.start <= t && t < p.end).cloned().collect();
    let gone = app.typing.as_ref().is_some_and(|w| app.selected != Some(w.id) || app.caption(w.id).is_none_or(|c| c.span().is_none()));
    if gone || !enabled || app.tap.is_some() {
        app.typing = None;
    }
    // The caption that is being typed in stays, also when it has no words.
    let mut typed = None;
    if let Some(id) = app.typing.as_ref().map(|w| w.id) {
        if let Some(p) = now.iter_mut().find(|p| app.doc.captions[p.index].id == id) {
            super::typing::make_room(&app.doc.captions[p.index], p);
            typed = Some(p.clone());
        } else {
            typed = super::typing::place(app, id);
            now.extend(typed.clone());
        }
    }
    // The selected one is full size while the video stands still, or a new one
    // would be tiny: it begins right at the playhead.
    // While the mouse looks through the video, it is as it is at that moment.
    let whole = app.selected.filter(|_| app.player.is_none() && !app.timeline.scrubbing());
    let whole = |p: &Placed| typed.as_ref().is_some_and(|w| w.index == p.index) || whole == Some(app.doc.captions[p.index].id);
    let whole: Vec<bool> = now.iter().map(whole).collect();
    // How they move is shown once when it was changed, also while the video
    // stands still.
    let long = |p: &Placed| {
        let (secs, hidden) = showing(&p.effects);
        secs + hidden
    };
    let longest = now.iter().map(long).fold(0.0, f64::max);
    let demo = app
        .demo
        .as_ref()
        .map(|d| (d.0.clone(), d.1.elapsed().as_secs_f64()))
        .filter(|d| d.1 < longest && app.player.is_none() && app.drag.is_none() && app.resize.is_none());
    match demo {
        Some(_) => ui.ctx().request_repaint(),
        None => app.demo = None,
    }
    let looks = now.iter().zip(whole).map(|(p, whole)| match &demo {
        Some((ids, at)) if typed.is_none() && ids.contains(&app.doc.captions[p.index].id) && *at < long(p) => p.motion(showing(&p.effects).0).at(*at),
        _ if whole => Look::STILL,
        _ => p.motion(p.end - p.start).at(t - p.start),
    });
    let looks: Vec<Look> = looks.collect();
    let empty = |p: &Placed| p.lines.iter().all(String::is_empty);
    let to_screen = |x: f32, y: f32| view.min + vec2(x, y) * k;
    // What a turned caption turns around. `off` its place is the shadow.
    let pivot = |p: &Placed, off: f32| to_screen(p.x + off, p.y + off + PIVOT * p.fs);
    // Boxes sit beneath everything else.
    for (i, p) in now.iter().enumerate().filter(|p| !empty(p.1)) {
        let look = &looks[i];
        let s = look.scale;
        if let Some((w, h, r)) = p.back(&st) {
            let [cr, cg, cb] = st.back_color;
            let fill = Color32::from_rgba_unmultiplied(cr, cg, cb, (st.back_opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
            let area = Rect::from_center_size(to_screen(p.x, p.y + look.below), vec2(w, h) * k * s);
            let area = egui::epaint::RectShape::filled(area, (r * k * s).min(255.0), fill.gamma_multiply(look.opacity));
            paint.add(area.with_angle_and_pivot(look.turn.to_radians(), pivot(p, 0.0)));
        }
    }
    // All shadows sit beneath all text, as in the export.
    for shadow in [true, false] {
        for (i, p) in now.iter().enumerate().filter(|p| !empty(p.1)) {
            let look = &looks[i];
            let s = look.scale;
            if shadow && !st.shadow {
                continue;
            }
            let m = masks(app, p, k * ppp, look.opacity);
            let off = if shadow { st.shadow_offset * p.fs } else { 0.0 };
            // At rest it is on whole pixels, or its letters would be soft. All of
            // its movement is moved along, so that it does not jump at the end.
            let rest = to_screen(p.x, p.y) - m.size / ppp / 2.0;
            let r = Rect::from_center_size(to_screen(p.x + off, p.y + off + look.below), m.size / ppp * s);
            let r = r.translate(rest.round_to_pixels(ppp) - rest);
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let image = |tex: &TextureHandle, r: Rect, tint: Color32| {
                if look.turn == 0.0 {
                    paint.image(tex.id(), r, whole, tint);
                    return;
                }
                // Egui turns a rectangle, but not the picture in it.
                let mut mesh = egui::Mesh::with_texture(tex.id());
                mesh.add_rect_with_uv(r, whole, tint);
                mesh.rotate(egui::emath::Rot2::from_angle(look.turn.to_radians()), pivot(p, off));
                paint.add(mesh);
            };
            if shadow {
                if let Some((tex, size)) = &m.shadow {
                    let tint = Color32::from_black_alpha((st.shadow_opacity.clamp(0.0, 1.0) * 255.0) as u8);
                    image(tex, Rect::from_min_size(r.min, *size / ppp * s), tint.gamma_multiply(look.opacity));
                }
                continue;
            }
            if let Some(o) = &m.outline {
                image(o, r, rgb(st.outline_color).gamma_multiply(look.opacity));
            }
            image(&m.text, r, rgb(p.color).gamma_multiply(look.opacity));
            // Those that fade are drawn that way already.
            let faded = m.faded.as_ref().map(|f| &f.1).filter(|_| look.opacity < 1.0);
            if let Some(e) = faded.or(m.emoji.as_ref()) {
                image(e, r, Color32::WHITE);
            }
        }
    }
    if vh > vw && (app.settings.guide || app.drag.is_some()) {
        phone_guide(&paint, view, app.settings.guide);
    }
    if !enabled || app.tap.is_some() {
        return;
    }

    let resp = ui.interact(view, ui.scope_id().with("stage"), Sense::CLICK | Sense::DRAG);
    if let Some(p) = &typed {
        if super::typing::show(app, ui, view, k, p) {
            return;
        }
    }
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
            if app.player.is_none() && app.drag.is_none() {
                resp.clone().on_hover_text_at_pointer("Drag to move, double-click to type");
            }
        }
    }

    let one = now.iter().find(|p| chosen == [id_of(p)] && app.player.is_none() && app.drag.is_none() && !app.timeline.scrubbing()).map(|p| {
        let c = &app.doc.captions[p.index];
        let size = st.size * c.scale.or(app.doc.speakers[c.speaker].scale).unwrap_or(1.0);
        // One with a place of its own grows around its middle, others up from their last line.
        let below = if c.pos.is_some() { 0.0 } else { (p.height() - p.fs) / 2.0 };
        (area(p), c.id, to_screen(p.x, p.y + below), size)
    });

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
        app.edit_on_video(id, resp.interact_pointer_pos());
        return;
    }
    if let Some(id) = more {
        super::panels::open_menu(app, ui, id);
        return;
    }
    if resp.drag_started_by(egui::PointerButton::Primary) {
        let origin = ui.input(|i| i.pointer.press_origin());
        let hit = origin.and_then(|m| now.iter().rev().find(|p| area(p).contains(m)).map(|p| (m, p)));
        if let Some((grab, p)) = hit {
            end_typing(ui);
            app.stop();
            let c = &app.doc.captions[p.index];
            // Captions that were chosen together move together, and only those.
            let several = chosen.len() > 1 && chosen.contains(&c.id);
            let scope = if several {
                Scope::Caption
            } else if app.selected == Some(c.id) {
                app.scope
            } else {
                app.scope_of(c.id)
            };
            let from = match scope {
                Scope::Caption => [p.x / vw, p.y / vh],
                _ if c.pos.is_some() => [p.x / vw, (p.y + (p.height() - p.fs) / 2.0) / vh],
                Scope::Speaker | Scope::All => app.doc.speakers[c.speaker].pos.unwrap_or(st.pos),
            };
            let id = c.id;
            let mut rest = Vec::new();
            if several {
                let all = app.layout();
                let others = all.iter().map(|p| (app.doc.captions[p.index].id, [p.x / vw, p.y / vh]));
                rest = others.filter(|o| o.0 != id && chosen.contains(&o.0)).collect();
            } else {
                app.group.clear();
            }
            // As far as it can go before the edge would cut it off. Several
            // lines grow upwards from the place of all captions.
            let tall = if scope == Scope::Caption { p.height() } else { p.fs };
            let half = (tall / 2.0 + crate::layout::back_pad(&st).map_or(0.0, |b| b.1) * p.fs) / vh;
            let room = if half < 0.5 { (half, 1.0 - half) } else { (0.0, 1.0) };
            let from = [from[0], from[1].clamp(room.0, room.1)];
            app.selected = Some(id);
            app.reveal = true;
            app.drag = Some(Drag { id, grab, scope, from, room, rest, before: app.doc.clone(), moved: false });
        }
    }
    if let (Some(d), Some(m)) = (&mut app.drag, ui.input(|i| i.pointer.interact_pos())) {
        let by = (m - d.grab) / k;
        let mut x = (d.from[0] + by.x / vw).clamp(0.0, 1.0);
        let y = (d.from[1] + by.y / vh).clamp(d.room.0, d.room.1);
        if (x - 0.5).abs() < 0.012 {
            x = 0.5;
            let line = [pos2(view.center().x, view.top()), pos2(view.center().x, view.bottom())];
            paint.line_segment(line, Stroke::new(1.0, accent()));
        }
        let (id, scope) = (d.id, d.scope);
        d.moved |= by.length() > 0.0;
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
        if let Some(d) = app.drag.take().filter(|d| d.moved && d.rest.is_empty()) {
            app.say_scope(d.id, d.scope, true);
        }
    }
    if let Some((r, id, still, size)) = one {
        corners(app, ui, r, id, still, size);
    }
}

/// Puts captions back that are being moved or resized. Returns false if none are.
pub fn cancel(app: &mut App) -> bool {
    let moved = app.drag.take().map(|d| (d.before, d.moved));
    let Some((before, changed)) = moved.or(app.resize.take().map(|d| (d.before, d.changed))) else { return false };
    if changed {
        app.doc = before;
    }
    true
}

/// The corners of the selected caption, which make it larger or smaller.
fn corners(app: &mut App, ui: &mut egui::Ui, r: Rect, id: u64, still: egui::Pos2, size: f32) {
    use egui::CursorIcon::{ResizeNeSw, ResizeNwSe};
    // Small captions must keep some room between them, to be moved and clicked.
    let side = (r.height() * 0.5).min(16.0);
    let all = [(r.left_top(), ResizeNwSe), (r.right_top(), ResizeNeSw), (r.right_bottom(), ResizeNwSe), (r.left_bottom(), ResizeNeSw)];
    for (i, (at, icon)) in all.into_iter().enumerate() {
        let resp = ui.interact(Rect::from_center_size(at, vec2(side, side)), ui.scope_id().with(("corner", i)), Sense::CLICK | Sense::DRAG);
        let held = resp.is_pointer_button_down_on() || resp.dragged();
        let dot = if held || resp.hovered() { 5.5 } else { 4.5 };
        ui.painter().circle(at, dot, Color32::WHITE, Stroke::new(1.5, accent()));
        if held || resp.hovered() {
            ui.ctx().set_cursor_icon(icon);
        }
        if let (true, Some(grab)) = (resp.drag_started_by(egui::PointerButton::Primary), ui.input(|i| i.pointer.press_origin())) {
            end_typing(ui);
            app.resize = Some(Resize { id, grab, arm: at - still, from: size, before: app.doc.clone(), changed: false });
        }
    }
    if !ui.input(|i| i.pointer.any_down()) {
        if let Some(d) = app.resize.take().filter(|d| d.changed) {
            app.say_scope(d.id, app.scope, false);
        }
    }
    let (Some(d), Some(m)) = (&mut app.resize, ui.input(|i| i.pointer.interact_pos())) else { return };
    // As far as the mouse went along the line from the still point to the corner.
    let part = 1.0 + (m - d.grab).dot(d.arm) / d.arm.length_sq().max(1.0);
    // The same steps and limits as the slider.
    let new = (d.from * part * 1000.0).round().clamp(30.0, 300.0) / 1000.0;
    if d.id == id && (new - size).abs() > 1e-4 && m != d.grab {
        d.changed = true;
        set_size(app, id, app.scope, new);
        ui.ctx().request_repaint();
    }
}

/// Changes the size of a caption, of its speaker's, or of all, like `set_position`.
pub fn set_size(app: &mut App, id: u64, scope: Scope, size: f32) {
    let Some(i) = app.doc.captions.iter().position(|c| c.id == id) else { return };
    let (s, base) = (app.doc.captions[i].speaker, app.doc.style.size);
    match scope {
        Scope::Caption => app.doc.captions[i].scale = Some(size / base),
        Scope::Speaker => {
            app.doc.captions[i].scale = None;
            app.doc.speakers[s].scale = Some(size / base);
        }
        Scope::All => {
            app.doc.captions[i].scale = None;
            app.doc.speakers[s].scale = None;
            app.doc.style.size = size;
        }
    }
}

/// Shades what TikTok, Shorts and Reels cover with their own buttons and text.
/// `stays` when it was asked for, and not only while a caption is moved.
fn phone_guide(paint: &egui::Painter, view: Rect, stays: bool) {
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
    let text = if stays { "Phone apps cover this" } else { "Phone apps cover this\nG keeps this in view" };
    let galley = paint.layout_no_wrap(text.into(), font, Color32::from_white_alpha(200));
    paint.galley(at(0.5, 0.89) - galley.size() / 2.0, galley, Color32::WHITE);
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
