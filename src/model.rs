//! The project document: everything that is saved, undone and exported.
use crate::censor::Censor;
use crate::effect::{self, Effect, Kind};
use crate::update::{newer, VERSION};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const PALETTE: [[u8; 3]; 8] =
    [[255, 255, 255], [0, 255, 0], [120, 230, 255], [225, 10, 10], [255, 225, 40], [255, 140, 220], [255, 150, 40], [185, 140, 255]];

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
    /// CUE told the voices apart, and was unsure who says this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
    /// On top of those that all captions have.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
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
    /// A line around the letters, its width in line heights.
    pub outline: bool,
    pub outline_color: [u8; 3],
    pub outline_width: f32,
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
    /// How all captions move, one effect on top of the other.
    #[serde(flatten, deserialize_with = "effect::read", serialize_with = "effect::write")]
    pub effects: Vec<Effect>,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            font: None,
            size: 0.115,
            pos: [0.5, 0.85],
            max_width: 0.9,
            stack_gap: 1.2,
            outline: false,
            outline_color: [0, 0, 0],
            outline_width: 0.05,
            shadow: true,
            shadow_opacity: 0.85,
            shadow_offset: 0.05,
            shadow_blur: 0.04,
            back: false,
            back_color: [0, 0, 0],
            back_opacity: 0.6,
            back_pad: 0.2,
            back_round: 0.25,
            effects: Effect::usual(),
        }
    }
}

/// The first quick colour that nobody has yet, or a new one when all are taken.
pub fn free_colour(used: &[[u8; 3]]) -> [u8; 3] {
    if let Some(c) = PALETTE.into_iter().find(|c| !used.contains(c)) {
        return c;
    }
    // The one that is most unlike those in use.
    let apart = |a: [u8; 3], b: [u8; 3]| (0..3).map(|i| (a[i] as i32 - b[i] as i32).pow(2)).sum::<i32>();
    let bright = |i: u8| {
        let (h, s) = ((i % 24) as f32 / 4.0, if i < 24 { 1.0 } else { 0.5 });
        [5.0, 3.0, 1.0].map(|n| {
            let k: f32 = (n + h) % 6.0;
            (255.0 * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0))) as u8
        })
    };
    let near = |c: &[u8; 3]| used.iter().map(|u| apart(*u, *c)).min().unwrap_or(0);
    (0..48).map(bright).max_by_key(near).unwrap_or(PALETTE[0])
}

impl Style {
    pub fn sanitize(&mut self) {
        // Opening a font on another computer would tell that computer who asked.
        let far = |p: &PathBuf| {
            let p = p.to_string_lossy();
            p.starts_with('\\') || p.starts_with("//") || p.starts_with("/\\") || p.starts_with("/??")
        };
        self.font = self.font.take().filter(|p| !far(p));
        self.pos = self.pos.map(|v| v.clamp(0.0, 1.0));
        for (v, lo, hi) in [
            (&mut self.size, 0.01, 1.0),
            (&mut self.max_width, 0.1, 1.0),
            (&mut self.stack_gap, 1.0, 5.0),
            (&mut self.outline_width, 0.0, 0.3),
            (&mut self.shadow_opacity, 0.0, 1.0),
            (&mut self.shadow_offset, -1.0, 1.0),
            (&mut self.shadow_blur, 0.0, 0.5),
            (&mut self.back_opacity, 0.0, 1.0),
            (&mut self.back_pad, 0.0, 3.0),
            (&mut self.back_round, 0.0, 1.0),
        ] {
            *v = v.clamp(lo, hi);
        }
        Effect::sanitize(&mut self.effects);
    }

