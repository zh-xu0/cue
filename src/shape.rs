//! Writing whose letters join, stack or run from right to left, and letters
//! that the chosen font does not have. Both are worked out here once, and the
//! preview and the export draw the same outlines.
use crate::emoji::{self, Seg};
use crate::font::{joins, mark, Font};
use fontique::{Collection, CollectionOptions, FallbackKey, FontStyle, SourceKind};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};
use ttf_parser::{GlyphId, OutlineBuilder};
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

/// A line of text, ready to be drawn. All measures are in line heights.
pub struct Line {
    pub width: f32,
    letters: Vec<Letter>,
    /// Which emoji, and where its room begins.
    pub emoji: Vec<(GlyphId, f32)>,
    /// Every letter was found in some font.
    pub whole: bool,
    /// Where each character begins and ends.
    pub edges: Vec<[f32; 2]>,
}

struct Letter {
    font: Font,
    glyph: GlyphId,
    x: f32,
    y: f32,
}

/// A stretch of text in one font, one kind of writing and one direction.
struct Run {
    /// How many characters come before it.
    from: usize,
    text: String,
    script: Script,
    level: unicode_bidi::Level,
    what: What,
}

enum What {
    Text(Font),
    /// Which one, and of how many characters it is made.
    Emoji(GlyphId, usize),
}

/// Whether a line of these letters runs from right to left.
pub fn runs_left(lines: &[String]) -> bool {
    let first = lines.iter().map(|l| unicode_bidi::get_base_direction(l.as_str())).find(|d| *d != unicode_bidi::Direction::Mixed);
    first == Some(unicode_bidi::Direction::Rtl)
}

/// Whether any of it runs from right to left.
pub fn turns(text: &str) -> bool {
    !text.is_ascii() && unicode_bidi::BidiInfo::new(text, None).has_rtl()
}

/// What belongs together and must not be torn apart: a letter with its marks,
/// or an emoji.
pub fn clusters(text: &str) -> Vec<(&str, Option<GlyphId>)> {
    let (mut out, mut from, mut at) = (Vec::new(), 0, 0);
    let plain = |out: &mut Vec<_>, a: usize, b: usize| out.extend(text[a..b].graphemes(true).map(|g| (g, None)));
    for u in emoji::units(text) {
        if u.emoji.is_some() {
            plain(&mut out, from, at);
            out.push((u.text, u.emoji));
            from = at + u.text.len();
        }
        at += u.text.len();
    }
    plain(&mut out, from, at);
    out
}

/// Whether text in this font needs more than one letter after another.
pub fn needed(font: &Font, text: &str) -> bool {
    if !text.is_ascii() || !font.has_english() {
        let face = font.face();
        let odd = |c: char| joins(c) || mark(c) || !seen(c) && face.glyph_index(c).is_none();
        if emoji::units(text).any(|u| u.emoji.is_none() && u.text.chars().any(odd)) {
            return true;
        }
    }
    font.may_change(text) && changes(font, text)
}

/// Whether the rules of this font change any of these letters, or their places.
/// All of them are in the font, and none need the letters beside them.
fn changes(font: &Font, text: &str) -> bool {
    let face = font.face();
    let mut parts = vec![String::new()];
    for u in emoji::units(text) {
        match u.emoji {
            Some(_) => parts.push(String::new()),
            None => parts.last_mut().unwrap().extend(u.text.chars().filter(|&c| c == ' ' || !seen(c))),
        }
    }
    parts.iter().filter(|p| !p.trim().is_empty()).any(|p| {
        let script = p.chars().map(|c| c.script()).find(|s| !matches!(s, Script::Common | Script::Inherited)).unwrap_or(Script::Common);
        let Some(b) = shaped(font, p, script, false) else { return false };
        let same = |c: char, g: &harfrust::GlyphInfo, at: &harfrust::GlyphPosition| {
            face.glyph_index(c).is_some_and(|own| own.0 as u32 == g.glyph_id && face.glyph_hor_advance(own) == u16::try_from(at.x_advance).ok())
                && (at.x_offset, at.y_offset) == (0, 0)
        };
        b.glyph_infos().len() != p.chars().count() || !p.chars().zip(b.glyph_infos().iter().zip(b.glyph_positions())).all(|(c, (g, at))| same(c, g, at))
    })
}

