//! Font loading and the metrics libass uses, so preview and export agree.
use crate::emoji::{self, Seg};
use crate::shape::{self, Line};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use ttf_parser::{name_id, Face, GlyphId};

const BUNDLED: &[u8] = include_bytes!("../assets/Anton-Regular.ttf");

/// Fonts that come with CUE: their names, and what `Style::font` holds for them.
pub const INCLUDED: [(&str, &str, &[u8]); 2] =
    [("Anton", "cue:Anton", BUNDLED), ("Noto Sans Bold", "cue:Noto Sans Bold", include_bytes!("../assets/NotoSans-Bold.ttf"))];

/// Some files hold several fonts. All but the first are written "file#2".
pub fn with_index(path: &Path, index: u32) -> PathBuf {
    if index == 0 {
        return path.into();
    }
    let mut s = path.as_os_str().to_os_string();
    s.push(format!("#{index}"));
    s.into()
}

pub fn split_index(font: &Path) -> (PathBuf, u32) {
    let whole = || (font.to_path_buf(), 0);
    let Some((path, index)) = font.to_str().and_then(|s| s.rsplit_once('#')) else { return whole() };
    match index.parse() {
        Ok(i) if !font.is_file() => (path.into(), i),
        _ => whole(),
    }
}

/// Makes one plain font out of a file with several, or with adjustable
/// weights, so that the preview and libass cannot pick different ones.
fn plain(data: Vec<u8>, index: u32) -> Result<Vec<u8>, String> {
    let raw = ttf_parser::RawFace::parse(&data, index).map_err(|e| format!("not a usable font: {e}"))?;
    let has = |tag: &[u8; 4]| raw.table_records.into_iter().any(|r| r.tag == ttf_parser::Tag::from_bytes(tag));
    let adjustable = has(b"fvar") && !has(b"CFF2");
    if !data.starts_with(b"ttcf") && !adjustable {
        return Ok(data);
    }
    const ADJUST: [&[u8; 4]; 8] = [b"fvar", b"gvar", b"avar", b"cvar", b"HVAR", b"VVAR", b"MVAR", b"STAT"];
    let tables: Vec<_> = raw
        .table_records
        .into_iter()
        .filter(|r| !adjustable || !ADJUST.iter().any(|t| r.tag == ttf_parser::Tag::from_bytes(t)))
        .filter_map(|r| Some((r.tag.to_bytes(), raw.table(r.tag)?)))
        .collect();
    Ok(assemble(&tables))
}

