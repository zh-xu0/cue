//! What CUE remembers between videos: friends, looks, panel sizes, the theme.
use crate::censor::Censor;
use crate::model::{unmarked, write_whole, Style};
use crate::tools;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    pub name: String,
    pub color: [u8; 3],
}

/// Sizes of the panels, once they have been dragged.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sizes {
    pub left: Option<f32>,
    pub right: Option<f32>,
    pub timeline: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub light: bool,
    /// Newest first.
    pub friends: Vec<Friend>,
    pub recent: Vec<PathBuf>,
    /// The look last used for landscape and for vertical videos.
    pub wide: Option<Style>,
    pub tall: Option<Style>,
    /// The words that got stars in the last video.
    pub censor: Censor,
    /// The sound track that was chosen last. None is the first one.
    pub sound: Option<usize>,
    pub sizes: Sizes,
    pub volume: Option<f32>,
    /// Fonts used last, by name. Newest first.
    pub fonts: Vec<(String, PathBuf)>,
    /// Where each video was left, in seconds. Newest first.
    pub places: Vec<(PathBuf, f64)>,
    /// The kind of finished video made last.
    pub export: crate::export::Video,
    /// What was exported last: the video, only the captions, or a transcript.
    pub export_as: crate::app::ExportAs,
    /// Whether to export with the graphics card.
    pub use_card: bool,
    /// Play large videos with the processor alone.
    pub no_card_playback: bool,
    /// The kind of transcript exported last, and whether it leaves out who is speaking.
    pub words: crate::transcript::Form,
    pub hide_names: bool,
    /// Write captions of about three words.
    pub short_lines: bool,
    /// Do not tell the voices apart when CUE writes captions.
    pub no_voices: bool,
    /// Always show what phone apps cover on a tall video.
    pub guide: bool,
    /// The language that was chosen last. None is English.
    pub language: Option<String>,
    /// Do not look for a newer CUE when it opens.
    pub no_update_check: bool,
    /// The newer version that was shown already, so it does not pop up again.
    pub update_shown: Option<String>,
    /// The file could not be read, so it is not written either.
    #[serde(skip)]
    pub keep_file: bool,
}

/// Reads the settings one by one if need be, so that one that is damaged, or
/// from a newer CUE, does not take the others with it.
fn read(bytes: &[u8], file: &Path) -> Settings {
    if let Ok(s) = serde_json::from_slice(bytes) {
        return s;
    }
    let mut backup = file.as_os_str().to_os_string();
    backup.push(".bak");
    let _ = std::fs::write(backup, bytes);
    let Ok(serde_json::Value::Object(all)) = serde_json::from_slice(bytes) else { return Settings::default() };
    let mut good = serde_json::Map::new();
    for (name, value) in all {
        let mut fits = |value| {
            good.insert(name.clone(), value);
            serde_json::from_value::<Settings>(good.clone().into()).is_ok()
        };
        if fits(value.clone()) {
            continue;
        }
        // Of a list, only the entries that are damaged are left out.
        let rest = value.as_array().map(|all| all.iter().filter(|v| fits(vec![(*v).clone()].into())).cloned().collect::<Vec<_>>());
        if !rest.is_some_and(|rest| fits(rest.into())) {
            good.remove(&name);
        }
    }
    serde_json::from_value(good.into()).unwrap_or_default()
}

const FRIENDS: usize = 60;
const RECENT: usize = 5;
const PLACES: usize = 50;
const FONTS: usize = 3;

/// Names that were made up because nobody typed one.
pub fn made_up(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    name.is_empty()
        || name == crate::transcript::UNKNOWN.to_lowercase()
        || ["person", "speaker"].iter().filter_map(|w| name.strip_prefix(w)).any(|n| n.trim().bytes().all(|b| b.is_ascii_digit()))
}

impl Settings {
    pub fn file() -> PathBuf {
        tools::data_dir().join("settings.json")
    }