/// Has the rules of the font applied. libass uses all but the ones that move
/// pairs of letters closer together, so ordinary text goes without those too.
fn shaped(font: &Font, text: &str, script: Script, left: bool) -> Option<harfrust::Buffer> {
    use harfrust::{Buffer, Direction, Feature, Script as Kind, ShapeOptions, ShaperFont, Tag};
    let mut b = Buffer::new();
    b.push_str(text);
    b.set_direction(if left { Direction::RightToLeft } else { Direction::LeftToRight });
    let name = script.short_name().as_bytes();
    let kind = <[u8; 4]>::try_from(name).ok().filter(|_| script != Script::Common);
    b.set_script(kind.and_then(|n| Kind::from_iso15924_tag(Tag::new(&n))));
    let off = [Feature::new(Tag::new(b"kern"), 0, ..)];
    let plain = !text.chars().any(|c| joins(c) || mark(c));
    harfrust::shape(&ShaperFont::new(font.shaper()?), &mut b, ShapeOptions::new().features(if plain { &off } else { &[] })).ok()?;
    Some(b)
}

/// Characters that need no letter in the font.
pub fn seen(c: char) -> bool {
    c.is_whitespace() || c.is_control() || emoji::hidden(c) || c == '\u{200D}'
}

/// Works out a line. `left` is for lines that run from right to left.
pub fn line(font: &Font, text: &str, left: bool) -> Line {
    let base = if left { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() };
    let levels = unicode_bidi::BidiInfo::new(text, Some(base)).levels;
    let (mut runs, mut at, mut count, mut whole): (Vec<Run>, usize, usize, bool) = (Vec::new(), 0, 0, true);
    for (part, emoji) in clusters(text) {
        let level = levels.get(at).copied().unwrap_or(base);
        at += part.len();
        let from = count;
        count += part.chars().count();
        if let Some(g) = emoji {
            runs.push(Run { from, text: String::new(), script: Script::Common, level, what: What::Emoji(g, count - from) });
            continue;
        }
        let kind = |c: char| Some(c.script()).filter(|s| !matches!(s, Script::Common | Script::Inherited | Script::Unknown));
        let script = part.chars().find_map(kind);
        let has = |f: &Font| {
            let face = f.face();
            part.chars().all(|c| seen(c) || face.glyph_index(c).is_some())
        };
        let part: String = part.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let last = runs.last_mut().filter(|r| r.level == level && script.is_none_or(|s| s == r.script || r.script == Script::Common));
        // Signs such as commas stay in the font of the letters before them.
        if let Some(r) = last {
            if let What::Text(f) = &r.what {
                let chosen = f.is(font);
                if if chosen { has(f) } else { script.is_some() && !has(font) && has(f) } {
                    r.text.push_str(&part);
                    r.script = script.unwrap_or(r.script);
                    continue;
                }
            }
        }
        let own = if has(font) { Some(font.clone()) } else { stand_in(&part, script.unwrap_or(Script::Common)) };
        whole &= own.is_some();
        runs.push(Run { from, text: part, script: script.unwrap_or(Script::Common), level, what: What::Text(own.unwrap_or_else(|| font.clone())) });
    }
    let order = unicode_bidi::BidiInfo::reorder_visual(&runs.iter().map(|r| r.level).collect::<Vec<_>>());
    let mut out = Line { width: 0.0, letters: Vec::new(), emoji: Vec::new(), whole, edges: vec![[0.0; 2]; count] };
    for r in order.into_iter().map(|i| &runs[i]) {
        match &r.what {
            What::Emoji(g, n) => {
                out.emoji.push((*g, out.width));
                let from = out.width;
                out.width += font.emoji_size(1.0) * 1.08;
                // The characters after its first one take no room.
                out.edges[r.from..r.from + n].fill([out.width; 2]);
                out.edges[r.from][0] = from;
            }
            What::Text(f) => write(f, r, &mut out),
        }
    }
    out
}

