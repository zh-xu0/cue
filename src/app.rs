//! Application state and the actions the interface can trigger.
use crate::export::{self, Job, State};
use crate::font::Font;
use crate::media::{self, Frame, Player, Scrubber, VideoInfo};
use crate::model::{self, Caption, Doc, History, Style};
use crate::settings::{self, Settings};
use crate::timing::{self, Listener, Model, Status, Tap, Task};
use crate::transcript::{self, Parsed};
use crate::{tools, ui};
use eframe::egui::{self, Key, Modifiers, TextureHandle};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// What a position or size change applies to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Scope {
    Caption,
    Speaker,
    All,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dialog {
    Transcript,
    Colours,
    Timing,
    Export,
    Credits,
    Shortcuts,
}

/// The three things that can be exported.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ExportAs {
    Video,
    Captions,
    Transcript,
}

/// What the panel on the right shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Caption,
    People,
    Style,
}

pub enum Picked {
    Video(PathBuf),
    Transcript(PathBuf),
    Font(PathBuf),
    Export(export::Kind, PathBuf),
    Words(transcript::Form, PathBuf),
}

/// The boxes for finding and replacing words.
#[derive(Default)]
pub struct Find {
    pub what: String,
    pub with: String,
    /// Put the cursor in the first box on the next frame.
    pub focus: bool,
}

pub struct App {
    pub ctx: egui::Context,
    pub info: Option<VideoInfo>,
    pub doc: Doc,
    pub history: History,
    pub font: Font,
    pub font_note: Option<String>,
    font_choice: Option<PathBuf>,

    /// Playhead, in seconds.
    pub t: f64,
    pub player: Option<Player>,
    /// Play this caption over and over.
    pub looping: Option<u64>,
    scrubber: Option<Scrubber>,
    pub picture: Option<TextureHandle>,
    pub wave: Option<media::Wave>,
    pub speed: f64,
    pub volume: f32,

    pub selected: Option<u64>,
    /// Several captions chosen together. Only counts while `selected` is one of them.
    pub group: BTreeSet<u64>,
    pub reveal: bool,
    /// Put the cursor in the selected caption's text box on the next frame.
    pub edit_text: bool,
    pub scope: Scope,
    pub dialog: Option<Dialog>,
    pub tab: Tab,
    pub settings: Settings,
    pub settings_file: PathBuf,
    settings_saved: Settings,
    /// Recent videos that still exist.
    pub recent: Vec<PathBuf>,
    pub find: Option<Find>,
    pub fonts: ui::font_list::FontList,
    pub export_as: ExportAs,
    /// Where each visible row of the caption list was last drawn.
    pub rows: Vec<(u64, egui::Rect)>,
    pub draft: String,
    pub parsed: Parsed,
    pub tap: Option<Tap>,
    /// The "Hold here" button is down.
    pub holding: bool,
    pub whisper_model: Model,
    pub retime_all: bool,
    pub language: &'static str,
    /// The current listening job writes new captions instead of timing old ones.
    pub writing: bool,
    pub listener: Option<Listener>,
    pub job: Option<Job>,
    /// The graphics cards that can make H.264, and 10-bit H.265.
    pub cards: Arc<OnceLock<[Option<export::Card>; 2]>>,
    message: String,
    message_at: Option<Instant>,
    /// Set when the AI prompt was copied.
    pub copied: bool,
    /// What is saved, when saving was last tried, and why it failed.
    saved: Doc,
    save_tried: Instant,
    pub unsaved: Option<String>,
    pub error: Option<String>,
    pub show_licences: bool,

    placed: (Doc, Arc<Vec<crate::layout::Placed>>),
    pub masks: HashMap<ui::preview::MaskKey, ui::preview::Masks>,
    pub drag: Option<ui::preview::Drag>,
    /// Where the video is on screen.
    pub stage: egui::Rect,
    pub timeline: ui::timeline::Timeline,
    picks: (Sender<Picked>, Receiver<Picked>),
    picking: Arc<std::sync::atomic::AtomicBool>,
}