    pub fn for_frame(w: u32, h: u32) -> Self {
        if h > w {
            // Clear of the buttons and description that phone apps draw at the bottom.
            Style { size: 0.1, pos: [0.5, 0.7], max_width: 0.8, ..Default::default() }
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
    /// Which words are shown and exported with stars in them.
    #[serde(default)]
    pub censor: Censor,
    /// The sound track that is played and listened to, counted from 0. None is
    /// the first one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<usize>,
}

impl Doc {
    pub fn next_id(&self) -> u64 {
        self.captions.iter().map(|c| c.id.saturating_add(1)).max().unwrap_or(1)
    }

    pub fn untimed(&self) -> usize {
        self.captions.iter().filter(|c| c.span().is_none()).count()
    }

    /// The captions and names as others see them, with nothing left to hide.
    pub fn shown(&self) -> Doc {
        let (filter, mut doc) = (self.censor.filter(), Doc { censor: Censor::default(), ..self.clone() });
        for text in doc.captions.iter_mut().map(|c| &mut c.text).chain(doc.speakers.iter_mut().map(|s| &mut s.name)) {
            *text = filter.hide(text).into_owned();
        }
        doc
    }

    /// Puts the captions in the order in which they are spoken. Those without a
    /// time stay behind the caption they followed.
    pub fn sort_by_time(&mut self) {
        let mut groups: Vec<(f64, Vec<Caption>)> = Vec::new();
        for c in self.captions.drain(..) {
            match (c.span(), groups.last_mut()) {
                (None, Some(g)) => g.1.push(c),
                (span, _) => groups.push((span.map_or(-1.0, |s| s.0), vec![c])),
            }
        }
        groups.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.captions = groups.into_iter().flat_map(|g| g.1).collect();
    }

    /// Finds a speaker by name (ignoring case) or adds one with the next free colour.
    pub fn speaker_index(&mut self, name: &str) -> usize {
        let key = name.trim().to_lowercase();
        if let Some(i) = self.speakers.iter().position(|s| s.name.trim().to_lowercase() == key) {
            return i;
        }
        let used: Vec<_> = self.speakers.iter().map(|s| s.color).collect();
        let color = free_colour(&used);
        self.speakers.push(Speaker { name: name.trim().to_string(), color, pos: None, scale: None });
        self.speakers.len() - 1
    }

    /// Makes sure that a project from a file can be used.
    pub fn tidy(&mut self) {
        self.sanitize();
        // CUE 1.3.0 could save them out of order while somebody tapped along.
        self.sort_by_time();
    }

    /// Repairs anything a hand-edited or damaged project file could break.
    pub fn sanitize(&mut self) {
        if self.speakers.is_empty() && !self.captions.is_empty() {
            self.speaker_index("Person 1");
        }
        // An id near the very top would leave no room for new ones.
        if self.captions.iter().any(|c| c.id > u64::MAX / 2) {
            (0..).zip(&mut self.captions).for_each(|(i, c)| c.id = i + 1);
        }
        let place = |p: &mut Option<[f32; 2]>| {
            if let Some(p) = p {
                *p = p.map(|v| v.clamp(0.0, 1.0));
            }
        };
        let scale = |s: &mut Option<f32>| *s = s.map(|v| v.clamp(0.05, 20.0));
        for s in &mut self.speakers {
            place(&mut s.pos);
            scale(&mut s.scale);
        }
        for c in &mut self.captions {
            place(&mut c.pos);
            scale(&mut c.scale);
            for t in [&mut c.start, &mut c.end].into_iter().flatten() {
                *t = t.clamp(0.0, 1e6);
            }
        }
        self.style.sanitize();
        self.captions.iter_mut().for_each(|c| Effect::sanitize(&mut c.effects));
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
    /// What CUE 1.6.0 and older go by.
    version: u32,
    /// The CUE that saved this, and the oldest one that knows everything in it.
    /// Written since 1.7.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    needs: Option<String>,
    /// How long the video is, which stays the same under a new name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    length: Option<f64>,
    /// Where the video was. Only in CUE's own folder, where the name of the
    /// file does not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video: Option<String>,
    doc: Doc,
}

/// The oldest CUE that knows everything in this project. An older one says so
/// when it opens the file, and offers to go on without what it does not know.
///
/// Whoever adds something to a project adds a line here, with the version that
/// brings it: only if this project really uses it, and only if a video would
/// look or sound different without it. A mark such as `unsure` needs nothing.
fn needs(doc: &Doc) -> &'static str {
    let effects = doc.style.effects != Effect::usual() || doc.captions.iter().any(|c| !c.effects.is_empty());
    let since = [("1.6.0", doc.sound.is_some() || !doc.censor.allowed.is_empty() || effects)];
    since.iter().filter(|s| s.1).map(|s| s.0).fold("1.0.0", |a, b| if newer(b, a) { b } else { a })
}

/// The newest kind of project that this CUE can read. A higher number is only
/// for a file that nobody could read any more without knowing how.
const NEWEST: u32 = 3;

/// The same for versions that do not know `needs`. They only look at a number,
/// and refuse the file if it is too high: before 1.6.0 a 2, and in 1.6.0 a 3.
fn version(needs: &str) -> u32 {
    1 + newer(needs, "1.5.0") as u32 + newer(needs, "1.6.0") as u32
}

impl ProjectFile {
    fn new(doc: &Doc, length: Option<f64>, video: Option<String>) -> ProjectFile {
        let needs = needs(doc);
        ProjectFile { version: version(needs), saved_by: Some(VERSION.into()), needs: Some(needs.into()), length, video, doc: doc.clone() }
    }
}

pub fn project_path(video: &Path) -> PathBuf {
    let mut name = video.file_name().unwrap_or_default().to_os_string();
    name.push(".cue.json");
    video.with_file_name(name)
}

/// Where a project goes when the video's own folder cannot be written to.
pub fn spare_path(video: &Path) -> PathBuf {
    // FNV-1a, so that videos of the same name in different folders differ.
    let hash = video.as_os_str().as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    crate::tools::data_dir().join("projects").join(format!("{hash:016x}.cue.json"))
}

/// Captions in the folder of this video whose own video is gone, although it
/// was as long as this one: it may have a new name. The newest ones.
pub fn left_behind(video: &Path, duration: f64) -> Option<PathBuf> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(video.parent()?)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.strip_suffix(".cue.json")?.to_string();
            let changed = e.metadata().ok()?.modified().ok()?;
            (!name.is_empty() && !video.with_file_name(name).exists()).then(|| (changed, e.path()))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    let fits = |f: &ProjectFile| match f.length {
        Some(l) => (l - duration).abs() < 0.5 && !f.doc.captions.is_empty(),
        // CUE 1.3.0 did not write it down, so there the last caption tells.
        None => f.doc.captions.iter().filter_map(|c| c.start).max_by(f64::total_cmp).is_some_and(|s| (duration / 2.0..duration + 1.0).contains(&s)),
    };
    found.into_iter().map(|f| f.1).take(20).find(|p| read(p).is_ok_and(|r| fits(&r.file)))
}

/// Captions in CUE's own folder whose video is gone from where it was: it may be
/// this one, as long as that and with the same name or in the same folder.
/// If this one has captions beside it, only newer ones count. Also tells the
/// name that the video had.
pub fn moved(video: &Path, duration: f64) -> Option<(PathBuf, String)> {
    let saved = |p: &Path| stamp(p).map(|s| s.0);
    let beside = saved(&project_path(video));
    let mut found: Vec<_> = std::fs::read_dir(spare_path(video).parent()?)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| Some((saved(&p)?, p)))
        .filter(|f| beside.is_none_or(|b| f.0 > b))
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().take(20).find_map(|(_, p)| {
        let f = read(&p).ok()?.file;
        let old = PathBuf::from(f.video?);
        let like = old.file_name() == video.file_name() || beside.is_none() && old.parent() == video.parent();
        let long = f.length.is_some_and(|l| (l - duration).abs() < 0.5);
        (like && long && !f.doc.captions.is_empty() && !old.exists()).then(|| (p, old.file_name().unwrap_or_default().to_string_lossy().into_owned()))
    })
}