fn write(font: &Font, run: &Run, out: &mut Line) {
    let Some(b) = shaped(font, &run.text, run.script, run.level.is_rtl()) else {
        out.whole = false;
        return;
    };
    let k = font.scale(1.0);
    // The room that each group of characters takes, by its first byte.
    let mut groups: BTreeMap<usize, [f32; 2]> = BTreeMap::new();
    for (g, p) in b.glyph_infos().iter().zip(b.glyph_positions()) {
        let (x, y) = (out.width + p.x_offset as f32 * k, p.y_offset as f32 * k);
        out.letters.push(Letter { font: font.clone(), glyph: GlyphId(g.glyph_id as u16), x, y });
        let from = out.width;
        out.width += p.x_advance as f32 * k;
        groups.entry(g.cluster as usize).and_modify(|e| e[1] = out.width).or_insert([from, out.width]);
    }
    let ends = groups.keys().copied().skip(1).chain([run.text.len()]);
    let mut at = run.from;
    for ((&start, &[from, to]), end) in groups.iter().zip(ends) {
        let part = &run.text[start..end];
        // Letters that became one sign share its room. Marks take none.
        let alone = part.chars().all(mark);
        let takes = |(i, c): (usize, char)| !mark(c) || alone && i == 0;
        let letters = part.chars().enumerate().filter(|&c| takes(c)).count() as f32;
        let mut n = 0.0;
        for c in part.chars().enumerate() {
            let a = n;
            n += if takes(c) { 1.0 } else { 0.0 };
            out.edges[at] = [a, n].map(|n| from + (to - from) * n / letters);
            at += 1;
        }
    }
}

struct Pen {
    k: f32,
    x: f32,
    y: f32,
    at: [f32; 2],
    segs: Vec<Seg>,
}

