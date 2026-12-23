//! Font loading and the metrics libass uses, so preview and export agree.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ttf_parser::{name_id, Face};

const BUNDLED: &[u8] = include_bytes!("../assets/Anton-Regular.ttf");

#[derive(Clone)]
pub struct Font {
    pub data: Arc<Vec<u8>>,
    pub family: String,
    pub path: Option<PathBuf>,
    /// Its place in its family, which libass needs to find it.
    pub bold: bool,
    pub italic: bool,
    /// Font units.
    pub ascent: f32,
    pub descent: f32,
}

impl Font {
    pub fn from_bytes(data: Vec<u8>, path: Option<PathBuf>) -> Result<Font, String> {
        let (family, bold, italic, ascent, descent) = {
            let face = Face::parse(&data, 0).map_err(|e| format!("not a usable font: {e}"))?;
            let names = |id| {
                face.names()
                    .into_iter()
                    .filter(move |n| n.name_id == id && n.is_unicode())
                    .filter_map(|n| n.to_string())
                    .find(|n| !n.is_empty() && !n.contains(','))
            };
            let family = names(name_id::FAMILY)
                .or_else(|| names(name_id::FULL_NAME))
                .ok_or("the font has no readable name")?;
            // libass sizes text by the OS/2 "win" metrics, falling back to hhea.
            let win = face
                .tables()
                .os2
                .map(|o| (o.windows_ascender() as f32, -o.windows_descender() as f32))
                .filter(|(a, d)| a + d > 0.0);
            let (a, d) = win.unwrap_or((face.ascender() as f32, -face.descender() as f32));
            if a + d <= 0.0 {
                return Err("the font has no usable size information".into());
            }
            (family, face.is_bold(), face.is_italic(), a, d)
        };
        Ok(Font { data: Arc::new(data), family, path, bold, italic, ascent, descent })
    }

    pub fn bundled() -> Font {
        Font::from_bytes(BUNDLED.to_vec(), None).expect("bundled font is valid")
    }

    pub fn open(path: &Path) -> Result<Font, String> {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        Font::from_bytes(data, Some(path.to_path_buf()))
    }

    /// The chosen font, or Impact, or the bundled one. The message explains a fallback.
    pub fn resolve(choice: Option<&Path>) -> (Font, Option<String>) {
        let mut note = None;
        if let Some(p) = choice {
            match Font::open(p) {
                Ok(f) => return (f, None),
                Err(e) => note = Some(format!("Could not use {}: {e}", p.display())),
            }
        }
        if let Some(f) = impact() {
            return (f, note);
        }
        let f = Font::bundled();
        note.get_or_insert("Impact is not installed, so the similar font Anton is used instead.".into());
        (f, note)
    }

    pub fn face(&self) -> Face<'_> {
        Face::parse(&self.data, 0).expect("font was checked when loaded")
    }

    /// Pixels per font unit at an ASS font size.
    pub fn scale(&self, fs: f32) -> f32 {
        fs / (self.ascent + self.descent)
    }

    pub fn width(&self, face: &Face, text: &str, fs: f32) -> f32 {
        let units: f32 = text
            .chars()
            .map(|c| {
                let g = face.glyph_index(c).unwrap_or_default();
                face.glyph_hor_advance(g).unwrap_or(0) as f32
            })
            .sum();
        units * self.scale(fs)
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
