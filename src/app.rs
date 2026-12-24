//! Application state and the actions the interface can trigger.
use crate::export::{self, Job, State};
use crate::font::Font;
use crate::media::{self, Frame, Player, Scrubber, VideoInfo};
use crate::model::{self, Caption, Doc, History, Style};
use crate::settings::{self, Settings};
use crate::timing::{self, Listener, Model, Status, Tap, Task};
use crate::transcript::{self, Parsed};
use crate::update::{self, Updater};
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
    Update,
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

/// A question that must be answered before anything else.
#[derive(Clone, PartialEq, Debug)]
pub enum Ask {
    /// The captions cannot be saved. Open this other video anyway?
    Open(PathBuf),
    /// The same, but the window is being closed.
    Close,
    /// Something is still running while the window is being closed.
    Busy,
    /// Another CUE window saved different captions for this video.
    Changed,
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
    /// Play this caption to its end, then stop.
    once: Option<u64>,
    /// The caption that was last selected because it was being spoken.
    heard: Option<u64>,
    scrubber: Option<Scrubber>,
    pub picture: Option<TextureHandle>,
    pub wave: Option<media::Wave>,
    pub speed: f64,
    pub volume: f32,

    pub selected: Option<u64>,
    /// Several captions chosen together. Only counts while `selected` is one of them.
    pub group: BTreeSet<u64>,
    pub reveal: bool,
    /// Where a selection made with Shift began, and its other end.
    head: Option<(u64, u64)>,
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
    /// Tap along for this person only.
    pub tap_who: Option<usize>,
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
    /// The project file as this window last saw it.
    disk: Option<(PathBuf, model::Stamp)>,
    pub ask: Option<Ask>,
    closing: bool,
    pub updates: Updater,
    /// The window is closing to install an update.
    restarting: bool,
    pub error: Option<String>,
    pub show_licences: bool,

    placed: (Doc, Arc<Vec<crate::layout::Placed>>),
    wraps: crate::layout::Wraps,
    pub masks: HashMap<ui::preview::MaskKey, ui::preview::Masks>,
    pub drag: Option<ui::preview::Drag>,
    /// Where the video is on screen.
    pub stage: egui::Rect,
    pub timeline: ui::timeline::Timeline,
    picks: (Sender<Picked>, Receiver<Picked>),
    picking: Arc<std::sync::atomic::AtomicBool>,
}

