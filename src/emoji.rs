//! Colour emoji from Twemoji, drawn from the same shapes in the preview and
//! the export. Caption fonts have none, and those of Windows and Linux differ.
use std::collections::HashMap;
use std::sync::OnceLock;
use ttf_parser::colr::{ClipBox, CompositeMode, Paint, Painter};
use ttf_parser::gsub::SubstitutionSubtable;
use ttf_parser::{Face, GlyphId, OutlineBuilder, RgbaColor, Transform};

pub const DATA: &[u8] = include_bytes!("../assets/Twemoji.ttf");
/// Asks for the coloured form of the character before it.
const COLOUR: char = '\u{FE0F}';
const PLAIN: char = '\u{FE0E}';
const JOINER: char = '\u{200D}';

struct Set {
    face: Face<'static>,
    /// Each emoji by its characters, without `COLOUR`.
    glyphs: HashMap<Vec<char>, GlyphId>,
    longest: usize,
}

fn set() -> &'static Set {
    static SET: OnceLock<Set> = OnceLock::new();
    SET.get_or_init(|| {
        let face = Face::parse(DATA, 0).expect("the bundled emoji font is valid");
        let mut chars = HashMap::new();
        for sub in face.tables().cmap.into_iter().flat_map(|c| c.subtables).filter(|s| s.is_unicode()) {
            sub.codepoints(|c| {
                if let (Some(c), Some(g)) = (char::from_u32(c), sub.glyph_index(c)) {
                    chars.insert(g, c);
                }
            });
        }
        let mut glyphs: HashMap<Vec<char>, GlyphId> = chars.iter().map(|(&g, &c)| (vec![c], g)).collect();
        for lookup in face.tables().gsub.into_iter().flat_map(|g| g.lookups) {
            for sub in lookup.subtables.into_iter::<SubstitutionSubtable>() {
                let SubstitutionSubtable::Ligature(l) = sub else { continue };
                for (&g, &first) in &chars {
                    for lig in l.coverage.get(g).and_then(|i| l.ligature_sets.get(i)).into_iter().flatten() {
                        let rest = lig.components.into_iter().map(|g| chars.get(&g).copied());
                        if let Some(key) = std::iter::once(Some(first)).chain(rest).collect::<Option<Vec<char>>>() {
                            glyphs.insert(key.into_iter().filter(|&c| c != COLOUR).collect(), lig.glyph);
                        }
                    }
                }
            }
        }
        glyphs.retain(|_, g| face.is_color_glyph(*g));
        let longest = glyphs.keys().map(Vec::len).max().unwrap_or(0);
        Set { face, glyphs, longest }
    })
}

/// Characters that are never seen: those that choose between the plain and
/// coloured form, and marks that come along with text from web pages.
pub fn hidden(c: char) -> bool {
    c == COLOUR
        || c == PLAIN
        || matches!(c, '\u{200B}' | '\u{200C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{AD}')
}

/// One character, or one emoji made of several.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Unit<'a> {
    pub text: &'a str,
    pub emoji: Option<GlyphId>,
}

/// Splits text into what is drawn as one thing.
pub fn units(text: &str) -> impl Iterator<Item = Unit<'_>> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let (len, emoji) = first(rest)?;
        let (text, after) = rest.split_at(len);
        rest = after;
        Some(Unit { text, emoji })
    })
}

/// Length in bytes of the first unit, and its picture if it is an emoji.
fn first(text: &str) -> Option<(usize, Option<GlyphId>)> {
    let c = text.chars().next()?;
    let mut next = text[c.len_utf8()..].chars();
    let one = c.len_utf8() + next.clone().take_while(|&c| hidden(c)).map(char::len_utf8).sum::<usize>();
    let coloured = next.next() == Some(COLOUR);
    if c.is_ascii() && !coloured && !text[1..].starts_with('\u{20E3}') {
        return Some((one, None));
    }
    let set = set();
    let (mut key, mut best) = (Vec::new(), None);
    let mut chars = text.char_indices().filter(|&(_, c)| c != COLOUR).peekable();
    while let Some((_, c)) = chars.next() {
        key.push(c);
        if key.len() > set.longest {
            break;
        }
        if let Some(&g) = set.glyphs.get(&key) {
            // Digits, (c), (r), tm and the like are ordinary letters unless asked otherwise.
            if key.len() > 1 || coloured || c >= '\u{2190}' {
                best = Some((chars.peek().map_or(text.len(), |&(i, _)| i), g));
            }
        }
    }
    let plain = text[c.len_utf8()..].starts_with(PLAIN);
    match best.filter(|_| !plain) {
        // A joiner that leads to nothing known would show as an empty box.
        Some((end, g)) => Some((end + if text[end..].starts_with(JOINER) { JOINER.len_utf8() } else { 0 }, Some(g))),
        None => Some((one, None)),
    }
}

#[derive(Clone, Copy)]
pub enum Seg {
    Move([f32; 2]),
    Line([f32; 2]),
    Curve([f32; 2], [f32; 2], [f32; 2]),
}

/// One flat-coloured shape of an emoji, where the whole picture is 1 by 1 and
/// its top left corner is 0, 0. Outer edges all run the same way round, so
/// shapes can be joined into one silhouette.
pub struct Shape {
    pub color: [u8; 4],
    pub segs: Vec<Seg>,
}

struct Pen {
    k: f32,
    top: f32,
    at: [f32; 2],
    segs: Vec<Seg>,
    out: Vec<Shape>,
}

