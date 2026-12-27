//! Typing in a caption on the video itself. The caption is drawn as always. On
//! top of it lies an ordinary text box that knows where every letter is, but
//! draws only the cursor and what is selected.
use super::widgets::named;
use crate::app::App;
use crate::font::Font;
use crate::layout::{self, Placed};
use crate::model::{Caption, Doc};
use crate::shape;
use eframe::egui::text::{CCursorRange, Galley, LayoutJob};
use eframe::egui::{self, pos2, vec2, Color32, FontId, Pos2, Rect, Stroke, TextBuffer, TextEdit};
use std::sync::Arc;

pub struct Typing {
    pub id: u64,
    begun: bool,
    /// Where it was clicked, which is where the cursor goes at first.
    at: Option<Pos2>,
    /// Where the cursor is, and since when, as it blinks only while it rests.
    rest: (Option<CCursorRange>, f64),
}

impl Typing {
    pub fn new(id: u64, at: Option<Pos2>) -> Typing {
        Typing { id, begun: false, at, rest: (None, 0.0) }
    }
}

/// The text box that lies over a caption.
pub fn field(id: u64) -> egui::Id {
    egui::Id::unique("typing on the video").with(id)
}

/// Where a caption goes that is not on the screen now, or that has no words yet.
pub fn place(app: &mut App, id: u64) -> Option<Placed> {
    let c = app.caption(id)?;
    let (start, end) = c.span()?;
    if !c.text.trim().is_empty() {
        let all = app.layout();
        return all.iter().find(|p| app.doc.captions[p.index].id == id).cloned();
    }
    // As if it had a word, among those that are seen together with it.
    let beside = |c: &&Caption| c.span().is_some_and(|(a, b)| a < end && start < b);
    let mut captions: Vec<Caption> = app.doc.captions.iter().filter(beside).cloned().collect();
    captions.iter_mut().filter(|c| c.id == id).for_each(|c| c.text = "x".into());
    let doc = Doc { captions, speakers: app.doc.speakers.clone(), style: app.doc.style.clone(), censor: app.doc.censor.clone(), sound: None };
    let info = app.info.as_ref()?;
    let all = layout::place(&doc, &app.font, info.width, info.height);
    let p = all.into_iter().find(|p| doc.captions[p.index].id == id)?;
    let index = app.doc.captions.iter().position(|c| c.id == id)?;
    Some(Placed { index, lines: vec![String::new()], width: p.fs * 3.0, ..p })
}

/// Moves a caption up for the new lines at its end, where it will be once they
/// have words.
pub fn make_room(c: &Caption, p: &mut Placed) {
    let new = c.text.split('\n').rev().take_while(|l| l.trim().is_empty()).count() as f32;
    // One with a place of its own grows both ways.
    let up = if c.pos.is_some() { 0.5 } else { 1.0 };
    p.y = (p.y - new * p.fs * up).max(p.y.min(p.height() / 2.0));
}

/// One row of the text box: its characters, and where each begins and ends.
struct Row {
    chars: Vec<(char, [f32; 2])>,
    /// How wide the words are, without spaces after them.
    width: f32,
    /// Which line of the caption it is, or none if there is nothing to see.
    line: Option<usize>,
    last: bool,
}

/// Finds every character of `text` in the lines of the caption. Those have no
/// empty lines, and only one space between words.
fn rows(font: &Font, text: &str, lines: &[String], fs: f32) -> Vec<Row> {
    let gap = font.edges(" ", fs)[0][1];
    let (mut out, mut next): (Vec<Row>, usize) = (Vec::new(), 0);
    for para in text.split('\n') {
        let mut seen: Vec<(char, [f32; 2])> = Vec::new();
        let mut at = 0;
        let mut row = Row { chars: Vec::new(), width: 0.0, line: None, last: false };
        for c in para.chars() {
            if !c.is_whitespace() && at == seen.len() && next < lines.len() {
                seen = lines[next].chars().zip(font.edges(&lines[next], fs)).collect();
                at = 0;
                let new = Row { chars: Vec::new(), width: seen.last().map_or(0.0, |s| s.1[1]), line: Some(next), last: false };
                let old = std::mem::replace(&mut row, new);
                if old.line.is_some() {
                    out.push(old);
                } else {
                    // Spaces before the first word are not seen.
                    row.chars = old.chars.into_iter().map(|(c, _)| (c, [0.0; 2])).collect();
                }
                next += 1;
            }
            let end = row.chars.last().map_or(0.0, |c| c.1[1]);
            let edge = match seen.get(at) {
                Some(&(s, _)) if c.is_whitespace() && s != ' ' => [end; 2],
                Some(&(_, e)) => {
                    at += 1;
                    e
                }
                // The cursor moves along with a space at the end.
                None => [end, end + if c.is_whitespace() { gap } else { 0.0 }],
            };
            row.chars.push((c, edge));
        }
        out.push(Row { last: true, ..row });
    }
    out
}