/// On Windows a file cannot be replaced while another thread waits until it is
/// on the drive, so those two take turns there.
static DRIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn my_turn() -> Option<std::sync::MutexGuard<'static, ()>> {
    cfg!(windows).then(|| DRIVE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Whether the drive has not finished with what was saved before. Saving now
/// would hold up the window.
pub fn busy() -> bool {
    cfg!(windows) && matches!(DRIVE.try_lock(), Err(std::sync::TryLockError::WouldBlock))
}

/// Gives a file its final name. A virus scanner or a cloud drive may be reading
/// the old one for a moment.
fn put(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let mut last = std::fs::rename(tmp, path);
    let tries = if cfg!(windows) { 5 } else { 0 };
    for _ in 0..tries {
        if last.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        last = std::fs::rename(tmp, path);
    }
    last
}

/// Saves the captions of a video that is this long.
pub fn save(doc: &Doc, length: Option<f64>, path: &Path) -> Result<(), String> {
    save_as(&ProjectFile::new(doc, length, None), path)
}

/// The same, but in CUE's own folder.
pub fn save_spare(doc: &Doc, length: Option<f64>, video: &Path) -> Result<(), String> {
    let path = spare_path(video);
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let video = video.to_str().map(String::from);
    save_as(&ProjectFile::new(doc, length, video), &path)
}

fn save_as(file: &ProjectFile, path: &Path) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    let _turn = my_turn();
    write_whole(path, &json).map_err(|e| e.to_string())
}

