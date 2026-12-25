//! Application state and the actions the interface can trigger.
use crate::censor::{Censor, Filter, Found};
use crate::effect::{self, Effect, Kind};
use crate::export::{self, Job, State};
use crate::font::Font;
use crate::media::{self, Frame, Player, Scrubber, VideoInfo};
use crate::model::{self, Caption, Doc, History, Speaker, Style};
use crate::settings::{self, Settings};
use crate::standby::{Standby, Start, LEAP};
use crate::timing::{self, Listener, Model, Status, Tap, Task};
use crate::transcript::{self, Parsed};
use crate::update::{self, Updater};
use crate::{tools, ui};
use eframe::egui::{self, Key, Modifiers, TextureHandle};
use std::collections::{BTreeSet, HashMap, VecDeque};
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
    Censor,
    Export,
    Credits,
    Shortcuts,
    Update,
}

/// The three things that can be exported.
#[derive(Clone, Copy, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ExportAs {
    #[default]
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
    /// How many changes "Replace all" made, until something else is looked for.
    pub changed: Option<usize>,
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
    /// Changes in the transcript window would be lost by this.
    Script(Then),
    /// All settings go back to how CUE came.
    Reset,
    /// This video has no captions, but these belong to one that is gone.
    Renamed(PathBuf),
}

/// What was about to happen when CUE asked about the transcript.
#[derive(Clone, PartialEq, Debug)]
pub enum Then {
    /// Only the window is closed.
    Nothing,
    Open(Vec<PathBuf>),
    /// This file is read as a transcript, whatever its name ends in.
    Read(PathBuf),
    Listen,
    Close,
}

const TEXTS: [&str; 5] = ["txt", "srt", "vtt", "sbv", "md"];
const FONTS: [&str; 4] = ["ttf", "otf", "ttc", "otc"];

/// The end of a file's name, in small letters.
fn ending(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// The words of a caption, cut short for a message.
fn in_short(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= 40 { text } else { text.chars().take(38).collect::<String>().trim_end().to_string() + "…" }
}

/// What a message calls these captions, and "it" or "them".
fn these(all: &[&Caption], filter: &Filter) -> (String, &'static str) {
    match all {
        [one] if one.text.trim().is_empty() => ("an empty caption".into(), "it"),
        [one] => (format!("\"{}\"", in_short(&filter.hide(&one.text))), "it"),
        _ => (tools::count(all.len(), "caption"), "them"),
    }
}

/// Captions that were copied, and who says each of them.
#[derive(Clone)]
pub struct Copies {
    /// The video that they are from.
    video: PathBuf,
    all: Vec<(Caption, Speaker)>,
}

/// A box with a person's name, while it is typed in.
#[derive(Clone, PartialEq, Debug)]
pub struct Naming {
    pub who: usize,
    /// The box is in the window for everybody's colour, not in the panel.
    pub wide: bool,
    /// The name before that.
    pub old: String,
}

/// A time that is being typed. It counts once its box is left.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TypedTime {
    pub id: u64,
    /// The start of the caption, not its end.
    pub start: bool,
    pub value: f64,
    /// What stands in the box can be read as a time.
    pub good: bool,
}

/// A video that is still being looked at.
struct Opening {
    path: PathBuf,
    info: Receiver<Result<VideoInfo, String>>,
    /// Somebody said that unsaved captions may be lost.
    sure: bool,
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
    /// The caption that was given a start while the video plays, and how long
    /// it stays selected, so that its end can be set as well.
    begun: Option<(u64, std::ops::Range<f64>)>,
    /// The selection as of the last frame, and where the playhead was when it
    /// was made, used, or last could be seen.
    aimed: (Option<u64>, f64),
    scrubber: Option<Scrubber>,
    pub standby: Option<Standby>,
    /// When the video had to start from nothing. A key that is held asks for
    /// that many times a second, so it stands still until `again`.
    asked: Instant,
    pub again: Option<Instant>,
    /// Somebody listens to single captions, so their starts are kept ready.
    hears: bool,
    /// When a key or the mouse was last used, or the video last played.
    pub touched: Instant,
    pub picture: Option<TextureHandle>,
    pub wave: Option<media::Wave>,
    pub speed: f64,
    pub volume: f32,
    /// How loud it was before the sound was switched off.
    muted: f32,

    pub selected: Option<u64>,
    /// Several captions chosen together. Only counts while `selected` is one of them.
    pub group: BTreeSet<u64>,
    pub reveal: bool,
    /// Where a selection made with Shift began, and its other end.
    head: Option<(u64, u64)>,
    pub copies: Option<Copies>,
    /// The keys that cut or paste have not been let go yet.
    cutting: bool,
    pasting: bool,
    /// Put the cursor in the selected caption's text box on the next frame.
    pub edit_text: bool,
    /// The caption that is being typed in on the video itself.
    pub typing: Option<ui::typing::Typing>,
    /// The text box in the panel that is typed in, and its caption.
    pub text_box: Option<(egui::Id, u64)>,
    /// Whom moving and resizing is for: what was chosen last, or less if the
    /// selected caption has a place or size of its own already.
    pub scope: Scope,
    pub wanted_scope: Scope,
    pub dialog: Option<Dialog>,
    pub tab: Tab,
    pub settings: Settings,
    pub settings_file: PathBuf,
    settings_saved: Settings,
    /// Recent videos that still exist.
    pub recent: Vec<PathBuf>,
    pub find: Option<Find>,
    pub fonts: ui::font_list::FontList,
    /// The list of effects is open.
    pub effect_list: Option<ui::effect_list::Picking>,
    /// Where each visible row of the caption list was last drawn.
    pub rows: Vec<(u64, egui::Rect)>,
    pub draft: String,
    /// The draft before anything was typed in it.
    script: String,
    /// How many drafts there were. Each has an undo list of its own.
    pub drafts: usize,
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
    /// Errors that are shown after that one.
    later: VecDeque<String>,
    opening: Option<Opening>,
    /// Transcripts and other files for the video that is being opened.
    waiting: Vec<PathBuf>,
    /// How long the window may stand still for a video to open.
    pub patience: Duration,
    /// Whether files can be dropped on the window.
    pub drops: bool,
    /// The dropped files on Wayland.
    #[cfg(target_os = "linux")]
    pub wayland: Option<std::sync::Arc<crate::wayland::Files>>,
    pub shortcuts: ui::dialogs::ShortcutList,
    pub show_licences: bool,
    /// The Censor window shows all swear words that CUE knows, and whether
    /// with their stars.
    pub word_list: Option<bool>,
    /// The person whose name is being typed.
    pub naming: Option<Naming>,
    /// A start or end time that is being typed.
    pub typed_time: Option<TypedTime>,
    /// The caption that was right-clicked, and where.
    pub menu: Option<(u64, egui::Pos2)>,
    /// Captions are being moved with Alt held down.
    nudged: bool,
    /// Tab was used last, not the mouse.
    tabbed: bool,

    /// Where the captions go, for this project and this caption being typed in.
    placed: (Doc, Option<u64>, Arc<Vec<crate::layout::Placed>>),
    wraps: crate::layout::Wraps,
    /// Finds the words that get stars.
    filter: Arc<Filter>,
    /// How often each of them is in this project.
    censored: (Doc, Arc<Vec<Found>>),
    /// These captions show how they move, since this moment.
    pub demo: Option<(Vec<u64>, Instant)>,
    pub masks: HashMap<ui::preview::MaskKey, ui::preview::Masks>,
    pub drag: Option<ui::preview::Drag>,
    pub resize: Option<ui::preview::Resize>,
    /// Where the video is on screen.
    pub stage: egui::Rect,
    pub timeline: ui::timeline::Timeline,
    /// What windows for choosing a file are made from.
    pub files: rfd::FileDialog,
    /// Set when CUE opens: whether its window was never opened before.
    pub new_window: Option<bool>,
    title: String,
    picks: (Sender<Picked>, Receiver<Picked>),
    picking: Arc<std::sync::atomic::AtomicBool>,
}

