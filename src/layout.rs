//! The single place where caption size, wrapping, position and animation are
//! worked out. Preview and export both use it.
use crate::censor::Censor;
use crate::effect::{self, Effect, Motion};
use crate::font::Font;
use crate::model::{Doc, Style};
use std::cell::LazyCell;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub lines: Vec<String>,
    /// Centre, in video pixels.
    pub x: f32,
    pub y: f32,
    /// ASS font size, which is also the height of one line.
    pub fs: f32,
    pub width: f32,
    pub color: [u8; 3],
    pub start: f64,
    pub end: f64,
    /// Those of all captions, and then its own.
    pub effects: Vec<Effect>,
}

impl Placed {
    /// How it moves if it is seen for so many seconds.
    pub fn motion(&self, secs: f64) -> Motion {
        effect::motion(&self.effects, self.width, self.fs, secs)
    }
    pub fn height(&self) -> f32 {
        self.fs * self.lines.len() as f32
    }
    /// Width, height and corner radius of the box behind this caption, which
    /// shares its centre.
    pub fn back(&self, st: &Style) -> Option<(f32, f32, f32)> {
        let (x, y) = back_pad(st)?;
        let (w, h) = (self.width + 2.0 * x * self.fs, self.height() + 2.0 * y * self.fs);
        let line = self.fs * (1.0 + 2.0 * y);
        Some((w, h, st.back_round.clamp(0.0, 1.0) * line.min(w) / 2.0))
    }
}

/// Space beside and above the text, in line heights. A line already has some
/// room above and below its letters, so less is added there.
pub fn back_pad(st: &Style) -> Option<(f32, f32)> {
    let pad = st.back_pad.max(0.0);
    st.back.then_some((pad, (pad - 0.15).max(0.0)))
}

/// Cuts a word that is wider than a whole line into pieces that fit.
fn pieces(word: &str, max: f32, measure: &impl Fn(&str) -> f32) -> Vec<String> {
    let words = crate::shape::words(word);
    if words.len() > 1 {
        return words.into_iter().flat_map(|w| pieces(w, max, measure)).collect();
    }
    if measure(word) <= max {
        return vec![word.to_string()];
    }
    let mut out = vec![String::new()];
    for (part, _) in crate::shape::clusters(word) {
        let cur = out.last_mut().unwrap();
        let before = cur.len();
        cur.push_str(part);
        if before > 0 && measure(cur) > max {
            cur.truncate(before);
            out.push(part.to_string());
        }
    }
    out
}

/// A space, or a sign that nobody can see, such as from a damaged file.
pub fn blank(c: char) -> bool {
    c.is_whitespace() || c.is_control()
}

fn wrap(text: &str, max: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    struct Piece {
        /// Whether a space goes before it.
        space: bool,
        text: String,
        width: f32,
    }
    let gap = measure(" ");
    let paras: Vec<Vec<Piece>> = text
        .split('\n')
        .map(|p| {
            let words = p.split(blank).filter(|w| !w.is_empty()).map(|w| pieces(w, max, &measure));
            let piece = |(i, text): (usize, String)| Piece { space: i == 0, width: measure(&text), text };
            words.flat_map(|w| w.into_iter().enumerate().map(piece).collect::<Vec<_>>()).collect()
        })
        .collect();
    // The number of pieces on each line, and the width of the widest line.
    let greedy = |limit: f32| {
        let (mut lines, mut widest): (Vec<Vec<usize>>, f32) = (Vec::new(), 0.0);
        for para in &paras {
            let (mut counts, mut n, mut width) = (Vec::new(), 0, 0.0);
            for p in para {
                let next = width + p.width + if n > 0 && p.space { gap } else { 0.0 };
                if n > 0 && next > limit {
                    counts.push(n);
                    widest = widest.max(width);
                    (n, width) = (1, p.width);
                } else {
                    (n, width) = (n + 1, next);
                }
            }
            if n > 0 {
                counts.push(n);
                widest = widest.max(width);
            }
            lines.push(counts);
        }
        (lines, widest)
    };
    let count = |l: &(Vec<Vec<usize>>, f32)| l.0.iter().map(Vec::len).sum::<usize>();
    let mut best = greedy(max);
    if count(&best) > 1 {
        // Even out the lines: the narrowest limit that needs no extra line.
        let (mut lo, mut hi) = (max * 0.3, max);
        for _ in 0..10 {
            let mid = (lo + hi) / 2.0;
            let l = greedy(mid);
            if count(&l) <= count(&best) && l.1 <= max {
                (hi, best) = (mid, l);
            } else {
                lo = mid;
            }
        }
    }
    let mut out = Vec::new();
    for (para, counts) in paras.iter().zip(&best.0) {
        let mut rest = para.iter();
        for &n in counts {
            let mut line = String::new();
            for p in rest.by_ref().take(n) {
                if p.space && !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(&p.text);
            }
            out.push(line);
        }
    }
    out
}