impl Pen {
    fn map(&self, x: f32, y: f32) -> [f32; 2] {
        [x * self.k, (self.top - y) * self.k]
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.map(x, y);
        self.segs.push(Seg::Move(self.at));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.at = self.map(x, y);
        self.segs.push(Seg::Line(self.at));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let (from, c, to) = (self.at, self.map(a, b), self.map(x, y));
        let toward = |p: [f32; 2]| [0, 1].map(|i| p[i] + (c[i] - p[i]) * 2.0 / 3.0);
        self.segs.push(Seg::Curve(toward(from), toward(to), to));
        self.at = to;
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.at = self.map(x, y);
        self.segs.push(Seg::Curve(self.map(a, b), self.map(c, d), self.at));
    }
    fn close(&mut self) {}
}

impl Painter<'_> for Pen {
    fn outline_glyph(&mut self, g: GlyphId) {
        self.segs.clear();
        set().face.outline_glyph(g, self);
    }
    fn paint(&mut self, paint: Paint) {
        if let Paint::Solid(c) = paint {
            let segs = std::mem::take(&mut self.segs);
            self.out.push(Shape { color: [c.red, c.green, c.blue, c.alpha], segs: same_way_round(segs) });
        }
    }
    fn push_clip(&mut self) {}
    fn push_clip_box(&mut self, _: ClipBox) {}
    fn pop_clip(&mut self) {}
    fn push_layer(&mut self, _: CompositeMode) {}
    fn pop_layer(&mut self) {}
    fn push_transform(&mut self, _: Transform) {}
    fn pop_transform(&mut self) {}
}

fn end(s: &Seg) -> [f32; 2] {
    match *s {
        Seg::Move(p) | Seg::Line(p) | Seg::Curve(_, _, p) => p,
    }
}

/// Reverses a shape whose edges mostly run the wrong way.
pub fn same_way_round(segs: Vec<Seg>) -> Vec<Seg> {
    let loops: Vec<&[Seg]> = segs.chunk_by(|_, b| !matches!(b, Seg::Move(_))).collect();
    let area = |l: &&[Seg]| -> f32 {
        let p: Vec<[f32; 2]> = l.iter().map(end).collect();
        (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum()
    };
    if loops.iter().map(area).sum::<f32>() >= 0.0 {
        return segs;
    }
    let mut out = Vec::with_capacity(segs.len());
    for l in loops {
        out.push(Seg::Move(end(&l[l.len() - 1])));
        for i in (1..l.len()).rev() {
            let to = end(&l[i - 1]);
            out.push(match l[i] {
                Seg::Curve(a, b, _) => Seg::Curve(b, a, to),
                _ => Seg::Line(to),
            });
        }
    }
    out
}

/// The shapes of an emoji, from back to front.
pub fn shapes(g: GlyphId) -> Vec<Shape> {
    let face = &set().face;
    let (top, height) = (face.ascender() as f32, face.height() as f32);
    let mut pen = Pen { k: 1.0 / height, top, at: [0.0; 2], segs: Vec::new(), out: Vec::new() };
    face.paint_color_glyph(g, 0, RgbaColor::new(0, 0, 0, 255), &mut pen);
    // The watermelon is wider than it is tall, so it has to be shrunk to fit.
    let wide = pen.out.iter().flat_map(|s| &s.segs).map(|s| end(s)[0]).fold(0.0, f32::max);
    if wide > 1.1 {
        let fit = |[x, y]: [f32; 2]| [x / wide, 0.5 + (y - 0.5) / wide];
        for s in pen.out.iter_mut().flat_map(|s| &mut s.segs) {
            *s = match *s {
                Seg::Move(p) => Seg::Move(fit(p)),
                Seg::Line(p) => Seg::Line(fit(p)),
                Seg::Curve(a, b, p) => Seg::Curve(fit(a), fit(b), fit(p)),
            };
        }
    }
    pen.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(s: &str) -> Vec<(&str, bool)> {
        units(s).map(|u| (u.text, u.emoji.is_some())).collect()
    }

    #[test]
    fn emoji_are_found_whole() {
        for s in ["😂", "❤️", "❤", "👍🏽", "👨‍👩‍👧‍👦", "🏳️‍🌈", "🇹🇭", "1️⃣", "🫨", "🩷", "☠️", "©️", "❤️‍🔥", "✨", "🏴󠁧󠁢󠁥󠁮󠁧󠁿"]
        {
            assert_eq!(split(s), [(s, true)], "{s}");
        }
        assert_eq!(split("a😂😂!"), [("a", false), ("😂", true), ("😂", true), ("!", false)]);
    }

    #[test]
    fn ordinary_text_is_left_alone() {
        for s in ["1#*©®™é…—“日", "I'm 100% sure"] {
            assert!(units(s).all(|u| u.emoji.is_none() && u.text.chars().count() == 1), "{s}");
        }
        assert_eq!(split("❤\u{FE0E}"), [("❤\u{FE0E}", false)], "asked for the plain form");
        // Unknown combinations fall back to their parts.
        assert_eq!(split("😂\u{200D}🍕"), [("😂\u{200D}", true), ("🍕", true)]);
    }

    #[test]
    fn every_emoji_has_shapes_inside_its_square() {
        let set = set();
        assert!(set.glyphs.len() > 3900, "{}", set.glyphs.len());
        for (k, &g) in &set.glyphs {
            let shapes = shapes(g);
            assert!(!shapes.is_empty(), "{k:?}");
            for p in shapes.iter().flat_map(|s| &s.segs).map(end) {
                assert!(p.iter().all(|v| (-0.03..=1.03).contains(v)), "{k:?} {p:?}");
            }
        }
    }
}