/// Writes a font file with these tables, which must be in order.
fn assemble(tables: &[([u8; 4], &[u8])]) -> Vec<u8> {
    let has = |tag: &[u8; 4]| tables.iter().any(|t| t.0 == *tag);
    let n = tables.len() as u16;
    let steps = n.max(1).ilog2() as u16;
    let mut out = Vec::new();
    out.extend(if has(b"CFF ") || has(b"CFF2") { *b"OTTO" } else { [0, 1, 0, 0] });
    for v in [n, 16 << steps, steps, n * 16 - (16 << steps)] {
        out.extend(v.to_be_bytes());
    }
    let mut at = 12 + 16 * tables.len();
    for (tag, t) in tables {
        let word = |c: &[u8]| c.iter().chain(&[0; 4]).take(4).fold(0u32, |v, b| v << 8 | *b as u32);
        let sum = t.chunks(4).fold(0u32, |sum, c| sum.wrapping_add(word(c)));
        out.extend(tag);
        for v in [sum, at as u32, t.len() as u32] {
            out.extend(v.to_be_bytes());
        }
        at += t.len().next_multiple_of(4);
    }
    for (_, t) in tables {
        out.extend(*t);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// A font's table of names with only this name in it.
fn name_table(name: &str) -> Vec<u8> {
    let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let compact: Vec<u8> = name.bytes().filter(|b| *b != b' ').collect();
    let compact: Vec<u8> = compact.iter().flat_map(|b| [0, *b]).collect();
    // Family, style, unique name, full name, and the name for PostScript.
    let regular: Vec<u8> = "Regular".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let all = [(1u16, &wide), (2, &regular), (3, &wide), (4, &wide), (6, &compact)];
    let mut out = Vec::new();
    for v in [0u16, all.len() as u16, 6 + 12 * all.len() as u16] {
        out.extend(v.to_be_bytes());
    }
    let mut at = 0;
    for (id, text) in all {
        // For Windows, in Unicode, in English.
        for v in [3u16, 1, 0x409, id, text.len() as u16, at] {
            out.extend(v.to_be_bytes());
        }
        at += text.len() as u16;
    }
    all.iter().for_each(|(_, text)| out.extend(*text));
    out
}

#[derive(Clone)]
pub struct Font {
    pub data: Arc<Vec<u8>>,
    pub family: String,
    pub path: Option<PathBuf>,
    /// Its place in its family, which libass needs to find it.
    pub bold: bool,
    pub italic: bool,
    /// From 100 to 900.
    pub weight: u16,
    /// Font units.
    pub ascent: f32,
    pub descent: f32,
    /// Height of a capital letter, which emoji are sized by.
    pub capital: f32,
    /// How wide the first 128 characters are. Looking them up every time made
    /// the size slider slow in long projects.
    plain: Arc<[f32; 128]>,
    shaping: Arc<Shaping>,
}

/// Letters at which a rule of the font may begin: the first 128 characters, and
/// all glyphs.
struct Rules([bool; 128], std::collections::HashSet<u16>);

/// Lines worked out before, by text and direction. None for ordinary ones.
type Lines = HashMap<(String, bool), Option<Arc<Line>>>;

/// What is needed for writing that is more than one letter after another.
#[derive(Default)]
struct Shaping {
    font: OnceLock<Option<harfrust::Font>>,
    lines: Mutex<Lines>,
    english: OnceLock<bool>,
    rules: OnceLock<Rules>,
}

/// Whether a font has the letters of a text.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lacks {
    Nothing,
    /// Another font has them.
    Some,
    /// No font that was found has them.
    All,
}

/// Where an emoji goes: its square, measured from the caption's centre.
pub struct Spot {
    pub glyph: GlyphId,
    pub x: f32,
    pub y: f32,
    pub size: f32,
}

/// How far a character moves the next one along, in font units. `tall` is the
/// height of a line.
fn wide(face: &Face, c: char, tall: f32) -> f32 {
    match face.glyph_index(c) {
        Some(g) => face.glyph_hor_advance(g).unwrap_or(0) as f32,
        // The export borrows such letters from another font. These are their
        // usual widths, so that a line of them still fits.
        None if mark(c) => 0.0,
        None => tall * if c as u32 >= 0x2E80 { 0.72 } else { 0.5 },
    }
}

/// Accents, vowel signs and tone marks that sit above or below another letter.
pub fn mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0591..=0x05BD | 0x05BF..=0x05C2 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC
        | 0x0900..=0x0902 | 0x093C | 0x0941..=0x0948 | 0x094D | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)
}