    pub fn load(file: &Path) -> Settings {
        let bytes = match std::fs::read(file) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // There, but busy or not ours: leave it alone.
            Err(_) => return Settings { keep_file: true, ..Default::default() },
        };
        if let Some(mut s) = bytes.map(|b| read(unmarked(&b), file)) {
            s.wide.iter_mut().chain(&mut s.tall).for_each(Style::sanitize);
            return s;
        }
        // CUE 0.1.0 kept the theme and the colours in files of their own.
        let old = |name: &str| std::fs::read(file.with_file_name(name)).ok();
        let colours: std::collections::BTreeMap<String, [u8; 3]> = old("colours.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Settings {
            light: old("theme.txt").is_some_and(|t| t.trim_ascii() == b"light"),
            friends: colours.into_iter().filter(|c| !made_up(&c.0)).map(|(name, color)| Friend { name, color }).collect(),
            ..Default::default()
        }
    }

    /// Losing these is a small thing, so a failure is not shown to anybody.
    /// Returns false if it is worth another try.
    pub fn save(&self, file: &Path) -> bool {
        if self.keep_file {
            return true;
        }
        let Ok(text) = serde_json::to_vec_pretty(self) else { return false };
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(file));
        let saved = write_whole(file, &text).is_ok();
        if saved {
            // Everything in them is in the new file now. Left there, they would
            // come back when somebody deletes it to start afresh.
            for old in ["colours.json", "theme.txt"] {
                let _ = std::fs::remove_file(file.with_file_name(old));
            }
        }
        saved
    }

    /// What to write when another CUE window has changed the file since `base`
    /// was read or written: what was changed here, and all else as it is there.
    pub fn joined(&self, base: &Settings, file: &Path) -> Settings {
        let other = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Settings>(unmarked(&b)).ok());
        let Some(other) = other.filter(|o| o != base) else { return self.clone() };
        let map = |s: &Settings| match serde_json::to_value(s) {
            Ok(serde_json::Value::Object(m)) => m,
            _ => Default::default(),
        };
        let base_friends = &base.friends;
        let (mine, base, mut out) = (map(self), map(base), map(&other));
        for (name, value) in mine {
            if base.get(&name) != Some(&value) {
                out.insert(name, value);
            }
        }
        let Ok(mut out) = serde_json::from_value::<Settings>(out.into()) else { return self.clone() };
        // Lists have something from both, the newest from here first. A friend
        // who was forgotten in one window does not come back from the other.
        let has = |s: &Settings, f: &Friend| s.friends.iter().any(|x| x.name.to_lowercase() == f.name.to_lowercase());
        out.friends = self.friends.iter().filter(|f| has(&other, f) || !base_friends.contains(f)).cloned().collect();
        out.places = self.places.clone();
        out.recent = self.recent.clone();
        out.fonts = self.fonts.clone();
        for f in &other.friends {
            if !has(&out, f) && (has(self, f) || !base_friends.contains(f)) {
                out.friends.push(f.clone());
            }
        }
        for p in other.places {
            if !out.places.iter().any(|x| x.0 == p.0) {
                out.places.push(p);
            }
        }
        for p in other.recent {
            if !out.recent.contains(&p) {
                out.recent.push(p);
            }
        }
        for f in other.fonts {
            if !out.fonts.iter().any(|x| x.0 == f.0 || x.1 == f.1) {
                out.fonts.push(f);
            }
        }
        out.friends.truncate(FRIENDS);
        out.places.truncate(PLACES);
        out.recent.truncate(RECENT);
        out.fonts.truncate(FONTS);
        Settings { keep_file: self.keep_file, ..out }
    }

    pub fn colour_of(&self, name: &str) -> Option<[u8; 3]> {
        let name = name.trim().to_lowercase();
        self.friends.iter().find(|f| f.name.to_lowercase() == name).map(|f| f.color)
    }

    pub fn remember_friend(&mut self, name: &str, color: [u8; 3]) {
        let name = name.trim();
        if made_up(name) || self.friends.iter().any(|f| f.name == name && f.color == color) {
            return;
        }
        self.friends.retain(|f| f.name.to_lowercase() != name.to_lowercase());
        self.friends.insert(0, Friend { name: name.into(), color });
        self.friends.truncate(FRIENDS);
    }

    pub fn remember_font(&mut self, name: String, font: PathBuf) {
        self.fonts.retain(|f| f.0 != name && f.1 != font);
        self.fonts.insert(0, (name, font));
        self.fonts.truncate(FONTS);
    }

    pub fn remember_place(&mut self, video: &Path, t: f64) {
        if video.to_str().is_none() {
            return; // cannot be written down
        }
        self.places.retain(|p| p.0 != video);
        self.places.insert(0, (video.to_path_buf(), t));
        self.places.truncate(PLACES);
    }

    /// Where to continue a video: from the start if it was watched to the end.
    pub fn place(&self, video: &Path, duration: f64) -> f64 {
        let t = self.places.iter().find(|p| p.0 == video).map_or(0.0, |p| p.1);
        if t < duration - 0.5 {
            t.max(0.0)
        } else {
            0.0
        }
    }

    pub fn remember_video(&mut self, path: &Path) {
        if path.to_str().is_none() {
            return;
        }
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.into());
        self.recent.truncate(RECENT);
    }

    pub fn style(&mut self, w: u32, h: u32) -> &mut Option<Style> {
        if h > w {
            &mut self.tall
        } else {
            &mut self.wide
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friends_and_old_files() {
        let dir = tools::TempDir::new().unwrap();
        let file = dir.path().join("settings.json");
        std::fs::write(dir.path().join("theme.txt"), "light").unwrap();
        std::fs::write(dir.path().join("colours.json"), r#"{"kai":[1,2,3],"speaker 1":[9,9,9]}"#).unwrap();
        let mut s = Settings::load(&file);
        assert!(s.light && s.friends.len() == 1 && s.colour_of(" KAI") == Some([1, 2, 3]));
        s.remember_friend("Kai", [4, 5, 6]);
        s.remember_friend("Speaker 12", [4, 5, 6]);
        s.remember_friend("Zach", [7, 8, 9]);
        assert_eq!(s.friends.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Zach", "Kai"]);
        for i in 0..9 {
            s.remember_video(Path::new(&format!("{}.mp4", i % 7)));
        }
        assert_eq!((s.recent.len(), s.recent[0].to_str()), (RECENT, Some("1.mp4")));
        s.save(&file);
        assert_eq!(Settings::load(&file), s);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(Settings::load(&file), Settings::default(), "starting afresh forgets everything");
    }

    #[test]
    fn settings_that_cannot_be_read_are_not_written_over() {
        let dir = tools::TempDir::new().unwrap();
        let file = dir.path().join("settings.json");
        std::fs::create_dir(&file).unwrap(); // there, but cannot be read
        let s = Settings::load(&file);
        assert!(s.keep_file);
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, "mine").unwrap();
        s.save(&file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
    }

    #[test]
    fn two_windows_remember_together() {
        let dir = tools::TempDir::new().unwrap();
        let file = dir.path().join("settings.json");
        let base = Settings { volume: Some(0.5), ..Default::default() };
        base.save(&file);
        let (mut a, mut b) = (base.clone(), base.clone());
        a.remember_friend("Kai", [1, 2, 3]);
        a.light = true;
        a.joined(&base, &file).save(&file);
        b.remember_friend("Zach", [4, 5, 6]);
        b.volume = Some(0.2);
        b.joined(&base, &file).save(&file);
        let both = Settings::load(&file);
        assert_eq!(both.friends.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Zach", "Kai"]);
        assert!(both.light && both.volume == Some(0.2));
        // Forgotten in one window, while the other remembers somebody new.
        let (mut a, mut b) = (both.clone(), both.clone());
        a.friends.retain(|f| f.name != "Kai");
        a.joined(&both, &file).save(&file);
        b.remember_friend("Mint", [7, 8, 9]);
        let b = b.joined(&both, &file);
        assert_eq!(b.friends.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Mint", "Zach"]);
        // And the other way round.
        b.save(&file);
        let mut a = Settings { volume: Some(0.9), ..both.clone() };
        a.friends.retain(|f| f.name != "Zach");
        assert_eq!(a.joined(&both, &file).friends.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Mint"]);
    }

    #[test]
    fn one_bad_setting_does_not_take_the_others_with_it() {
        let dir = tools::TempDir::new().unwrap();
        let file = dir.path().join("settings.json");
        let mut s = Settings { light: true, ..Default::default() };
        s.remember_friend("Kai", [1, 2, 3]);
        s.save(&file);
        let text = std::fs::read_to_string(&file).unwrap().replace("H264", "AV1");
        std::fs::write(&file, &text).unwrap();
        assert_eq!(Settings::load(&file), s);
        assert_eq!(std::fs::read_to_string(dir.path().join("settings.json.bak")).unwrap(), text);
        // Of a list, only the entry that is damaged is left out.
        s.remember_friend("Zach", [4, 5, 6]);
        s.save(&file);
        let text = std::fs::read_to_string(&file).unwrap().replace("      4,", "      999,");
        std::fs::write(&file, [b"\xef\xbb\xbf", text.as_bytes()].concat()).unwrap();
        let read = Settings::load(&file);
        assert_eq!((read.friends.len(), read.colour_of("Kai"), read.light), (1, Some([1, 2, 3]), true));
        std::fs::write(&file, "{oops").unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            s.remember_video(Path::new(std::ffi::OsStr::from_bytes(b"a\xff.mp4")));
            s.save(&file);
            assert_eq!(Settings::load(&file).friends.len(), 2);
        }
    }
}