/// Writes a file, and leaves the one that was there as it is if that fails.
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // A link stays one, and the file that it leads to is written.
    let real = path.is_symlink().then(|| std::fs::canonicalize(path).ok()).flatten();
    let path = real.as_deref().unwrap_or(path);
    // Write beside the target first, so a crash cannot leave half a file.
    let mut tmp = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // The longest names that a drive takes leave no room for more.
    while tmp.len() > 200 {
        tmp.pop();
    }
    // Two copies of CUE must not write to one file.
    let tmp = path.with_file_name(format!("{tmp}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).and_then(|()| put(&tmp, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Removes what is left in this folder from a CUE that was ended while it saved.
pub fn sweep(folder: &Path) {
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let number = name.strip_suffix(".tmp").and_then(|n| n.rsplit_once(".cue.json.")).map(|n| n.1);
        let ours = number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        // Another CUE may be saving right now.
        let age = || e.metadata().ok()?.modified().ok()?.elapsed().ok();
        if ours && age().is_some_and(|a| a.as_secs() > 86_400) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Waits until a file is really on the drive, so that a power cut cannot leave
/// it empty.
pub fn flush(path: &Path) {
    let _turn = my_turn();
    let _ = std::fs::OpenOptions::new().write(true).open(path).and_then(|f| f.sync_all());
}

/// Copies a project that cannot be used, unless there is such a copy already.
pub fn keep_copy(project: &Path) -> std::io::Result<PathBuf> {
    keep_copy_of(project, project)
}

/// Copies this file, as if it were a copy of that project.
pub fn keep_copy_of(file: &Path, project: &Path) -> std::io::Result<PathBuf> {
    let bytes = std::fs::read(file)?;
    let new = backup_path(project);
    let same = |p: &PathBuf| std::fs::read(p).is_ok_and(|b| b == bytes);
    if let Some(old) = backups(project).take_while(|p| *p != new).find(same) {
        return Ok(old);
    }
    write_whole(&new, &bytes)?;
    Ok(new)
}

fn backups(project: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    (1..1000).map(|n: u32| {
        let mut p = project.as_os_str().to_os_string();
        p.push(if n == 1 { ".bak".to_string() } else { format!(".bak{n}") });
        PathBuf::from(p)
    })
}

/// A name for a copy of a project that is about to be replaced.
pub fn backup_path(project: &Path) -> PathBuf {
    backups(project).find(|p| !p.exists()).or(backups(project).next()).unwrap()
}

/// Tells whether a file was written since it was last looked at.
pub type Stamp = (std::time::SystemTime, u64);

pub fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The error for a project that this CUE is too old for.
pub const NEWER: &str = "this project was saved by a newer version of CUE";

/// Reads a project, unless it has something that this CUE does not know.
pub fn load(path: &Path) -> Result<Doc, String> {
    let r = read(path)?;
    match r.newer {
        None => Ok(r.file.doc),
        Some(_) => Err(NEWER.into()),
    }
}

/// Reads what this CUE knows of a project. If that is not everything, it also
/// tells which CUE the project is from.
pub fn load_known(path: &Path) -> Result<(Doc, Option<String>), String> {
    read(path).map(|r| (r.file.doc, r.newer))
}

/// A project as this CUE understands it.
struct Read {
    file: ProjectFile,
    /// The CUE that it is from, if this one leaves something out.
    newer: Option<String>,
}

fn read(path: &Path) -> Result<Read, String> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct From {
        version: Value,
        saved_by: Value,
        needs: Value,
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let bytes = unmarked(&bytes);
    // On its own first: the rest may look different in a newer one.
    let from: From = serde_json::from_slice(bytes).unwrap_or_default();
    if from.version.as_u64().is_some_and(|v| v > NEWEST as u64) {
        return Err(NEWER.into());
    }
    let needs = from.needs.as_str().filter(|n| newer(n, VERSION));
    let newer = needs.map(|n| from.saved_by.as_str().filter(|s| newer(s, n)).unwrap_or(n).to_string());
    let mut file: ProjectFile = match serde_json::from_slice(bytes) {
        Ok(f) => f,
        Err(e) if newer.is_none() => return Err(e.to_string()),
        Err(_) => known(bytes).ok_or(NEWER)?,
    };
    if newer.is_some() {
        // Only new effects: then they pop up, as they usually do.
        let all = &mut file.doc.style.effects;
        if !all.is_empty() && all.iter().all(|e| e.kind == Kind::Unknown) {
            *all = Effect::usual();
        }
    }
    file.doc.tidy();
    Ok(Read { file, newer })
}

/// What can be read of a project from a newer CUE in which something looks
/// different. None if there are no captions in it.
fn known(bytes: &[u8]) -> Option<ProjectFile> {
    let all: Value = serde_json::from_slice(bytes).ok()?;
    let doc = &all["doc"];
    let list = |name: &str| doc[name].as_array();
    let person = serde_json::json!({"name": "", "color": PALETTE[0]});
    let caption = serde_json::json!({"id": 0, "speaker": 0, "text": "", "start": null, "end": null});
    let doc = Doc {
        speakers: list("speakers").into_iter().flatten().filter_map(|v| fitting(&person, v)).collect(),
        captions: list("captions")?.iter().filter_map(|v| fitting(&caption, v)).collect(),
        style: fitting(&serde_json::json!({}), &doc["style"]).unwrap_or_default(),
        censor: fitting(&serde_json::json!({}), &doc["censor"]).unwrap_or_default(),
        sound: serde_json::from_value(doc["sound"].clone()).unwrap_or_default(),
    };
    let length = all["length"].as_f64();
    Some(ProjectFile { length, video: all["video"].as_str().map(String::from), ..ProjectFile::new(&doc, None, None) })
}

/// Reads something field by field, and leaves those that do not fit as in `usual`.
fn fitting<T: DeserializeOwned>(usual: &Value, found: &Value) -> Option<T> {
    let mut good = usual.clone();
    for (name, value) in found.as_object().into_iter().flatten() {
        let before = good.clone();
        good[name] = value.clone();
        if serde_json::from_value::<T>(good.clone()).is_err() {
            good = before;
        }
    }
    serde_json::from_value(good).ok()
}

/// Some editors put a mark in front of a text that they save.
pub fn unmarked(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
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
    /// The document as of the last commit.
    pub fn current(&self) -> &Doc {
        &self.current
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
    use crate::effect::Kind;

    fn sample() -> Doc {
        let mut d = Doc::default();
        let s = d.speaker_index("Kai");
        d.captions.push(Caption {
            id: 1,
            speaker: s,
            text: "héllo {x} \\N".into(),
            start: Some(1.0),
            end: Some(2.0),
            pos: Some([0.2, 0.3]),
            scale: None,
            check: false,
            unsure: false,
            effects: Vec::new(),
        });
        d
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("cue-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = project_path(&dir.join("my vidéo.mp4"));
        save(&sample(), None, &p).unwrap();
        assert_eq!(load(&p).unwrap(), sample());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_video_as_long_as_before_may_have_a_new_name() {
        let dir = std::env::temp_dir().join(format!("cue-left-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = project_path(&dir.join("January.mp4"));
        let found = |length| left_behind(&dir.join("February.mp4"), length) == Some(p.clone());
        let mut d = sample();
        save(&d, Some(60.0), &p).unwrap();
        assert_eq!([60.0, 60.1, 61.0, 600.0, 30.0, 2.0].map(found), [true, true, false, false, false, false]);
        // One that was saved by an older CUE.
        d.captions[0].start = Some(50.0);
        save(&d, None, &p).unwrap();
        assert_eq!([60.0, 49.5, 600.0, 30.0].map(found), [true, true, false, false]);
        save(&Doc::default(), Some(60.0), &p).unwrap();
        assert!(!found(60.0));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn effects_of_older_and_newer_files_are_read() {
        let read = |json: &str| {
            let mut s: Style = serde_json::from_str(json).unwrap();
            s.sanitize();
            s.effects
        };
        let pop = |amount, pace| vec![Effect { kind: Kind::Pop, amount, pace }];
        // CUE 1.5.0 only had the bounce.
        assert_eq!(read(r#"{"size":0.1,"pop":true,"overshoot":1.35,"grow_ms":175,"settle_ms":125}"#), pop(135.0, 300.0));
        assert_eq!(read(r#"{"pop":false,"overshoot":1.2,"grow_ms":70,"settle_ms":50}"#), []);
        assert_eq!(read("{}"), Style::default().effects);
        assert_eq!(read(r#"{"pop":true,"overshoot":9.0,"grow_ms":0,"settle_ms":0}"#), pop(160.0, 40.0));
        // What a newer one adds is left out, and the rest stays.
        assert_eq!(read(r#"{"effects":[{"kind":"Explode","amount":1,"size":3},{"kind":"Pop","amount":110,"pace":200}]}"#), pop(110.0, 200.0));
        assert_eq!(read(r#"{"effects":[]}"#), []);
        assert_eq!(read(&serde_json::to_string(&Style::default()).unwrap()), Style::default().effects);
        let mut d = sample();
        d.captions[0].effects = Kind::ALL.iter().flat_map(|g| g.1).map(|k| Effect::new(*k)).collect();
        d.style.effects = d.captions[0].effects.clone();
        let mut back: Doc = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        back.sanitize();
        assert_eq!(back, d);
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
    fn sanitize_survives_a_hand_edited_project() {
        let mut d = sample();
        d.captions[0].id = u64::MAX;
        d.captions[0].scale = Some(1e9);
        d.style.size = 1e9;
        d.style.shadow_blur = 1e9;
        d.style.font = Some(r"\\somewhere\x.ttf".into());
        d.sanitize();
        assert_eq!((d.captions[0].id, d.next_id(), &d.style.font), (1, 2, &None));
        for far in [r"\??\UNC\somewhere\x.ttf", r"\\?\UNC\somewhere\x.ttf", "//somewhere/x.ttf"] {
            d.style.font = Some(far.into());
            d.sanitize();
            assert_eq!(d.style.font, None, "{far}");
        }
        assert!(d.style.size <= 1.0 && d.style.shadow_blur <= 0.5 && d.captions[0].scale <= Some(20.0));
        d.style.font = Some("/usr/share/fonts/x.ttf".into());
        d.sanitize();
        assert!(d.style.font.is_some());
    }

    #[test]
    fn speakers_match_ignoring_case_and_get_distinct_colours() {
        let mut d = Doc::default();
        assert_eq!(d.speaker_index("Kai"), d.speaker_index("kai "));
        d.speaker_index("Zach");
        assert_ne!(d.speakers[0].color, d.speakers[1].color);
    }

    #[test]
    fn windows_does_not_wait_for_the_drive_twice() {
        let _turn = my_turn();
        assert_eq!(busy(), cfg!(windows));
    }

    #[test]
    fn times_come_back_exactly() {
        let dir = crate::tools::TempDir::new().unwrap();
        let p = dir.path().join("a.cue.json");
        let mut d = sample();
        for i in 1..3000u32 {
            let t = i as f64 * 1001.0 / 30000.0 + 0.1;
            (d.captions[0].start, d.captions[0].end) = (Some(t), Some(t + 1.0 / 3.0));
            let text = serde_json::to_vec(&d).unwrap();
            assert_eq!(serde_json::from_slice::<Doc>(&text).unwrap(), d);
        }
        save(&d, None, &p).unwrap();
        assert_eq!(load(&p).unwrap(), d);
    }

    #[test]
    fn projects_from_a_newer_version_are_known() {
        let dir = crate::tools::TempDir::new().unwrap();
        let p = dir.path().join("a.cue.json");
        std::fs::write(&p, r#"{"version":4,"doc":"something else"}"#).unwrap();
        assert_eq!(load(&p), Err(NEWER.into()));
        // The same file is copied once, and a different one again.
        let first = keep_copy(&p).unwrap();
        assert_eq!(keep_copy(&p).unwrap(), first);
        std::fs::write(&p, "{").unwrap();
        assert_ne!(keep_copy(&p).unwrap(), first);
    }

    /// Versions that would drop something have to refuse, and all others not.
    #[test]
    fn only_a_project_with_something_new_needs_a_new_cue() {
        let dir = crate::tools::TempDir::new().unwrap();
        let p = dir.path().join("a.cue.json");
        let number = |change: &dyn Fn(&mut Doc)| {
            let mut d = sample();
            change(&mut d);
            save(&d, None, &p).unwrap();
            assert_eq!(load(&p).unwrap(), d);
            let f = read(&p).unwrap().file;
            assert_eq!(f.needs.as_deref(), Some(if f.version == 1 { "1.0.0" } else { "1.6.0" }));
            assert_eq!(f.saved_by.as_deref(), Some(VERSION));
            f.version
        };
        assert_eq!(number(&|_| {}), 1);
        assert_eq!(number(&|d| (d.style.outline, d.censor.words) = (true, "money".into())), 1);
        assert_eq!(number(&|d| d.style.effects.clear()), 2);
        assert_eq!(number(&|d| d.captions[0].effects = vec![Effect::new(Kind::Shake)]), 2);
        assert_eq!(number(&|d| d.sound = Some(1)), 2);
        assert_eq!(number(&|d| d.censor.toggle("damn")), 2);
        assert_eq!(number(&|d| d.captions[0].unsure = true), 1, "only a mark");
        // What 1.7.0 and later bring is refused by 1.6.0, which only knows the number.
        assert_eq!(["1.0.0", "1.6.0", "1.6.1", "1.7.0", "2.0.0"].map(version), [1, 2, 3, 3, 3]);
    }

    /// A project as a CUE of the future saves it.
    fn future(change: &dyn Fn(&mut Value)) -> (crate::tools::TempDir, PathBuf) {
        let dir = crate::tools::TempDir::new().unwrap();
        let p = dir.path().join("a.cue.json");
        let mut d = sample();
        d.captions.push(Caption { id: 2, text: "two".into(), start: Some(3.0), end: Some(4.0), ..d.captions[0].clone() });
        save(&d, Some(60.0), &p).unwrap();
        let mut v: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        (v["version"], v["saved_by"], v["needs"]) = (3.into(), "99.2.0".into(), "99.1.0".into());
        change(&mut v);
        std::fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
        (dir, p)
    }

    #[test]
    fn only_what_a_project_needs_counts_not_who_saved_it() {
        let (_d, p) = future(&|v| (v["version"], v["needs"]) = (2.into(), "1.6.0".into()));
        assert_eq!(load(&p).unwrap().captions.len(), 2, "a newer CUE saved it, but nothing in it is new");
        let (_d, p) = future(&|_| ());
        assert_eq!(load(&p), Err(NEWER.into()));
        assert_eq!(load_known(&p).unwrap().1.as_deref(), Some("99.2.0"));
        // Files of older versions say nothing about it.
        let (_d, p) = future(&|v| {
            let v = v.as_object_mut().unwrap();
            v.remove("needs");
            v.remove("saved_by");
            v.insert("version".into(), 2.into());
        });
        assert_eq!(load(&p).unwrap().captions.len(), 2);
    }

    #[test]
    fn what_is_known_of_a_newer_project_is_read() {
        let boom = serde_json::json!({"kind": "Explode", "amount": 1.0, "pace": 1.0, "size": 3});
        let shake = serde_json::json!({"kind": "Shake", "amount": 100.0, "pace": 100.0});
        // New effects, fields and choices.
        let (_d, p) = future(&|v| {
            v["doc"]["glitter"] = 3.into();
            v["doc"]["style"]["effects"] = vec![boom.clone()].into();
            v["doc"]["captions"][0]["effects"] = vec![boom.clone(), shake.clone()].into();
            v["doc"]["captions"][1]["effects"] = vec![boom.clone()].into();
        });
        let (d, _) = load_known(&p).unwrap();
        assert_eq!(d.style.effects, Effect::usual(), "instead of none at all");
        assert_eq!(d.captions[0].effects, [Effect::new(Kind::Shake)]);
        assert!(d.captions[1].effects.is_empty() && d.captions[1].text == "two");
        // Things that this CUE knows, but in another form.
        let (_d, p) = future(&|v| {
            v["doc"]["style"]["effects"] = "all of them".into();
            v["doc"]["style"]["size"] = serde_json::json!({"wide": 0.1});
            v["doc"]["style"]["outline"] = true.into();
            v["doc"]["speakers"][0]["color"] = "pink".into();
            v["doc"]["captions"][0]["pos"] = "left".into();
            v["doc"]["captions"][1]["effects"] = serde_json::json!({"a": 1});
            v["doc"]["sound"] = "music".into();
        });
        let (d, newer) = load_known(&p).unwrap();
        assert!(newer.is_some() && load(&p).is_err());
        assert_eq!((d.style.size, d.style.outline, &d.style.effects), (Style::default().size, true, &Effect::usual()));
        assert_eq!((d.speakers[0].name.as_str(), d.captions[0].pos, d.captions[0].span()), ("Kai", None, Some((1.0, 2.0))));
        assert_eq!((d.captions[1].text.as_str(), d.sound), ("two", None));
        // Nothing is made up from a file without captions.
        let (_d, p) = future(&|v| v["doc"] = "something else".into());
        assert_eq!(load_known(&p).map(|k| k.1), Err(NEWER.into()));
    }

    /// Fails when a project gets something new. Then think of `needs`: does a
    /// video look or sound different without it? If so, it needs a line there.
    /// Only after that, add the name here.
    #[test]
    fn whoever_adds_to_a_project_thinks_of_older_versions() {
        let mut d = sample();
        (d.sound, d.captions[0].unsure) = (Some(1), true);
        d.captions[0].effects = vec![Effect::new(Kind::Shake)];
        d.censor.toggle("damn");
        let v = serde_json::to_value(ProjectFile::new(&d, Some(1.0), Some("v".into()))).unwrap();
        let names = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(" ");
        assert_eq!(names(&v), "doc length needs saved_by version video");
        assert_eq!(names(&v["doc"]), "captions censor sound speakers style");
        assert_eq!(names(&v["doc"]["speakers"][0]), "color name pos scale");
        assert_eq!(names(&v["doc"]["captions"][0]), "check effects end id pos scale speaker start text unsure");
        assert_eq!(names(&v["doc"]["captions"][0]["effects"][0]), "amount kind pace");
        assert_eq!(names(&v["doc"]["censor"]), "allowed level words");
        let style = "back back_color back_opacity back_pad back_round effects font max_width outline outline_color outline_width \
                     pos shadow shadow_blur shadow_offset shadow_opacity size stack_gap";
        assert_eq!(names(&v["doc"]["style"]), style);
        let kinds: Vec<_> = Kind::ALL.iter().flat_map(|g| g.1).map(|k| format!("{k:?}")).collect();
        assert_eq!(kinds.join(" "), "Pop FadeIn SlideIn SwingIn Shake Sway Pulse FadeOut");
    }

    #[test]
    fn a_project_from_an_editor_that_marks_its_texts_is_read() {
        let dir = crate::tools::TempDir::new().unwrap();
        let p = dir.path().join("a.cue.json");
        save(&sample(), None, &p).unwrap();
        std::fs::write(&p, [b"\xef\xbb\xbf", &std::fs::read(&p).unwrap()[..]].concat()).unwrap();
        assert_eq!(load(&p).unwrap(), sample());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_project_stays_a_link() {
        let dir = crate::tools::TempDir::new().unwrap();
        let (link, real) = (dir.path().join("a.cue.json"), dir.path().join("synced.json"));
        std::fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        save(&sample(), None, &link).unwrap();
        assert!(link.is_symlink() && load(&real).unwrap() == sample());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_drive_leaves_no_empty_copies() {
        let dir = crate::tools::TempDir::new().unwrap();
        let p = dir.path().join("a.cue.json");
        std::fs::write(&p, "{").unwrap();
        // Everything that is written there fails, as on a full drive.
        std::os::unix::fs::symlink("/dev/full", dir.path().join(format!("a.cue.json.bak.{}.tmp", std::process::id()))).unwrap();
        assert!(keep_copy(&p).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn only_old_leftovers_of_a_save_are_removed() {
        let dir = crate::tools::TempDir::new().unwrap();
        let names = ["v.mp4.cue.json.123.tmp", "v.mp4.cue.json.124.tmp", "v.mp4.cue.json", "mine.123.tmp", "v.cue.json.x.tmp"];
        for n in names {
            std::fs::write(dir.path().join(n), "x").unwrap();
            if n != names[1] {
                crate::tools::age(&dir.path().join(n), 3);
            }
        }
        sweep(dir.path());
        assert_eq!(names.map(|n| dir.path().join(n).exists()), [false, true, true, true, true]);
    }

    #[test]
    fn everybody_gets_a_colour_of_their_own() {
        let mut d = Doc::default();
        for i in 0..40 {
            d.speaker_index(&format!("P{i}"));
        }
        let colours: std::collections::HashSet<_> = d.speakers.iter().map(|s| s.color).collect();
        assert_eq!(colours.len(), 40);
    }

    #[test]
    fn captions_are_put_in_order() {
        let mut d = sample();
        let new = |id: u64, start: Option<f64>| Caption { id, start, end: start.map(|s| s + 1.0), ..sample().captions[0].clone() };
        d.captions = vec![new(1, None), new(2, Some(9.0)), new(3, None), new(4, Some(3.0)), new(5, Some(3.0)), new(6, None)];
        d.sort_by_time();
        assert_eq!(d.captions.iter().map(|c| c.id).collect::<Vec<_>>(), [1, 4, 5, 6, 2, 3]);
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

    #[test]
    fn a_new_edit_after_undo_cannot_be_redone_over() {
        let mut d = sample();
        let mut h = History::default();
        h.reset(&d);
        d.captions[0].text = "first".into();
        h.commit(&d);
        assert!(h.undo(&mut d));
        d.captions[0].text = "second".into();
        h.commit(&d);
        assert!(!h.redo(&mut d) && !h.can_redo());
        assert_eq!(d.captions[0].text, "second");
    }
}
