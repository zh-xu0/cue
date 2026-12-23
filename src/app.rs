//! Application state and the actions the interface can trigger.
use crate::export::{self, Job, State};
use crate::font::Font;
use crate::media::{self, Frame, Player, Scrubber, VideoInfo};
use crate::model::{self, Caption, Doc, History, Style};
use crate::timing::{self, Listener, Model, Status, Tap};
use crate::transcript::{self, Parsed};
use crate::{tools, ui};
use eframe::egui::{self, Key, Modifiers, TextureHandle};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};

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
    scrubber: Option<Scrubber>,
    pub picture: Option<TextureHandle>,
    pub speed: f64,
    pub volume: f32,

    pub selected: Option<u64>,
    pub reveal: bool,
    /// Put the cursor in the selected caption's text box on the next frame.
    pub edit_text: bool,
    pub scope: Scope,
    pub dialog: Option<Dialog>,
    pub tab: Tab,
    pub sizes: ui::Sizes,
    /// Where each visible row of the caption list was last drawn.
    pub rows: Vec<(u64, egui::Rect)>,
    pub draft: String,
    pub parsed: Parsed,
    pub tap: Option<Tap>,
    pub whisper_model: Model,
    pub retime_all: bool,
    pub language: &'static str,
    /// The current listening job writes new captions instead of timing old ones.
    pub writing: bool,
    pub listener: Option<Listener>,
    pub job: Option<Job>,
    pub nvenc: bool,
    pub nvenc_ok: Arc<OnceLock<bool>>,
    pub message: String,
    pub error: Option<String>,
    pub show_licences: bool,
    pub light: bool,

    pub masks: HashMap<ui::preview::MaskKey, ui::preview::Masks>,
    pub drag: Option<ui::preview::Drag>,
    /// Where the video is on screen.
    pub stage: egui::Rect,
    pub timeline: ui::timeline::Timeline,
    colours: HashMap<String, [u8; 3]>,
    picks: (Sender<Picked>, Receiver<Picked>),
    picking: Arc<std::sync::atomic::AtomicBool>,
}

fn colours_file() -> PathBuf {
    tools::data_dir().join("colours.json")
}