/// Captions of one person that start this soon after each other can be joined.
const JOIN: f64 = 2.0;
/// With less than this between them they touch: no picture fits in there.
const TOUCH: f64 = 0.02;
/// No end of a caption can be moved closer to the other one than this.
const SHORTEST: f64 = 0.05;
/// How long a file may keep the window waiting.
const PATIENCE: Duration = Duration::from_millis(400);
const VOLUME: f32 = 0.8;
/// How long a message stays in the top bar.
const MESSAGE: Duration = Duration::from_secs(8);
/// How much bigger a caption becomes for shouting.
const SHOUT: f32 = 1.35;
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
            begun: None,
            aimed: (None, 0.0),
            scrubber: None,
            standby: None,
            asked: Instant::now(),
            again: None,
            hears: false,
            touched: Instant::now(),
            picture: None,
            wave: None,
            speed: 1.0,
            volume: settings.volume.unwrap_or(VOLUME).clamp(0.0, 1.0),
            muted: 0.0,
            selected: None,
            group: BTreeSet::new(),
            reveal: false,
            head: None,
            copies: None,
            cutting: false,
            pasting: false,
            edit_text: false,
            typing: None,
            text_box: None,
            scope: Scope::All,
            wanted_scope: Scope::All,
            dialog: None,
            tab: Tab::Caption,
            recent: existing(settings.recent.clone()),
            settings_saved: settings.clone(),
            settings,
            settings_file,
            find: None,
            fonts: Default::default(),
            effect_list: None,
            rows: Vec::new(),
            draft: String::new(),
            script: String::new(),
            drafts: 0,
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
            later: VecDeque::new(),
            opening: None,
            waiting: Vec::new(),
            patience: PATIENCE,
            drops: can_drop(),
            #[cfg(target_os = "linux")]
            wayland: None,
            shortcuts: Default::default(),
            show_licences: false,
            word_list: None,
            naming: None,
            typed_time: None,
            menu: None,
            nudged: false,
            tabbed: false,
            placed: Default::default(),
            wraps: Default::default(),
            filter: Default::default(),
            censored: Default::default(),
            demo: None,
            masks: HashMap::new(),
            drag: None,
            resize: None,
            stage: egui::Rect::ZERO,
            timeline: Default::default(),
            files: rfd::FileDialog::new(),
            new_window: None,
            title: String::new(),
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
            // Another window may have remembered other things meanwhile.
            self.settings = self.settings.joined(&self.settings_saved, &self.settings_file);
            self.settings.save(&self.settings_file);
            if self.settings.light != ui::is_light() {
                ui::theme(&self.ctx, self.settings.light);
            }
            self.settings_saved = self.settings.clone();
        }
    }

    /// Every choice goes back to how CUE came. What was made or done with CUE
    /// stays: captions, people and the videos opened before.
    pub fn reset_settings(&mut self) {
        self.stop();
        let old = std::mem::take(&mut self.settings);
        self.settings = Settings {
            friends: old.friends,
            recent: old.recent,
            places: old.places,
            fonts: old.fonts,
            update_shown: old.update_shown,
            keep_file: old.keep_file,
            ..Default::default()
        };
        self.volume = VOLUME;
        self.speed = 1.0;
        (self.scope, self.wanted_scope) = (Scope::All, Scope::All);
        self.tap_who = None;
        self.whisper_model = Model::Small;
        self.retime_all = false;
        self.language = "en";
        self.timeline.fit();
        if let Some(i) = &self.info {
            self.doc.style = Style::for_frame(i.width, i.height);
        }
        // The words that somebody wrote were work, so they stay for later.
        let words = std::mem::take(&mut self.doc.censor.words);
        self.doc.censor = Censor { words, ..Default::default() };
        self.settings.censor = self.doc.censor.clone();
        self.doc.sound = None;
        self.keep_settings();
        self.say("All settings are as CUE came.");
    }

    /// Shows an error, after any that is still on the screen.
    pub fn fail(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.error.is_none() {
            self.error = Some(text);
        } else if self.error.as_ref() != Some(&text) && !self.later.contains(&text) {
            self.later.push_back(text);
        }
    }

    /// The error on the screen was read.
    pub fn next_error(&mut self) {
        self.error = self.later.pop_front();
    }

    /// Shows a message in the top bar for a while.
    pub fn say(&mut self, text: impl Into<String>) {
        self.message = text.into();
        self.message_at = Some(Instant::now());
        self.ctx.request_repaint_after(MESSAGE);
    }
    /// The message, or the name of the video when there is nothing to say.
    pub fn message(&self) -> String {
        if let Some(o) = &self.opening {
            return format!("Opening {}…", o.path.file_name().unwrap_or_default().to_string_lossy());
        }
        if self.message_at.is_some_and(|t| t.elapsed() < MESSAGE) {
            return self.message.clone();
        }
        self.info.as_ref().map_or(String::new(), |i| i.path.file_name().unwrap_or_default().to_string_lossy().into_owned())
    }

    /// A video is taking long to open.
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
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
        // The files that were dropped together wait for the same answer.
        match &mut self.ask {
            Some(Ask::Script(Then::Open(more))) => return more.push(p.into()),
            Some(Ask::Renamed(_)) => return self.waiting.push(p.into()),
            Some(_) => return,
            None => {}
        }
        let ext = ending(p);
        let (text, font) = (TEXTS.contains(&ext.as_str()), FONTS.contains(&ext.as_str()));
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let copy = is_copy(p);
        if self.opening.is_some() && (text || font || copy) {
            return self.waiting.push(p.into());
        }
        // A transcript may also be typed before its video is there.
        if self.typed() && !font && (text || copy || self.info.is_some()) {
            self.ask = Some(Ask::Script(Then::Open(vec![p.into()])));
            return;
        }
        if text {
            self.open_transcript(p);
        } else if font {
            self.doc.style.font = Some(tools::absolute(p));
        } else if copy {
            self.open_copy(p);
        } else if ext == "json" {
            let Some(video) = name.strip_suffix(".cue.json").map(|v| p.with_file_name(v)) else {
                return self.fail("That is not a CUE project. Choose a video, a transcript, or a file ending in .cue.json.");
            };
            if !video.exists() {
                return self.fail(format!(
                    "These captions belong to {}, which is not beside them any more. If you renamed the video, \
                     open the video itself. CUE then offers you these captions.\n\n{}",
                    video.file_name().unwrap_or_default().to_string_lossy(), p.display()
                ));
            }
            self.open_video(&video);
        } else {
            self.open_video(p);
        }
    }

    /// Opens a copy that CUE kept of a video's captions. The captions the
    /// video has now can be brought back with undo, and are kept as a copy too.
    fn open_copy(&mut self, p: &Path) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let video = p.with_file_name(name.split(".cue.json.bak").next().unwrap_or_default());
        let doc = match model::load(p) {
            Ok(d) => d,
            Err(e) => return self.fail(format!("The captions in this copy cannot be read.\n\n{}: {e}", p.display())),
        };
        if !self.shows(&video) {
            self.open_video(&video);
            if self.opening.is_some() {
                return self.waiting.push(p.into());
            }
            if !self.shows(&video) {
                return; // the reason is on the screen
            }
        }
        self.stop();
        self.end_tap();
        self.finish_edit();
        self.save(true);
        let project = model::project_path(&video);
        if project.is_file() && model::keep_copy(&project).is_err() {
            return self.fail("The captions of this video could not be copied, so nothing was changed. Is the drive full?");
        }
        self.doc = doc;
        self.dialog = None;
        self.ask = None;
        self.select_only(None);
        self.finish_edit();
        self.say(format!("These captions are from {name}. Undo brings back the others."));
    }

    /// Whether this is the video that is open.
    fn shows(&self, video: &Path) -> bool {
        self.info.as_ref().is_some_and(|i| tools::absolute(&i.path) == tools::absolute(video))
    }

    pub fn open_video(&mut self, p: &Path) {
        self.look_at(p, false);
    }

    /// Finds out about a video on another thread. The window waits a moment for
    /// it, which is enough unless the drive is asleep or far away.
    fn look_at(&mut self, p: &Path, sure: bool) {
        let (tx, info) = channel();
        let (path, ctx) = (p.to_path_buf(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(media::probe(&path));
            ctx.request_repaint();
        });
        self.opening = None;
        match info.recv_timeout(self.patience) {
            Ok(r) => self.looked_at(p, r, sure),
            Err(_) => self.opening = Some(Opening { path: p.into(), info, sure }),
        }
    }

    fn looked_at(&mut self, p: &Path, info: Result<VideoInfo, String>, sure: bool) {
        let info = match info {
            Ok(i) => i,
            Err(e) => return self.fail(e),
        };
        if !sure {
            self.save_all();
            if self.unsaved.is_some() {
                self.ask.get_or_insert(Ask::Open(p.into()));
                return;
            }
        }
        self.show_video(info);
    }

    /// Goes on with a video that took long to open.
    fn go_on_opening(&mut self) {
        if self.locked() || self.ask.is_some() {
            return;
        }
        let Some(o) = &self.opening else { return };
        let info = match o.info.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Ok(r) => r,
            Err(_) => Err(media::cannot_open(&o.path, "CUE made a mistake while opening it.")),
        };
        let o = self.opening.take().unwrap();
        self.looked_at(&o.path, info, o.sure);
        if !self.shows(&o.path) {
            // A copy would have CUE look for this video again, for ever.
            self.waiting.retain(|p| !is_copy(p));
        }
        self.open_waiting();
    }

    fn open_waiting(&mut self) {
        for p in std::mem::take(&mut self.waiting) {
            self.open_path(&p);
        }
    }

    fn show_video(&mut self, mut info: VideoInfo) {
        // The look used last, but in the usual place: where the captions went
        // in another video depends on what was in that one.
        let usual = Style::for_frame(info.width, info.height);
        let style = match self.settings.style(info.width, info.height).clone() {
            Some(s) => Style { pos: usual.pos, ..s },
            None => usual,
        };
        let (censor, sound) = (self.settings.censor.clone(), self.settings.sound);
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
                Err(e) if e == model::NEWER => {
                    return self.fail(format!(
                        "The captions of this video were made with a newer version of CUE. Update CUE to open them. Nothing was changed.\n\n{}",
                        p.display()
                    ));
                }
                Err(e) => {
                    // Without a copy, the next save would be the end of it.
                    let Ok(backup) = model::keep_copy(p) else {
                        return self.fail(format!(
                            "This video has saved captions, but they cannot be read at the moment. Another program may be using the file. \
                             Wait a little, then open the video again.\n\n{}: {e}", p.display()
                        ));
                    };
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
        self.select_only(None);
        self.job = None;
        self.naming = None;
        self.typed_time = None;
        self.menu = None;
        self.find = None;
        self.picture = None;
        self.t = 0.0;
        // Captions already loaded before any video belong to this one.
        let first = self.info.is_none();
        let carry = first && !self.doc.captions.is_empty();
        if !first {
            // Windows about the video before are not about this one.
            self.dialog = None;
            self.draft.clear();
            self.script.clear();
            self.parsed = Parsed::default();
        }
        // Unless it has some of its own. Then the new ones are only offered.
        let offer = first && found.is_some() && !self.parsed.lines.is_empty();
        self.writing = false;
        self.unsaved = None;
        self.disk = project.and_then(|p| model::stamp(&p).map(|s| (p, s)));
        self.saved = found.clone().unwrap_or_default();
        let none = found.is_none() && damaged.is_none() && !carry && (self.parsed.lines.is_empty() || !first);
        self.doc = match found {
            Some(d) => d,
            None if carry => Doc { style, censor, sound, ..std::mem::take(&mut self.doc) },
            None => Doc { style, censor, sound, ..Default::default() },
        };
        if let Some(e) = damaged {
            // The damaged file stays as it is until there is something to save.
            if !carry {
                self.saved = self.doc.clone();
            }
            self.fail(e);
        }
        self.history.reset(&self.doc);
        self.settings.remember_video(&info.path);
        self.keep_settings();
        let ctx = self.ctx.clone();
        self.scrubber = Some(Scrubber::new(&info, move || ctx.request_repaint()));
        info.choose_sound(self.doc.sound);
        self.ready_sound(&info);
        let place = self.settings.place(&info.path, info.duration);
        self.timeline = Default::default();
        let title = format!("{}  {}×{}  {}", info.path.file_name().unwrap_or_default().to_string_lossy(), info.width, info.height, ui::clock(info.duration));
        self.say(title);
        self.info = Some(info);
        self.placed = Default::default();
        self.seek(place);
        if self.doc.captions.is_empty() || offer {
            self.dialog = Some(Dialog::Transcript);
        }
        if let Some(p) = self.info.as_ref().filter(|_| none).and_then(|i| model::left_behind(&i.path, i.duration)) {
            self.ask.get_or_insert(Ask::Renamed(p));
        }
    }

    /// Gets the sound of this video ready to be played and drawn.
    fn ready_sound(&mut self, info: &VideoInfo) {
        self.standby = Some(Standby::new(info));
        let ctx = self.ctx.clone();
        self.wave = media::Wave::start(info, move || ctx.request_repaint());
    }

    /// Plays, shows and listens to another sound track of the video.
    pub fn choose_sound(&mut self, n: usize) {
        let Some(info) = &self.info else { return };
        let first = info.sounds().next().map(|t| t.0);
        let name = info.sound_name(n);
        self.doc.sound = Some(n).filter(|n| Some(*n) != first);
        // Whoever records the voices on a track of their own does it every time.
        self.settings.sound = self.doc.sound;
        self.keep_settings();
        self.say(format!("You hear {name}. The exported video keeps every track."));
    }

    /// The next sound track, and after the last one the first again.
    pub fn next_sound(&mut self) {
        let Some(info) = &self.info else { return };
        let all: Vec<usize> = info.sounds().map(|t| t.0).collect();
        if let Some(n) = all.iter().find(|n| **n > info.sound).or(all.first()).copied() {
            self.choose_sound(n);
        }
    }

    /// Another sound track was chosen, or that was undone.
    fn follow_sound(&mut self) {
        let wanted = self.doc.sound;
        if !self.info.as_mut().is_some_and(|i| i.choose_sound(wanted)) {
            return;
        }
        let on = self.player.is_some() && self.tap.is_none();
        self.stop();
        if let Some(info) = self.info.clone() {
            self.ready_sound(&info);
        }
        if on {
            self.play();
        }
    }

    /// Uses the captions of a video that is gone: this is that video, under a
    /// new name.
    fn take_over(&mut self, old: &Path) {
        match model::load(old) {
            Ok(d) => self.doc = d,
            Err(e) => return self.fail(format!("These captions cannot be read.\n\n{}: {e}", old.display())),
        }
        self.history.reset(&self.doc);
        self.dialog = None;
        self.save(true);
        if self.unsaved.is_none() && self.ask.is_none() {
            // They are beside the video now, under its new name. The old file
            // is not offered again, but stays, in case it was another video.
            let _ = std::fs::rename(old, model::backup_path(old));
        }
        self.select_only(self.doc.captions.first().map(|c| c.id));
        self.reveal = true;
        self.say("The captions belong to this video again.");
    }

    /// Does what was asked about, or leaves things as they are.
    pub fn answer(&mut self, yes: bool) {
        let Some(ask) = self.ask.take() else { return };
        self.restarting &= yes;
        match ask {
            Ask::Open(p) if yes => self.look_at(&p, true),
            Ask::Script(then) if yes => {
                self.draft = self.script.clone();
                self.drafts += 1;
                self.parsed = Parsed::default();
                self.dialog = None;
                match then {
                    Then::Nothing => {}
                    Then::Open(files) => files.iter().for_each(|p| self.open_path(p)),
                    Then::Read(p) => self.open_transcript(&p),
                    Then::Listen => self.start_listening(true),
                    Then::Close => {
                        self.closing = true;
                        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            Ask::Renamed(p) => {
                if yes {
                    self.take_over(&p);
                }
                self.open_waiting();
            }
            Ask::Close | Ask::Busy if yes => {
                self.closing = true;
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Ask::Changed => self.settle(yes),
            Ask::Reset if yes => self.reset_settings(),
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
            model::save(&self.doc, Some(info.duration), &backup)
        };
        let theirs = if mine { Ok(None) } else { model::load(&project).map(Some) };
        let theirs = match kept.and(theirs) {
            Ok(t) => t,
            Err(e) => {
                return self.fail(format!("The two versions could not be sorted out, so nothing was changed. CUE will ask again.\n\n{e}"));
            }
        };
        self.disk = model::stamp(&project).map(|s| (project, s));
        self.unsaved = None;
        if let Some(d) = theirs {
            // Its lines are not the ones that were being tapped or repeated.
            self.stop();
            self.tap = None;
            self.saved = d.clone();
            self.doc = d;
            self.select_only(None);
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
            self.drafts += 1;
            self.parsed = Parsed::default();
            self.script = self.draft.clone();
        }
        self.dialog = Some(Dialog::Transcript);
    }

    /// Closes the transcript window, but asks first if something was typed.
    pub fn close_script(&mut self) {
        if self.typed() {
            self.ask.get_or_insert(Ask::Script(Then::Nothing));
        } else {
            self.dialog = None;
        }
    }

    /// The transcript window has changes in it that were not used yet.
    fn typed(&self) -> bool {
        self.dialog == Some(Dialog::Transcript) && self.draft.trim() != self.script.trim()
    }

    /// Writes captions from the video, but asks first if a transcript was typed.
    pub fn write_from_video(&mut self) {
        if self.typed() {
            self.ask.get_or_insert(Ask::Script(Then::Listen));
        } else {
            self.start_listening(true);
        }
    }

    /// Reads the transcript again after it was changed.
    pub fn read_draft(&mut self) {
        let friends = &self.settings;
        let people: Vec<&str> = self.doc.speakers.iter().map(|s| s.name.trim()).collect();
        self.parsed = transcript::parse_with(&self.draft, &people, &|n| friends.colour_of(n).is_some());
    }

    pub fn open_transcript(&mut self, p: &Path) {
        if self.locked() {
            return;
        }
        if self.typed() {
            self.ask.get_or_insert(Ask::Script(Then::Read(p.into())));
            return;
        }
        match std::fs::read(p) {
            Ok(b) => {
                self.stop();
                self.end_tap();
                self.copied = false;
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if b.trim_ascii().is_empty() {
                    return self.fail(format!("There is nothing in {name}."));
                }
                self.draft = decode(&b);
                self.drafts += 1;
                self.script = self.draft.clone();
                self.read_draft();
                self.dialog = Some(Dialog::Transcript);
            }
            Err(e) => self.fail(media::cannot_open(p, &e.to_string())),
        }
    }

    pub fn use_draft(&mut self) {
        self.stop();
        self.tap = None;
        self.tap_who = None;
        self.group.clear();
        let old = std::mem::take(&mut self.doc.captions);
        let before: BTreeSet<usize> = old.iter().map(|c| c.speaker).collect();
        let people = self.doc.speakers.len();
        transcript::apply(&self.parsed, &mut self.doc);
        let same = transcript::keep_old(old, &self.parsed.lines, &mut self.doc.captions);
        self.script = self.draft.clone();
        // Drop people left over from a previous transcript, but not those who
        // were just added to this one.
        let mut keep = Vec::new();
        let speaks: BTreeSet<usize> = self.doc.captions.iter().map(|c| c.speaker).collect();
        for i in 0..self.doc.speakers.len() {
            let new = same && i < people && !before.contains(&i);
            if new || speaks.contains(&i) {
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
            if before.contains(&keep[i]) || !speaks.contains(&keep[i]) {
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
                s.color = model::free_colour(&used);
                used.push(s.color);
            }
        }
        self.selected = self.doc.captions.first().map(|c| c.id);
        self.dialog = Some(Dialog::Colours);
    }

    /// Opens a file window without freezing the app.
    pub fn pick(&mut self, what: impl FnOnce(rfd::FileDialog) -> Option<Picked> + Send + 'static) {
        use std::sync::atomic::Ordering;
        if self.picking.swap(true, Ordering::Relaxed) {
            return self.say("A window for choosing a file is open already. It may be behind this one.");
        }
        let mut d = self.files.clone();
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

    pub fn pick_video(&mut self) {
        self.pick(|d| {
            d.add_filter("Video", &["mp4", "mov", "mkv", "avi", "webm", "m4v", "mts", "wmv"])
                .add_filter("All files", &["*"])
                .pick_file()
                .map(Picked::Video)
        });
    }
    pub fn pick_transcript(&mut self) {
        self.pick(|d| {
            d.add_filter("Transcript", &TEXTS)
                .add_filter("All files", &["*"])
                .pick_file()
                .map(Picked::Transcript)
        });
    }
    pub fn pick_font(&mut self) {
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

    pub fn pick_words(&mut self, form: transcript::Form) {
        let Some(info) = &self.info else { return };
        let stem = info.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let ext = form.extension();
        let name = if ext == "txt" { format!("{stem} transcript.txt") } else { format!("{stem}.{ext}") };
        self.pick(move |d| {
            let p = d.add_filter("Transcript", &[ext]).set_file_name(name).save_file()?;
            Some(Picked::Words(form, chosen_path(p, ext)))
        });
    }

    pub fn export_words(&mut self, form: transcript::Form, path: &Path) {
        self.finish_edit();
        let text = transcript::write(&self.doc.shown(), form, !self.settings.hide_names);
        match std::fs::write(path, text) {
            Ok(()) => {
                self.dialog = None;
                self.say(format!("Saved {}.", path.file_name().unwrap_or_default().to_string_lossy()));
            }
            Err(e) => self.fail(format!("The transcript could not be saved there. Choose another folder, or check that the drive is not full.\n\n{}: {e}", path.display())),
        }
    }

    pub fn pick_export(&mut self, kind: export::Kind) {
        let Some(info) = &self.info else { return };
        let suggested = kind.suggested_path(&info.path);
        self.pick(move |d| {
            let name = suggested.file_name()?.to_string_lossy().into_owned();
            let p = d.add_filter("Video", &[kind.extension()]).set_file_name(name).save_file()?;
            Some(Picked::Export(kind, chosen_path(p, kind.extension())))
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

    /// The same while the mouse moves the playhead.
    pub fn scrub(&mut self, t: f64) {
        self.stop();
        self.t = t.clamp(0.0, self.duration());
        if let Some(s) = &self.scrubber {
            s.drag(self.t);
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
        self.heard = None;
        if let Some(s) = &self.scrubber {
            s.rest();
        }
        self.ctx.request_repaint();
        let (start, was_due) = (self.start_at(self.t), self.again.take().is_some_and(|at| at <= Instant::now()));
        let mut old = self.player.take();
        let near = old.take_if(|p| p.near(start.t, start.speed));
        if let Some(mut p) = near.or_else(|| self.standby.as_ref()?.take(&start)) {
            p.go(start.t, self.volume);
            self.player = Some(p);
            return;
        }
        let held = std::mem::replace(&mut self.asked, Instant::now()).elapsed() < Duration::from_millis(250);
        if let Some(p) = old.as_mut().filter(|_| held && !was_due) {
            p.rest();
            (self.player, self.again) = (old, Some(Instant::now() + Duration::from_millis(120)));
            return;
        }
        drop(old); // its sound ends before the new one begins
        match Player::start(info, start.t, start.speed, self.volume, start.card) {
            Ok(p) => self.player = Some(p),
            Err(e) => self.fail(e),
        }
    }

    fn start_at(&self, t: f64) -> Start {
        Start { t, speed: self.speed, card: !self.settings.no_card_playback }
    }

    /// Keeps players ready for where the video may have to play next: from the
    /// playhead, and from the start of the caption that somebody listens to.
    /// Not for a window that nobody uses. They need memory, and on Windows a
    /// video cannot be renamed or replaced as long as one has it open.
    fn prepare(&mut self) {
        const IDLE: Duration = Duration::from_secs(120);
        self.follow_sound();
        let (Some(standby), Some(info)) = (&self.standby, &self.info) else { return };
        let (in_front, used) = self.ctx.input(|i| (i.focused, !i.events.is_empty()));
        let left = IDLE.saturating_sub(self.touched.elapsed());
        if used || self.player.is_some() {
            self.touched = Instant::now();
        }
        let mut places = Vec::new();
        if in_front && !left.is_zero() && !self.hidden_away() && !self.locked() {
            let moment = Duration::from_millis(120);
            let selected = self.selected.and_then(|id| self.caption(id)?.span());
            if let Some((a, _)) = selected.filter(|_| self.looping.is_some()) {
                places.push((self.start_at(a), moment));
            } else if self.player.is_none() {
                let t = if self.t >= self.duration() - 0.05 { 0.0 } else { self.t };
                let here = self.start_at(t);
                places.push((here, moment));
                // For a 4K video each of them needs half a gigabyte. But a new
                // one can do for both if the caption has only just begun.
                let second = self.hears && info.width * info.height <= 2560 * 1440;
                let both = |a: f64| t - a < LEAP && !standby.waits(&here);
                if let Some((a, _)) = selected.filter(|(a, b)| *a < t && t < *b && (second || both(*a))) {
                    places.push((self.start_at(a), Duration::from_secs(1)));
                }
            }
            self.ctx.request_repaint_after(left);
        }
        standby.want(places);
    }

    /// Heard at once, also while the video plays.
    pub fn set_volume(&mut self, v: f32) {
        self.volume = v;
        if let Some(p) = &self.player {
            p.set_volume(v);
        }
    }

    /// Switches the sound off, or on again as loud as it was.
    pub fn mute(&mut self) {
        let was = std::mem::replace(&mut self.muted, self.volume);
        self.set_volume(if self.volume > 0.0 { 0.0 } else if was > 0.0 { was } else { 1.0 });
    }

    pub fn stop(&mut self) {
        self.looping = None;
        self.once = None;
        let elsewhere = self.again.take().is_some();
        match self.player.take() {
            Some(p) if !elsewhere => self.rest(p),
            Some(_) => self.seek(self.t),
            None => {}
        }
    }

    /// The video stands still, and can go on at once. The playhead goes to where
    /// the picture on the screen belongs, so that this one can stay. Otherwise
    /// the right one has to be looked for.
    fn rest(&mut self, mut p: Player) {
        let shown = |t: f64| self.doc.captions.iter().filter(move |c| c.span().is_some_and(|(a, b)| a <= t && t < b)).map(|c| c.id);
        let seen = p.rest().filter(|t| shown(*t).eq(shown(self.t)));
        self.t = seen.unwrap_or(self.t);
        match &self.scrubber {
            Some(s) if seen.is_some() => s.settle(self.t),
            Some(s) => s.request(self.t),
            None => {}
        }
        if let Some(s) = &self.standby {
            s.keep(self.start_at(self.t), p);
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
        let Some(id) = self.needed() else { return };
        let Some((start, _)) = self.caption(id).and_then(|c| c.span()) else { return self.say("This caption has no time yet.") };
        if self.too_late(start) {
            return;
        }
        self.stop();
        self.t = start;
        self.play();
        self.looping = Some(id);
        self.hears = true;
    }

    /// Plays a caption to its end, to hear who says it.
    pub fn play_once(&mut self, id: u64) {
        let Some((start, _)) = self.caption(id).and_then(|c| c.span()) else { return };
        if self.too_late(start) {
            return;
        }
        self.stop();
        self.t = start;
        self.play();
        self.once = Some(id);
        self.hears = true;
    }

    /// The same for the selected caption, also while it is being typed in.
    pub fn hear(&mut self) {
        let Some(id) = self.needed() else { return };
        if self.caption(id).is_some_and(|c| c.span().is_none()) {
            return self.say("This caption has no time yet.");
        }
        self.play_once(id);
    }

    /// There is nothing to play there. Playing would begin at the start.
    fn too_late(&mut self, start: f64) -> bool {
        let late = start >= self.duration() - 0.05;
        if late {
            self.stop();
            self.say("This caption is after the end of the video.");
        }
        late
    }

    /// The caption at this moment. Of several, the one that began last.
    fn spoken(&self, t: f64) -> Option<u64> {
        let spans = self.doc.captions.iter().filter_map(|c| c.span().map(|s| (c.id, s)));
        let now = spans.filter(|(_, (a, b))| *a <= t && t < *b);
        now.max_by(|a, b| a.1 .0.total_cmp(&b.1 .0)).map(|n| n.0)
    }

    /// One without a time waits for it, and a group is there to be changed
    /// together. Moving through the video does not take them away.
    fn keeps_selection(&self) -> bool {
        self.selected.and_then(|id| self.caption(id)).is_some_and(|c| c.span().is_none()) || self.chosen().len() > 1
    }

    /// The mouse moved the playhead here from another moment. As while it
    /// plays, the caption that is reached is selected. One that was chosen by
    /// hand stays until the next one begins, also where they overlap.
    pub fn follow_scrub(&mut self, from: f64) {
        if self.tap.is_some() || self.keeps_selection() {
            return;
        }
        let here = self.selected.and_then(|id| self.caption(id)?.span()).is_some_and(|(a, b)| a <= self.t && self.t < b);
        let Some(id) = self.spoken(self.t).filter(|id| !here || self.spoken(from) != Some(*id)) else { return };
        if self.selected != Some(id) {
            self.select_only(Some(id));
            self.reveal = true;
        }
    }

    /// While the video plays, the caption that is being spoken is the selected
    /// one, so that every key changes what is on the screen.
    fn follow(&mut self) {
        let busy = self.tap.is_some() || self.looping.is_some() || self.once.is_some() || self.dialog.is_some();
        if self.player.is_none() || busy || self.keeps_selection() {
            return;
        }
        // What an open menu does is for the caption that it was opened on.
        if self.ctx.text_edit_focused() || self.ctx.input(|i| i.pointer.any_down()) || egui::Popup::is_any_open(&self.ctx) {
            return;
        }
        self.begun = self.begun.take().filter(|b| Some(b.0) == self.selected && b.1.contains(&self.t));
        if self.begun.is_some() {
            return;
        }
        if let Some(id) = self.spoken(self.t).filter(|id| Some(*id) != self.heard) {
            self.heard = Some(id);
            if self.selected != Some(id) {
                self.select_only(Some(id));
                self.reveal = true;
            }
        }
    }

    fn show_frame(&mut self, f: Frame) {
        let img = egui::ColorImage::from_rgba_premultiplied([f.w, f.h], &f.rgba);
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
        let typed = self.typing.as_ref().map(|t| t.id);
        if let Some(i) = self.info.as_ref().filter(|_| self.placed.0 != self.doc || self.placed.1 != typed) {
            let placed = crate::layout::place_with(&self.doc, &self.font, i.width, i.height, typed, &mut self.wraps);
            self.placed = (self.doc.clone(), typed, Arc::new(placed));
        }
        self.placed.2.clone()
    }

    /// Finds the words that get stars. Made again only when others were chosen,
    /// as somebody may have a list of thousands.
    pub fn filter(&mut self) -> Arc<Filter> {
        if self.filter.censor != self.doc.censor {
            self.filter = Arc::new(self.doc.censor.filter());
        }
        self.filter.clone()
    }

    /// Which words get stars, and how often. Counted again only when something
    /// changed.
    pub fn censored(&mut self) -> Arc<Vec<Found>> {
        if self.censored.0 != self.doc {
            let found = self.filter().found(self.doc.captions.iter().map(|c| c.text.as_str()));
            self.censored = (self.doc.clone(), Arc::new(found));
        }
        self.censored.1.clone()
    }

    /// The selected caption. Says so if there is none, because a key was
    /// pressed that needs one.
    fn needed(&mut self) -> Option<u64> {
        let one = self.selected.filter(|id| self.caption(*id).is_some());
        if one.is_none() {
            self.say(if self.doc.captions.is_empty() { "There are no captions yet. Press N to add one here." } else { "Select a caption first." });
        }
        one
    }

    /// If the playhead was moved away from the selected caption, to where only
    /// one other shows, that one is selected: a key changes what can be seen.
    fn aim(&mut self) {
        let Some(id) = self.selected.filter(|id| self.aimed == (Some(*id), self.aimed.1) && self.aimed.1 != self.t) else { return };
        let there = |c: &&Caption| c.span().is_some_and(|(a, b)| a <= self.t && self.t < b);
        let away = self.caption(id).is_some_and(|c| c.span().is_some() && !there(&c));
        if self.player.is_some() || self.group.len() > 1 || !away {
            return;
        }
        let mut now = self.doc.captions.iter().filter(there).map(|c| c.id);
        if let (Some(one), None) = (now.next(), now.next()) {
            self.select_only(Some(one));
            self.reveal = true;
        }
    }

    /// Whom moving or resizing this caption is for. One that was given a place
    /// or a size of its own keeps it for itself.
    pub fn scope_of(&self, id: u64) -> Scope {
        let Some(c) = self.caption(id) else { return self.wanted_scope };
        let s = &self.doc.speakers[c.speaker];
        match self.wanted_scope {
            _ if c.pos.is_some() || c.scale.is_some() => Scope::Caption,
            Scope::All if s.pos.is_some() || s.scale.is_some() => Scope::Speaker,
            wanted => wanted,
        }
    }

    /// Says who was moved or resized along with a caption.
    pub fn say_scope(&mut self, id: u64, scope: Scope, moved: bool) {
        let Some(k) = self.caption(id).map(|c| c.speaker) else { return };
        let what = if moved { "Moved" } else { "Resized" };
        if self.doc.captions.iter().any(|c| c.id != id && (scope == Scope::All || c.speaker == k)) {
            match scope {
                Scope::All => self.say(format!("{what} every caption. To change only one, choose \"This one\" at the right.")),
                Scope::Speaker => self.say(format!("{what} all captions of {}.", self.doc.speakers[k].name)),
                Scope::Caption => {}
            }
        }
    }

    /// The selected caption is meant, wherever the playhead is now.
    pub fn aim_here(&mut self) {
        self.aimed.1 = self.t;
    }

    /// Selects this caption and no other, or nothing at all.
    pub fn select_only(&mut self, id: Option<u64>) {
        self.selected = id;
        self.group.clear();
        self.head = None;
    }

    /// Finishes one caption, and starts typing in the next while it is heard.
    pub fn edit_next(&mut self, id: u64) {
        self.finish_edit();
        let at = self.doc.captions.iter().position(|c| c.id == id).map_or(0, |i| i + 1);
        let Some(next) = self.doc.captions.get(at).map(|c| c.id) else {
            return self.say("That was the last caption.");
        };
        self.select_only(None);
        self.edit(next);
        self.reveal = true;
        if self.info.as_ref().is_some_and(|i| i.audio_codec.is_some()) {
            self.play_once(next);
        }
    }

    /// Selects a caption and starts typing in it.
    pub fn edit(&mut self, id: u64) {
        self.stop();
        self.group.clear();
        let showing = self.caption(id).and_then(|c| c.span()).is_some_and(|(a, b)| a <= self.t && self.t < b);
        self.select(id, !showing);
        self.edit_text = true;
        self.tab = Tab::Caption;
    }

    /// The same, but on the video. `at` is where it was clicked.
    pub fn edit_on_video(&mut self, id: u64, at: Option<egui::Pos2>) {
        self.edit(id);
        self.type_on_video(at);
    }

    /// Moves typing that is about to begin from the text box to the video.
    pub fn type_on_video(&mut self, at: Option<egui::Pos2>) {
        let shown = self.selected.filter(|id| self.caption(*id).is_some_and(|c| c.span().is_some()));
        if let (true, Some(id)) = (self.edit_text, shown) {
            self.edit_text = false;
            self.typing = Some(ui::typing::Typing::new(id, at));
        }
    }

    /// Where the playhead goes for a caption: after it has come in, where it is
    /// fully visible, but not after a short one.
    fn landing(&self, c: &Caption) -> f64 {
        let settle = effect::entrance(&self.doc.style.effects).max(effect::entrance(&c.effects)) as f64 / 1000.0 + 0.01;
        c.start.unwrap_or(0.0) + settle.min(c.span().map_or(f64::MAX, |(a, b)| b - a) / 2.0)
    }

    pub fn select(&mut self, id: u64, go: bool) {
        self.selected = Some(id);
        if go {
            if let Some((t, seen)) = self.caption(id).and_then(|c| c.start.map(|t| (t, self.landing(c)))) {
                self.seek(if self.player.is_some() { t } else { seen });
                if self.looping.is_some() {
                    self.looping = Some(id); // what is repeated is what is selected
                }
            } else if self.looping.is_some() {
                self.stop();
            }
        }
        self.aim_here();
    }

    /// The last moment at which a new caption can begin and still be seen.
    fn latest(&self) -> f64 {
        (self.duration() - 0.3).max(0.0)
    }

    pub fn add_caption(&mut self) {
        if self.doc.speakers.is_empty() {
            self.doc.speaker_index("Person 1");
        }
        self.stop(); // it begins with the picture on the screen
        let speaker = self.selected.and_then(|id| self.caption(id)).map_or(0, |c| c.speaker);
        let id = self.doc.next_id();
        let start = self.t.min(self.latest());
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
            check: false, effects: Vec::new()
        });
        self.select_only(Some(id));
        self.reveal = true;
        self.edit_text = true;
        self.tab = Tab::Caption;
    }

    /// Selects every caption of one person.
    pub fn choose_person(&mut self, speaker: usize) {
        self.aim_here();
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
        self.aim_here();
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
        let (gone, filter) = (self.chosen(), self.filter());
        let Some(i) = self.doc.captions.iter().position(|c| gone.contains(&c.id)) else { return };
        let (what, it) = these(&self.doc.captions.iter().filter(|c| gone.contains(&c.id)).collect::<Vec<_>>(), &filter);
        self.say(format!("Deleted {what}. Ctrl+Z brings {it} back."));
        self.doc.captions.retain(|c| !gone.contains(&c.id));
        self.select_only(self.doc.captions.get(i).or(self.doc.captions.last()).map(|c| c.id));
    }

    /// Copies the chosen captions, and takes them away if they are `cut`. Other
    /// programs get their words.
    pub fn copy(&mut self, cut: bool) {
        let filter = self.filter();
        let (Some(_), Some(info)) = (self.needed(), &self.info) else { return };
        let chosen = self.chosen();
        let all: Vec<&Caption> = self.doc.captions.iter().filter(|c| chosen.contains(&c.id)).collect();
        let words = all.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("\n");
        // CUE only hears of Ctrl+V if there is something on the clipboard.
        self.ctx.copy_text(if words.is_empty() { " ".into() } else { words });
        let (what, it) = these(&all, &filter);
        let all = all.into_iter().map(|c| (c.clone(), self.doc.speakers[c.speaker].clone())).collect();
        self.copies = Some(Copies { video: info.path.clone(), all });
        if cut {
            self.delete_selected();
        }
        let done = if cut { "Cut" } else { "Copied" };
        self.say(format!("{done} {what}. Ctrl+V puts {it} at the playhead."));
    }

    /// Puts what was copied at the playhead, as long as it was, and with the same
    /// look. The first one begins there, and others follow as far behind it as
    /// they did before.
    pub fn paste(&mut self) {
        let Some(Copies { video, all }) = self.copies.clone() else {
            return self.say("Nothing is copied yet. Select a caption and press Ctrl+C.");
        };
        let same = self.info.as_ref().is_some_and(|i| i.path == video);
        let first = all.iter().filter_map(|c| c.0.span()).map(|s| s.0).fold(f64::MAX, f64::min);
        let mut end = 0.0;
        let spans = all.iter().map(|(c, _)| {
            // One that had no time yet comes right after the one before it.
            let guess = (end, end + transcript::guess_duration(&c.text));
            let s = c.span().map_or(guess, |(a, b)| (a - first, b - first));
            end = s.1;
            s
        });
        let spans: Vec<(f64, f64)> = spans.collect();
        // All of them have to begin before the video is over.
        let (latest, last) = (self.latest(), spans.iter().fold(0.0, |m, s| s.0.max(m)));
        let at = self.t.min((latest - last).max(0.0));
        if last > 0.0 && at < self.t {
            self.say("They begin before the playhead, or they would not fit in the video.");
        }
        let mut new = BTreeSet::new();
        for ((c, s), (a, b)) in all.into_iter().zip(spans) {
            let speaker = self.who_said(s, same);
            let (id, start) = (self.doc.next_id(), (at + a).min(latest));
            let end = (at + b).min(self.duration().max(start + 0.2));
            self.doc.captions.push(Caption { id, speaker, start: Some(start), end: Some(end), check: false, ..c });
            new.insert(id);
        }
        self.doc.sort_by_time();
        self.select_only(new.first().copied());
        self.group = new;
        self.aim_here();
        self.reveal = true;
    }

    /// The number of a person who said a copied caption. Somebody who is not in
    /// this video comes along, with their look.
    fn who_said(&mut self, s: Speaker, same_video: bool) -> usize {
        let key = |s: &Speaker| s.name.trim().to_lowercase();
        let known = self.doc.speakers.iter().position(|o| key(o) == key(&s));
        // They may have been given another name since. Their colour tells.
        let renamed = || self.doc.speakers.iter().position(|o| same_video && o.color == s.color);
        if let Some(k) = known.or_else(renamed) {
            return k;
        }
        let k = self.doc.speaker_index(&s.name);
        // Two people never get the same colour.
        let taken = self.doc.speakers.iter().any(|o| o.color == s.color);
        let color = if taken { self.doc.speakers[k].color } else { s.color };
        self.doc.speakers[k] = Speaker { color, ..s };
        k
    }

    /// The caption that the playhead is well inside of: the selected one, or
    /// else the one that is showing.
    fn at_playhead(&self) -> Option<usize> {
        let there = |c: &Caption| c.span().is_some_and(|(a, b)| self.t > a + 0.05 && self.t < b - 0.05);
        let all = &self.doc.captions;
        all.iter().position(|c| Some(c.id) == self.selected && there(c)).or(all.iter().rposition(there))
    }

    /// Where a caption can be cut in two at the playhead: its place in the
    /// list, and how much of its text stays in the first half.
    pub fn split_point(&self) -> Option<(usize, usize)> {
        let i = self.at_playhead()?;
        let c = &self.doc.captions[i];
        let (a, b) = c.span()?;
        Some((i, cut(&c.text, (self.t - a) / (b - a))?))
    }

    /// Why there is nothing to split.
    pub fn why_no_split(&self) -> &'static str {
        match self.at_playhead() {
            Some(_) => "A single word cannot be split",
            None => "Put the playhead inside this caption to split it",
        }
    }

    pub fn split(&mut self) {
        let Some((i, n)) = self.split_point() else { return self.say(self.why_no_split()) };
        let (id, t) = (self.doc.next_id(), self.t);
        let c = &mut self.doc.captions[i];
        let (first, second) = (c.text[..n].trim().to_string(), c.text[n..].trim().to_string());
        let new = Caption { id, text: second, start: Some(t), ..c.clone() };
        (c.text, c.end) = (first, Some(t));
        let first = c.id;
        self.doc.captions.insert(i + 1, new);
        self.select_only(Some(first));
        self.aim_here();
    }

    /// The caption that is being typed in, and how many characters are before
    /// the cursor.
    fn cursor(&self) -> Option<(u64, usize)> {
        let on = self.ctx.memory(|m| m.focused())?;
        let on_video = self.typing.as_ref().map(|t| (ui::typing::field(t.id), t.id));
        let (_, id) = on_video.into_iter().chain(self.text_box).find(|b| b.0 == on)?;
        let range = egui::text_edit::TextEditState::load(&self.ctx, on)?.cursor.char_range()?;
        Some((id, range.primary.index.0))
    }

    /// Cuts the caption that is being typed in at the cursor. The time is that
    /// of the playhead if somebody put it inside the caption, or else a guess
    /// from how much is said before the cut. Typing goes on in the second part.
    fn split_at_cursor(&mut self) {
        let Some((id, n)) = self.cursor() else { return };
        let (new, t) = (self.doc.next_id(), self.t);
        let Some(i) = self.doc.captions.iter().position(|c| c.id == id) else { return };
        // Choosing a caption also puts it inside, and hearing one leaves it near
        // the end. Neither means anything.
        let put = (self.landing(&self.doc.captions[i]) - t).abs() > 0.02;
        let c = &mut self.doc.captions[i];
        let at = c.text.char_indices().nth(n).map_or(c.text.len(), |x| x.0);
        let (first, second) = (c.text[..at].trim().to_string(), c.text[at..].trim().to_string());
        if first.is_empty() || second.is_empty() {
            return self.say("Put the cursor between two words to split there.");
        }
        if c.span().is_some_and(|(a, b)| b - a < 0.11) {
            return self.say("This caption is too short to split.");
        }
        let c = c.clone();
        // What was typed before and after this are steps of their own to undo.
        self.finish_edit();
        let Some(i) = self.doc.captions.iter().position(|c| c.id == id) else { return };
        let cut = c.span().map(|(a, b)| {
            let share = first.chars().count() as f64 / (first.chars().count() + second.chars().count()) as f64;
            let cut = if put && t > a + 0.1 && t < b - 0.1 { t } else { a + (b - a) * share };
            cut.clamp(a + 0.05, b - 0.05) // neither part may be too short to be seen
        });
        let end = c.end;
        let second = Caption { id: new, text: second, start: cut.or(c.start), end, ..c.clone() };
        self.doc.captions[i] = Caption { text: first, end: cut.or(end), ..c };
        self.doc.captions.insert(i + 1, second);
        self.finish_edit();
        let on_video = self.typing.take().is_some();
        self.edit(new);
        if on_video {
            self.type_on_video(None);
        }
        self.reveal = true;
    }

    /// Makes the chosen captions bigger, for shouting, or normal again if they
    /// all are.
    pub fn shout(&mut self) {
        if self.needed().is_none() {
            return;
        }
        let (all, back) = (self.chosen(), self.shouted());
        let (speakers, most) = (&self.doc.speakers, 0.3 / self.doc.style.size);
        for c in self.doc.captions.iter_mut().filter(|c| all.contains(&c.id)) {
            let usual = speakers[c.speaker].scale.unwrap_or(1.0);
            c.scale = (!back).then_some((usual * SHOUT).min(most.max(usual)));
        }
        if let Some(id) = self.selected {
            self.scope = self.scope_of(id);
        }
        self.say(if back { "Back to the usual size." } else { "Bigger. Press H again for the usual size." });
    }

    /// Whether all the chosen captions are bigger than their person's others.
    pub fn shouted(&self) -> bool {
        let usual = |c: &Caption| self.doc.speakers[c.speaker].scale.unwrap_or(1.0);
        let big = |c: &Caption| c.scale.is_some_and(|s| s > usual(c) * 1.1);
        let all = self.chosen();
        !all.is_empty() && all.iter().filter_map(|id| self.caption(*id)).all(big)
    }

    /// The effects that the chosen captions have for themselves. None if they differ.
    pub fn own_effects(&self) -> Option<Vec<Effect>> {
        let mut all = self.chosen().into_iter().filter_map(|id| self.caption(id).map(|c| &c.effects));
        let first = all.next()?;
        all.all(|e| e == first).then(|| first.clone())
    }

    /// Changes effects and shows on the video what they do now, `anew` from the
    /// beginning. While a slider moves, that goes on instead.
    pub fn change_effects(&mut self, of: ui::effect_list::Of, anew: bool, change: impl Fn(&mut Vec<Effect>)) {
        let ids = match of {
            ui::effect_list::Of::All => {
                change(&mut self.doc.style.effects);
                self.doc.captions.iter().map(|c| c.id).collect()
            }
            ui::effect_list::Of::Chosen => {
                let ids = self.chosen();
                self.doc.captions.iter_mut().filter(|c| ids.contains(&c.id)).for_each(|c| change(&mut c.effects));
                ids
            }
        };
        self.doc.captions.iter_mut().for_each(|c| c.effects.truncate(effect::MOST));
        if anew || self.demo.is_none() {
            self.demo = Some((ids, Instant::now()));
        }
    }

    /// Whether all the chosen captions shake by themselves.
    pub fn shaking(&self) -> bool {
        let all = self.chosen();
        let shakes = |c: &Caption| c.effects.iter().any(|e| e.kind == Kind::Shake);
        !all.is_empty() && all.iter().filter_map(|id| self.caption(*id)).all(shakes)
    }

    /// Lets the chosen captions shake, or stops it.
    pub fn shake(&mut self) {
        if self.needed().is_none() {
            return;
        }
        let stop = self.shaking();
        self.change_effects(ui::effect_list::Of::Chosen, true, |all| {
            all.retain(|e| e.kind != Kind::Shake);
            if !stop {
                all.push(Effect::new(Kind::Shake));
            }
        });
        self.say(if stop { "It does not shake any more." } else { "Shaking. Press E again to stop it." });
    }

    /// Shows what phone apps cover, or hides it again.
    fn guide(&mut self) {
        if !self.info.as_ref().is_some_and(|i| i.height > i.width) {
            return self.say("G shows what phone apps cover, on tall videos only.");
        }
        self.settings.guide ^= true;
        self.say(if self.settings.guide { "This is what phone apps cover. It is not in the export." } else { "The phone guide is off." });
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

    /// Whether all the chosen captions are said by the same person.
    pub fn one_person(&self) -> bool {
        let mut who = self.chosen().into_iter().filter_map(|id| self.caption(id)).map(|c| c.speaker);
        who.next().is_some_and(|k| who.all(|o| o == k))
    }

    /// Joins the selected caption and the same person's next one, or all the
    /// chosen ones.
    pub fn merge(&mut self) {
        let mut chosen = self.chosen();
        if chosen.len() > 1 {
            if !self.one_person() {
                return self.say("Only captions of the same person can be joined.");
            }
            // In the order in which they are spoken, and not as they were clicked.
            let begin = |id: &u64| self.caption(*id).and_then(|c| c.span()).map_or(f64::MAX, |s| s.0);
            let order: Vec<u64> = self.doc.captions.iter().map(|c| c.id).filter(|id| chosen.contains(id)).collect();
            chosen = order;
            chosen.sort_by(|a, b| begin(a).total_cmp(&begin(b)));
            let place = |s: &Self, id: u64| s.doc.captions.iter().position(|c| c.id == id);
            for id in &chosen[1..] {
                if let (Some(i), Some(k)) = (place(self, chosen[0]), place(self, *id)) {
                    self.join(i, k);
                }
            }
            self.select_only(Some(chosen[0]));
            return self.say(format!("{} joined.", tools::count(chosen.len(), "caption")));
        }
        let Some((i, k)) = self.merge_pair() else {
            if self.needed().is_some() {
                self.say("This person says nothing soon after this caption.");
            }
            return;
        };
        self.join(i, k);
        self.group.clear();
    }

    /// Puts the words of caption `k` behind those of `i`.
    fn join(&mut self, i: usize, k: usize) {
        let next = self.doc.captions.remove(k);
        let i = i - (k < i) as usize;
        let c = &mut self.doc.captions[i];
        let (a, b) = (c.text.trim(), next.text.trim());
        // Chinese, Japanese and Thai have no space there.
        let close = a.chars().last().is_some_and(tight) && b.chars().next().is_some_and(tight);
        c.text = format!("{a}{}{b}", if close { "" } else { " " }).trim().to_string();
        c.end = match (c.end, next.end) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        c.start = c.start.or(next.start);
        c.check |= next.check;
    }

    /// Goes to the nearest caption after or before the selected one for which
    /// something is true, all the way round. Returns false if there is none.
    fn go_to(&mut self, back: bool, wanted: impl Fn(&Caption) -> bool) -> bool {
        let n = self.doc.captions.len();
        let at = self.doc.captions.iter().position(|c| Some(c.id) == self.selected);
        let first = at.map_or(if back { n } else { 0 }, |i| if back { i } else { i + 1 });
        let place = |k: usize| if back { (first + 2 * n - 1 - k) % n } else { (first + k) % n };
        let Some(id) = (0..n).map(|k| &self.doc.captions[place(k)]).find(|c| wanted(c)).map(|c| c.id) else { return false };
        self.select_only(None);
        self.select(id, true);
        self.reveal = true;
        true
    }

    /// Goes to the next caption that has these words, or the one before.
    pub fn find_next(&mut self, back: bool) {
        let what = self.find.as_ref().map_or(String::new(), |f| f.what.clone());
        if what.is_empty() {
            self.find.get_or_insert_default().focus = true;
        } else if !self.go_to(back, |c| replace(&c.text, &what, "").1 > 0) {
            self.say("Not found.");
        }
    }

    /// How many captions have no time, have no words, or were timed without
    /// being sure.
    pub fn to_fix(&self) -> usize {
        self.doc.captions.iter().filter(|c| unfinished(c)).count()
    }

    pub fn fix_next(&mut self, back: bool) {
        self.once = None;
        if self.go_to(back, unfinished) {
            self.tab = Tab::Caption;
        } else {
            self.say(if self.doc.captions.is_empty() { "There are no captions yet." } else { "Every caption has words and a time." });
        }
    }

    /// How many times the words are there.
    pub fn found(&self) -> usize {
        self.find.as_ref().map_or(0, |f| self.doc.captions.iter().map(|c| replace(&c.text, &f.what, "").1).sum())
    }

    pub fn replace_all(&mut self) {
        let Some(f) = &mut self.find else { return };
        let mut n = 0;
        for c in &mut self.doc.captions {
            let (text, k) = replace(&c.text, &f.what, &f.with);
            if k > 0 {
                c.text = text;
                n += k;
            }
        }
        f.changed = Some(n);
    }

    /// Moves the chosen captions by a number of frames.
    pub fn nudge(&mut self, frames: f64) {
        if self.needed().is_none() {
            return;
        }
        let (all, total) = (self.chosen(), self.duration());
        let by = frames * self.info.as_ref().map_or(1.0 / 30.0, |i| 1.0 / i.pictures());
        let mut moved: Vec<&mut Caption> = self.doc.captions.iter_mut().filter(|c| c.span().is_some() && all.contains(&c.id)).collect();
        if moved.is_empty() {
            return self.say("This caption has no time yet.");
        }
        let (first, last) = moved.iter().filter_map(|c| c.span()).fold((f64::MAX, 0.0f64), |m, s| (m.0.min(s.0), m.1.max(s.1)));
        let by = by.clamp(-first, (total - last).max(0.0));
        for c in &mut moved {
            (c.start, c.end) = (c.start.map(|t| t + by), c.end.map(|t| t + by));
            c.check &= all.len() > 1;
        }
        (self.nudged, self.reveal) = (true, true);
    }

    /// The caption of the same person that ends where this one starts, or that
    /// starts where this one ends, and its times.
    pub fn touching(&self, id: u64, start: bool) -> Option<(u64, f64, f64)> {
        let one = self.caption(id)?;
        let (from, to) = one.span()?;
        let others = self.doc.captions.iter().filter(|c| c.id != id && c.speaker == one.speaker);
        let others = others.filter_map(|c| c.span().map(|(a, b)| (c.id, a, b)));
        let gap = |o: &(u64, f64, f64)| if start { (from - o.2).abs() } else { (o.1 - to).abs() };
        others.filter(|o| gap(o) < TOUCH).min_by(|x, y| gap(x).total_cmp(&gap(y)))
    }

    /// Moves the start or the end of a caption as far as the mouse pulls it. The
    /// one `beside` it touches it there, and gets shorter or longer in return.
    pub fn pull(&mut self, id: u64, start: bool, t: f64, beside: Option<(u64, f64, f64)>) {
        let Some((a, b)) = self.caption(id).and_then(|c| c.start.zip(c.end)) else { return };
        let total = self.duration();
        let (least, most) = if start {
            (beside.map_or(0.0, |o| o.1 + SHORTEST), (b - SHORTEST).max(0.0))
        } else {
            (a + SHORTEST, beside.map_or(total.max(a + SHORTEST), |o| o.2.min(total) - SHORTEST))
        };
        if least > most {
            return; // both are too short already
        }
        let t = Some(t.clamp(least, most));
        if let Some(c) = self.caption_mut(id) {
            *(if start { &mut c.start } else { &mut c.end }) = t;
            c.check = false;
        }
        if let Some(c) = beside.and_then(|o| self.caption_mut(o.0)) {
            *(if start { &mut c.end } else { &mut c.start }) = t;
            self.say("Both captions change, because they touch. Hold Alt to change only one.");
        }
    }

    /// The same when a time was set by a key or typed: the caption that touched
    /// this one makes room for it. But a pause between the two may stay, and it is
    /// left alone if nothing would remain of it.
    fn give_way(&mut self, beside: Option<(u64, f64, f64)>, start: bool, t: f64) {
        let Some((id, a, b)) = beside else { return };
        let Some(c) = self.caption_mut(id) else { return };
        if start && a + SHORTEST < t && t < b {
            c.end = Some(t);
        } else if !start && a < t && t < b - SHORTEST {
            c.start = Some(t);
        }
    }

    pub fn set_edge(&mut self, start: bool) {
        let (t, max) = (self.t, self.duration());
        let Some(id) = self.needed() else { return };
        let playing = self.player.is_some();
        self.begun = None;
        let beside = self.touching(id, start);
        let Some(c) = self.caption_mut(id) else { return };
        c.check = false;
        let guess = transcript::guess_duration(&c.text);
        if start {
            c.start = Some(t);
            let guessed = c.end.is_none_or(|e| e <= t + 0.05);
            if guessed {
                c.end = Some((t + guess).min(max.max(t + 0.1)));
            }
            // Until it is over. The guess may be too short.
            let until = c.end.unwrap_or(t) + if guessed { 2.0 } else { 0.0 };
            self.begun = playing.then_some((id, t..until));
        } else {
            c.end = Some(t.max(0.1));
            if c.start.is_none_or(|s| s >= t - 0.05) {
                c.start = Some((t - guess).max(0.0));
            }
        }
        self.give_way(beside, start, t);
    }

    /// Uses a time that was typed, once its box is left.
    pub fn finish_typed_time(&mut self) {
        let Some(t) = self.typed_time.take().filter(|t| t.good) else { return };
        self.set_time(t.id, t.start, t.value);
    }

    /// Changes the start or the end of a caption to a time that was typed. One
    /// that looks the same changes nothing: the real time is finer than what
    /// the box shows, and the next caption may begin right there.
    pub fn set_time(&mut self, id: u64, start: bool, t: f64) {
        let max = self.duration();
        let beside = self.touching(id, start);
        let Some(c) = self.caption_mut(id) else { return };
        let (Some(a), Some(b)) = (c.start, c.end) else { return };
        if ui::clock(t) == ui::clock(if start { a } else { b }) {
            return;
        }
        let long = b - a;
        // A start after the end moves the whole caption, and so does an end
        // before the start.
        let (a, b) = match start {
            true if t > b - SHORTEST => {
                let a = t.min((max - long).max(0.0));
                (a, a + long)
            }
            true => (t, b),
            false if t < a + SHORTEST => {
                let a = (t - long).max(0.0);
                (a, t.max(a + SHORTEST))
            }
            false => (a, t),
        };
        (c.start, c.end, c.check) = (Some(a), Some(b), false);
        self.give_way(beside, start, t);
    }

    pub fn start_tap(&mut self, all: bool) {
        self.finish_edit();
        self.tap_who = self.tap_who.filter(|w| *w < self.doc.speakers.len());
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
        self.select_only(Some(first));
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
            // All of it is one step to undo.
            self.finish_edit();
            self.say(format!("{} of {} timed.", t.timed(), tools::count(t.queue.len(), "caption")));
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
        let phrases = timing::phrases(words, self.settings.short_lines);
        if phrases.is_empty() {
            self.fail("No speech was heard in this video.");
            return self.after_writing_stopped();
        }
        if self.doc.speakers.is_empty() {
            self.doc.speaker_index("Person 1");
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
                check: false, effects: Vec::new()
            })
            .collect();
        self.select_only(Some(1));
        self.reveal = true;
        let name = timing::LANGUAGES.iter().find(|l| l.0 == language).map_or(language, |l| l.1);
        self.say(format!("{} written. Language: {name}.", tools::count(self.doc.captions.len(), "caption")));
        self.dialog = Some(Dialog::Colours);
    }

    /// Gives the chosen captions to a person.
    pub fn give(&mut self, speaker: usize) {
        let all = self.chosen();
        for c in self.doc.captions.iter_mut().filter(|c| all.contains(&c.id)) {
            c.speaker = speaker;
        }
    }

    /// Gives the selected caption to a person and moves on to the next one.
    pub fn assign(&mut self, speaker: usize) {
        let Some(id) = self.needed() else { return };
        let Some(i) = self.doc.captions.iter().position(|c| c.id == id) else { return };
        if speaker >= self.doc.speakers.len() {
            return self.say(format!("There is no person number {} yet. You can add people in the tab \"People\".", speaker + 1));
        }
        // While the video plays, the selection moves on by itself.
        let playing = self.player.is_some() && self.once.is_none() && self.looping.is_none();
        self.give(speaker);
        if self.chosen().len() > 1 || playing {
            return;
        }
        if let Some(next) = self.doc.captions.get(i + 1).map(|c| c.id) {
            let again = self.looping.is_some();
            self.select(next, true);
            self.reveal = true;
            if !again && self.info.as_ref().is_some_and(|i| i.audio_codec.is_some()) {
                self.play_once(next);
            }
        } else {
            if self.once.is_some() {
                self.stop();
            }
            self.say("That was the last caption.");
        }
    }

    /// The window about people is done: on to the times, or to the captions.
    pub fn people_done(&mut self) {
        let wrote = std::mem::take(&mut self.writing);
        self.remember_people();
        self.dialog = None;
        if self.info.is_none() {
            return;
        }
        if self.doc.untimed() > 0 {
            self.dialog = Some(Dialog::Timing);
            return;
        }
        let Some(id) = self.doc.captions.iter().find(|c| c.span().is_some()).map(|c| c.id) else { return };
        self.select_only(Some(id));
        self.select(id, true);
        self.reveal = true;
        if wrote && self.doc.speakers.len() > 1 {
            // This is how all of them get their person in one go.
            self.say("Who says this? Press their number. Faster: Space, then numbers while they talk.");
            if self.info.as_ref().is_some_and(|i| i.audio_codec.is_some()) {
                self.play_once(id);
            }
        }
    }

    /// Finishes the name that was being typed, once its box is left.
    pub fn finish_naming(&mut self) {
        let left = |n: &Naming| !self.ctx.memory(|m| m.has_focus(ui::panels::name_box(n.who, n.wide)));
        // While the mouse is down no row may move, or it would let go over another.
        if self.ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        if self.naming.as_ref().is_some_and(left) {
            let n = self.naming.take().unwrap();
            self.finish_name(n);
        }
    }

    pub fn finish_name(&mut self, n: Naming) {
        let i = n.who;
        if i >= self.doc.speakers.len() {
            return;
        }
        if self.doc.speakers[i].name.trim().is_empty() {
            self.doc.speakers[i].name = n.old.clone();
        }
        if self.doc.speakers[i].name != n.old && !self.renamed(i) {
            // A friend from an earlier video gets their colour back, unless
            // somebody here has it.
            let c = self.settings.colour_of(&self.doc.speakers[i].name);
            if let Some(c) = c.filter(|c| self.doc.speakers.iter().all(|s| s.color != *c)) {
                self.doc.speakers[i].color = c;
            }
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

    /// Adds a person under a name that is not taken yet, and returns where.
    pub fn add_person(&mut self) -> usize {
        let taken = |n: &String| self.doc.speakers.iter().any(|s| s.name.trim().to_lowercase() == n.to_lowercase());
        let name = (1..).map(|n| format!("Person {n}")).find(|n| !taken(n)).unwrap();
        self.doc.speaker_index(&name)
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
        // Two people never get the same colour.
        if self.doc.speakers.iter().all(|s| s.color != f.color) {
            self.doc.speakers[i].color = f.color;
        }
    }

    /// Deletes the name and colour of a friend from an earlier video.
    pub fn forget_friend(&mut self, name: &str) {
        self.settings.friends.retain(|f| f.name != name);
        self.keep_settings();
        self.say(format!("CUE forgot {name}."));
    }

    /// Removes a person who has no captions.
    pub fn remove_speaker(&mut self, k: usize) {
        if k >= self.doc.speakers.len() || self.doc.captions.iter().any(|c| c.speaker == k) {
            return;
        }
        self.doc.speakers.remove(k);
        self.tap_who = None;
        // The rows below move up, and the keyboard has to go along with its row.
        self.naming = self.naming.take().filter(|n| n.who != k).map(|n| {
            let new = Naming { who: n.who - (n.who > k) as usize, ..n.clone() };
            let (from, to) = (ui::panels::name_box(n.who, n.wide), ui::panels::name_box(new.who, n.wide));
            if from != to && self.ctx.memory(|m| m.has_focus(from)) {
                if let Some(cursor) = egui::text_edit::TextEditState::load(&self.ctx, from) {
                    cursor.store(&self.ctx, to);
                }
                self.ctx.memory_mut(|m| m.request_focus(to));
            }
            new
        });
        for c in &mut self.doc.captions {
            c.speaker -= (c.speaker > k) as usize;
        }
    }

    // ---- history and saving --------------------------------------------------

    fn finish_edit(&mut self) {
        if self.tap.is_none() && self.doc != *self.history.current() {
            // Up and Down go through the captions as they are spoken.
            let order = |d: &Doc| d.captions.iter().map(|c| c.id).collect::<Vec<_>>();
            let before = order(&self.doc);
            self.doc.sort_by_time();
            self.reveal |= order(&self.doc) != before;
        }
        let (look, censor) = (self.history.current().style.clone(), self.history.current().censor.clone());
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
        self.remember_look(&look, &censor);
        self.keep_settings();
        self.save(!model::busy());
    }

    /// The next video of this shape starts with the same look, if it changed.
    /// Only the place of the captions is not used again. And the next one of any
    /// shape hides the same words.
    fn remember_look(&mut self, before: &Style, censor: &Censor) {
        if self.doc.censor != *censor {
            self.settings.censor = self.doc.censor.clone();
        }
        if let (true, Some(i)) = (self.doc.style != *before, &self.info) {
            *self.settings.style(i.width, i.height) = Some(self.doc.style.clone());
        }
    }

    /// Remembers everyone in this video for the next one.
    pub fn remember_people(&mut self) {
        for s in &self.doc.speakers {
            self.settings.remember_friend(&s.name, s.color);
        }
        self.keep_settings();
    }

    /// Whether another CUE window saved something else for this video. Fails
    /// if that cannot be known, because the file cannot be read.
    fn changed_elsewhere(&mut self, beside: &Path) -> Result<bool, String> {
        let path = self.disk.as_ref().map_or(beside, |d| &d.0).to_path_buf();
        let now = model::stamp(&path);
        if now.is_none() || self.disk.as_ref().map(|d| d.1) == now {
            return Ok(false);
        }
        // The date alone may change, for example when a folder is synchronised.
        std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let Ok(there) = model::load(&path) else {
            // Damaged, or from a newer CUE. This window has all the captions, so
            // it goes on, but nothing is thrown away.
            let copy = model::keep_copy(&path).map_err(|e| e.to_string())?;
            let copy = copy.file_name().unwrap_or_default().to_string_lossy();
            self.say(format!("Something else changed the saved captions. A copy was kept: {copy}"));
            return Ok(false);
        };
        let mut mine = self.saved.clone();
        mine.tidy();
        let same = there == mine;
        self.disk = now.filter(|_| same).map(|s| (path, s)).or(self.disk.take());
        Ok(!same)
    }

    /// Saves at once, because somebody asked for it.
    pub fn save_now(&mut self) {
        self.save_all();
        if self.unsaved.is_none() {
            self.say("Saved. CUE also saves by itself.");
        }
    }

    /// Saves everything, also a time that is still being typed, and waits until
    /// it is on the drive.
    fn save_all(&mut self) {
        self.finish_typed_time();
        self.finish_edit();
        self.save(true);
        self.secure();
    }

    /// Waits until what was saved is really on the drive.
    fn secure(&self) {
        if let Some((path, _)) = &self.disk {
            model::flush(path);
        }
    }

    /// Writes the project beside the video, or else in CUE's own folder.
    /// Returns where, or None if a file is in the way that cannot be read.
    fn write(&mut self, beside: &Path, spare: &Path) -> Result<Option<PathBuf>, String> {
        let length = self.info.as_ref().map(|i| i.duration);
        let elsewhere = |doc: &Doc, e: String| {
            std::fs::create_dir_all(spare.parent().unwrap()).map_err(|_| e.clone())?;
            model::save(doc, length, spare).map_err(|_| e)
        };
        match self.changed_elsewhere(beside) {
            Ok(false) => {}
            Ok(true) => {
                self.ask = Some(Ask::Changed);
                return Err("Another CUE window changed these captions too.".into());
            }
            Err(e) => return elsewhere(&self.doc, e).map(|()| None),
        }
        match model::save(&self.doc, length, beside) {
            Ok(()) => {
                // An older one must not come back one day.
                let _ = std::fs::remove_file(spare);
                Ok(Some(beside.into()))
            }
            Err(e) => elsewhere(&self.doc, e).map(|()| Some(spare.into())),
        }
    }

    /// Saves the project if it changed. Unless it is urgent, or the last try
    /// failed, this waits a little, so typing is not saved letter by letter.
    fn save(&mut self, now: bool) {
        let Some(info) = &self.info else { return };
        if self.ask == Some(Ask::Changed) {
            return;
        }
        let since = self.save_tried.elapsed();
        if !now && (since < SAVE || model::busy()) {
            if self.doc != self.saved {
                // Also if nothing else happens until then.
                self.ctx.request_repaint_after(SAVE.saturating_sub(since).max(Duration::from_millis(100)));
            }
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
        match self.write(&beside, &spare) {
            Ok(path) => {
                if let Some(path) = path {
                    std::thread::spawn({
                        let path = path.clone();
                        move || model::flush(&path)
                    });
                    if path == spare && self.disk.as_ref().is_none_or(|d| d.0 != spare) {
                        self.say("CUE cannot write beside this video, so the captions are kept in its own folder.");
                    }
                    self.disk = model::stamp(&path).map(|s| (path, s));
                }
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
        let (old, look, censor) = (self.doc.captions.clone(), self.doc.style.clone(), self.doc.censor.clone());
        let changed = if redo { self.history.redo(&mut self.doc) } else { self.history.undo(&mut self.doc) };
        if changed {
            self.tap = None;
            self.looping = None;
            self.remember_look(&look, &censor);
            self.keep_settings();
            self.tap_who = self.tap_who.filter(|w| *w < self.doc.speakers.len());
            // Go to what changed, or to the neighbour of what is gone.
            let new = &self.doc.captions;
            let before: HashMap<u64, &Caption> = old.iter().map(|c| (c.id, c)).collect();
            let after: BTreeSet<u64> = new.iter().map(|c| c.id).collect();
            let changed: Vec<&Caption> = new.iter().filter(|c| before.get(&c.id) != Some(c)).collect();
            let gone = |c: &&Caption| !after.contains(&c.id);
            let one = changed.iter().find(|c| Some(c.id) == self.selected).or(changed.first());
            let hit = one.copied().or_else(|| new.get(old.iter().position(|c| gone(&c))?).or(new.last()));
            let here = |c: &Caption| c.span().is_some_and(|(a, b)| a <= self.t && self.t < b);
            let seen = changed.iter().copied().chain(old.iter().filter(gone)).chain(hit).any(here);
            if let Some((id, timed)) = hit.map(|c| (c.id, c.span().is_some())) {
                // Several that were chosen together stay so, to try again.
                if self.chosen().len() < 2 || !self.group.contains(&id) {
                    self.select_only(Some(id));
                }
                self.reveal = true;
                self.aim_here();
                // Nothing may change where nobody can see it.
                if timed && !seen && self.player.is_none() {
                    let one = self.selected;
                    self.select(id, true);
                    self.selected = one;
                }
            }
            self.group.retain(|id| self.doc.captions.iter().any(|c| c.id == *id));
            if self.selected.is_some_and(|id| self.caption(id).is_none()) {
                self.select_only(None);
            }
            // A size of its own may have come or gone.
            self.scope = self.selected.map_or(self.wanted_scope, |id| self.scope_of(id));
            self.save(true);
        }
    }

    // ---- every frame -----------------------------------------------------------

    fn background(&mut self) {
        self.go_on_opening();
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
                TEXTS.contains(&ending(p).as_str())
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
        // Taken also while the video plays, or an old one would flash up when it stops.
        let still = self.scrubber.as_ref().and_then(|s| s.frames.try_iter().last());
        if let Some(at) = self.again {
            match at.saturating_duration_since(Instant::now()) {
                Duration::ZERO => self.play(),
                left => self.ctx.request_repaint_after(left),
            }
        }
        if let Some(mut p) = self.player.take_if(|_| self.again.is_none()) {
            self.t = p.time();
            let end = self.looping.and_then(|id| self.caption(id)?.span());
            let once = self.once.map(|id| self.caption(id).and_then(|c| c.span()).unwrap_or_default());
            // The picture after the end of the caption would only flash up.
            let frame = p.frame(end.or(once).map_or(self.t, |(_, b)| self.t.min(b - 0.006)));
            if self.looping.is_some() && end.is_none_or(|(_, b)| self.t >= b || p.finished()) {
                // Once more from the start of the caption, wherever that is now.
                let id = self.looping.take();
                if let Some((a, _)) = end {
                    drop(p);
                    self.t = a;
                    self.play();
                    self.looping = id;
                }
            } else if let Some((a, b)) = once.filter(|s| self.t >= s.1 || p.finished()) {
                // Rest where the caption can still be seen.
                self.once = None;
                self.t = (b - 0.02).max(a);
                self.rest(p);
            } else if !p.finished() {
                self.player = Some(p);
                self.ctx.request_repaint();
            }
            self.follow();
            if let Some(f) = frame {
                self.show_frame(f);
            }
        } else if let Some(f) = still.filter(|_| self.player.is_none()) {
            self.show_frame(f);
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
                let mut text = format!("{} timed.", tools::count(o.timed, "caption"));
                if o.unsure > 0 {
                    text += &format!(" Unclear and still without a time: {}.", o.unsure);
                }
                if o.kept > 0 {
                    text += &format!(" Unclear, so the old time was kept: {}.", o.kept);
                }
                self.say(text);
                self.dialog = (o.unsure > 0).then_some(Dialog::Timing);
            }
            Some(Status::Failed(e)) => {
                self.listener = None;
                self.after_writing_stopped();
                self.fail(e);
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
        let (mut cut, mut copy, mut paste) = (false, false, false);
        self.ctx.input(|i| {
            self.cutting &= i.focused;
            self.pasting &= i.focused;
            for e in &i.events {
                // These come again and again while the keys are held.
                let first = |held: &mut bool| !std::mem::replace(held, true);
                match e {
                    egui::Event::Copy => copy = true,
                    egui::Event::Cut => cut |= first(&mut self.cutting),
                    egui::Event::Paste(_) | egui::Event::PasteImage(_) => paste |= first(&mut self.pasting),
                    egui::Event::Key { pressed: false, .. } => (self.cutting, self.pasting) = (false, false),
                    egui::Event::Key { key: Key::Tab, pressed: true, .. } => self.tabbed = true,
                    egui::Event::PointerButton { pressed: true, .. } => self.tabbed = false,
                    _ => {}
                }
            }
            self.nudged &= i.modifiers.alt;
        });
        // The control that was reached with Tab has these keys to itself.
        let taken = self.tabbed && self.tap.is_none() && self.ctx.memory(|m| m.focused().is_some());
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
                    // The digits by their place, as some keyboards have other signs there.
                    egui::Event::Key { key, physical_key, pressed: true, repeat, modifiers: o }
                        if (*key == k || DIGITS.contains(&k) && *physical_key == Some(k)) && (o.command, o.shift, o.alt) == (m.command, m.shift, m.alt) =>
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
            let (next, before) = (take(Modifiers::NONE, Key::F3, true), take(Modifiers::SHIFT, Key::F3, true));
            if next || before {
                self.find_next(before);
            }
        }
        // These two also work while a caption is being typed in.
        if open && !egui::Popup::is_any_open(&self.ctx) && self.tap.is_none() {
            let (hear, split) = (ctrl(Key::Space), ctrl(Key::B));
            if hear {
                self.hear();
            }
            match (split, self.ctx.text_edit_focused()) {
                (true, true) => self.split_at_cursor(),
                (true, false) => self.split(),
                _ => {}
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
                egui::Event::Key { key: Key::Space, pressed, repeat, .. } if !taken => {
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
        let arrow = |m, k| !taken && take(m, k, true);
        if self.tap.is_some() {
            let (esc, back, p, skip) = (hit(Key::Escape), hit(Key::Backspace), hit(Key::P), hit(Key::ArrowDown));
            let earlier = hit(Key::ArrowLeft);
            for down in space {
                self.tap_key(down);
            }
            if back {
                self.tap_back();
            }
            if skip {
                self.tap_skip();
            }
            if earlier {
                self.tap_earlier();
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
        let (hear, shout, guide, play, shake) = (hit(Key::R), hit(Key::H), hit(Key::G), hit(Key::K), hit(Key::E));
        let esc = hit(Key::Escape);
        let enter = !taken && hit(Key::Enter);
        let shift = |k| arrow(Modifiers::SHIFT, k);
        let (back, ahead, more_up, more_down) = (shift(Key::ArrowLeft), shift(Key::ArrowRight), shift(Key::ArrowUp), shift(Key::ArrowDown));
        let plain = |k| arrow(Modifiers::NONE, k);
        let (left, right, up, down) = (plain(Key::ArrowLeft), plain(Key::ArrowRight), plain(Key::ArrowUp), plain(Key::ArrowDown));
        let (fix_up, fix_down) = (take(Modifiers::COMMAND, Key::ArrowUp, true), take(Modifiers::COMMAND, Key::ArrowDown, true));
        for (m, n) in [(Modifiers::ALT, 1.0), (Modifiers::ALT | Modifiers::SHIFT, 10.0)] {
            for (k, by) in [(Key::ArrowLeft, -n), (Key::ArrowRight, n)] {
                if take(m, k, true) {
                    self.nudge(by);
                }
            }
        }
        let (to_start, to_end) = (take(Modifiers::SHIFT, Key::I, false), take(Modifiers::SHIFT, Key::O, false));
        let cmd = |k| take(Modifiers::COMMAND, k, true);
        let cmd_shift = |k| take(Modifiers::COMMAND | Modifiers::SHIFT, k, true);
        let redo = cmd_shift(Key::Z) | cmd(Key::Y);
        let undo = cmd(Key::Z);
        let all = cmd(Key::A);
        // The plus key needs Shift on some keyboards.
        let zoom_in = cmd(Key::Plus) | cmd(Key::Equals) | cmd_shift(Key::Plus) | cmd_shift(Key::Equals);
        let (zoom_out, fit) = (cmd(Key::Minus), cmd(Key::Num0));
        let person = DIGITS.into_iter().skip(1).position(|k| hit(k) | take(Modifiers::SHIFT, k, false));
        if person.is_some() || enter || del || merge || shout || shake {
            self.aim();
        }
        if let Some(k) = person {
            self.assign(k);
        }
        if space.contains(&true) || play {
            self.toggle_play();
        }
        if hear {
            self.hear();
        }
        if shout {
            self.shout();
        }
        if shake {
            self.shake();
        }
        if guide {
            self.guide();
        }
        if let Some(id) = enter.then(|| self.needed()).flatten() {
            self.edit(id);
        }
        if del && self.needed().is_some() {
            self.delete_selected();
        }
        if fix_up || fix_down {
            self.fix_next(fix_up);
        }
        if let Some(id) = (to_start || to_end).then(|| self.needed()).flatten() {
            match self.caption(id).and_then(|c| c.span()) {
                Some((a, b)) => self.seek(if to_start { a } else { b }),
                None => self.say("This caption has no time yet."),
            }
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
        if copy || cut {
            self.copy(cut);
        }
        if paste {
            self.paste();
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
        if esc && ui::timeline::cancel(self) {
            return;
        }
        if esc {
            // One thing at a time.
            if self.looping.is_some() {
                self.stop();
            } else if self.effect_list.take().is_some() {
                // Only the list of effects is closed.
            } else if self.find.is_some() || self.fonts.open {
                self.find = None;
                self.close_fonts();
            } else if ui::dialogs::was_typing(&self.ctx) {
                // It has left the text box.
            } else if self.chosen().len() > 1 {
                self.group.clear();
            } else {
                self.select_only(None);
            }
        }
        if left || right {
            // A single frame can only be seen while the video stands still.
            self.stop();
            let step = self.info.as_ref().map_or(0.033, |i| 1.0 / i.pictures());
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

    /// Hears the last two seconds again, for a line whose start was missed.
    pub fn tap_earlier(&mut self) {
        if let Some(tap) = &mut self.tap {
            tap.pressed = None;
            self.seek(self.t - 2.0);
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
        self.save_all();
        if self.locked() {
            self.ask = Some(Ask::Busy);
        } else if self.unsaved.is_some() {
            self.ask.get_or_insert(Ask::Close);
        } else if self.typed() {
            self.ask.get_or_insert(Ask::Script(Then::Close));
        } else {
            return;
        }
        self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if self.hidden_away() {
            // Closed from the taskbar. The question must be seen.
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// The window is minimised or completely covered, so nothing is drawn.
    fn hidden_away(&self) -> bool {
        self.ctx.input(|i| i.viewport().visible()) == Some(false)
    }

    /// What has to go on then too.
    pub fn unseen(&mut self) {
        self.guard_close();
        self.tell_system();
        self.prepare();
        self.save(false);
    }

    /// Puts right what the system did to the window when CUE was opened.
    fn check_window(&mut self) {
        let Some(first) = self.new_window else { return };
        let (size, screen, small) = self.ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect.map(|r| r.size()), v.monitor_size, v.minimized == Some(true))
        });
        let Some(size) = size.filter(|_| !small) else { return };
        self.new_window = None;
        let send = |c| self.ctx.send_viewport_cmd(c);
        if size.x < 0.8 * ui::LEAST[0] || size.y < 0.8 * ui::LEAST[1] {
            // Closed while it was minimised, so its size was remembered as
            // nothing at all.
            send(egui::ViewportCommand::InnerSize(ui::USUAL.into()));
            send(egui::ViewportCommand::OuterPosition(egui::pos2(40.0, 40.0)));
        }
        // The title and the taskbar need some room as well.
        let fits = |s: egui::Vec2| s.x >= ui::USUAL[0] + 20.0 && s.y >= ui::USUAL[1] + 80.0;
        if first && screen.is_some_and(|s| s.x > 1.0 && !fits(s)) {
            send(egui::ViewportCommand::Maximized(true));
        }
    }

    /// Tells the system what CUE is doing: how far an export is, for the
    /// taskbar, and that the computer must not go to sleep now.
    fn tell_system(&mut self) {
        let export = self.job.as_ref().map(|j| j.state());
        let title = match export {
            Some(State::Running(f)) => format!("{:.0}% exported - CUE", (f * 100.0).floor()),
            Some(State::Done(_)) if self.dialog == Some(Dialog::Export) => "Export finished - CUE".into(),
            _ => "CUE".to_string(),
        };
        if title != self.title {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        let fetching = matches!(self.updates.state(), update::State::Fetching(..) | update::State::Unpacking(_));
        let listening = self.listener.as_ref().is_some_and(|l| l.working());
        tools::stay_awake(self.exporting() || listening || fetching, self.player.is_some() && !self.hidden_away());
    }

    pub fn frame(&mut self, root: &mut egui::Ui) {
        self.check_window();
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
        self.finish_naming();
        let shown = self.selected.and_then(|id| self.caption(id)?.span()).is_some_and(|(a, b)| a <= self.t && self.t < b);
        if self.aimed.0 != self.selected {
            self.scope = self.selected.map_or(self.wanted_scope, |id| self.scope_of(id));
        }
        if self.aimed.0 != self.selected || shown || self.player.is_some() {
            self.aimed = (self.selected, self.t);
        }
        self.tell_system();
        self.prepare();
        // Keys held for tapping or moving captions are one step to undo.
        let busy = self.tap.is_some() || self.nudged || self.ctx.input(|i| i.pointer.any_down()) || self.ctx.text_edit_focused();
        if !busy {
            self.finish_edit();
        }
        self.save(false);
    }

    pub fn shut_down(&mut self) {
        self.player = None;
        self.end_tap();
        self.save_all();
        if let (Some(Ask::Changed), Some(info)) = (&self.ask, &self.info) {
            // Closed without an answer: keep both.
            let _ = model::save(&self.doc, Some(info.duration), &model::backup_path(&model::project_path(&info.path)));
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
            if !self.exporting() && !self.listener.as_ref().is_some_and(|l| l.working()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// The digits, with 0 first.
const DIGITS: [Key; 10] =
    [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];

/// The library that makes the window cannot receive files on Wayland yet, which
/// it uses if one of these is set. There CUE has to listen for them itself.
pub fn can_drop() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    !(cfg!(target_os = "linux") && (set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET")))
}

/// The files that are still there. If a drive takes long to answer, all of
/// them: a click tells soon enough.
fn existing(files: Vec<PathBuf>) -> Vec<PathBuf> {
    if files.is_empty() {
        return files;
    }
    let (tx, rx) = channel();
    let all = files.clone();
    std::thread::spawn(move || tx.send(files.into_iter().filter(|p| p.is_file()).collect()));
    rx.recv_timeout(PATIENCE).unwrap_or(all)
}

fn unfinished(c: &Caption) -> bool {
    c.span().is_none() || c.check || c.text.trim().is_empty()
}

/// A copy that CUE kept of a video's captions.
fn is_copy(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().contains(".cue.json.bak"))
}

/// Letters and signs that are written without spaces.
fn tight(c: char) -> bool {
    timing::spaceless(c) || matches!(c as u32, 0x3000..=0x303F | 0xFF00..=0xFFEF)
}

/// Whether a line may be cut between these two letters.
fn apart(a: char, b: char) -> bool {
    let sign = |c: char| c.is_ascii_punctuation() || matches!(c, '\u{200d}' | '\u{fe0f}');
    let opens = "「『（【〈《เแโใไ".contains(a);
    let clings = "ー、。！？，：；…」』）】〉》ฯๆ々ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ".contains(b);
    (tight(a) || tight(b)) && !sign(a) && !sign(b) && !opens && !clings && !timing::attached(b) && !crate::font::mark(b)
}

/// Where to cut a text so that about this part of it, from 0 to 1, comes
/// first: at a space, or between two letters that are written without one.
fn cut(text: &str, part: f64) -> Option<usize> {
    let letters: Vec<(usize, char)> = text.char_indices().collect();
    let first = letters.iter().position(|l| !l.1.is_whitespace())?;
    let last = letters.iter().rposition(|l| !l.1.is_whitespace())?;
    let whole = (last + 1 - first) as f64;
    let mut best: Option<(f64, usize)> = None;
    for i in first + 1..=last {
        let (a, b) = (letters[i - 1].1, letters[i].1);
        let space = b.is_whitespace() && !a.is_whitespace();
        if space || !a.is_whitespace() && !b.is_whitespace() && apart(a, b) {
            // A space is the better place unless it is far off.
            let off = ((i - first) as f64 / whole - part).abs() + if space { 0.0 } else { 0.1 };
            if best.is_none_or(|b| off < b.0) {
                best = Some((off, letters[i].0));
            }
        }
    }
    best.map(|b| b.1)
}

/// Replaces words whether or not their capitals match, and counts them.
/// A space also finds a line break. If there are as many in the new words, the
/// line still breaks there.
fn replace(text: &str, what: &str, with: &str) -> (String, usize) {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let same = |a: char, b: char| low(a) == b || a.is_whitespace() && b.is_whitespace();
    let (t, w): (Vec<char>, Vec<char>) = (text.chars().collect(), what.chars().map(low).collect());
    let (mut out, mut n, mut i) = (String::new(), 0, 0);
    while i < t.len() {
        if !w.is_empty() && t.len() - i >= w.len() && t[i..i + w.len()].iter().zip(&w).all(|(a, b)| same(*a, *b)) {
            let mut gaps = t[i..i + w.len()].iter().copied().filter(|c| c.is_whitespace());
            let keep = gaps.clone().count() == with.chars().filter(|c| c.is_whitespace()).count();
            out.extend(with.chars().map(|c| if keep && c.is_whitespace() { gaps.next().unwrap_or(c) } else { c }));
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

/// The name that was chosen for a new file. If the ending was left out, the
/// file window did not ask about replacing the one that has it.
fn chosen_path(p: PathBuf, ext: &str) -> PathBuf {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        return p;
    }
    let mut s = p.into_os_string();
    s.push(format!(".{ext}"));
    let p = PathBuf::from(s);
    let free = p.exists().then(|| export::others(&p).next()).flatten();
    free.unwrap_or(p)
}

impl eframe::App for App {
    /// The only one that is called while the window cannot be seen.
    fn logic(&mut self, _: &egui::Context, _: &mut eframe::Frame) {
        self.unseen();
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.frame(ui);
    }
    #[cfg(target_os = "linux")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(files) = &self.wayland {
            files.tell(ctx, raw);
        }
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
    fn texts_are_cut_where_they_may_be() {
        let halves = |s: &str, part: f64| cut(s, part).map(|n| (s[..n].trim().to_string(), s[n..].trim().to_string()));
        let two = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(halves("one two\nthree four", 0.8), two("one two\nthree", "four"), "line breaks stay");
        assert_eq!(halves("one two\nthree four", 0.4), two("one two", "three four"));
        assert_eq!(halves("你好世界再见朋友", 0.5), two("你好世界", "再见朋友"));
        // Not before a small letter, a long vowel or a full stop.
        assert_eq!(halves("ちょコー。", 0.3), two("ちょ", "コー。"));
        assert_eq!(halves("ちょコー。", 0.9), two("ちょ", "コー。"));
        // Thai: a vowel sign stays with its letter, on either side.
        assert_eq!(halves("เกิด", 0.2), two("เกิ", "ด"));
        for one in ["hello", "  hello  ", "", " ", "好", "好!", "café"] {
            assert_eq!(cut(one, 0.5), None, "{one}");
        }
    }

    #[test]
    fn a_file_is_never_replaced_unasked() {
        let dir = tools::TempDir::new().unwrap();
        let p = |n: &str| dir.path().join(n);
        assert_eq!(chosen_path(p("a"), "mp4"), p("a.mp4"));
        std::fs::write(p("a.mp4"), "x").unwrap();
        assert_eq!(chosen_path(p("a"), "mp4"), p("a (2).mp4"));
        assert_eq!(chosen_path(p("a.MP4"), "mp4"), p("a.MP4"), "the file window asked about this one");
    }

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