impl Pen {
    fn map(&self, x: f32, y: f32) -> [f32; 2] {
        [self.x + x * self.k, self.y - y * self.k]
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

impl Line {
    /// The outline of every letter in pixels. The line's left end is at `x` and
    /// its letters stand on `y`.
    pub fn outlines(&self, x: f32, y: f32, fs: f32, out: &mut Vec<Vec<Seg>>) {
        for l in &self.letters {
            let mut pen = Pen { k: l.font.scale(fs), x: x + l.x * fs, y: y - l.y * fs, at: [0.0; 2], segs: Vec::new() };
            l.font.face().outline_glyph(l.glyph, &mut pen);
            if !pen.segs.is_empty() {
                out.push(emoji::same_way_round(pen.segs));
            }
        }
    }
}

/// Tried after the font that the system suggests.
const OTHERS: [&str; 20] = [
    "Segoe UI Symbol", "Noto Sans Symbols", "Noto Sans Symbols 2", "Noto Sans Symbols2", "Noto Sans Math", "Segoe UI", "Tahoma", "Arial", "Leelawadee UI",
    "Nirmala UI", "Ebrima", "Gadugi", "Microsoft YaHei", "Yu Gothic", "Meiryo", "Malgun Gothic", "Noto Sans CJK SC", "Noto Sans CJK JP", "DejaVu Sans",
    "Arial Unicode MS",
];

/// The fonts that can stand in for another, looked for once.
#[derive(Default)]
struct Finder {
    system: Option<Collection>,
    /// By family.
    fonts: HashMap<String, Option<Font>>,
    /// The family that the system suggests for each kind of writing.
    usual: HashMap<&'static str, Vec<String>>,
}

impl Finder {
    fn family(&mut self, name: &str) -> Option<Font> {
        if let Some(f) = self.fonts.get(name) {
            return f.clone();
        }
        let all = self.system.get_or_insert_with(|| Collection::new(CollectionOptions { shared: false, system_fonts: true }));
        let font = all.family_by_name(name).and_then(|family| {
            // Captions are thick, so a thick one suits them best.
            let off = |f: &&fontique::FontInfo| {
                let slanted = f.style() != FontStyle::Normal;
                (slanted, ((f.width().ratio() - 1.0).abs() * 100.0) as i32, (f.weight().value() - 700.0).abs() as i32)
            };
            let best = family.fonts().iter().min_by_key(off)?;
            match best.source().kind() {
                SourceKind::Path(p) => Font::open(&crate::font::with_index(p, best.index())).ok(),
                _ => None,
            }
        });
        self.fonts.insert(name.to_string(), font.clone());
        font
    }

    fn usual(&mut self, script: Script) -> Vec<String> {
        let name = script.short_name();
        if let Some(u) = self.usual.get(name) {
            return u.clone();
        }
        let all = self.system.get_or_insert_with(|| Collection::new(CollectionOptions { shared: false, system_fonts: true }));
        let mut found = Vec::new();
        if let Ok(tag) = <[u8; 4]>::try_from(name.as_bytes()) {
            let ids: Vec<_> = all.fallback_families(FallbackKey::new(fontique::Script::from_bytes(tag), None)).collect();
            found.extend(ids.into_iter().filter_map(|id| all.family_name(id).map(String::from)));
        }
        self.usual.insert(name, found.clone());
        found
    }
}

/// A font of this computer that can write what the chosen one cannot.
fn stand_in(text: &str, script: Script) -> Option<Font> {
    static BUNDLED: OnceLock<Font> = OnceLock::new();
    static FINDER: OnceLock<Mutex<Finder>> = OnceLock::new();
    let can = |f: &Font| {
        let face = f.face();
        text.chars().filter(|c| !seen(*c)).all(|c| face.glyph_index(c).is_some_and(|g| face.glyph_bounding_box(g).is_some()))
    };
    let bundled = BUNDLED.get_or_init(|| Font::open(std::path::Path::new("cue:Noto Sans Bold")).expect("bundled font is valid"));
    if can(bundled) {
        return Some(bundled.clone());
    }
    let mut finder = FINDER.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    let usual = finder.usual(script);
    let found = usual.iter().map(String::as_str).chain(OTHERS).find_map(|n| finder.family(n).filter(can));
    found
}

/// Written without spaces between the words.
fn unspaced(c: char) -> bool {
    matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Where a line may end inside a "word", which is a whole sentence in Thai.
pub fn words(text: &str) -> Vec<&str> {
    if text.is_ascii() || !text.chars().any(unspaced) {
        return vec![text];
    }
    thread_local!(static KNOWN: RefCell<HashMap<String, Vec<usize>>> = RefCell::default());
    let ends = KNOWN.with_borrow_mut(|known| {
        // Dragging a slider asks for the same ones again and again.
        if known.len() > 20_000 {
            known.clear();
        }
        known
            .entry(text.to_string())
            .or_insert_with(|| {
                let finder = icu_segmenter::LineSegmenter::new_lstm(Default::default());
                let whole: Vec<usize> = text.grapheme_indices(true).map(|g| g.0).collect();
                let mut ends: Vec<usize> = finder.segment_str(text).filter(|e| *e > 0 && (*e == text.len() || whole.binary_search(e).is_ok())).collect();
                ends.push(text.len());
                ends.dedup();
                ends
            })
            .clone()
    });
    let mut from = 0;
    ends.into_iter().map(|e| &text[std::mem::replace(&mut from, e)..e]).collect()
}

/// Where every word ends in writing that has no spaces between them.
pub fn word_ends(text: &str) -> Vec<usize> {
    icu_segmenter::WordSegmenter::new_dictionary(Default::default()).segment_str(text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widths(text: &str) -> (Line, Font) {
        let f = Font::bundled();
        (line(&f, text, runs_left(&[text.to_string()])), f)
    }

    #[test]
    fn ordinary_text_is_left_to_the_old_way() {
        let f = Font::bundled();
        for s in ["Hello, 100%!", "caf\u{E9} \u{2026}", "so funny \u{1F602}\u{1F602}", "two\twords", "a\u{200B}b", "co\u{200D}op"] {
            assert!(!needed(&f, s), "{s}");
        }
        for s in ["\u{E2A}\u{E27}\u{E31}\u{E2A}\u{E14}\u{E35}", "\u{645}\u{631}\u{62D}\u{628}\u{627}", "e\u{301}"] {
            assert!(needed(&f, s), "{s}");
        }
    }

    /// Letters that the font writes as one sign, such as "ffi".
    #[test]
    fn joined_letters_of_a_font_are_used() {
        let path = "/usr/share/fonts/TTF/DejaVuSerif-Bold.ttf";
        let Ok(f) = Font::open(std::path::Path::new(path)) else { return println!("{path} is not installed") };
        assert!(needed(&f, "office") && !needed(&f, "money"));
        let face = f.face();
        let one = |t: &str| f.width(&face, t, 100.0);
        assert!((one("office") - one("ffi") - one("o") - one("c") - one("e")).abs() < 0.1 && one("ffi") < one("f") * 2.0 + one("i") - 1.0);
        let (e, all) = (f.edges("office", 100.0), one("office"));
        assert!(e.len() == 6 && (e[5][1] - all).abs() < 0.1 && e.windows(2).all(|w| w[0][1] <= w[1][0] + 0.01), "{e:?} of {all}");
    }

    #[test]
    fn marks_sit_on_their_letters_and_letters_join() {
        let (thai, _) = widths("\u{E01}\u{E49}");
        let (bare, _) = widths("\u{E01}");
        assert!(thai.whole && (thai.width - bare.width).abs() < 1e-3, "a tone mark takes no room");
        // The same letter four times: alone, and joined to its neighbours.
        let (joined, _) = widths("\u{628}\u{628}\u{628}");
        let glyphs: Vec<_> = joined.letters.iter().map(|l| l.glyph).collect();
        assert!(joined.whole && glyphs.iter().any(|g| *g != glyphs[0]), "{glyphs:?}");
        // Hindi puts this vowel before the letter that it is typed after.
        let (hindi, _) = widths("\u{915}\u{93F}");
        let (ka, _) = widths("\u{915}");
        assert!(hindi.whole && hindi.letters.len() == 2 && hindi.letters[1].glyph == ka.letters[0].glyph);
    }

    #[test]
    fn every_character_has_its_place() {
        let f = Font::bundled();
        let texts = [
            "two words", "a\u{200B}b", "caf\u{E9}", "\u{E01}\u{E49}\u{E32} ok", "\u{915}\u{93F}\u{92E}\u{938}\u{94D}\u{924}\u{947}",
            "a \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} b", "\u{E01}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{E01}", "\u{4F60}\u{597D}",
        ];
        for s in texts {
            let (e, wide) = (f.edges(s, 50.0), f.width(&f.face(), s, 50.0));
            assert_eq!(e.len(), s.chars().count(), "{s}");
            assert!(e[0][0].abs() < 1e-3 && (e.last().unwrap()[1] - wide).abs() < 1e-2, "{s}: {e:?} of {wide}");
            assert!(e.iter().all(|e| e[0] <= e[1]) && e.windows(2).all(|w| (w[0][1] - w[1][0]).abs() < 1e-2), "{s}: {e:?}");
        }
        // A tone mark has no room of its own.
        let e = f.edges("\u{E01}\u{E49}", 50.0);
        assert!(e[0][1] > 1.0 && e[1][0] == e[1][1], "{e:?}");
        assert!(turns("ok \u{5E9}") && !turns("\u{E01}\u{E49}"));
    }

    #[test]
    fn right_to_left_with_numbers_and_english_inside() {
        // "shalom 123 abc": the number and the English word keep their own order.
        let text = "\u{5E9}\u{5DC}\u{5D5}\u{5DD} 123 abc";
        assert!(runs_left(&[text.to_string()]) && !runs_left(&["abc \u{5E9}".into()]));
        assert!(runs_left(&["123".into(), "\u{5E9}".into()]));
        let (l, f) = widths(text);
        let face = f.face();
        let at = |c: char| l.letters.iter().find(|x| x.font.is(&f) && Some(x.glyph) == face.glyph_index(c)).unwrap().x;
        assert!(at('a') < at('b') && at('b') < at('c') && at('c') < at('1') && at('1') < at('2') && at('2') < at('3'));
        assert!(l.letters.iter().filter(|x| !x.font.is(&f)).all(|x| x.x > at('3')));
    }

    #[test]
    fn emoji_have_their_place_among_other_letters() {
        let (l, f) = widths("\u{5E9}\u{1F602}\u{5DC}");
        assert_eq!((l.emoji.len(), l.letters.len()), (1, 2));
        assert!(l.letters[0].x < l.emoji[0].1 && l.emoji[0].1 + f.emoji_size(1.0) < l.letters[1].x);
    }

    #[test]
    fn thai_is_split_between_words() {
        // "today we go to the beach" without spaces.
        let text = "\u{E27}\u{E31}\u{E19}\u{E19}\u{E35}\u{E49}\u{E40}\u{E23}\u{E32}\u{E44}\u{E1B}\u{E17}\u{E30}\u{E40}\u{E25}";
        let w = words(text);
        assert_eq!(w.concat(), text);
        assert!(w.len() >= 3 && w.contains(&"\u{E40}\u{E23}\u{E32}") && w.contains(&"\u{E17}\u{E30}\u{E40}\u{E25}"), "{w:?}");
        assert_eq!(words("well-known"), ["well-known"], "other languages are left alone");
        assert!(clusters(text).iter().all(|c| !crate::font::mark(c.0.chars().next().unwrap())));
    }

    #[test]
    fn a_long_project_in_english_stays_quick() {
        use crate::layout::{place_with, Wraps};
        let mut d = crate::model::Doc::default();
        let who = d.speaker_index("A");
        // A build without optimisation is many times slower, so it does less.
        for i in 0..if cfg!(debug_assertions) { 100 } else { 2000 } {
            let text = format!("we did not find any of the {i} fish in office number {}", i * 7);
            d.captions.push(crate::model::Caption {
                id: i,
                speaker: who,
                text,
                start: Some(i as f64),
                end: Some(i as f64 + 1.0),
                pos: None,
                scale: None,
                check: false,
                unsure: false,
                effects: Vec::new(),
            });
        }
        for font in crate::font::INCLUDED {
            let (font, mut wraps) = (Font::open(std::path::Path::new(font.1)).unwrap(), Wraps::default());
            let clock = std::time::Instant::now();
            place_with(&d, &font, 1080, 1920, None, &mut wraps);
            println!("{}: the first time {:?}", font.family, clock.elapsed());
            assert!(cfg!(debug_assertions) || clock.elapsed().as_millis() < 600);
        }
    }

    #[test]
    fn a_long_project_in_thai_stays_quick() {
        use crate::layout::{place_with, Wraps};
        let mut d = crate::model::Doc::default();
        let who = d.speaker_index("A");
        for i in 0..2000 {
            let text = format!("\u{E27}\u{E31}\u{E19}\u{E19}\u{E35}\u{E49}\u{E40}\u{E23}\u{E32}\u{E44}\u{E1B}\u{E17}\u{E30}\u{E40}\u{E25}\u{E01}\u{E31}\u{E1A}\u{E40}\u{E1E}\u{E37}\u{E48}\u{E2D}\u{E19} {i}");
            d.captions.push(crate::model::Caption {
                id: i,
                speaker: who,
                text,
                start: Some(i as f64),
                end: Some(i as f64 + 1.0),
                pos: None,
                scale: None,
                check: false,
                unsure: false,
                effects: Vec::new(),
            });
        }
        let (font, mut wraps) = (Font::bundled(), Wraps::default());
        let clock = std::time::Instant::now();
        stand_in("\u{E01}", Script::Thai).expect("a Thai font");
        println!("finding a font: {:?}", clock.elapsed());
        let clock = std::time::Instant::now();
        place_with(&d, &font, 1080, 1920, None, &mut wraps);
        println!("the first time: {:?}", clock.elapsed());
        d.style.size *= 1.1;
        let clock = std::time::Instant::now();
        let p = place_with(&d, &font, 1080, 1920, None, &mut wraps);
        println!("another size: {:?}", clock.elapsed());
        assert!(p.iter().any(|p| p.lines.len() > 1) && p.iter().all(|p| p.width <= 1080.0));
        // A build without optimisation is many times slower.
        assert!(clock.elapsed().as_millis() < if cfg!(debug_assertions) { 60 } else { 1 } * 150);
    }
}
