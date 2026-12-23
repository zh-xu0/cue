//! The fonts installed on this computer, for choosing one.
use crate::font::{self, Font};
use fontique::{Collection, CollectionOptions, FontStyle, SourceKind};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// "Regular", "Bold Italic" and so on.
    pub name: String,
    /// What `Style::font` holds: see `font::with_index`.
    pub font: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub name: String,
    /// Lightest first, upright before italic.
    pub faces: Vec<Face>,
    /// Which face to start with: the regular one.
    pub usual: usize,
}

impl Family {
    pub fn font(&self) -> &Path {
        &self.faces[self.usual].font
    }

    /// What to call one of its fonts: "Arial", but "Arial Black".
    pub fn title(&self, i: usize) -> String {
        if i == self.usual { self.name.clone() } else { format!("{} {}", self.name, self.faces[i].name) }
    }

    fn entry(&self, i: usize) -> (String, PathBuf) {
        (self.title(i), self.faces[i].font.clone())
    }
}

/// Fonts that suit captions, shown first if they are installed.
const GOOD: &[&str] = &[
    "Impact", "Arial Black", "Montserrat", "Bebas Neue", "Poppins", "Komika Axis", "The Bold Font", "Oswald", "Bangers", "Luckiest Guy",
    "Bahnschrift", "Comic Sans MS", "Franklin Gothic Heavy", "Segoe UI Black", "Roboto", "Inter", "Open Sans", "Arial", "Verdana",
];
const GOOD_SHOWN: usize = 8;

/// Every family that can write English, by name. Takes a moment.
pub fn installed() -> Vec<Family> {
    let mut all = Collection::new(CollectionOptions { shared: false, system_fonts: true });
    let names: Vec<String> = all.family_names().map(String::from).collect();
    let mut out: Vec<Family> = Vec::new();
    for name in names {
        // Windows hides fonts turned on their side behind an @, and others use a dot.
        if name.starts_with(['.', '@']) {
            continue;
        }
        let Some(family) = all.family_by_name(&name) else { continue };
        let mut faces: Vec<(bool, f32, f32, PathBuf)> = family
            .fonts()
            .iter()
            .filter_map(|f| match f.source().kind() {
                SourceKind::Path(p) => {
                    let slanted = f.style() != FontStyle::Normal;
                    Some((slanted, f.weight().value(), f.width().ratio(), font::with_index(p, f.index())))
                }
                _ => None,
            })
            .collect();
        // One of each: narrow and wide forms would only make the list longer.
        faces.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap().then((a.2 - 1.0).abs().total_cmp(&(b.2 - 1.0).abs())).then(a.3.cmp(&b.3)));
        faces.dedup_by(|a, b| (a.0, a.1) == (b.0, b.1) || a.3 == b.3);
        // Odd weights in between would get the same name as their neighbour.
        let off = |w: f32| (w - (w / 100.0).round() * 100.0).abs();
        let mut best: Vec<(bool, f32, f32, PathBuf)> = Vec::new();
        for f in faces {
            match best.last_mut().filter(|b| describe(b.1, b.0) == describe(f.1, f.0)) {
                Some(b) if off(f.1) < off(b.1) => *b = f,
                Some(_) => {}
                None => best.push(f),
            }
        }
        let faces = best;
        let usual = (0..faces.len()).min_by_key(|&i| (faces[i].0, (faces[i].1 - 400.0).abs() as i32));
        let Some(usual) = usual.filter(|&i| writes_english(&faces[i].3).unwrap_or(false)) else { continue };
        let faces = faces.into_iter().map(|(slanted, weight, _, font)| Face { name: describe(weight, slanted), font }).collect();
        out.push(Family { name, faces, usual });
    }
    // Some fonts go by several names, such as "Lato" and "Lato Black".
    out.sort_by(|a, b| a.font().cmp(b.font()).then(a.name.len().cmp(&b.name.len())));
    out.dedup_by(|a, b| a.font() == b.font());
    out.sort_by_key(|f| f.name.to_lowercase());
    out.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    out
}

/// The installed ones among the fonts that suit captions: names and files.
pub fn good(all: &[Family]) -> Vec<(String, PathBuf)> {
    let find = |n: &str| {
        let whole = all.iter().find(|f| f.name.eq_ignore_ascii_case(n)).map(|f| f.entry(f.usual));
        // "Arial Black" is often the black weight of "Arial".
        let part = |f: &Family| (0..f.faces.len()).find(|&i| f.title(i).eq_ignore_ascii_case(n)).map(|i| f.entry(i));
        whole.or_else(|| all.iter().find_map(part))
    };
    GOOD.iter().filter_map(|n| find(n)).take(GOOD_SHOWN).collect()
}

/// Families whose name has every word that was typed, then single weights,
/// as in "arial black".
pub fn search(all: &[Family], what: &str) -> Vec<(String, PathBuf)> {
    let words: Vec<String> = what.split_whitespace().map(str::to_lowercase).collect();
    let mut hits = Vec::new();
    for f in all {
        let name = f.name.to_lowercase();
        if words.iter().all(|w| name.contains(w)) {
            hits.push((false, f.entry(f.usual)));
        } else if words.iter().any(|w| name.contains(w)) {
            for (i, face) in f.faces.iter().enumerate() {
                let face = face.name.to_lowercase();
                let joined = face.replace(' ', "");
                if words.iter().all(|w| name.contains(w) || face.contains(w) || joined.contains(w)) {
                    hits.push((true, f.entry(i)));
                }
            }
        }
    }
    // Names that begin with it come first.
    hits.sort_by_key(|(part, h)| (*part, !words.first().is_some_and(|w| h.0.to_lowercase().starts_with(w))));
    hits.into_iter().map(|h| h.1).collect()
}