/// What was worked out before, for one font only.
#[derive(Default)]
pub struct Wraps {
    /// The lines of a text and their width, by size and room.
    lines: HashMap<(String, u32, u32), (Vec<String>, f32)>,
    /// Texts with the stars of this censor.
    shown: HashMap<String, String>,
    censor: Censor,
}

/// Lays out every timed caption. Order follows start time.
pub fn place(doc: &Doc, font: &Font, w: u32, h: u32) -> Vec<Placed> {
    place_with(doc, font, w, h, None, &mut Wraps::default())
}

/// The caption that is being `typed` in shows its real words.
pub fn place_with(doc: &Doc, font: &Font, w: u32, h: u32, typed: Option<u64>, wraps: &mut Wraps) -> Vec<Placed> {
    let (wf, hf) = (w as f32, h as f32);
    let face = font.face();
    let st = &doc.style;
    // Dragging a slider makes new sizes all the time, and typing new texts.
    let most = 1000 + 4 * doc.captions.len();
    if wraps.lines.len() > most {
        wraps.lines.clear();
    }
    if wraps.shown.len() > most || wraps.censor != doc.censor {
        (wraps.shown, wraps.censor) = (HashMap::new(), doc.censor.clone());
    }
    // Only needed for texts that are new.
    let filter = LazyCell::new(|| doc.censor.filter());
    let mut order: Vec<usize> = (0..doc.captions.len()).filter(|&i| doc.captions[i].span().is_some()).collect();
    order.sort_by(|&a, &b| doc.captions[a].start.partial_cmp(&doc.captions[b].start).unwrap().then(a.cmp(&b)));
    let mut out: Vec<Placed> = Vec::new();
    let (side, above) = back_pad(st).unwrap_or_default();
    // Captions at an automatic position, which later ones must not cover.
    let mut auto: Vec<usize> = Vec::new();
    for i in order {
        let c = &doc.captions[i];
        let sp = &doc.speakers[c.speaker];
        let (start, end) = c.span().unwrap();
        let [px, py] = c.pos.or(sp.pos).unwrap_or(st.pos);
        let text: &str = if typed == Some(c.id) || !doc.censor.on() {
            &c.text
        } else {
            wraps.shown.entry(c.text.clone()).or_insert_with(|| filter.hide(&c.text).into_owned())
        };
        let mut set = |fs: f32| -> Option<Placed> {
            // Beside an edge there is less room, but some must be left.
            let room = 2.0 * px.min(1.0 - px) * wf - 2.0 * side * fs;
            let max = (st.max_width * wf).min(room.max(0.3 * wf));
            let key = (text.to_string(), fs.to_bits(), max.to_bits());
            let (lines, width) = wraps
                .lines
                .entry(key)
                .or_insert_with(|| {
                    let lines = wrap(text, max, |s| font.width(&face, s, fs));
                    let width = lines.iter().map(|l| font.width(&face, l, fs)).fold(0.0, f32::max);
                    (lines, width)
                })
                .clone();
            if lines.is_empty() {
                return None;
            }
            let half = (width / 2.0 + side * fs).min(wf / 2.0);
            Some(Placed {
                index: i,
                lines,
                x: (px * wf).clamp(half, wf - half),
                y: py * hf,
                fs,
                width,
                color: sp.color,
                start,
                end,
                effects: [&st.effects[..], &c.effects].concat(),
            })
        };
        let size = (st.size * wf.min(hf) * c.scale.or(sp.scale).unwrap_or(1.0)).max(4.0);
        let Some(mut p) = set(size) else { continue };
        // Wherever it was put, it is not cut off by the edge, unless it is
        // taller than the picture.
        let framed = |y: f32, p: &Placed| {
            let half = p.height() / 2.0 + above * p.fs;
            if 2.0 * half <= hf {
                y.clamp(half, hf - half)
            } else {
                y
            }
        };
        if c.pos.is_some() {
            p.y = framed(p.y, &p);
            out.push(p);
            continue;
        }
        // Times are shown and typed in hundredths of a second, so captions
        // that overlap by less than that are one after the other.
        auto.retain(|&k| out[k].end > start + 0.01);
        // When many people talk at once, the last ones get smaller to fit.
        for part in [1.0, 0.85, 0.7, 0.55, 0.45] {
            let fs = size * part;
            if part < 1.0 {
                p = set(fs).unwrap();
            }
            // The anchor is the bottom line, so wrapped text grows upwards, but
            // not out of the frame.
            let first = p.y - fs / 2.0;
            p.y = (p.y - (p.height() - fs) / 2.0).max(first.min(above * fs) + p.height() / 2.0);
            p.y = framed(p.y, &p);
            let mut busy: Vec<&Placed> = auto.iter().map(|&k| &out[k]).filter(|o| (o.x - p.x).abs() < (o.width + p.width) / 2.0 + side * (o.fs + fs)).collect();
            // Moves past the others, up or down.
            let mut stack = |up: bool| {
                busy.sort_by(|a, b| if up { b.y.total_cmp(&a.y) } else { a.y.total_cmp(&b.y) });
                let mut y = p.y;
                for o in &busy {
                    // Boxes must not overlap either: that would show as a darker band.
                    let boxes = if st.back { above * (o.fs + fs) + 0.06 * fs } else { 0.0 };
                    let gap = ((st.stack_gap - 1.0).max(0.0) * fs).max(boxes);
                    let need = (o.height() + p.height()) / 2.0 + gap;
                    if (o.y - y).abs() < need - 0.01 {
                        y = if up { o.y - need } else { o.y + need };
                    }
                }
                y
            };
            // Towards the middle of the frame, where there is room.
            let up = py >= 0.5;
            let half = p.height() / 2.0;
            let inside = |y: f32| y - half >= -0.01 && y + half <= hf + 0.01;
            let (usual, other) = (stack(up), stack(!up));
            let alone = busy.is_empty();
            p.y = if inside(usual) || !inside(other) { usual } else { other };
            if alone || inside(p.y) {
                break;
            }
            // Even the smallest does not fit: better on top of another than cut off.
            p.y = p.y.clamp(half.min(hf / 2.0), (hf - half).max(hf / 2.0));
        }
        auto.push(out.len());
        out.push(p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Caption;

    fn doc(items: &[(&str, &str, f64, f64)]) -> Doc {
        let mut d = Doc::default();
        for (i, (who, text, a, b)) in items.iter().enumerate() {
            let speaker = d.speaker_index(who);
            d.captions.push(Caption {
                id: i as u64,
                speaker,
                text: text.to_string(),
                start: Some(*a),
                end: Some(*b),
                pos: None,
                scale: None,
                check: false,
                unsure: false,
                effects: Vec::new(),
            });
        }
        d
    }

    /// They are not in the exported video either.
    #[test]
    fn signs_that_nobody_sees_take_no_room() {
        let d = doc(&[("A", "a\u{7}b\u{1b} \u{0}c", 0.0, 3.0), ("A", "a b c", 4.0, 5.0)]);
        let p = place(&d, &Font::bundled(), 1920, 1080);
        assert_eq!((&p[0].lines, p[0].width), (&p[1].lines, p[1].width));
    }

    #[test]
    fn overlapping_captions_stack_and_slots_are_reused() {
        let d = doc(&[("A", "30K", 0.0, 3.0), ("B", "yo", 1.0, 5.0), ("C", "me", 2.0, 2.5), ("A", "next", 3.0, 4.0)]);
        let p = place(&d, &Font::bundled(), 1920, 1080);
        assert!(p[1].y < p[0].y && p[2].y < p[1].y);
        assert!((p[0].y - p[1].y - p[0].fs * 1.2).abs() < 0.1);
        assert_eq!(p[3].y, p[0].y, "the bottom slot is free again");
        // No two visible at once may overlap.
        for a in &p {
            for b in &p {
                if a.index < b.index && a.start < b.end && b.start < a.end {
                    assert!((a.y - b.y).abs() >= (a.height() + b.height()) / 2.0);
                }
            }
        }
    }

    #[test]
    fn captions_at_the_top_stack_downwards_and_stay_in_the_frame() {
        let mut d = doc(&[("A", "with the bumps", 0.0, 3.0), ("B", "dude am I lagging like crazier now?", 1.0, 5.0), ("C", "me too", 2.0, 2.5)]);
        for (w, h) in [(1920, 1080), (1080, 1920)] {
            for back in [false, true] {
                for y in [0.03, 0.08, 0.12, 0.3, 0.49] {
                    d.style.back = back;
                    d.style.pos[1] = y;
                    let p = place(&d, &Font::bundled(), w, h);
                    // It stays where it was put, unless the edge would cut it off.
                    let half = p[0].height() / 2.0 + back_pad(&d.style).map_or(0.0, |b| b.1) * p[0].fs;
                    assert!((p[0].y - (y * h as f32).max(half)).abs() < 0.1, "{y} {back}: {:?}", p[0]);
                    assert!(p[1].y - p[0].y >= (p[0].height() + p[1].height()) / 2.0);
                    assert!(p[2].y - p[1].y >= (p[1].height() + p[2].height()) / 2.0);
                    assert!(p[2].y + p[2].height() / 2.0 < h as f32);
                }
            }
        }
        // A long caption alone at the top is not cut off either.
        let d2 = {
            let mut d = doc(&[("A", "this is quite a long sentence that cannot fit on one line at all", 0.0, 1.0)]);
            d.style.pos[1] = 0.06;
            d
        };
        let p = place(&d2, &Font::bundled(), 1080, 1920).remove(0);
        assert!(p.lines.len() > 1 && p.y - p.height() / 2.0 >= -0.1, "{p:?}");
    }

    #[test]
    fn captions_beside_an_edge_stay_in_the_frame() {
        let long = "this is quite a long caption which has to wrap around";
        let mut d = doc(&[("A", long, 0.0, 1.0), ("B", "short one", 0.0, 1.0), ("C", long, 0.0, 1.0)]);
        for (w, h) in [(1920u32, 1080u32), (1080, 1920)] {
            for x in [0.0, 0.05, 0.15, 0.3, 0.5, 0.85, 1.0] {
                for back in [false, true] {
                    d.style.back = back;
                    d.speakers.iter_mut().for_each(|s| s.pos = Some([x, 0.6]));
                    d.captions[2].pos = Some([x, 0.3]);
                    for p in place(&d, &Font::bundled(), w, h) {
                        let half = p.back(&d.style).map_or(p.width, |b| b.0) / 2.0;
                        assert!(p.x - half >= -0.5 && p.x + half <= w as f32 + 0.5, "{x} {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn many_people_at_once_all_fit() {
        let text = "one two three four five six seven eight nine ten eleven twelve thirteen";
        let who = ["A", "B", "C", "D", "E", "F"];
        for n in 2..=6 {
            let lines: Vec<_> = who[..n].iter().enumerate().map(|(i, w)| (*w, text, i as f64 * 0.1, 5.0)).collect();
            for y in [0.85, 0.1] {
                let mut d = doc(&lines);
                d.style.pos[1] = y;
                let p = place(&d, &Font::bundled(), 1280, 720);
                assert!(p.iter().all(|p| p.y - p.height() / 2.0 >= -0.5 && p.y + p.height() / 2.0 <= 720.5), "{n} at {y}: {p:?}");
                if n <= 4 {
                    for (i, a) in p.iter().enumerate() {
                        assert!(p[i + 1..].iter().all(|b| (a.y - b.y).abs() >= (a.height() + b.height()) / 2.0 - 0.1), "{n} at {y} cover each other");
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_project_is_laid_out_quickly() {
        let text = "this is quite a long caption which has to wrap around";
        let lines: Vec<(&str, String, f64, f64)> = (0..3000).map(|i| ("A", format!("{text} {i}"), i as f64, i as f64 + 1.5)).collect();
        let lines: Vec<_> = lines.iter().map(|l| (l.0, l.1.as_str(), l.2, l.3)).collect();
        let (mut d, font, mut wraps) = (doc(&lines), Font::bundled(), Wraps::default());
        let first = place_with(&d, &font, 1080, 1920, None, &mut wraps);
        d.captions[5].start = Some(5.2);
        let clock = std::time::Instant::now();
        let second = place_with(&d, &font, 1080, 1920, None, &mut wraps);
        println!("one more time: {:?}", clock.elapsed());
        // A build without optimisation is many times slower.
        let limit = if cfg!(debug_assertions) { 10 } else { 1 } * 150;
        assert!(clock.elapsed().as_millis() < limit);
        assert_eq!((first.len(), &first[9]), (second.len(), &second[9]));
        assert_eq!(place(&d, &font, 1080, 1920), second);
        // With other words to hide, only the captions that have one are wrapped
        // again, as this happens with every key while they are typed.
        d.captions[9].text = "what the fuck".into();
        d.censor.level = crate::censor::Level::High;
        let clock = std::time::Instant::now();
        let third = place_with(&d, &font, 1080, 1920, None, &mut wraps);
        println!("with stars: {:?}", clock.elapsed());
        assert!(clock.elapsed().as_millis() < limit);
        assert_eq!(third[9].lines.join(" "), "what the f**k");
        assert_eq!(place(&d, &font, 1080, 1920), third);
        let typed = place_with(&d, &font, 1080, 1920, Some(9), &mut wraps);
        assert_eq!(typed[9].lines.join(" "), "what the fuck");
    }

    #[test]
    fn boxes_of_stacked_captions_never_overlap() {
        let mut d = doc(&[("A", "30K", 0.0, 3.0), ("B", "two\nlines", 1.0, 5.0), ("C", "me", 2.0, 2.5)]);
        d.speakers[1].scale = Some(1.5);
        d.style.back = true;
        for pad in [0.0, 0.2, 0.6] {
            d.style.back_pad = pad;
            let p = place(&d, &Font::bundled(), 1920, 1080);
            let h = |i: usize| p[i].back(&d.style).unwrap().1;
            assert!(p[0].y - p[1].y > (h(0) + h(1)) / 2.0 && p[1].y - p[2].y > (h(1) + h(2)) / 2.0, "padding {pad}");
        }
    }

    #[test]
    fn long_text_wraps_inside_the_frame_and_grows_up() {
        let d = doc(&[("A", "this is quite a long sentence that cannot fit on one line", 0.0, 1.0), ("A", "short", 2.0, 3.0)]);
        let p = place(&d, &Font::bundled(), 1080, 1920);
        assert!(p[0].lines.len() > 1);
        assert!(p[0].width <= 1080.0 * d.style.max_width);
        let bottom = |q: &Placed| q.y + q.height() / 2.0;
        assert!((bottom(&p[0]) - bottom(&p[1])).abs() < 0.1);
    }

    #[test]
    fn a_word_wider_than_the_frame_is_cut() {
        let long = "A".repeat(20) + &"H".repeat(80);
        let d = doc(&[("A", &format!("oh {long} no"), 0.0, 1.0)]);
        for (w, h) in [(1920, 1080), (1080, 1920)] {
            let p = place(&d, &Font::bundled(), w, h).remove(0);
            assert!(p.width <= w as f32 * d.style.max_width, "{}", p.width);
            assert_eq!(p.lines.concat().replace(' ', ""), format!("oh{long}no"), "nothing is lost");
        }
    }

    #[test]
    fn overrides_win_and_blank_or_untimed_lines_are_left_out() {
        let mut d = doc(&[("A", "x", 0.0, 1.0), ("A", "  ", 0.0, 1.0), ("A", "z", 0.0, 1.0)]);
        d.speakers[0].pos = Some([0.2, 0.2]);
        d.captions[0].pos = Some([0.25, 0.5]);
        d.captions[2].end = None;
        let p = place(&d, &Font::bundled(), 1000, 500);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].x, p[0].y), (250.0, 250.0));
    }
}