/// Captions of one person that start this soon after each other can be joined.
const JOIN: f64 = 2.0;
/// How long a message stays in the top bar.
const MESSAGE: Duration = Duration::from_secs(8);
/// How often work in progress is saved, and a failed save is tried again.
const SAVE: Duration = Duration::from_secs(2);

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        let app = App::with_settings(ctx, Settings::file());
        if !app.settings.no_update_check {
            app.look_for_update();
        }
        app
    }

    pub fn with_settings(ctx: &egui::Context, settings_file: PathBuf) -> App {
        let settings = Settings::load(&settings_file);
        ui::fonts(ctx);
        ui::theme(ctx, settings.light);
        // Those keys zoom the timeline instead of the whole window.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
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
            once: None,
            heard: None,
            scrubber: None,
            picture: None,
            wave: None,
            speed: 1.0,
            volume: settings.volume.unwrap_or(0.8).clamp(0.0, 1.0),
            selected: None,
            group: BTreeSet::new(),
            reveal: false,
            head: None,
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
            tap_who: None,
            holding: false,
            whisper_model: Model::Small,
            retime_all: false,
            language: "en",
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
            disk: None,
            ask: None,
            closing: false,
            updates: Updater::default(),
            restarting: false,
            error: None,
            show_licences: false,
            placed: Default::default(),
            wraps: Default::default(),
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

    // ---- updates -----------------------------------------------------------

    pub fn look_for_update(&self) {
        let ctx = self.ctx.clone();
        self.updates.look(move || ctx.request_repaint());
    }

    pub fn fetch_update(&self) {
        let ctx = self.ctx.clone();
        self.updates.fetch(move || ctx.request_repaint());
    }

    /// Closes CUE, installs the update and opens CUE again.
    pub fn restart_to_update(&mut self) {
        self.restarting = true;
        self.dialog = None;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Shows a new version once, when nobody is in the middle of something.
    /// After that it is only a button.
    fn offer_update(&mut self) {
        if self.dialog.is_some() || self.error.is_some() || self.ask.is_some() || self.tap.is_some() || self.player.is_some() || self.locked() {
            return;
        }
        let busy = self.ctx.text_edit_focused() || egui::Popup::is_any_open(&self.ctx) || self.ctx.input(|i| i.pointer.any_down());
        if let (false, update::State::Found(r) | update::State::Ready(r)) = (busy, self.updates.state()) {
            if self.settings.update_shown.as_ref() != Some(&r.version) {
                self.settings.update_shown = Some(r.version);
                self.keep_settings();
                self.dialog = Some(Dialog::Update);
            }
        }
    }

    /// Remembers the volume and the place in the video, for next time.
    fn keep_place(&mut self) {
        self.settings.volume = Some(self.volume);
        if let Some(info) = &self.info {
            self.settings.remember_place(&info.path, self.t);
        }
        self.keep_settings();
    }

    pub fn keep_settings(&mut self) {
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
        if self.locked() || self.ask.is_some() {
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
                    None => self.error = Some("That is not a CUE project. Choose a video, a transcript, or a file ending in .cue.json.".into()),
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
        if self.unsaved.is_some() {
            self.ask.get_or_insert(Ask::Open(p.into()));
            return;
        }
        self.show_video(info);
    }

    fn show_video(&mut self, info: VideoInfo) {
        let style = self.settings.style(info.width, info.height).clone().unwrap_or(Style::for_frame(info.width, info.height));
        // The newer of the two places it may have been saved in.
        let project = [model::project_path(&info.path), model::spare_path(&info.path)]
            .into_iter()
            .filter(|p| p.is_file())
            .max_by_key(|p| model::stamp(p).map(|s| s.0));
        let mut found = None;
        let mut damaged = None;
        if let Some(p) = &project {
            match model::load(p) {
                Ok(d) => found = Some(d),
                Err(e) => {
                    // Without a copy, the next save would be the end of it.
                    let backup = model::backup_path(p);
                    if std::fs::read(p).and_then(|b| std::fs::write(&backup, b)).is_err() {
                        self.error = Some(format!(
                            "This video has saved captions, but they cannot be read at the moment. Another program may be using the file. \
                             Wait a little, then open the video again.\n\n{}: {e}", p.display()
                        ));
                        return;
                    }
                    damaged = Some(format!(
                        "The saved captions of this video are damaged, so CUE starts without them. A copy of the file was kept.\n\n{}\n{e}",
                        backup.display()
                    ));
                }
            }
        }
        self.stop();
        self.keep_place();
        self.tap = None;
        self.tap_who = None;
        self.listener = None;
        self.selected = None;
        self.group.clear();
        self.find = None;
        self.picture = None;
        self.t = 0.0;
        // Captions already loaded before any video belong to this one.
        let first = self.info.is_none();
        let carry = first && !self.doc.captions.is_empty();
        if !first {
            self.draft.clear();
            self.parsed = Parsed::default();
        }
        // Unless it has some of its own. Then the new ones are only offered.
        let offer = first && found.is_some() && !self.parsed.lines.is_empty();
        self.writing = false;
        self.unsaved = None;
        self.disk = project.and_then(|p| model::stamp(&p).map(|s| (p, s)));
        self.saved = found.clone().unwrap_or_default();
        self.error = damaged.or(self.error.take());
        self.doc = match found {
            Some(d) => d,
            None if carry => Doc { style, ..std::mem::take(&mut self.doc) },
            None => Doc { style, ..Default::default() },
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
        if self.doc.captions.is_empty() || offer {
            self.dialog = Some(Dialog::Transcript);
        }
    }

    /// Does what was asked about, or leaves things as they are.
    pub fn answer(&mut self, yes: bool) {
        let Some(ask) = self.ask.take() else { return };
        self.restarting &= yes;
        match ask {
            Ask::Open(p) if yes => match media::probe(&p) {
                Ok(i) => self.show_video(i),
                Err(e) => self.error = Some(e),
            },
            Ask::Close | Ask::Busy if yes => {
                self.closing = true;
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Ask::Changed => self.settle(yes),
            _ => {}
        }
    }

    /// Two windows have different captions for this video. Goes on with one of
    /// them and keeps a copy of the other.
    fn settle(&mut self, mine: bool) {
        let Some(info) = &self.info else { return };
        let project = self.disk.as_ref().map_or(model::project_path(&info.path), |d| d.0.clone());
        let backup = model::backup_path(&project);
        let kept = if mine {
            std::fs::copy(&project, &backup).map(|_| ()).map_err(|e| e.to_string())
        } else {
            model::save(&self.doc, &backup)
        };
        let theirs = if mine { Ok(None) } else { model::load(&project).map(Some) };
        let theirs = match kept.and(theirs) {
            Ok(t) => t,
            Err(e) => {
                self.error = Some(format!("The two versions could not be sorted out, so nothing was changed. CUE will ask again.\n\n{e}"));
                return;
            }
        };
        self.disk = model::stamp(&project).map(|s| (project, s));
        self.unsaved = None;
        if let Some(d) = theirs {
            self.saved = d.clone();
            self.doc = d;
            self.selected = None;
            self.group.clear();
        }
        self.finish_edit();
        self.save(true);
        self.say(format!("A copy of the other version was kept: {}", backup.file_name().unwrap_or_default().to_string_lossy()));
    }

    /// Opens the transcript window with the captions as they are now.
    pub fn open_script(&mut self) {
        self.stop();
        self.copied = false;
        if !self.doc.captions.is_empty() {
            self.draft = transcript::write(&self.doc, transcript::Form::Text, true);
            self.parsed = Parsed::default();
        }
        self.dialog = Some(Dialog::Transcript);
    }

    /// Reads the transcript again after it was changed.
    pub fn read_draft(&mut self) {
        let friends = &self.settings;
        self.parsed = transcript::parse_with(&self.draft, &|n| friends.colour_of(n).is_some());
    }

    pub fn open_transcript(&mut self, p: &Path) {
        if self.locked() {
            return;
        }
        match std::fs::read(p) {
            Ok(b) => {
                self.end_tap();
                self.copied = false;
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if b.trim_ascii().is_empty() {
                    self.error = Some(format!("There is nothing in {name}."));
                    return;
                }
                self.draft = decode(&b);
                self.read_draft();
                self.dialog = Some(Dialog::Transcript);
            }
            Err(e) => self.error = Some(media::cannot_open(p, &e.to_string())),
        }
    }

    pub fn use_draft(&mut self) {
        self.stop();
        self.tap = None;
        self.tap_who = None;
        self.group.clear();
        let old = std::mem::take(&mut self.doc.captions);
        let before: BTreeSet<usize> = old.iter().map(|c| c.speaker).collect();
        transcript::apply(&self.parsed, &mut self.doc);
        // Captions that stayed the same keep their exact times and places.
        let same = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let near = |a: Option<f64>, b: Option<f64>| a.zip(b).map_or(a.is_none() && b.is_none(), |(a, b)| (a - b).abs() < 0.002);
        let mut at = 0;
        for c in &mut self.doc.captions {
            let hit = old[at..].iter().position(|o| o.speaker == c.speaker && same(&o.text) == same(&c.text) && (near(o.start, c.start) || o.span().is_none() && c.span().is_none()));
            if let Some(k) = hit {
                *c = Caption { id: c.id, ..old[at + k].clone() };
                at += k + 1;
            }
        }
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
        // People who were here keep their colour. Then come the remembered
        // colours, and fresh ones for everybody else. No two are the same.
        let mut used: Vec<[u8; 3]> = Vec::new();
        let mut done = vec![false; self.doc.speakers.len()];
        for (i, s) in self.doc.speakers.iter().enumerate() {
            if before.contains(&keep[i]) {
                used.push(s.color);
                done[i] = true;
            }
        }
        for (i, s) in self.doc.speakers.iter_mut().enumerate().filter(|(i, _)| !done[*i]).collect::<Vec<_>>() {
            if let Some(c) = self.settings.colour_of(&s.name).filter(|c| !used.contains(c)) {
                s.color = c;
                used.push(c);
                done[i] = true;
            }
        }
        for (i, s) in self.doc.speakers.iter_mut().enumerate() {
            if !done[i] {
                s.color = model::free_colour(&used).unwrap_or(s.color);
                used.push(s.color);
            }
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

    /// Opens the export window.
    pub fn open_export(&mut self) {
        if !self.doc.captions.iter().any(|c| c.span().is_some()) {
            return self.say("There is no caption with a time yet.");
        }
        self.stop();
        self.finish_edit();
        self.job = None;
        self.find_cards();
        self.dialog = Some(Dialog::Export);
    }

    /// Captions that the finished video will not show, and why.
    pub fn hidden(&self) -> Vec<(u64, &'static str)> {
        let end = self.duration();
        let why = |c: &Caption| match (c.span(), c.text.trim().is_empty()) {
            (None, _) => Some("no time"),
            (_, true) => Some("no words"),
            (Some((a, _)), _) if a >= end => Some("after the end"),
            _ => None,
        };
        self.doc.captions.iter().filter_map(|c| Some((c.id, why(c)?))).collect()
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
            if self.tap.is_some() {
                return; // the lines that are left are not at the start
            }
            self.t = 0.0;
        }
        self.player = None; // stop the old sound before starting the new
        self.heard = None;
        match Player::start(info, self.t, self.speed, self.volume) {
            Ok(p) => self.player = Some(p),
            Err(e) => self.error = Some(e),
        }
    }

    pub fn stop(&mut self) {
        self.looping = None;
        self.once = None;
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

    /// Plays a caption to its end, to hear who says it.
    fn play_once(&mut self, id: u64) {
        let Some((start, _)) = self.caption(id).and_then(|c| c.span()) else { return };
        self.stop();
        self.t = start;
        self.play();
        self.once = Some(id);
    }

    /// While the video plays, the caption that is being spoken is the selected
    /// one, so that every key changes what is on the screen.
    fn follow(&mut self) {
        let busy = self.tap.is_some() || self.looping.is_some() || self.once.is_some() || self.dialog.is_some();
        let untimed = self.selected.and_then(|id| self.caption(id)).is_some_and(|c| c.span().is_none());
        if self.player.is_none() || busy || untimed || self.chosen().len() > 1 {
            return;
        }
        if self.ctx.text_edit_focused() || self.ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let spans = self.doc.captions.iter().filter_map(|c| c.span().map(|s| (c.id, s)));
        let now = spans.filter(|(_, (a, b))| *a <= self.t && self.t < *b).max_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
        if let Some((id, _)) = now.filter(|n| Some(n.0) != self.heard) {
            self.heard = Some(id);
            if self.selected != Some(id) {
                self.selected = Some(id);
                self.reveal = true;
            }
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

    /// Where every caption goes. Worked out again only when something changed.
    pub fn layout(&mut self) -> Arc<Vec<crate::layout::Placed>> {
        if let Some(i) = self.info.as_ref().filter(|_| self.placed.0 != self.doc) {
            let placed = crate::layout::place_with(&self.doc, &self.font, i.width, i.height, &mut self.wraps);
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
                if self.looping.is_some() {
                    self.looping = Some(id); // what is repeated is what is selected
                }
            } else if self.looping.is_some() {
                self.stop();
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
            text: String::new(),
            start: Some(start),
            end: Some((start + 1.0).min(self.duration().max(start + 0.2))),
            pos: None,
            scale: None,
            check: false,
        });
        self.stop();
        self.group.clear();
        self.selected = Some(id);
        self.reveal = true;
        self.edit_text = true;
        self.tab = Tab::Caption;
    }

    /// Selects every caption of one person.
    pub fn choose_person(&mut self, speaker: usize) {
        self.group = self.doc.captions.iter().filter(|c| c.speaker == speaker).map(|c| c.id).collect();
        self.selected = self.selected.filter(|s| self.group.contains(s)).or(self.group.first().copied());
        self.tab = Tab::Caption;
        self.reveal = true;
    }

    /// Selects one caption more, or one less, up or down the list.
    fn extend(&mut self, down: bool) {
        let Some(anchor) = self.selected else { return };
        let head = self.head.filter(|h| h.0 == anchor && self.group.contains(&h.1)).map_or(anchor, |h| h.1);
        let Some(i) = self.doc.captions.iter().position(|c| c.id == head) else { return };
        let i = if down { i + 1 } else { i.wrapping_sub(1) };
        let Some(id) = self.doc.captions.get(i).map(|c| c.id) else { return };
        self.choose(id, Modifiers::SHIFT);
        self.head = Some((anchor, id));
        self.reveal = true;
    }

    /// The caption that the list should keep in view.
    pub fn in_view(&self) -> Option<u64> {
        self.head.filter(|h| Some(h.0) == self.selected && self.group.contains(&h.1)).map(|h| h.1).or(self.selected)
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

    /// Where a caption can be cut in two at the playhead: its place in the
    /// list and the number of words that stay in the first half. This is the
    /// selected caption, or else the one that is showing.
    pub fn split_point(&self) -> Option<(usize, usize)> {
        let there = |c: &Caption| c.span().is_some_and(|(a, b)| self.t > a + 0.05 && self.t < b - 0.05);
        let all = &self.doc.captions;
        let i = all.iter().position(|c| Some(c.id) == self.selected && there(c)).or(all.iter().rposition(there))?;
        let c = &all[i];
        let (a, b) = c.span()?;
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
        self.selected = Some(self.doc.captions[i].id);
        self.doc.captions.insert(i + 1, new);
        self.group.clear();
    }

    /// The selected caption and the next one of the same person, if that one
    /// follows soon enough to be the same sentence.
    pub fn merge_pair(&self) -> Option<(usize, usize)> {
        let all = &self.doc.captions;
        let i = all.iter().position(|c| Some(c.id) == self.selected)?;
        let mine = |k: &usize| *k != i && all[*k].speaker == all[i].speaker;
        let untimed = || (i + 1..all.len()).find(mine).filter(|&k| all[i].span().is_none() || all[k].span().is_none());
        let next = all[i].span().and_then(|(a, b)| {
            let later = (0..all.len()).filter(mine).filter_map(|k| all[k].span().map(|s| (k, s.0)));
            let later = later.filter(|&(k, s)| s > a || s == a && k > i);
            later.min_by(|x, y| x.1.total_cmp(&y.1)).filter(|n| n.1 <= b + JOIN).map(|n| n.0)
        });
        next.or_else(untimed).map(|k| (i, k))
    }

    /// Joins the selected caption and the same person's next one.
    pub fn merge(&mut self) {
        let Some((i, k)) = self.merge_pair() else { return };
        let next = self.doc.captions.remove(k);
        let i = i - (k < i) as usize;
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
        let (t, max) = (self.t, self.duration());
        let Some(c) = self.selected.and_then(|id| self.caption_mut(id)) else { return };
        let guess = transcript::guess_duration(&c.text);
        if start {
            c.start = Some(t);
            if c.end.is_none_or(|e| e <= t + 0.05) {
                c.end = Some((t + guess).min(max.max(t + 0.1)));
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
        // Doing them all again continues from the selected caption.
        let from = self.selected.filter(|_| all);
        let tap = Tap::new(&self.doc, all, self.tap_who, from);
        let Some(first) = tap.current() else {
            self.say("Every caption already has a time.");
            return;
        };
        // Begin just before where the previous caption ends. When only one
        // person is tapped, that caption may be one they talk over.
        let i = self.doc.captions.iter().position(|c| c.id == first).unwrap_or(0);
        let before = self.doc.captions[..i].iter().rev().find_map(|c| c.span());
        let from = before.map_or(0.0, |(a, b)| if self.tap_who.is_some() { a } else { b });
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
            self.say(format!("{} of {} captions timed.", t.timed(), t.queue.len()));
        }
    }

    /// The model that hears the chosen language best.
    pub fn speech_model(&self) -> Model {
        if self.language == "en" { Model::Nano } else { self.whisper_model }
    }

    pub fn start_listening(&mut self, writing: bool) {
        self.stop();
        self.writing = writing;
        let task = if writing { Task::Write } else { Task::Time { doc: self.doc.clone(), all: self.retime_all } };
        if let Some(info) = &self.info {
            let ctx = self.ctx.clone();
            self.listener = Some(timing::listen(info, self.speech_model(), self.language, task, move || ctx.request_repaint()));
            self.dialog = Some(Dialog::Timing);
        }
    }

    fn after_writing_stopped(&mut self) {
        if std::mem::take(&mut self.writing) {
            self.dialog = Some(Dialog::Transcript);
        }
    }

    /// Makes captions from what was heard. Everything starts with the first
    /// person, because CUE cannot tell voices apart.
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
        self.group.clear();
        self.tap_who = None;
        self.doc.captions = phrases
            .into_iter()
            .map(|(text, start, end)| (text, start.min((max - 0.1).max(0.0)), end))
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
        // While the video plays, the selection moves on by itself.
        let playing = self.player.is_some() && self.once.is_none() && self.looping.is_none();
        let all = self.chosen();
        for c in self.doc.captions.iter_mut().filter(|c| all.contains(&c.id)) {
            c.speaker = speaker;
        }
        if all.len() > 1 || playing {
            return;
        }
        if let Some(next) = self.doc.captions.get(i + 1).map(|c| c.id) {
            let again = self.looping.is_some();
            self.select(next, true);
            self.reveal = true;
            if !again && self.info.as_ref().is_some_and(|i| i.audio_codec.is_some()) {
                self.play_once(next);
            }
        } else if self.once.is_some() {
            self.stop();
        }
    }

    /// Gives a person their new name. If somebody already has it, the two
    /// become one. Returns true if they did.
    pub fn renamed(&mut self, k: usize) -> bool {
        let key = |s: &str| s.trim().to_lowercase();
        let name = key(&self.doc.speakers[k].name);
        let other = self.doc.speakers.iter().enumerate().position(|(i, s)| i != k && key(&s.name) == name);
        let Some(other) = other.filter(|_| !name.is_empty()) else { return false };
        for c in self.doc.captions.iter_mut().filter(|c| c.speaker == k) {
            c.speaker = other;
        }
        let name = self.doc.speakers[other].name.clone();
        self.remove_speaker(k);
        self.say(format!("Both are now one person: {name}."));
        true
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
        self.tap_who = None;
        for c in &mut self.doc.captions {
            c.speaker -= (c.speaker > k) as usize;
        }
    }

    // ---- history and saving --------------------------------------------------

    fn finish_edit(&mut self) {
        let look = self.history.current().style.clone();
        let people = self.history.current().speakers.clone();
        if !self.history.commit(&self.doc) {
            return;
        }
        // Names that were typed or given a colour here. Those from a new
        // transcript count only once the window about them is closed.
        if self.dialog.is_none() && people.len() == self.doc.speakers.len() {
            for (s, _) in self.doc.speakers.iter().zip(&people).filter(|(a, b)| (&a.name, a.color) != (&b.name, b.color)) {
                self.settings.remember_friend(&s.name, s.color);
            }
        }
        if let (true, Some(i)) = (self.doc.style != look, &self.info) {
            *self.settings.style(i.width, i.height) = Some(self.doc.style.clone());
        }
        self.keep_settings();
        self.save(true);
    }

    /// Remembers everyone in this video for the next one.
    pub fn remember_people(&mut self) {
        for s in &self.doc.speakers {
            self.settings.remember_friend(&s.name, s.color);
        }
        self.keep_settings();
    }

    /// Whether another CUE window saved something else for this video.
    fn changed_elsewhere(&mut self, beside: &Path) -> Result<bool, String> {
        let path = self.disk.as_ref().map_or(beside, |d| &d.0).to_path_buf();
        let now = model::stamp(&path);
        if now.is_none() || self.disk.as_ref().map(|d| d.1) == now {
            return Ok(false);
        }
        // The date alone may change, for example when a folder is synchronised.
        let same = model::load(&path)? == self.saved;
        self.disk = now.filter(|_| same).map(|s| (path, s)).or(self.disk.take());
        Ok(!same)
    }

    /// Saves at once, because somebody asked for it.
    pub fn save_now(&mut self) {
        self.finish_edit();
        self.save(true);
        if self.unsaved.is_none() {
            self.say("Saved. CUE also saves by itself.");
        }
    }

    /// Saves the project if it changed. Unless it is urgent, or the last try
    /// failed, this waits a little, so typing is not saved letter by letter.
    fn save(&mut self, now: bool) {
        let Some(info) = &self.info else { return };
        if !now && self.save_tried.elapsed() < SAVE || self.ask == Some(Ask::Changed) {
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
        let result = self.changed_elsewhere(&beside).and_then(|changed| {
            if changed {
                self.ask = Some(Ask::Changed);
                return Err("Another CUE window changed these captions too.".into());
            }
            model::save(&self.doc, &beside).map(|()| beside).or_else(|e| {
                std::fs::create_dir_all(spare.parent().unwrap()).map_err(|_| e.clone())?;
                model::save(&self.doc, &spare).map(|()| spare).map_err(|_| e)
            })
        });
        match result {
            Ok(path) => {
                self.disk = model::stamp(&path).map(|s| (path, s));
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
        self.finish_edit();
        let old = self.doc.captions.clone();
        let changed = if redo { self.history.redo(&mut self.doc) } else { self.history.undo(&mut self.doc) };
        if changed {
            self.tap = None;
            self.looping = None;
            // Go to what changed, or to the neighbour of what is gone.
            let new = &self.doc.captions;
            let known: HashMap<u64, &Caption> = old.iter().map(|c| (c.id, c)).collect();
            let hit = new.iter().find(|c| known.get(&c.id) != Some(c)).or_else(|| {
                let i = old.iter().position(|c| !new.iter().any(|n| n.id == c.id))?;
                new.get(i).or(new.last())
            });
            if let Some(id) = hit.map(|c| c.id) {
                self.selected = Some(id);
                self.group.clear();
                self.reveal = true;
            }
            self.group.retain(|id| self.doc.captions.iter().any(|c| c.id == *id));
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
            self.wraps = Default::default();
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
            } else if let Some((a, b)) = self.once.map(|id| self.caption(id).and_then(|c| c.span()).unwrap_or_default()).filter(|s| self.t >= s.1 || p.finished()) {
                // Rest where the caption can still be seen.
                drop(p);
                self.once = None;
                self.t = (b - 0.02).max(a);
                self.seek(self.t);
            } else if !p.finished() {
                self.player = Some(p);
                self.ctx.request_repaint();
            }
            self.follow();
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
                    format!("{} captions timed.", o.timed)
                } else {
                    format!("{} captions timed. {} were unclear and still need a time.", o.timed, o.unsure)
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
        let free = self.error.is_none() && self.ask.is_none() && self.tap.is_none() && self.listener.is_none() && !self.exporting();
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
        // Exactly these keys, and only once however long they are held.
        let ctx = self.ctx.clone();
        let take = |m: Modifiers, k: Key, again: bool| {
            ctx.input_mut(|i| {
                let mut hit = false;
                i.events.retain(|e| match e {
                    egui::Event::Key { key, pressed: true, repeat, modifiers: o, .. }
                        if *key == k && (o.command, o.shift, o.alt) == (m.command, m.shift, m.alt) =>
                    {
                        hit |= again || !repeat;
                        false
                    }
                    _ => true,
                });
                hit
            })
        };
        let ctrl = |k| take(Modifiers::COMMAND, k, false);
        let open = free && self.dialog.is_none() && self.ask.is_none();
        if open && ctrl(Key::O) {
            self.pick_video();
        }
        if self.info.is_none() {
            return;
        }
        if open {
            let (find, save, export) = (ctrl(Key::F) | ctrl(Key::H), ctrl(Key::S), ctrl(Key::E));
            if find {
                self.find.get_or_insert_default().focus = true;
            }
            if save {
                self.save_now();
            }
            if export {
                self.open_export();
            }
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
        if self.dialog.is_some() || self.error.is_some() || self.ask.is_some() {
            return;
        }
        let hit = |k| take(Modifiers::NONE, k, false);
        let held = |k| take(Modifiers::NONE, k, true);
        if self.tap.is_some() {
            let (esc, back, p, skip) = (hit(Key::Escape), hit(Key::Backspace), hit(Key::P), hit(Key::ArrowDown));
            for down in space {
                self.tap_key(down);
            }
            if back {
                self.tap_back();
            }
            if skip {
                self.tap_skip();
            }
            if p {
                self.toggle_play();
            }
            if esc {
                self.end_tap();
            }
            return;
        }
        let (del, i, o) = (hit(Key::Delete) | hit(Key::Backspace), hit(Key::I), hit(Key::O));
        let (add, home, end) = (hit(Key::N), hit(Key::Home), hit(Key::End));
        let (split, merge, again) = (hit(Key::S), hit(Key::M), hit(Key::L));
        let esc = hit(Key::Escape);
        let enter = self.selected.filter(|_| hit(Key::Enter));
        let shift = |k| take(Modifiers::SHIFT, k, true);
        let (back, ahead, more_up, more_down) = (shift(Key::ArrowLeft), shift(Key::ArrowRight), shift(Key::ArrowUp), shift(Key::ArrowDown));
        let (left, right) = (held(Key::ArrowLeft), held(Key::ArrowRight));
        let (up, down) = (held(Key::ArrowUp), held(Key::ArrowDown));
        let cmd = |k| take(Modifiers::COMMAND, k, true);
        let cmd_shift = |k| take(Modifiers::COMMAND | Modifiers::SHIFT, k, true);
        let redo = cmd_shift(Key::Z) | cmd(Key::Y);
        let undo = cmd(Key::Z);
        let all = cmd(Key::A);
        // The plus key needs Shift on some keyboards.
        let zoom_in = cmd(Key::Plus) | cmd(Key::Equals) | cmd_shift(Key::Plus) | cmd_shift(Key::Equals);
        let (zoom_out, fit) = (cmd(Key::Minus), cmd(Key::Num0));
        const DIGITS: [Key; 9] =
            [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        if let Some(k) = DIGITS.into_iter().position(|k| hit(k) | take(Modifiers::SHIFT, k, false)) {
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
        if add {
            self.add_caption();
        }
        if home || end {
            self.stop();
            self.seek(if home { 0.0 } else { self.duration() });
        }
        if zoom_in || zoom_out {
            ui::timeline::zoom(self, if zoom_in { 1.6 } else { 1.0 / 1.6 });
        }
        if fit {
            self.timeline.fit();
        }
        if more_up || more_down {
            self.extend(more_down);
        }
        if esc {
            if self.looping.is_some() {
                self.stop();
            }
            self.group.clear();
            self.find = None;
            self.close_fonts();
        }
        if left || right {
            // A single frame can only be seen while the video stands still.
            self.stop();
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
            self.once = None;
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
                self.message_at = None;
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
            let t = tap.back(&mut self.doc);
            self.selected = tap.current();
            self.reveal = true;
            if let Some(t) = t {
                self.seek(t);
            }
        }
    }

    /// Leaves a line as it is and goes on to the next one.
    pub fn tap_skip(&mut self) {
        let Some(tap) = &mut self.tap else { return };
        tap.skip(&self.doc);
        self.selected = tap.current().or(self.selected);
        self.reveal = true;
        if tap.current().is_none() {
            self.end_tap();
        }
    }

    /// The window is closed only when nothing is lost by that.
    fn guard_close(&mut self) {
        if self.closing || !self.ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        self.finish_edit();
        self.save(true);
        if self.locked() {
            self.ask = Some(Ask::Busy);
        } else if self.unsaved.is_some() {
            self.ask.get_or_insert(Ask::Close);
        } else {
            return;
        }
        self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
    }

    pub fn frame(&mut self, root: &mut egui::Ui) {
        // Works everywhere, even while typing.
        if self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F11)) {
            let full = self.ctx.input(|i| i.viewport().fullscreen == Some(true));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
        }
        self.background();
        self.guard_close();
        self.offer_update();
        self.keys();
        ui::draw(self, root);
        let busy = self.ctx.input(|i| i.pointer.any_down()) || self.ctx.text_edit_focused() || self.tap.as_ref().is_some_and(|t| t.pressed.is_some());
        if !busy {
            self.finish_edit();
        }
        self.save(false);
    }

    pub fn shut_down(&mut self) {
        self.player = None;
        self.finish_edit();
        self.save(true);
        if let (Some(Ask::Changed), Some(info)) = (&self.ask, &self.info) {
            // Closed without an answer: keep both.
            let _ = model::save(&self.doc, &model::backup_path(&model::project_path(&info.path)));
        }
        self.keep_place();
        if self.restarting {
            self.updates.install_after_closing(self.info.as_ref().map(|i| tools::absolute(&i.path)));
        }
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

/// Windows Notepad may save UTF-16, and old programs the letters of Western
/// Europe one byte each. Everything else is UTF-8.
fn decode(b: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| {
        String::from_utf16_lossy(&b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>())
    };
    // Every other byte of plain letters in UTF-16 is zero.
    let zeros = |odd: usize| b.iter().skip(odd).step_by(2).filter(|v| **v == 0).count() * 5 > b.len();
    // What Windows-1252 has where Unicode has nothing to show.
    let signs: Vec<char> = "\u{20AC}\u{81}\u{201A}\u{192}\u{201E}\u{2026}\u{2020}\u{2021}\u{2C6}\u{2030}\u{160}\u{2039}\u{152}\u{8D}\u{17D}\u{8F}\u{90}\u{2018}\u{2019}\u{201C}\u{201D}\u{2022}\u{2013}\u{2014}\u{2DC}\u{2122}\u{161}\u{203A}\u{153}\u{9D}\u{17E}\u{178}".chars().collect();
    match b {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ if zeros(1) => wide(u16::from_le_bytes),
        _ if zeros(0) => wide(u16::from_be_bytes),
        _ => String::from_utf8(b.to_vec())
            .unwrap_or_else(|_| b.iter().map(|&c| if (0x80..0xA0).contains(&c) { signs[c as usize - 0x80] } else { c as char }).collect()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_files_of_every_kind() {
        let text = "Zoë: “café” – 5 €\n";
        let wide: Vec<u16> = text.encode_utf16().collect();
        let (le, be): (Vec<u8>, Vec<u8>) = (wide.iter().flat_map(|c| c.to_le_bytes()).collect(), wide.iter().flat_map(|c| c.to_be_bytes()).collect());
        for b in [text.as_bytes().to_vec(), le.clone(), be.clone(), b"Zo\xeb: \x93caf\xe9\x94 \x96 5 \x80\n".to_vec()] {
            assert_eq!(decode(&b), text);
        }
        assert_eq!(decode(&[&[0xFF, 0xFE], &le[..]].concat()).trim_start_matches('\u{feff}'), text);
        assert_eq!(decode(b""), "");
    }
}