/// The text box's view of a caption, and how far its first line is below the top.
fn blank(ui: &egui::Ui, font: &Font, text: &str, lines: &[String], fs: f32) -> (Arc<Galley>, f32) {
    let mould = ui.painter().layout_no_wrap("x".into(), FontId::proportional(12.0), Color32::TRANSPARENT);
    let mut galley = (*mould).clone();
    let rows = rows(font, text, lines, fs);
    let shown = rows.iter().filter(|r| r.line.is_some()).count();
    let before = if shown > 0 { rows.iter().take_while(|r| r.line.is_none()).count() } else { 0 };
    let long = |r: &Row| r.chars.last().map_or(0.0, |c| c.1[1]);
    let half = rows.iter().map(|r| (long(r) - r.width / 2.0).max(r.width / 2.0)).fold(0.0, f32::max);
    let (mut done, mut after, mut bottom) = (0, 0, fs);
    let count = rows.len();
    let placed = rows
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let (y, tall) = match r.line {
                Some(_) => {
                    done += 1;
                    ((before + done - 1) as f32, 1.0)
                }
                None if done == 0 && shown > 0 => (i as f32, 1.0),
                // The caption leaves out an empty line between two others.
                None if done < shown => ((before + done) as f32 - 0.1, 0.2),
                None => {
                    after += 1;
                    ((before + shown + after - 1) as f32, 1.0)
                }
            };
            let mut row = (*mould.rows[0].row).clone();
            let glyph = row.glyphs[0];
            row.visuals = Default::default();
            row.size = vec2(long(&r), tall * fs);
            row.glyphs = r
                .chars
                .iter()
                .map(|&(chr, [a, b])| {
                    let mut g = glyph;
                    (g.chr, g.pos, g.advance_width, g.line_height) = (chr, pos2(a, 0.0), b - a, tall * fs);
                    (g.font_ascent, g.font_height, g.first_vertex) = (0.0, tall * fs, 0);
                    g
                })
                .collect();
            bottom = f32::max(bottom, (y + tall) * fs);
            let mut place = mould.rows[0].clone();
            (place.pos, place.row, place.ends_with_newline) = (pos2(half - r.width / 2.0, y * fs), Arc::new(row), r.last && i + 1 < count);
            place
        })
        .collect();
    galley.rows = placed;
    galley.job = Arc::new(LayoutJob::simple(text.into(), FontId::proportional(12.0), Color32::TRANSPARENT, f32::INFINITY));
    galley.rect = Rect::from_min_size(Pos2::ZERO, vec2(2.0 * half, bottom));
    galley.mesh_bounds = galley.rect;
    (galley.num_vertices, galley.num_indices) = (0, 0);
    (Arc::new(galley), before as f32 * fs)
}

