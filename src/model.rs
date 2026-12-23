//! The project document: everything that is saved, undone and exported.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const PALETTE: [[u8; 3]; 8] = [
    [255, 255, 255],
    [0, 255, 0],
    [120, 230, 255],
    [225, 10, 10],
    [255, 225, 40],
    [255, 140, 220],
    [255, 150, 40],
    [185, 140, 255],
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Speaker {
    pub name: String,
    pub color: [u8; 3],
    /// Centre of the caption as a fraction of the frame. None = project default.
    #[serde(default)]
    pub pos: Option<[f32; 2]>,
    /// Size multiplier on top of the project size. None = 1.
    #[serde(default)]
    pub scale: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Caption {
    pub id: u64,
    pub speaker: usize,
    pub text: String,
    pub start: Option<f64>,
    pub end: Option<f64>,
    #[serde(default)]
    pub pos: Option<[f32; 2]>,
    #[serde(default)]
    pub scale: Option<f32>,
    /// Automatic timing was unsure about this line.
    #[serde(default)]
    pub check: bool,
}

impl Caption {
    pub fn span(&self) -> Option<(f64, f64)> {
        match (self.start, self.end) {
            (Some(a), Some(b)) if b > a => Some((a, b)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    /// None = Impact if installed, otherwise the bundled font.
    pub font: Option<PathBuf>,
    /// Line height as a fraction of the frame's shorter side.
    pub size: f32,
    pub pos: [f32; 2],
    /// Wrap width as a fraction of the frame width.
    pub max_width: f32,
    /// Distance between stacked captions, in line heights.
    pub stack_gap: f32,
    pub shadow: bool,
    pub shadow_opacity: f32,
    /// Shadow offset and blur, in line heights.
    pub shadow_offset: f32,
    pub shadow_blur: f32,
    /// A box behind each caption.
    pub back: bool,
    pub back_color: [u8; 3],
    pub back_opacity: f32,
    /// Space around the text, in line heights.
    pub back_pad: f32,
    /// 0 = square corners, 1 = fully round ends on a one-line caption.
    pub back_round: f32,
    pub pop: bool,
    pub overshoot: f32,
    pub grow_ms: u32,
    pub settle_ms: u32,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            font: None,
            size: 0.113,
            pos: [0.5, 0.865],
            max_width: 0.9,
            stack_gap: 1.2,
            shadow: true,
            shadow_opacity: 0.85,
            shadow_offset: 0.045,
            shadow_blur: 0.04,
            back: false,
            back_color: [0, 0, 0],
            back_opacity: 0.6,
            back_pad: 0.2,
            back_round: 0.0,
            pop: true,
            overshoot: 1.2,
            grow_ms: 67,
            settle_ms: 50,
        }
    }
}

impl Style {
    pub fn for_frame(w: u32, h: u32) -> Self {
        if h > w {
            // Clear of the buttons and description that phone apps draw at the bottom.
            Style { size: 0.105, pos: [0.5, 0.68], max_width: 0.82, ..Default::default() }
        } else {
            Style::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub speakers: Vec<Speaker>,
    pub captions: Vec<Caption>,
    pub style: Style,
}

impl Doc {
    pub fn next_id(&self) -> u64 {
        self.captions.iter().map(|c| c.id + 1).max().unwrap_or(1)
    }

    pub fn untimed(&self) -> usize {
        self.captions.iter().filter(|c| c.span().is_none()).count()
    }

    /// Finds a speaker by name (ignoring case) or adds one with the next free colour.
    pub fn speaker_index(&mut self, name: &str) -> usize {
        let key = name.trim().to_lowercase();
        if let Some(i) = self.speakers.iter().position(|s| s.name.to_lowercase() == key) {
            return i;
        }
        let used: Vec<_> = self.speakers.iter().map(|s| s.color).collect();
        let color = PALETTE
            .iter()
            .find(|c| !used.contains(c))
            .copied()
            .unwrap_or(PALETTE[self.speakers.len() % PALETTE.len()]);
        self.speakers.push(Speaker { name: name.trim().to_string(), color, pos: None, scale: None });
        self.speakers.len() - 1
    }

    /// Repairs anything a hand-edited or damaged project file could break.
    pub fn sanitize(&mut self) {
        if self.speakers.is_empty() && !self.captions.is_empty() {
            self.speaker_index("Speaker 1");
        }
        let n = self.speakers.len();
        let mut seen = std::collections::HashSet::new();
        let mut next = self.next_id();
        for c in &mut self.captions {
            if c.speaker >= n {
                c.speaker = 0;
            }
            if !seen.insert(c.id) {
                c.id = next;
                next += 1;
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    version: u32,
    doc: Doc,
}

pub fn project_path(video: &Path) -> PathBuf {
    let mut name = video.file_name().unwrap_or_default().to_os_string();
    name.push(".cue.json");
    video.with_file_name(name)
}

pub fn save(doc: &Doc, path: &Path) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(&ProjectFile { version: 1, doc: doc.clone() })
        .map_err(|e| e.to_string())?;
    // Write beside the target first, so a crash cannot leave half a project.
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn load(path: &Path) -> Result<Doc, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let file: ProjectFile = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if file.version > 1 {
        return Err("this project was saved by a newer version of CUE".into());
    }
    let mut doc = file.doc;
    doc.sanitize();
    Ok(doc)
}

/// Undo by snapshot. Edits made while the mouse is held or a text box is
/// focused are merged into one step by the caller deciding when to commit.
#[derive(Default)]
pub struct History {
    undo: Vec<Doc>,
    redo: Vec<Doc>,
    current: Doc,
}

impl History {
    pub fn reset(&mut self, doc: &Doc) {
        *self = History { current: doc.clone(), ..Default::default() };
    }
    /// Returns true if the document had changed since the last commit.
    pub fn commit(&mut self, doc: &Doc) -> bool {
        if *doc == self.current {
            return false;
        }
        self.undo.push(std::mem::replace(&mut self.current, doc.clone()));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }
    pub fn undo(&mut self, doc: &mut Doc) -> bool {
        self.commit(doc);
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.current, prev));
        *doc = self.current.clone();
        true
    }
    pub fn redo(&mut self, doc: &mut Doc) -> bool {
        self.commit(doc);
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.current, next));
        *doc = self.current.clone();
        true
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Doc {
        let mut d = Doc::default();
        let s = d.speaker_index("Kai");
        d.captions.push(Caption {
            id: 1, speaker: s, text: "héllo {x} \\N".into(), start: Some(1.0), end: Some(2.0),
            pos: Some([0.2, 0.3]), scale: None, check: false,
        });
        d
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("cue-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = project_path(&dir.join("my vidéo.mp4"));
        save(&sample(), &p).unwrap();
        assert_eq!(load(&p).unwrap(), sample());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sanitize_fixes_bad_indices() {
        let mut d = sample();
        let mut c = d.captions[0].clone();
        c.speaker = 9;
        d.captions.push(c);
        d.sanitize();
        assert_eq!(d.captions[1].speaker, 0);
        assert_ne!(d.captions[0].id, d.captions[1].id);
    }

    #[test]
    fn speakers_match_ignoring_case_and_get_distinct_colours() {
        let mut d = Doc::default();
        assert_eq!(d.speaker_index("Kai"), d.speaker_index("kai "));
        d.speaker_index("Zach");
        assert_ne!(d.speakers[0].color, d.speakers[1].color);
    }

    #[test]
    fn undo_redo() {
        let mut d = sample();
        let mut h = History::default();
        h.reset(&d);
        d.captions[0].text = "b".into();
        assert!(h.commit(&d));
        d.captions[0].text = "c".into(); // uncommitted edit is still undoable
        assert!(h.undo(&mut d));
        assert_eq!(d.captions[0].text, "b");
        assert!(h.undo(&mut d));
        assert_eq!(d, sample());
        assert!(!h.undo(&mut d));
        assert!(h.redo(&mut d) && h.redo(&mut d));
        assert_eq!(d.captions[0].text, "c");
    }
}