/// Letters that change with the ones beside them, or run from right to left.
pub fn joins(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0x0900..=0x0DFF | 0x0E00..=0x0EFF | 0x0F00..=0x109F | 0x1780..=0x17FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// Counts the parts of a letter down from `left`. None if there are more: in a font that was made to do harm, letters
/// are made of others, and those of others again, a billion times, and drawing one would never end.
fn count_parts(places: &ttf_parser::loca::Table, shapes: &[u8], letter: u16, deep: u8, left: &mut u32) -> Option<()> {
    *left = left.checked_sub(1)?;
    let shape = places.glyph_range(ttf_parser::GlyphId(letter)).and_then(|r| shapes.get(r));
    // The library goes down 32 times. Only what is made of others begins with a number below zero.
    let Some(shape) = shape.filter(|s| deep < 32 && s[0] >= 0x80) else { return Some(()) };
    let two = |at: usize| Some(u16::from_be_bytes(*shape.get(at..)?.first_chunk()?));
    let mut at = 10;
    while let Some((how, part)) = two(at).zip(two(at + 2)) {
        count_parts(places, shapes, part, deep + 1, left)?;
        at += [4, 4, 6, 8][how as usize & 3];
        at += [(0x80, 8), (0x40, 4), (8, 2)].iter().find(|(bit, _)| how & bit != 0).map_or(0, |(_, size)| *size);
        if how & 0x20 == 0 {
            break;
        }
    }
    Some(())
}

/// Larger than any font. A project from somebody else can name any file as its font.
const LARGEST: u64 = 200 << 20;

impl Font {
    pub fn from_bytes(data: Vec<u8>, path: Option<PathBuf>) -> Result<Font, String> {
        let (family, bold, italic, weight, ascent, descent, capital, plain) = {
            let face = Face::parse(&data, 0).map_err(|e| format!("not a usable font: {e}"))?;
            let raw = face.raw_face();
            let table = |tag| raw.table(ttf_parser::Tag::from_bytes(tag));
            if let (Some(places), Some(shapes)) = (table(b"loca"), table(b"glyf")) {
                let places = std::num::NonZeroU16::new(face.number_of_glyphs())
                    .and_then(|n| ttf_parser::loca::Table::parse(n, face.tables().head.index_to_location_format, places));
                // 4,000 parts take about 6 ms to draw.
                if places.is_some_and(|p| (0..p.len()).any(|g| count_parts(&p, shapes, g, 0, &mut 4000).is_none())) {
                    return Err("its letters cannot be drawn".into());
                }
            }
            let names = |id| {
                face.names()
                    .into_iter()
                    .filter(move |n| n.name_id == id && n.is_unicode())
                    .filter_map(|n| n.to_string())
                    .find(|n| !n.is_empty() && !n.contains(','))
            };
            let family = names(name_id::FAMILY).or_else(|| names(name_id::FULL_NAME)).ok_or("the font has no readable name")?;
            // libass sizes text by the OS/2 "win" metrics, falling back to hhea.
            let win = face.tables().os2.map(|o| (o.windows_ascender() as f32, -o.windows_descender() as f32)).filter(|(a, d)| a + d > 0.0);
            let (a, d) = win.unwrap_or((face.ascender() as f32, -face.descender() as f32));
            if a + d <= 0.0 {
                return Err("the font has no usable size information".into());
            }
            let tall = face.glyph_index('H').and_then(|g| face.glyph_bounding_box(g)).map(|b| b.y_max as f32);
            let capital = tall.filter(|t| (0.2..1.0).contains(&(t / (a + d)))).unwrap_or(0.6 * (a + d));
            let plain = std::array::from_fn(|i| wide(&face, i as u8 as char, a + d));
            (family, face.is_bold(), face.is_italic(), face.weight().to_number().clamp(100, 900), a, d, capital, Arc::new(plain))
        };
        Ok(Font { data: Arc::new(data), family, path, bold, italic, weight, ascent, descent, capital, plain, shaping: Default::default() })
    }

    pub fn bundled() -> Font {
        Font::from_bytes(BUNDLED.to_vec(), None).expect("bundled font is valid")
    }

    pub fn open(path: &Path) -> Result<Font, String> {
        if let Some((_, _, data)) = INCLUDED.iter().find(|i| Path::new(i.1) == path) {
            return Font::from_bytes(data.to_vec(), Some(path.to_path_buf()));
        }
        let (file, index) = split_index(path);
        let why = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => "it is not on this computer".to_string(),
            _ => e.to_string(),
        };
        let about = std::fs::metadata(&file).map_err(why)?;
        if !about.is_file() || about.len() > LARGEST {
            return Err("it is not a font".into());
        }
        // Some things that look like files have no end.
        let mut data = Vec::new();
        std::fs::File::open(file).and_then(|f| f.take(LARGEST + 1).read_to_end(&mut data)).map_err(why)?;
        if data.len() as u64 > LARGEST {
            return Err("it is not a font".into());
        }
        Font::from_bytes(plain(data, index)?, Some(path.to_path_buf()))
    }

    /// The chosen font, or Impact, or the bundled one. The message explains a fallback.
    pub fn resolve(choice: Option<&Path>) -> (Font, Option<String>) {
        let mut note = None;
        if let Some(p) = choice {
            match Font::open(p) {
                Ok(f) => return (f, None),
                Err(e) => note = Some(format!("Could not use the font {}: {e}. Another is used instead.", p.file_name().unwrap_or_default().to_string_lossy())),
            }
        }
        if let Some(f) = impact() {
            return (f, note);
        }
        let f = Font::bundled();
        note.get_or_insert("Impact is not installed, so the similar font Anton is used instead.".into());
        (f, note)
    }

    /// The font file under another name, for libass.
    pub fn renamed(&self, name: &str) -> Vec<u8> {
        let Ok(raw) = ttf_parser::RawFace::parse(&self.data, 0) else { return self.data.to_vec() };
        let names = name_table(name);
        // Some fonts ask to be drawn only in whole sizes, such as Anton. libass
        // would then make the words a little wider than the preview does.
        let mut head = raw.table(ttf_parser::Tag::from_bytes(b"head")).unwrap_or_default().to_vec();
        if let Some(flags) = head.get_mut(17) {
            *flags &= !8;
        }
        let mut tables: Vec<([u8; 4], &[u8])> = raw
            .table_records
            .into_iter()
            .filter(|r| ![*b"name", *b"DSIG", *b"head"].contains(&r.tag.to_bytes()))
            .filter_map(|r| Some((r.tag.to_bytes(), raw.table(r.tag)?)))
            .collect();
        tables.extend([(*b"name", &names[..]), (*b"head", &head[..])]);
        tables.sort_by_key(|t| t.0);
        assemble(&tables)
    }

    pub fn face(&self) -> Face<'_> {
        Face::parse(&self.data, 0).expect("font was checked when loaded")
    }

    /// Pixels per font unit at an ASS font size.
    pub fn scale(&self, fs: f32) -> f32 {
        fs / (self.ascent + self.descent)
    }

    /// Whether it is the very same font.
    pub fn is(&self, other: &Font) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
    }

    pub fn has_english(&self) -> bool {
        *self.shaping.english.get_or_init(|| {
            let face = self.face();
            (' '..='~').all(|c| face.glyph_index(c).is_some())
        })
    }

    /// Whether the font may write some of these letters as one sign, such as
    /// "fi", or change them by their neighbours. Quick, and never wrong if it
    /// says no.
    pub fn may_change(&self, text: &str) -> bool {
        use ttf_parser::opentype_layout::Coverage;
        // Not "ccmp", which puts letters and marks together: text with marks is
        // always worked out by `shape`.
        const RULES: [&[u8; 4]; 4] = [b"liga", b"clig", b"calt", b"rlig"];
        let face = std::cell::LazyCell::new(|| self.face());
        let Rules(plain, all) = self.shaping.rules.get_or_init(|| {
            let mut all = std::collections::HashSet::new();
            for gsub in face.tables().gsub.iter() {
                let wanted = gsub.features.into_iter().filter(|f| RULES.contains(&&f.tag.to_bytes()));
                let lookups: std::collections::BTreeSet<u16> = wanted.flat_map(|f| f.lookup_indices).collect();
                for table in
                    lookups.into_iter().filter_map(|i| gsub.lookups.get(i)).flat_map(|l| l.subtables.into_iter::<ttf_parser::gsub::SubstitutionSubtable>())
                {
                    match table.coverage() {
                        Coverage::Format1 { glyphs } => all.extend(glyphs.into_iter().map(|g| g.0)),
                        Coverage::Format2 { records } => all.extend(records.into_iter().flat_map(|r| r.start.0..=r.end.0)),
                    }
                }
            }
            let begins = |i: usize| face.glyph_index(i as u8 as char).is_some_and(|g| all.contains(&g.0));
            Rules(std::array::from_fn(begins), all)
        });
        !all.is_empty() && text.chars().any(|c| plain.get(c as usize).copied().unwrap_or_else(|| face.glyph_index(c).is_some_and(|g| all.contains(&g.0))))
    }

    pub fn shaper(&self) -> Option<&harfrust::Font> {
        let open = || {
            let data: Arc<dyn AsRef<[u8]> + Send + Sync> = self.data.clone();
            harfrust::Font::new(harfrust::font::Blob::from(data), 0)
        };
        self.shaping.font.get_or_init(open).as_ref()
    }

    /// A line worked out by `shape`, if it is not an ordinary one.
    fn shaped(&self, text: &str, left: bool) -> Option<Arc<Line>> {
        let key = (text.to_string(), left);
        let mut lines = self.shaping.lines.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = lines.get(&key) {
            return l.clone();
        }
        let new = shape::needed(self, text).then(|| Arc::new(shape::line(self, text, left)));
        // If no font has a sign, the export may still find one by itself.
        let new = new.filter(|l| l.whole || text.chars().any(joins));
        if lines.len() > 20_000 {
            lines.clear();
        }
        lines.insert(key, new.clone());
        new
    }

    /// Whether all letters of a caption are in this font.
    pub fn lacks(&self, text: &str) -> Lacks {
        let face = self.face();
        let gone = |c: char| !shape::seen(c) && face.glyph_index(c).is_none();
        if !emoji::units(text).any(|u| u.emoji.is_none() && u.text.chars().any(gone)) {
            return Lacks::Nothing;
        }
        let found = |l: &str| self.shaped(l, false).is_some_and(|l| l.whole);
        // Line by line, as each is remembered.
        if text.split('\n').filter(|l| shape::needed(self, l)).all(found) {
            Lacks::Some
        } else {
            Lacks::All
        }
    }

    /// The outlines of a caption's letters around its centre, in pixels. None if
    /// it is ordinary text, which `raster` and libass write themselves.
    pub fn outlines(&self, lines: &[String], fs: f32) -> Option<Vec<Vec<Seg>>> {
        if !lines.iter().any(|l| self.shaped(l, false).is_some()) {
            return None;
        }
        let (left, mut out) = (shape::runs_left(lines), Vec::new());
        for (i, text) in lines.iter().enumerate() {
            let line = self.shaped(text, left).unwrap_or_else(|| Arc::new(shape::line(self, text, left)));
            let y = (i as f32 - lines.len() as f32 / 2.0) * fs + self.ascent * self.scale(fs);
            line.outlines(-line.width * fs / 2.0, y, fs, &mut out);
        }
        Some(out)
    }

    /// How far one character or emoji moves the next one along.
    pub fn advance(&self, face: &Face, unit: &emoji::Unit, fs: f32) -> f32 {
        if unit.emoji.is_some() {
            return self.emoji_size(fs) * 1.08;
        }
        let units: f32 = unit
            .text
            .chars()
            .filter(|&c| !emoji::hidden(c) && c != '\u{200D}')
            .map(|c| self.plain.get(c as usize).copied().unwrap_or_else(|| wide(face, c, self.ascent + self.descent)))
            .sum();
        units * self.scale(fs)
    }

    pub fn width(&self, face: &Face, text: &str, fs: f32) -> f32 {
        if !text.is_ascii() || !self.has_english() || self.may_change(text) {
            if let Some(l) = self.shaped(text, false) {
                return l.width * fs;
            }
        }
        emoji::units(text).map(|u| self.advance(face, &u, fs)).sum()
    }

    /// Where each character of a line begins and ends, from the line's left end.
    pub fn edges(&self, text: &str, fs: f32) -> Vec<[f32; 2]> {
        if let Some(l) = self.shaped(text, false) {
            return l.edges.iter().map(|e| e.map(|x| x * fs)).collect();
        }
        let (face, mut x, mut out) = (self.face(), 0.0, Vec::new());
        for u in emoji::units(text) {
            let from = x;
            x += self.advance(&face, &u, fs);
            // What follows the first character is hidden or part of the emoji.
            out.push([from, x]);
            out.extend(u.text.chars().skip(1).map(|_| [x, x]));
        }
        out
    }

    /// Emoji are a little taller than capital letters.
    pub fn emoji_size(&self, fs: f32) -> f32 {
        (1.25 * self.capital * self.scale(fs)).min(fs)
    }

    /// Every emoji of a caption, centred on the height of its line's capitals.
    pub fn emoji(&self, lines: &[String], fs: f32) -> Vec<Spot> {
        let face = self.face();
        let size = self.emoji_size(fs);
        let mut out = Vec::new();
        let left = shape::runs_left(lines);
        for (i, line) in lines.iter().enumerate() {
            let base = (i as f32 - lines.len() as f32 / 2.0) * fs + self.ascent * self.scale(fs);
            let y = base - (self.capital * self.scale(fs) + size) / 2.0;
            let mut x = -self.width(&face, line, fs) / 2.0;
            if let Some(l) = self.shaped(line, left) {
                out.extend(l.emoji.iter().map(|&(glyph, at)| Spot { glyph, x: x + at * fs + 0.04 * size, y, size }));
                continue;
            }
            for u in emoji::units(line) {
                let adv = self.advance(&face, &u, fs);
                if let Some(glyph) = u.emoji {
                    out.push(Spot { glyph, x: x + (adv - size) / 2.0, y, size });
                }
                x += adv;
            }
        }
        out
    }
}