fn theme_file() -> PathBuf {
    tools::data_dir().join("theme.txt")
}

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        let light = std::fs::read_to_string(theme_file()).is_ok_and(|s| s.trim() == "light");
        ui::fonts(ctx);
        ui::theme(ctx, light);
        let (font, font_note) = Font::resolve(None);
        let colours = std::fs::read(colours_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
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
            scrubber: None,
            picture: None,
            speed: 1.0,
            volume: 0.8,
            selected: None,
            reveal: false,
            edit_text: false,
            scope: Scope::Caption,
            dialog: None,
            tab: Tab::Caption,
            sizes: Default::default(),
            rows: Vec::new(),
            draft: String::new(),
            parsed: Parsed::default(),
            tap: None,
            whisper_model: Model::Small,
            retime_all: false,
            language: "auto",
            writing: false,
            listener: None,
            job: None,
            nvenc: false,
            nvenc_ok: Arc::default(),
            message: String::new(),
            error: None,
            show_licences: false,
            light,
            masks: HashMap::new(),
            drag: None,
            stage: egui::Rect::ZERO,
            timeline: Default::default(),
            colours,
            picks: channel(),
            picking: Arc::default(),
        };
        if !tools::available("ffmpeg") || !tools::available("ffprobe") {
            app.error = Some(
                "ffmpeg was not found. Keep ffmpeg and ffprobe in the same folder as CUE, or install ffmpeg.".into(),
            );
        }
        app
    }

    /// Switches between the dark and light theme and remembers the choice.
    pub fn set_light(&mut self, light: bool) {
        self.light = light;
        ui::theme(&self.ctx, light);
        let f = theme_file();
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, if light { "light" } else { "dark" });
    }

    // ---- files -------------------------------------------------------------

    pub fn open_path(&mut self, p: &Path) {
        let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        match ext.as_str() {
            "txt" | "srt" | "vtt" | "md" => self.open_transcript(p),
            "ttf" | "otf" => self.doc.style.font = Some(tools::absolute(p)),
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
        self.stop();
        self.tap = None;
        self.listener = None;
        self.selected = None;
        self.picture = None;
        self.t = 0.0;
        let style = Style::for_frame(info.width, info.height);
        let project = model::project_path(&info.path);
        // Captions already loaded before any video belong to this one.
        let carry = self.info.is_none() && !self.doc.captions.is_empty();
        self.doc = if project.is_file() {
            model::load(&project).unwrap_or_else(|e| {
                let mut backup = project.as_os_str().to_os_string();
                backup.push(".bak");
                let _ = std::fs::copy(&project, &backup);
                self.error = Some(format!(
                    "The saved captions for this video could not be read ({e}). A copy was kept next to the video, ending in .bak."
                ));
                Doc { style: style.clone(), ..Default::default() }
            })
        } else if carry {
            Doc { style, ..std::mem::take(&mut self.doc) }
        } else {
            Doc { style, ..Default::default() }
        };
        self.history.reset(&self.doc);
        let ctx = self.ctx.clone();
        self.scrubber = Some(Scrubber::new(&info, move || ctx.request_repaint()));
        self.timeline = Default::default();
        self.message = format!(
            "{}  {}x{}  {}",
            info.path.file_name().unwrap_or_default().to_string_lossy(),
            info.width,
            info.height,
            ui::clock(info.duration)
        );
        self.info = Some(info);
        self.seek(0.0);
        if self.doc.captions.is_empty() {
            self.dialog = Some(Dialog::Transcript);
        }
    }

    pub fn open_transcript(&mut self, p: &Path) {
        match std::fs::read(p) {
            Ok(b) => {
                self.draft = decode(&b);
                self.parsed = transcript::parse(&self.draft);
                self.dialog = Some(Dialog::Transcript);
            }
            Err(e) => self.error = Some(format!("Could not read {}: {e}", p.display())),
        }
    }

    pub fn use_draft(&mut self) {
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
            self.doc.speakers.iter().map(|s| self.colours.get(&s.name.to_lowercase()).copied()).collect();
        let mut used: Vec<[u8; 3]> = known.iter().flatten().copied().collect();
        for (s, k) in self.doc.speakers.iter_mut().zip(known) {
            s.color = k.unwrap_or_else(|| {
                let free = model::PALETTE.iter().find(|c| !used.contains(c)).copied().unwrap_or(s.color);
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
        self.pick(|d| d.add_filter("Font", &["ttf", "otf"]).pick_file().map(Picked::Font));
    }
    pub fn pick_export(&self, kind: export::Kind) {
        let Some(info) = &self.info else { return };
        let suggested = kind.suggested_path(&info.path);
        self.pick(move |d| {
            let name = suggested.file_name()?.to_string_lossy().into_owned();
            let mut p = d.add_filter("Video", &[kind.extension()]).set_file_name(name).save_file()?;
            if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case(kind.extension())) {
                let mut s = p.into_os_string();
                s.push(format!(".{}", kind.extension()));
                p = s.into();
            }
            Some(Picked::Export(kind, p))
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

    /// Finds out once, in the background, whether NVIDIA encoding works here.
    pub fn check_nvenc(&self) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let (cell, ctx) = (self.nvenc_ok.clone(), self.ctx.clone());
        ONCE.call_once(|| {
            std::thread::spawn(move || {
                let ok = tools::command("ffmpeg")
                    .args(["-v", "quiet", "-nostdin", "-f", "lavfi", "-i", "color=s=640x360:d=0.1", "-c:v", "h264_nvenc", "-f", "null", "-"])
                    .stdin(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                let _ = cell.set(ok);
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

    pub fn delete_selected(&mut self) {
        if let Some(id) = self.selected.take() {
            if let Some(i) = self.doc.captions.iter().position(|c| c.id == id) {
                self.doc.captions.remove(i);
                self.selected = self.doc.captions.get(i).or(self.doc.captions.last()).map(|c| c.id);
            }
        }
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
            self.message = "Every line already has a time.".into();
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
        self.message.clear();
    }

    pub fn end_tap(&mut self) {
        if let Some(t) = self.tap.take() {
            self.stop();
            self.message = format!("{} of {} lines timed.", t.done, t.queue.len());
        }
    }

    pub fn start_whisper(&mut self, writing: bool) {
        self.stop();
        self.writing = writing;
        if let Some(info) = &self.info {
            let ctx = self.ctx.clone();
            self.listener = Some(timing::listen(info, self.whisper_model, self.language, move || ctx.request_repaint()));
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
        self.message = format!("{} captions written. Language: {name}.", self.doc.captions.len());
        self.dialog = Some(Dialog::Colours);
    }

    /// Gives the selected caption to a person and moves on to the next one.
    pub fn assign(&mut self, speaker: usize) {
        let Some(i) = self.selected.and_then(|id| self.doc.captions.iter().position(|c| c.id == id)) else { return };
        if speaker >= self.doc.speakers.len() {
            return;
        }
        self.doc.captions[i].speaker = speaker;
        if let Some(next) = self.doc.captions.get(i + 1).map(|c| c.id) {
            self.select(next, true);
            self.reveal = true;
        }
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
        if !self.history.commit(&self.doc) {
            return;
        }
        self.autosave();
        let before = self.colours.clone();
        for s in &self.doc.speakers {
            if s.name != transcript::UNKNOWN {
                self.colours.insert(s.name.to_lowercase(), s.color);
            }
        }
        if before != self.colours {
            let f = colours_file();
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let _ = std::fs::write(f, serde_json::to_vec(&self.colours).unwrap_or_default());
        }
    }

    fn autosave(&mut self) {
        if let Some(info) = &self.info {
            let p = model::project_path(&info.path);
            if !self.doc.captions.is_empty() || p.is_file() {
                if let Err(e) = model::save(&self.doc, &p) {
                    self.message = format!("Your changes could not be saved next to the video: {e}");
                }
            }
        }
    }

    pub fn undo(&mut self, redo: bool) {
        let changed = if redo { self.history.redo(&mut self.doc) } else { self.history.undo(&mut self.doc) };
        if changed {
            self.tap = None;
            self.autosave();
        }
    }

    // ---- every frame -----------------------------------------------------------

    fn background(&mut self) {
        while let Ok(p) = self.picks.1.try_recv() {
            match p {
                Picked::Video(p) => self.open_path(&p),
                Picked::Transcript(p) => self.open_transcript(&p),
                Picked::Font(p) => self.doc.style.font = Some(p),
                Picked::Export(k, p) => self.start_export(k, &p),
            }
        }
        let dropped: Vec<PathBuf> =
            self.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !self.exporting() {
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
        }
        if let Some(mut p) = self.player.take() {
            self.t = p.time();
            let frame = p.frame(self.t);
            if !p.finished() {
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
            Some(Status::Heard(words, language)) if self.writing => {
                self.listener = None;
                self.write_captions(&words, &language);
            }
            Some(Status::Heard(words, _)) => {
                self.listener = None;
                let o = timing::align(&mut self.doc, &words, self.retime_all);
                self.message = if o.unsure == 0 {
                    format!("{} lines timed.", o.timed)
                } else {
                    format!("{} lines timed. {} were unclear and still need a time.", o.timed, o.unsure)
                };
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
        if self.ctx.text_edit_focused() || self.info.is_none() {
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
        let (del, i, o) = (hit(Key::Delete) || hit(Key::Backspace), hit(Key::I), hit(Key::O));
        let enter = self.selected.filter(|_| hit(Key::Enter));
        // With Shift first, because the plain keys would match those too.
        let far = |k| self.ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, k));
        let (back, ahead) = (far(Key::ArrowLeft), far(Key::ArrowRight));
        let (left, right) = (hit(Key::ArrowLeft), hit(Key::ArrowRight));
        let (up, down) = (hit(Key::ArrowUp), hit(Key::ArrowDown));
        let cmd = |m: Modifiers, k| self.ctx.input_mut(|i| i.consume_key(m, k));
        let redo = cmd(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || cmd(Modifiers::COMMAND, Key::Y);
        let undo = cmd(Modifiers::COMMAND, Key::Z);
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
        if self.player.is_none() {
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
        self.background();
        self.keys();
        ui::draw(self, root);
        let busy = self.ctx.input(|i| i.pointer.any_down()) || self.ctx.text_edit_focused() || self.tap.is_some();
        if !busy {
            self.finish_edit();
        }
    }

    pub fn shut_down(&mut self) {
        self.player = None;
        self.finish_edit();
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
                .is_some_and(|l| matches!(*l.status.lock().unwrap(), Status::Working(..) | Status::Downloading(_)));
            if !self.exporting() && !listening {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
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
}