/// Shows the text box over the caption `p`, which is drawn already. `k` is the
/// size of the video on the screen. Returns true when another caption is next.
pub fn show(app: &mut App, ui: &mut egui::Ui, view: Rect, k: f32, p: &Placed) -> bool {
    let (Some(typing), Some(info)) = (&mut app.typing, &app.info) else { return false };
    let (c, fs) = (&app.doc.captions[p.index], p.fs * k);
    let (id, mut text) = (c.id, c.text.clone());
    if shape::turns(&text) {
        // The cursor cannot find its way in writing that runs from right to left.
        app.typing = None;
        app.edit(id);
        return false;
    }
    let font = app.font.clone();
    let (galley, above) = blank(ui, &font, &text, &p.lines, fs);
    let top = view.top() + (p.y - p.height() / 2.0) * k - above;
    // Room for a few more letters before the box is made wider.
    let size = galley.size() + vec2(3.0 * fs.max(16.0), 0.0);
    let area = Rect::from_min_size(pos2(view.left() + p.x * k - size.x / 2.0, top), size);

    let field = field(id);
    let first = !std::mem::replace(&mut typing.begun, true);
    if first {
        let origin = pos2(area.center().x - galley.size().x / 2.0, top);
        let cursor = typing.at.map_or(galley.end(), |at| galley.cursor_from_pos(at - origin));
        let mut state = egui::text_edit::TextEditState::default();
        state.cursor.set_char_range(Some(CCursorRange::one(cursor)));
        state.store(ui.ctx(), field);
        ui.memory_mut(|m| m.request_focus(field));
    }

    // The same words are wrapped as they will be once they are in the caption.
    let mut alone = Doc { captions: vec![c.clone()], speakers: app.doc.speakers.clone(), style: app.doc.style.clone(), ..Default::default() };
    let (w, h, old) = (info.width, info.height, text.clone());
    let mut layouter = |ui: &egui::Ui, text: &dyn TextBuffer, _: f32| {
        if text.as_str() == old {
            return galley.clone();
        }
        alone.captions[0].text = text.as_str().into();
        let lines = layout::place(&alone, &font, w, h).pop().map_or(Vec::new(), |p| p.lines);
        blank(ui, &font, text.as_str(), &lines, fs).0
    };
    let out = ui
        .scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(view));
            let v = ui.visuals_mut();
            // Over the letters, which can have any colour, but are often white.
            v.selection.bg_fill = Color32::from_rgba_unmultiplied(30, 100, 255, 130);
            // The cursor is drawn below, so that it shows on any picture.
            v.text_cursor.stroke = Stroke::NONE;
            TextEdit::multiline(&mut text)
                .id(field)
                .frame(egui::Frame::NONE)
                .font(FontId::proportional(6.0))
                .desired_rows(1)
                .desired_width(area.width())
                .align(egui::Align2::CENTER_TOP)
                // Enter is done, Shift+Enter starts a new line, as in the other box.
                .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                .layouter(&mut layouter)
                .show(ui)
        })
        .inner;
    let changed = out.response.changed();
    let focus = out.response.has_focus();
    let now = ui.input(|i| i.time);
    let mut lit = ui.input(|i| i.focused);
    if let Some(t) = &mut app.typing {
        if changed || t.rest.0 != out.cursor_range || out.response.is_pointer_button_down_on() {
            t.rest = (out.cursor_range, now);
        }
        // Like the cursor of every other text box.
        let v = &ui.visuals().text_cursor;
        if v.blink {
            let at = ((now - t.rest.1) % (v.on_duration + v.off_duration) as f64) as f32;
            lit &= at < v.on_duration;
            let next = if at < v.on_duration { v.on_duration } else { v.on_duration + v.off_duration };
            ui.ctx().request_repaint_after_secs(next - at);
        }
    }
    if let (true, Some(range)) = (focus && lit, out.cursor_range) {
        let r = out.galley.pos_from_cursor(range.primary).translate(out.galley_pos.to_vec2());
        let line = [r.center_top() + vec2(0.0, r.height() * 0.06), r.center_bottom() - vec2(0.0, r.height() * 0.06)];
        let paint = ui.painter_at(view);
        paint.line_segment([line[0] - vec2(0.0, 1.0), line[1] + vec2(0.0, 1.0)], Stroke::new(4.0, Color32::from_black_alpha(200)));
        paint.line_segment(line, Stroke::new(2.0, Color32::WHITE));
    }
    named(out.response.response, "Caption text on the video");
    if changed {
        app.doc.captions[p.index].text = text;
        // The caption was drawn before this letter came.
        ui.ctx().request_repaint();
    }
    if !focus {
        app.typing = None;
    } else if ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
        ui.memory_mut(|m| m.surrender_focus(field));
        app.typing = None;
        if ui.input(|i| i.modifiers.command) {
            app.edit_next(id);
            app.type_on_video(None);
            return true;
        }
    }
    false
}