fn impact() -> Option<Font> {
    let mut paths = Vec::new();
    if cfg!(windows) {
        let win = std::env::var_os("WINDIR").map_or_else(|| "C:\\Windows".into(), PathBuf::from);
        paths.push(win.join("Fonts").join("impact.ttf"));
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            paths.push(PathBuf::from(l).join("Microsoft/Windows/Fonts/impact.ttf"));
        }
    } else {
        for d in ["/usr/share/fonts/TTF", "/usr/share/fonts/truetype/msttcorefonts", "/usr/share/fonts/wps-fonts", "/usr/share/fonts"] {
            for f in ["Impact.TTF", "Impact.ttf", "impact.ttf"] {
                paths.push(Path::new(d).join(f));
            }
        }
    }
    paths.iter().find_map(|p| Font::open(p).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ordinary_files_are_opened_as_fonts() {
        let dir = crate::tools::TempDir::new().unwrap();
        assert!(Font::open(dir.path()).is_err());
        assert!(Font::open(Path::new("/dev/zero")).is_err());
    }

    /// Each letter of such a font is made of the next one, twice.
    #[test]
    fn a_font_whose_letters_never_end_is_refused() {
        let made = |deep: usize, around: bool| {
            let mut d = include_bytes!("../assets/NotoSans-Bold.ttf").to_vec();
            let raw = ttf_parser::RawFace::parse(&d, 0).unwrap();
            let start = |tag| {
                let tag = ttf_parser::Tag::from_bytes(tag);
                raw.table_records.into_iter().find(|r| r.tag == tag).unwrap().offset as usize
            };
            let (head, loca, glyf) = (start(b"head"), start(b"loca"), start(b"glyf"));
            let two = |at: usize| u16::from_be_bytes([d[at], d[at + 1]]) as usize;
            let place = |g: usize| if two(head + 50) == 1 { two(loca + 4 * g) << 16 | two(loca + 4 * g + 2) } else { 2 * two(loca + 2 * g) };
            let a = Face::parse(&d, 0).unwrap().glyph_index('A').unwrap().0 as usize;
            // Only letters that leave room for it.
            let others = (1..3000).filter(|g| *g != a && place(g + 1) - place(*g) >= 22);
            let mut chain: Vec<(usize, usize)> = std::iter::once(a).chain(others).take(deep + 1).map(|g| (g, glyf + place(g))).collect();
            if around {
                chain.push(chain[0]);
            }
            for w in chain.windows(2) {
                let part = |more: u8| [0, 2 | more, (w[1].0 >> 8) as u8, w[1].0 as u8, 0, 0];
                d[w[0].1..w[0].1 + 2].copy_from_slice(&[0xFF, 0xFF]);
                d[w[0].1 + 10..w[0].1 + 16].copy_from_slice(&part(0x20));
                d[w[0].1 + 16..w[0].1 + 22].copy_from_slice(&part(0));
            }
            Font::from_bytes(d, None)
        };
        assert!(made(3, false).is_ok());
        for (deep, around) in [(14, false), (30, false), (1, true)] {
            assert_eq!(made(deep, around).err().as_deref(), Some("its letters cannot be drawn"), "{deep} {around}");
        }
    }

    #[test]
    fn known_widths_are_the_real_ones() {
        let f = Font::bundled();
        let face = f.face();
        for c in (0..128u8).map(char::from).filter(|c| face.glyph_index(*c).is_some()) {
            let g = face.glyph_index(c).unwrap();
            assert_eq!(f.plain[c as usize], face.glyph_hor_advance(g).unwrap_or(0) as f32, "{c:?}");
        }
        // A tone mark sits above its letter and takes no room.
        assert_eq!(f.width(&face, "\u{E01}\u{E49}", 50.0), f.width(&face, "\u{E01}", 50.0));
    }
}