/// How long a message stays in the top bar.
const MESSAGE: Duration = Duration::from_secs(8);
/// How often work in progress is saved, and a failed save is tried again.
const SAVE: Duration = Duration::from_secs(2);

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        App::with_settings(ctx, Settings::file())
    }

    pub fn with_settings(ctx: &egui::Context, settings_file: PathBuf) -> App {
        let settings = Settings::load(&settings_file);
        ui::fonts(ctx);
        ui::theme(ctx, settings.light);
        let (font, font_note) = Font::resolve(None);
        let mut app = App {
            ctx: ctx.clone(),
            info: None,
            doc: Doc::default(),
            history: History::default(),
            font,
            font_note,
            font_choice: None,
            t: 0.0,
            player: None,
            looping: None,
            scrubber: None,
            picture: None,
            wave: None,
            speed: 1.0,
            volume: settings.volume.unwrap_or(0.8).clamp(0.0, 1.0),
            selected: None,
            group: BTreeSet::new(),
            reveal: false,
            edit_text: false,
            scope: Scope::Caption,
            dialog: None,
            tab: Tab::Caption,
            recent: settings.recent.iter().filter(|p| p.is_file()).cloned().collect(),
            settings_saved: settings.clone(),
            settings,
            settings_file,
            find: None,
            fonts: Default::default(),
            export_as: ExportAs::Video,
            rows: Vec::new(),
            draft: String::new(),
            parsed: Parsed::default(),
            tap: None,
            holding: false,
            whisper_model: Model::Small,
            retime_all: false,
            language: "auto",
            writing: false,
            listener: None,
            job: None,
            cards: Arc::default(),
            message: String::new(),
            message_at: None,
            copied: false,
            saved: Doc::default(),
            save_tried: Instant::now(),
            unsaved: None,
            error: None,
            show_licences: false,
            placed: Default::default(),
            masks: HashMap::new(),
            drag: None,
            stage: egui::Rect::ZERO,
            timeline: Default::default(),
            picks: channel(),
            picking: Arc::default(),
        };
        if !tools::available("ffmpeg") || !tools::available("ffprobe") {
            app.error = Some(if cfg!(windows) {
                "CUE cannot find its other files. If you opened it from inside the zip, close it, right-click the zip, \
                 choose Extract All, and open CUE from the new folder. Otherwise, keep CUE.exe and the \"tools\" folder together."
                    .into()
            } else {
                "ffmpeg was not found. Install it, or keep ffmpeg and ffprobe in the same folder as CUE.".into()
            });
        }
        app
    }

    /// Switches between the dark and light theme and remembers the choice.
    pub fn set_light(&mut self, light: bool) {
        self.settings.light = light;
        ui::theme(&self.ctx, light);
        self.keep_settings();
    }

    /// Remembers the volume and the place in the video, for next time.
    fn keep_place(&mut self) {
        self.settings.volume = Some(self.volume);
        if let Some(info) = &self.info {
            self.settings.remember_place(&info.path, self.t);
        }
        self.keep_settings();
    }

    fn keep_settings(&mut self) {
        if self.settings != self.settings_saved {
            self.settings.save(&self.settings_file);
            self.settings_saved = self.settings.clone();
        }
    }

    /// Shows a message in the top bar for a while.
    pub fn say(&mut self, text: impl Into<String>) {
        self.message = text.into();
        self.message_at = Some(Instant::now());
        self.ctx.request_repaint_after(MESSAGE);
    }
    /// The message, or the name of the video when there is nothing to say.
    pub fn message(&self) -> String {
        if self.message_at.is_some_and(|t| t.elapsed() < MESSAGE) {
            return self.message.clone();
        }
        self.info.as_ref().map_or(String::new(), |i| i.path.file_name().unwrap_or_default().to_string_lossy().into_owned())
    }

    /// A long job is running that the project must not change under.
    pub fn locked(&self) -> bool {
        self.exporting() || self.listener.is_some()
    }

    // ---- files -------------------------------------------------------------

    pub fn open_path(&mut self, p: &Path) {
        if self.locked() {
            return;
        }
        let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        match ext.as_str() {
            "txt" | "srt" | "vtt" | "md" => self.open_transcript(p),
            "ttf" | "otf" | "ttc" | "otc" => self.doc.style.font = Some(tools::absolute(p)),
            "json" => {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                match name.strip_suffix(".cue.json") {
                    Some(v) => self.open_video(&p.with_file_name(v)),
                    None => self.error = Some("That is not a CUE project file.".into()),
                }
            }
            _ => self.open_video(p),
        }
    }

    pub fn open_video(&mut self, p: &Path) {
        let info = match media::probe(p) {
            Ok(i) => i,
            Err(e) => return self.error = Some(e),
        };
        self.finish_edit();
        self.save(true);
        self.stop();
        self.keep_place();
        self.tap = None;
        self.listener = None;
        self.selected = None;
        self.group.clear();
        self.find = None;
        self.picture = None;
        self.t = 0.0;
        let style = self.settings.style(info.width, info.height).clone().unwrap_or(Style::for_frame(info.width, info.height));
        // Captions already loaded before any video belong to this one.
        let carry = self.info.is_none() && !self.doc.captions.is_empty();
        if self.info.is_some() {
            self.draft.clear();
            self.parsed = Parsed::default();
        }
        self.writing = false;
        self.unsaved = None;
        // The newer of the two places it may have been saved in.
        let when = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let project = [model::project_path(&info.path), model::spare_path(&info.path)]
            .into_iter()
            .filter(|p| p.is_file())
            .max_by_key(when);
        self.saved = Doc::default();
        self.doc = if let Some(project) = project {
            let doc = model::load(&project).unwrap_or_else(|e| {
                let mut backup = project.as_os_str().to_os_string();
                backup.push(".bak");
                let _ = std::fs::copy(&project, &backup);
                self.error = Some(format!(
                    "The saved captions for this video could not be read ({e}). A copy was kept, ending in .bak: {}",
                    Path::new(&backup).display()
                ));
                Doc { style: style.clone(), ..Default::default() }
            });
            self.saved = doc.clone();
            doc
        } else if carry {
            Doc { style, ..std::mem::take(&mut self.doc) }
        } else {
            Doc { style, ..Default::default() }
        };
        self.history.reset(&self.doc);
        self.settings.remember_video(&info.path);
        self.keep_settings();
        let ctx = self.ctx.clone();
        self.scrubber = Some(Scrubber::new(&info, move || ctx.request_repaint()));
        let ctx = self.ctx.clone();
        self.wave = media::Wave::start(&info, move || ctx.request_repaint());
        let place = self.settings.place(&info.path, info.duration);
        self.timeline = Default::default();
        let title = format!("{}  {}x{}  {}", info.path.file_name().unwrap_or_default().to_string_lossy(), info.width, info.height, ui::clock(info.duration));
        self.say(title);
        self.info = Some(info);
        self.placed = Default::default();
        self.seek(place);
        if self.doc.captions.is_empty() {
            self.dialog = Some(Dialog::Transcript);
        }
    }

    pub fn open_transcript(&mut self, p: &Path) {
        if self.locked() {
            return;
        }
        match std::fs::read(p) {
            Ok(b) => {
                self.end_tap();
                self.copied = false;
                self.draft = decode(&b);
                self.parsed = transcript::parse(&self.draft);
                self.dialog = Some(Dialog::Transcript);
            }
            Err(e) => self.error = Some(format!("Could not read {}: {e}", p.display())),
        }
    }

    pub fn use_draft(&mut self) {
        self.tap = None;
        transcript::apply(&self.parsed, &mut self.doc);
        // Drop people left over from a previous transcript.
        let mut keep = Vec::new();
        for i in 0..self.doc.speakers.len() {
            if self.doc.captions.iter().any(|c| c.speaker == i) {
                keep.push(i);
            }
        }
        for c in &mut self.doc.captions {
            c.speaker = keep.iter().position(|&k| k == c.speaker).unwrap();
        }
        self.doc.speakers = keep.iter().map(|&k| self.doc.speakers[k].clone()).collect();
        // Remembered colours first, then fresh ones for everybody else.
        let known: Vec<Option<[u8; 3]>> =
            self.doc.speakers.iter().map(|s| self.settings.colour_of(&s.name)).collect();
        let mut used: Vec<[u8; 3]> = known.iter().flatten().copied().collect();
        for (s, k) in self.doc.speakers.iter_mut().zip(known) {
            s.color = k.unwrap_or_else(|| {
                let free = model::free_colour(&used).unwrap_or(s.color);
                used.push(free);
                free
            });
        }
        self.selected = self.doc.captions.first().map(|c| c.id);
        self.dialog = Some(Dialog::Colours);
    }

    /// Opens a file window without freezing the app.
    pub fn pick(&self, what: impl FnOnce(rfd::FileDialog) -> Option<Picked> + Send + 'static) {
        use std::sync::atomic::Ordering;
        if self.picking.swap(true, Ordering::Relaxed) {
            return;
        }
        let mut d = rfd::FileDialog::new();
        if let Some(dir) = self.info.as_ref().and_then(|i| i.path.parent()) {
            d = d.set_directory(dir);
        }
        let (tx, ctx, busy) = (self.picks.0.clone(), self.ctx.clone(), self.picking.clone());
        std::thread::spawn(move || {
            if let Some(p) = what(d) {
                let _ = tx.send(p);
            }
            busy.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

    pub fn pick_video(&self) {
        self.pick(|d| {
            d.add_filter("Video", &["mp4", "mov", "mkv", "avi", "webm", "m4v", "mts", "wmv"])
                .add_filter("All files", &["*"])
                .pick_file()
                .map(Picked::Video)
        });
    }
    pub fn pick_transcript(&self) {
        self.pick(|d| {
            d.add_filter("Transcript", &["txt", "srt", "vtt", "md"])
                .add_filter("All files", &["*"])
                .pick_file()
                .map(Picked::Transcript)
        });
    }
    pub fn pick_font(&self) {
        self.pick(|d| d.add_filter("Font", &["ttf", "otf", "ttc", "otc"]).pick_file().map(Picked::Font));
    }
    /// Remembers the font for next time, unless it came with CUE.
    pub fn close_fonts(&mut self) {
        self.fonts.open = false;
        if let Some(font) = self.doc.style.font.clone().filter(|_| self.font_note.is_none()) {
            if !crate::font::INCLUDED.iter().any(|i| Path::new(i.1) == font) {
                let title = |f: &crate::fonts::Family| f.faces.iter().position(|x| x.font == font).map(|i| f.title(i));
                let name = self.fonts.family(&font).and_then(title).unwrap_or(self.font.family.clone());
                self.settings.remember_font(name, font);
                self.keep_settings();
            }
        }
    }

    pub fn pick_words(&self, form: transcript::Form) {
        let Some(info) = &self.info else { return };
        let stem = info.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let ext = form.extension();
        let name = if ext == "txt" { format!("{stem} transcript.txt") } else { format!("{stem}.{ext}") };
        self.pick(move |d| {
            let p = d.add_filter("Transcript", &[ext]).set_file_name(name).save_file()?;
            Some(Picked::Words(form, with_extension(p, ext)))
        });
    }

    pub fn export_words(&mut self, form: transcript::Form, path: &Path) {
        self.finish_edit();
        let text = transcript::write(&self.doc, form, !self.settings.hide_names);
        match std::fs::write(path, text) {
            Ok(()) => {
                self.dialog = None;
                self.say(format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()));
            }
            Err(e) => self.error = Some(format!("Could not save {}: {e}", path.display())),
        }
    }

    pub fn pick_export(&self, kind: export::Kind) {
        let Some(info) = &self.info else { return };
        let suggested = kind.suggested_path(&info.path);
        self.pick(move |d| {
            let name = suggested.file_name()?.to_string_lossy().into_owned();
            let p = d.add_filter("Video", &[kind.extension()]).set_file_name(name).save_file()?;
            Some(Picked::Export(kind, with_extension(p, kind.extension())))
        });
    }

    pub fn start_export(&mut self, kind: export::Kind, path: &Path) {
        self.stop();
        self.finish_edit();
        if let Some(info) = &self.info {
            let ctx = self.ctx.clone();
            self.job = Some(export::start(&self.doc, &self.font, info, kind, path, move || ctx.request_repaint()));
            self.dialog = Some(Dialog::Export);
        }
    }

    pub fn exporting(&self) -> bool {
        self.job.as_ref().is_some_and(|j| matches!(j.state(), State::Running(_)))
    }

    /// Finds out once, in the background, which graphics card can export.
    pub fn find_cards(&self) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let (cell, ctx) = (self.cards.clone(), self.ctx.clone());
        ONCE.call_once(|| {
            std::thread::spawn(move || {
                let _ = cell.set([export::Format::H264, export::Format::H265].map(export::Card::find));
                ctx.request_repaint();
            });
        });
    }

    // ---- playback ----------------------------------------------------------

    pub fn duration(&self) -> f64 {
        self.info.as_ref().map_or(0.0, |i| i.duration)
    }

    pub fn seek(&mut self, t: f64) {
        self.t = t.clamp(0.0, self.duration());
        if self.player.is_some() {
            self.play();
        } else if let Some(s) = &self.scrubber {
            s.request(self.t);
        }
    }

    pub fn play(&mut self) {
        let Some(info) = &self.info else { return };
        if self.t >= info.duration - 0.05 {
            self.t = 0.0;
        }
        self.player = None; // stop the old sound before starting the new
        match Player::start(info, self.t, self.speed, self.volume) {
            Ok(p) => self.player = Some(p),
            Err(e) => self.error = Some(e),
        }
    }

    pub fn stop(&mut self) {
        self.looping = None;
        if self.player.take().is_some() {
            if let Some(s) = &self.scrubber {
                s.request(self.t);
            }
        }
    }

    pub fn toggle_play(&mut self) {
        if self.player.is_some() {
            self.stop();
        } else {
            self.play();
        }
    }

    /// Plays the selected caption over and over, or stops doing so.
    pub fn toggle_loop(&mut self) {
        if self.looping.is_some() {
            return self.stop();
        }
        let Some((id, start, _)) = self.selected.and_then(|id| self.caption(id)?.span().map(|(a, b)| (id, a, b))) else { return };
        self.stop();
        self.t = start;
        self.play();
        self.looping = Some(id);
    }

    fn show_frame(&mut self, f: Frame) {
        let img = egui::ColorImage::from_rgba_unmultiplied([f.w, f.h], &f.rgba);
        match &mut self.picture {
            Some(t) if t.resolution() == [f.w, f.h] => t.set(img, egui::TextureOptions::LINEAR),
            p => *p = Some(self.ctx.load_texture("picture", img, egui::TextureOptions::LINEAR)),
        }
    }

    // ---- captions ----------------------------------------------------------

    pub fn caption(&self, id: u64) -> Option<&Caption> {
        self.doc.captions.iter().find(|c| c.id == id)
    }
    pub fn caption_mut(&mut self, id: u64) -> Option<&mut Caption> {
        self.doc.captions.iter_mut().find(|c| c.id == id)
    }

    /// Where every caption goes. Worked out again only when something changed.
    pub fn layout(&mut self) -> Arc<Vec<crate::layout::Placed>> {
        if let Some(i) = self.info.as_ref().filter(|_| self.placed.0 != self.doc) {
            let placed = crate::layout::place(&self.doc, &self.font, i.width, i.height);
            self.placed = (self.doc.clone(), Arc::new(placed));
        }
        self.placed.1.clone()
    }

    /// Selects a caption and starts typing in it.
    pub fn edit(&mut self, id: u64) {
        self.stop();
        let showing = self.caption(id).and_then(|c| c.span()).is_some_and(|(a, b)| a <= self.t && self.t < b);
        self.select(id, !showing);
        self.edit_text = true;
        self.tab = Tab::Caption;
    }

    pub fn select(&mut self, id: u64, go: bool) {
        self.selected = Some(id);
        if go {
            if let Some(t) = self.caption(id).and_then(|c| c.start) {
                // Land after the pop-in, where the caption is fully visible.
                let settle = (self.doc.style.grow_ms + self.doc.style.settle_ms) as f64 / 1000.0 + 0.01;
                self.seek(if self.player.is_some() { t } else { t + settle });
            }
        }
    }

    pub fn add_caption(&mut self) {
        if self.doc.speakers.is_empty() {
            self.doc.speaker_index("Speaker 1");
        }
        let speaker = self.selected.and_then(|id| self.caption(id)).map_or(0, |c| c.speaker);
        let id = self.doc.next_id();
        let start = self.t.min((self.duration() - 0.3).max(0.0));
        // Keep the list in time order where the neighbours have times.
        let at = self.doc.captions.iter().rposition(|c| c.start.is_some_and(|s| s <= start)).map_or(0, |i| i + 1);
        self.doc.captions.insert(at, Caption {
            id,
            speaker,
            text: "new caption".into(),
            start: Some(start),
            end: Some((start + 1.0).min(self.duration().max(start + 0.2))),
            pos: None,
            scale: None,
            check: false,
        });
        self.selected = Some(id);
        self.reveal = true;
    }

    /// Every chosen caption, in the order of the list.
    pub fn chosen(&self) -> Vec<u64> {
        let Some(one) = self.selected else { return Vec::new() };
        if !self.group.contains(&one) {
            return vec![one];
        }
        self.doc.captions.iter().map(|c| c.id).filter(|id| self.group.contains(id)).collect()
    }

    /// A click on a caption: Shift chooses everything up to it, Ctrl adds or
    /// removes it. Returns false for an ordinary click, which is left to do.
    pub fn choose(&mut self, id: u64, keys: Modifiers) -> bool {
        let old = self.selected.filter(|s| self.caption(*s).is_some());
        let (Some(old), true) = (old, keys.shift || keys.command) else {
            self.group.clear();
            return false;
        };
        self.group = self.chosen().into_iter().collect();
        if keys.shift {
            let at = |id| self.doc.captions.iter().position(|c| c.id == id).unwrap_or(0);
            let (a, b) = (at(old).min(at(id)), at(old).max(at(id)));
            self.group = self.doc.captions[a..=b].iter().map(|c| c.id).collect();
        } else if !self.group.insert(id) {
            self.group.remove(&id);
            if id == old {
                self.selected = self.group.first().copied();
            }
        } else {
            self.selected = Some(id);
        }
        true
    }

    pub fn choose_all(&mut self) {
        self.group = self.doc.captions.iter().map(|c| c.id).collect();
        self.selected = self.selected.or(self.group.first().copied());
    }

    pub fn delete_selected(&mut self) {
        let gone = self.chosen();
        let Some(i) = self.doc.captions.iter().position(|c| gone.contains(&c.id)) else { return };
        self.doc.captions.retain(|c| !gone.contains(&c.id));
        self.selected = self.doc.captions.get(i).or(self.doc.captions.last()).map(|c| c.id);
        self.group.clear();
    }

    /// Where the selected caption can be cut in two at the playhead: its place
    /// in the list and the number of words that stay in the first half.
    pub fn split_point(&self) -> Option<(usize, usize)> {
        let i = self.doc.captions.iter().position(|c| Some(c.id) == self.selected)?;
        let c = &self.doc.captions[i];
        let (a, b) = c.span().filter(|(a, b)| self.t > a + 0.05 && self.t < b - 0.05)?;
        let words: Vec<usize> = c.text.split_whitespace().map(|w| w.chars().count() + 1).collect();
        let (all, part) = (words.iter().sum::<usize>() as f64, (self.t - a) / (b - a));
        let off = |n: usize| (words[..n].iter().sum::<usize>() as f64 / all - part).abs();
        let n = (1..words.len()).min_by(|&x, &y| off(x).total_cmp(&off(y)))?;
        Some((i, n))
    }

    pub fn split(&mut self) {
        let Some((i, n)) = self.split_point() else { return };
        let (id, t) = (self.doc.next_id(), self.t);
        let c = &mut self.doc.captions[i];
        let words: Vec<&str> = c.text.split_whitespace().collect();
        let (first, second) = (words[..n].join(" "), words[n..].join(" "));
        let new = Caption { id, text: second, start: Some(t), ..c.clone() };
        (c.text, c.end) = (first, Some(t));
        self.doc.captions.insert(i + 1, new);
        self.group.clear();
    }

    pub fn can_merge(&self) -> bool {
        self.selected.is_some() && self.doc.captions.last().map(|c| c.id) != self.selected
    }

    /// Joins the selected caption and the one after it.
    pub fn merge(&mut self) {
        let Some(i) = self.doc.captions.iter().position(|c| Some(c.id) == self.selected) else { return };
        if i + 1 >= self.doc.captions.len() {
            return;
        }
        let next = self.doc.captions.remove(i + 1);
        let c = &mut self.doc.captions[i];
        c.text = format!("{} {}", c.text.trim(), next.text.trim()).trim().to_string();
        c.end = match (c.end, next.end) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        c.start = c.start.or(next.start);
        c.check |= next.check;
        self.group.clear();
    }

    /// Goes to the next caption that has these words.
    pub fn find_next(&mut self) {
        let Some(f) = &self.find else { return };
        let at = self.doc.captions.iter().position(|c| Some(c.id) == self.selected).map_or(0, |i| i + 1);
        let n = self.doc.captions.len();
        let hit = (0..n).map(|k| &self.doc.captions[(at + k) % n]).find(|c| replace(&c.text, &f.what, "").1 > 0);
        if let Some(id) = hit.map(|c| c.id) {
            self.group.clear();
            self.select(id, true);
            self.reveal = true;
        }
    }

    /// How many times the words are there.
    pub fn found(&self) -> usize {
        self.find.as_ref().map_or(0, |f| self.doc.captions.iter().map(|c| replace(&c.text, &f.what, "").1).sum())
    }

    pub fn replace_all(&mut self) {
        let Some(f) = &self.find else { return };
        let mut n = 0;
        for c in &mut self.doc.captions {
            let (text, k) = replace(&c.text, &f.what, &f.with);
            if k > 0 {
                c.text = text;
                n += k;
            }
        }
        self.say(if n == 1 { "1 change made.".to_string() } else { format!("{n} changes made.") });
    }

    pub fn set_edge(&mut self, start: bool) {
        let t = self.t;
        let Some(c) = self.selected.and_then(|id| self.caption_mut(id)) else { return };
        let guess = transcript::guess_duration(&c.text);
        if start {
            c.start = Some(t);
            if c.end.is_none_or(|e| e <= t + 0.05) {
                c.end = Some(t + guess);
            }
        } else {
            c.end = Some(t.max(0.1));
            if c.start.is_none_or(|s| s >= t - 0.05) {
                c.start = Some((t - guess).max(0.0));
            }
        }
        c.check = false;
    }

    pub fn start_tap(&mut self, all: bool) {
        let tap = Tap::new(&self.doc, all);
        let Some(first) = tap.current() else {
            self.say("Every line already has a time.");
            return;
        };
        // Begin just before where the previous line ends.
        let i = self.doc.captions.iter().position(|c| c.id == first).unwrap_or(0);
        let from = self.doc.captions[..i].iter().rev().find_map(|c| c.end).filter(|_| !all).unwrap_or(0.0);
        self.tap = Some(tap);
        self.selected = Some(first);
        self.reveal = true;
        self.dialog = None;
        self.stop();
        self.t = (from - 1.0).max(0.0);
        self.seek(self.t);
        self.message_at = None;
        self.holding = false;
    }

    pub fn end_tap(&mut self) {
        if let Some(t) = self.tap.take() {
            self.stop();
            self.say(format!("{} of {} lines timed.", t.done, t.queue.len()));
        }
    }

    pub fn start_whisper(&mut self, writing: bool) {
        self.stop();
        self.writing = writing;
        let task = if writing { Task::Write } else { Task::Time { doc: self.doc.clone(), all: self.retime_all } };
        if let Some(info) = &self.info {
            let ctx = self.ctx.clone();
            self.listener = Some(timing::listen(info, self.whisper_model, self.language, task, move || ctx.request_repaint()));
            self.dialog = Some(Dialog::Timing);
        }
    }

    fn after_writing_stopped(&mut self) {
        if std::mem::take(&mut self.writing) {
            self.dialog = Some(Dialog::Transcript);
        }
    }

    /// Makes captions from what Whisper heard. Everything starts with the first
    /// person, because Whisper cannot tell voices apart.
    pub fn write_captions(&mut self, words: &[timing::Word], language: &str) {
        let phrases = timing::phrases(words);
        if phrases.is_empty() {
            self.error = Some("No speech was heard in this video.".into());
            return self.after_writing_stopped();
        }
        if self.doc.speakers.is_empty() {
            self.doc.speaker_index("Speaker 1");
        }
        let max = self.duration();
        self.doc.captions = phrases
            .into_iter()
            .enumerate()
            .map(|(i, (text, start, end))| Caption {
                id: i as u64 + 1,
                speaker: 0,
                text,
                start: Some(start),
                end: Some(end.min(max).max(start + 0.05)),
                pos: None,
                scale: None,
                check: false,
            })
            .collect();
        self.selected = Some(1);
        self.reveal = true;
        let name = timing::LANGUAGES.iter().find(|l| l.0 == language).map_or(language, |l| l.1);
        self.say(format!("{} captions written. Language: {name}.", self.doc.captions.len()));
        self.dialog = Some(Dialog::Colours);
    }

    /// Gives the selected caption to a person and moves on to the next one.
    pub fn assign(&mut self, speaker: usize) {
        let Some(i) = self.selected.and_then(|id| self.doc.captions.iter().position(|c| c.id == id)) else { return };
        if speaker >= self.doc.speakers.len() {
            return;
        }
        let all = self.chosen();
        for c in self.doc.captions.iter_mut().filter(|c| all.contains(&c.id)) {
            c.speaker = speaker;
        }
        if all.len() > 1 {
            return;
        }
        if let Some(next) = self.doc.captions.get(i + 1).map(|c| c.id) {
            self.select(next, true);
            self.reveal = true;
        }
    }

    /// Adds a person under a name that is not taken yet.
    pub fn add_person(&mut self) {
        let taken = |n: &String| self.doc.speakers.iter().any(|s| s.name.trim().to_lowercase() == n.to_lowercase());
        let name = (1..).map(|n| format!("Speaker {n}")).find(|n| !taken(n)).unwrap();
        self.doc.speaker_index(&name);
    }

    /// Friends from earlier videos who are not in this one.
    pub fn absent_friends(&self) -> Vec<settings::Friend> {
        let here = |f: &settings::Friend| self.doc.speakers.iter().any(|s| s.name.trim().to_lowercase() == f.name.to_lowercase());
        self.settings.friends.iter().filter(|f| !here(f)).take(6).cloned().collect()
    }

    /// Adds a friend, in place of the first person who has no real name yet.
    pub fn add_friend(&mut self, f: &settings::Friend) {
        let i = match self.doc.speakers.iter().position(|s| settings::made_up(&s.name)) {
            Some(i) => i,
            None => self.doc.speaker_index(&f.name),
        };
        self.doc.speakers[i].name = f.name.clone();
        self.doc.speakers[i].color = f.color;
    }

    /// Removes a person who has no captions.
    pub fn remove_speaker(&mut self, k: usize) {
        if self.doc.captions.iter().any(|c| c.speaker == k) {
            return;
        }
        self.doc.speakers.remove(k);
        for c in &mut self.doc.captions {
            c.speaker -= (c.speaker > k) as usize;
        }
    }

    // ---- history and saving --------------------------------------------------

    fn finish_edit(&mut self) {
        let look = self.history.current().style.clone();
        if !self.history.commit(&self.doc) {
            return;
        }
        for s in &self.doc.speakers {
            self.settings.remember_friend(&s.name, s.color);
        }
        if let (true, Some(i)) = (self.doc.style != look, &self.info) {
            *self.settings.style(i.width, i.height) = Some(self.doc.style.clone());
        }
        self.keep_settings();
        self.save(true);
    }

    /// Saves the project if it changed. Unless it is urgent, or the last try
    /// failed, this waits a little, so typing is not saved letter by letter.
    fn save(&mut self, now: bool) {
        let Some(info) = &self.info else { return };
        if !now && self.save_tried.elapsed() < SAVE {
            return;
        }
        self.save_tried = Instant::now();
        if self.doc == self.saved && self.unsaved.is_none() {
            return;
        }
        let (beside, spare) = (model::project_path(&info.path), model::spare_path(&info.path));
        if self.doc.captions.is_empty() && !beside.is_file() && !spare.is_file() {
            return;
        }
        let result = model::save(&self.doc, &beside).or_else(|e| {
            std::fs::create_dir_all(spare.parent().unwrap()).map_err(|_| e.clone())?;
            model::save(&self.doc, &spare).map_err(|_| e)
        });
        match result {
            Ok(()) => {
                self.saved = self.doc.clone();
                self.unsaved = None;
            }
            Err(e) => {
                self.unsaved = Some(e);
                self.ctx.request_repaint_after(SAVE);
            }
        }
    }

    pub fn undo(&mut self, redo: bool) {
        let changed = if redo { self.history.redo(&mut self.doc) } else { self.history.undo(&mut self.doc) };
        if changed {
            self.tap = None;
            self.looping = None;
            self.save(true);
        }
    }

    // ---- every frame -----------------------------------------------------------

    fn background(&mut self) {
        while let Ok(p) = self.picks.1.try_recv() {
            match p {
                Picked::Video(p) => self.open_path(&p),
                Picked::Transcript(p) => self.open_transcript(&p),
                _ if self.locked() => {}
                Picked::Font(p) => self.doc.style.font = Some(p),
                Picked::Export(k, p) => self.start_export(k, &p),
                Picked::Words(f, p) => self.export_words(f, &p),
            }
        }
        let dropped: Vec<PathBuf> =
            self.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !self.locked() {
            // Video first, so a transcript dropped with it is not overwritten.
            let (text, video): (Vec<_>, Vec<_>) = dropped.into_iter().partition(|p| {
                p.extension().is_some_and(|e| ["txt", "srt", "vtt", "md"].contains(&e.to_string_lossy().to_lowercase().as_str()))
            });
            for p in video.iter().chain(&text) {
                self.open_path(p);
            }
        }
        if self.font_choice != self.doc.style.font {
            self.font_choice = self.doc.style.font.clone();
            (self.font, self.font_note) = Font::resolve(self.font_choice.as_deref());
            self.masks.clear();
            self.placed = Default::default();
        }
        if let Some(mut p) = self.player.take() {
            self.t = p.time();
            let frame = p.frame(self.t);
            let end = self.looping.and_then(|id| self.caption(id)?.span());
            if self.looping.is_some() && end.is_none_or(|(_, b)| self.t >= b || p.finished()) {
                // Once more from the start of the caption, wherever that is now.
                let id = self.looping.take();
                if let Some((a, _)) = end {
                    drop(p);
                    self.t = a;
                    self.play();
                    self.looping = id;
                }
            } else if !p.finished() {
                self.player = Some(p);
                self.ctx.request_repaint();
            }
            if let Some(f) = frame {
                self.show_frame(f);
            }
        } else {
            let last = self.scrubber.as_ref().and_then(|s| s.frames.try_iter().last());
            if let Some(f) = last {
                self.show_frame(f);
            }
        }
        let status = self.listener.as_ref().map(|l| l.status.lock().unwrap().clone());
        match status {
            Some(Status::Heard(words, language)) => {
                self.listener = None;
                self.write_captions(&words, &language);
            }
            Some(Status::Timed(doc, o)) => {
                self.listener = None;
                self.doc.captions = doc.captions;
                self.say(if o.unsure == 0 {
                    format!("{} lines timed.", o.timed)
                } else {
                    format!("{} lines timed. {} were unclear and still need a time.", o.timed, o.unsure)
                });
                self.dialog = (o.unsure > 0).then_some(Dialog::Timing);
            }
            Some(Status::Failed(e)) => {
                self.listener = None;
                self.after_writing_stopped();
                self.error = Some(e);
            }
            Some(Status::Cancelled) => {
                self.listener = None;
                self.after_writing_stopped();
            }
            _ => {}
        }
        // The window that shows a job cannot be replaced while it runs.
        if self.listener.is_some() {
            self.dialog = Some(Dialog::Timing);
        }
    }

    fn keys(&mut self) {
        let free = self.error.is_none() && self.tap.is_none() && self.listener.is_none() && !self.exporting();
        if free && self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1)) {
            match self.dialog {
                None => {
                    self.stop();
                    self.dialog = Some(Dialog::Shortcuts);
                }
                Some(Dialog::Shortcuts) => self.dialog = None,
                _ => {}
            }
        }
        if self.info.is_none() {
            return;
        }
        if free && self.dialog.is_none() && self.ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.find.get_or_insert_default().focus = true;
        }
        // Open menus use the keys themselves.
        if self.ctx.text_edit_focused() || egui::Popup::is_any_open(&self.ctx) {
            return;
        }
        // Take Space out of the input first, or it would also press a focused button.
        let mut space = Vec::new();
        self.ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Key { key: Key::Space, pressed, repeat, .. } => {
                    if !repeat {
                        space.push(*pressed);
                    }
                    false
                }
                _ => true,
            });
        });
        if self.dialog.is_some() || self.error.is_some() {
            return;
        }
        let hit = |k| self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if self.tap.is_some() {
            let (esc, back, p) = (hit(Key::Escape), hit(Key::Backspace), hit(Key::P));
            for down in space {
                self.tap_key(down);
            }
            if back {
                self.tap_back();
            }
            if p {
                self.toggle_play();
            }
            if esc {
                self.end_tap();
            }
            return;
        }
        let (del, i, o) = (hit(Key::Delete), hit(Key::I), hit(Key::O));
        let (split, merge, again) = (hit(Key::S), hit(Key::M), hit(Key::L));
        let esc = hit(Key::Escape);
        let enter = self.selected.filter(|_| hit(Key::Enter));
        // With Shift first, because the plain keys would match those too.
        let far = |k| self.ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, k));
        let (back, ahead) = (far(Key::ArrowLeft), far(Key::ArrowRight));
        let (left, right) = (hit(Key::ArrowLeft), hit(Key::ArrowRight));
        let (up, down) = (hit(Key::ArrowUp), hit(Key::ArrowDown));
        let cmd = |m: Modifiers, k| self.ctx.input_mut(|i| i.consume_key(m, k));
        let redo = cmd(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || cmd(Modifiers::COMMAND, Key::Y);
        let undo = cmd(Modifiers::COMMAND, Key::Z);
        let all = cmd(Modifiers::COMMAND, Key::A);
        const DIGITS: [Key; 9] =
            [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        if let Some(k) = DIGITS.into_iter().position(hit) {
            self.assign(k);
        }
        if space.contains(&true) {
            self.toggle_play();
        }
        if let Some(id) = enter {
            self.edit(id);
        }
        if del {
            self.delete_selected();
        }
        if i || o {
            self.set_edge(i);
        }
        if split {
            self.split();
        }
        if merge {
            self.merge();
        }
        if again {
            self.toggle_loop();
        }
        if all {
            self.choose_all();
        }
        if esc {
            self.group.clear();
            self.find = None;
            self.close_fonts();
        }
        if left || right {
            let step = self.info.as_ref().map_or(0.033, |i| 1.0 / i.fps);
            self.seek(self.t + if right { step } else { -step });
        }
        if back || ahead {
            self.seek(self.t + if ahead { 1.0 } else { -1.0 });
        }
        if up || down {
            let n = self.doc.captions.len();
            let at = self.selected.and_then(|id| self.doc.captions.iter().position(|c| c.id == id));
            let to = match at {
                Some(k) if down => (k + 1).min(n.saturating_sub(1)),
                Some(k) => k.saturating_sub(1),
                None => 0,
            };
            self.group.clear();
            if let Some(id) = self.doc.captions.get(to).map(|c| c.id) {
                self.select(id, true);
                self.reveal = true;
            }
        }
        if undo || redo {
            self.undo(redo);
        }
    }

    pub fn tap_key(&mut self, down: bool) {
        // A line that is being held ends where the video stopped.
        let held = self.tap.as_ref().is_some_and(|t| t.pressed.is_some());
        if self.player.is_none() && !(held && !down) {
            if down {
                self.play(); // the first press only starts the video
            }
            return;
        }
        let Some(tap) = &mut self.tap else { return };
        if down {
            tap.press(self.t);
        } else {
            tap.release(self.t, self.speed, &mut self.doc);
        }
        self.selected = tap.current().or(self.selected);
        self.reveal = true;
        if tap.current().is_none() {
            self.end_tap();
        }
    }

    pub fn tap_back(&mut self) {
        if let Some(tap) = &mut self.tap {
            if let Some(t) = tap.back(&mut self.doc) {
                self.selected = tap.current();
                self.reveal = true;
                self.seek(t);
            }
        }
    }

    pub fn frame(&mut self, root: &mut egui::Ui) {
        // Works everywhere, even while typing.
        if self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F11)) {
            let full = self.ctx.input(|i| i.viewport().fullscreen == Some(true));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
        }
        self.background();
        self.keys();
        ui::draw(self, root);
        let busy = self.ctx.input(|i| i.pointer.any_down()) || self.ctx.text_edit_focused() || self.tap.is_some();
        if !busy {
            self.finish_edit();
        }
        self.save(false);
    }

    pub fn shut_down(&mut self) {
        self.player = None;
        self.finish_edit();
        self.save(true);
        self.keep_place();
        // Give running helpers a moment to stop, so none is left behind.
        use std::sync::atomic::Ordering::Relaxed;
        if let Some(j) = &self.job {
            j.cancel.store(true, Relaxed);
        }
        if let Some(l) = &self.listener {
            l.cancel.store(true, Relaxed);
        }
        for _ in 0..40 {
            let listening = self
                .listener
                .as_ref()
                .is_some_and(|l| matches!(*l.status.lock().unwrap(), Status::Working(_) | Status::Downloading(_)));
            if !self.exporting() && !listening {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// Replaces words whether or not their capitals match, and counts them.
fn replace(text: &str, what: &str, with: &str) -> (String, usize) {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let (t, w): (Vec<char>, Vec<char>) = (text.chars().collect(), what.chars().map(low).collect());
    let (mut out, mut n, mut i) = (String::new(), 0, 0);
    while i < t.len() {
        if !w.is_empty() && t.len() - i >= w.len() && t[i..i + w.len()].iter().zip(&w).all(|(a, b)| low(*a) == *b) {
            out.push_str(with);
            i += w.len();
            n += 1;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    (out, n)
}

/// Windows Notepad may save UTF-16; everything else is treated as UTF-8.
fn decode(b: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| {
        String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>())
    };
    match b {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

fn with_extension(p: PathBuf, ext: &str) -> PathBuf {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        return p;
    }
    let mut s = p.into_os_string();
    s.push(format!(".{ext}"));
    s.into()
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.frame(ui);
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.shut_down();
    }
    fn persist_egui_memory(&self) -> bool {
        false
    }
    /// Often, so that the size from before going fullscreen is known.
    fn auto_save_interval(&self) -> Duration {
        Duration::from_secs(3)
    }
}