fn describe(weight: f32, slanted: bool) -> String {
    let name = match weight as u32 {
        0..=149 => "Thin",
        150..=274 => "Extra Light",
        275..=349 => "Light",
        350..=449 => "Regular",
        450..=549 => "Medium",
        550..=649 => "Semi Bold",
        650..=749 => "Bold",
        750..=849 => "Extra Bold",
        _ => "Black",
    };
    match (name, slanted) {
        (n, false) => n.into(),
        ("Regular", true) => "Italic".into(),
        (n, true) => format!("{n} Italic"),
    }
}

/// Whether a font has the English letters. Reads only the part that says so,
/// as there can be thousands of fonts. Symbol fonts do not have them.
fn writes_english(font: &Path) -> Option<bool> {
    let (path, index) = font::split_index(font);
    let mut f = File::open(path).ok()?;
    let mut read = |at: u64, n: usize| {
        let mut b = vec![0u8; n];
        f.seek(SeekFrom::Start(at)).ok()?;
        f.read_exact(&mut b).ok()?;
        Some(b)
    };
    let u32_at = |b: &[u8], i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let head = read(0, 12)?;
    let start = if &head[..4] == b"ttcf" { u32_at(&read(12 + 4 * index as u64, 4)?, 0) as u64 } else { 0 };
    let head = read(start, 12)?;
    if !matches!(&head[..4], b"\0\x01\0\0" | b"OTTO" | b"true") {
        return None;
    }
    let count = u16::from_be_bytes([head[4], head[5]]) as usize;
    let tables = read(start + 12, count * 16)?;
    let cmap = tables.chunks(16).find(|t| &t[..4] == b"cmap")?;
    let data = read(u32_at(cmap, 8) as u64, (u32_at(cmap, 12) as usize).min(8 << 20))?;
    let table = ttf_parser::cmap::Table::parse(&data)?;
    let has = |c: char| table.subtables.into_iter().any(|s| s.is_unicode() && s.glyph_index(c as u32).is_some_and(|g| g.0 != 0));
    Some("AZaz09.,!?'".chars().all(has))
}

/// A font's own name written in it, for the list. None if it cannot be.
pub fn sample(font: &Path, name: &str, capitals: f32) -> Option<crate::raster::Mask> {
    let f = Font::open(font).ok()?;
    let face = f.face();
    if !name.chars().all(|c| c.is_whitespace() || face.glyph_index(c).is_some()) {
        return None;
    }
    // Fonts differ a lot in how much of a line their letters fill.
    let size = capitals / (f.capital * f.scale(1.0));
    Some(crate::raster::text(&f, &[name.to_string()], size, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_fonts_can_be_used() {
        let t = std::time::Instant::now();
        let all = installed();
        println!("{} families in {:?}", all.len(), t.elapsed());
        assert!(all.iter().all(|f| !f.faces.is_empty() && f.usual < f.faces.len()));
        // A few from all over the list, and every collection.
        let some = all.iter().enumerate().filter(|(i, f)| i % 40 == 0 || f.font().to_string_lossy().contains('#')).take(80);
        for (_, f) in some {
            let font = Font::open(f.font()).unwrap_or_else(|e| panic!("{}: {e}", f.name));
            assert!(font.width(&font.face(), "Hello", 50.0) > 0.0, "{}", f.name);
        }
    }

    #[test]
    fn searching() {
        let one = |n: &str| Family { name: n.into(), faces: vec![Face { name: "Regular".into(), font: n.into() }], usual: 0 };
        let all = [one("Arial"), one("Arial Black"), one("Blackout"), one("Impact")];
        let names = |w: &str| search(&all, w).into_iter().map(|f| f.0).collect::<Vec<_>>();
        assert_eq!(names("black"), ["Blackout", "Arial Black"]);
        assert_eq!(names(" BLA ari"), ["Arial Black"]);
        assert_eq!(names("").len(), 4);
        assert_eq!(good(&all).into_iter().map(|f| f.0).collect::<Vec<_>>(), ["Impact", "Arial Black", "Arial"]);
        // The same when the black one is a weight of another family.
        let face = |n: &str| Face { name: n.into(), font: n.into() };
        let all = [Family { name: "Arial".into(), faces: vec![face("Regular"), face("Semi Bold"), face("Black")], usual: 0 }];
        assert_eq!(search(&all, "arial black"), [("Arial Black".to_string(), PathBuf::from("Black"))]);
        assert_eq!(search(&all, "arial semibold")[0].0, "Arial Semi Bold");
        assert_eq!((search(&all, "arial").len(), search(&all, "black").len()), (1, 0));
        assert_eq!(good(&all).into_iter().map(|f| f.0).collect::<Vec<_>>(), ["Arial Black", "Arial"]);
        assert_eq!((describe(400.0, true), describe(700.0, true), describe(900.0, false)), ("Italic".into(), "Bold Italic".into(), "Black".into()));
    }
}
