//! Application state and the actions the interface can trigger.
use crate::censor::{Censor, Filter, Found};
use crate::effect::{self, Effect, Kind};
use crate::export::{self, Job, State};
use crate::font::Font;
use crate::media::{self, Frame, Player, Scrubber, VideoInfo};
use crate::model::{self, Caption, Doc, History, Speaker, Style};
use crate::settings::{self, Settings};
use crate::standby::{Standby, Start, LEAP};
use crate::timing::{self, Listener, Model, Status, Tap, Task, Voices};
use crate::transcript::{self, Parsed};
use crate::update::{self, Updater};
use crate::{tools, ui};
use eframe::egui::{self, Key, Modifiers, TextureHandle};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

mod captions;
mod files;
mod frame;
mod keys;
mod people;
mod playback;
mod saving;
mod tapping;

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

type Choice = (Option<PathBuf>, Picked);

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
    /// CUE's own folder has captions of a video that is gone, with this name.
    Moved(PathBuf, String),
    /// The captions of this video are from this newer CUE, and have something
    /// that is not known here.
    Newer(PathBuf, String),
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
    if text.chars().count() <= 40 {
        text
    } else {
        text.chars().take(38).collect::<String>().trim_end().to_string() + "…"
    }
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
    /// The caption in the list that the mouse last moved over.
    pub pointed: Option<u64>,
    /// Where a selection made with Shift began, and its other end.
    head: Option<(u64, u64)>,
    pub copies: Option<Copies>,
    /// The keys that cut or paste have not been let go yet.
    cutting: bool,
    pasting: bool,
    /// Keys that came with the same picture as one before them.
    late: Vec<egui::Event>,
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
    /// What became of telling the voices apart, for the window about people. The
    /// list is empty if there was only one.
    pub voices: Voices,
    /// Whose voice was played last there, and how many of their captions.
    pub(crate) sample: (usize, usize),
    /// This video may be opened although its captions are from a newer CUE.
    known_only: Option<PathBuf>,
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
    /// The one beside the video, also while this window saves in CUE's own folder.
    beside: Option<model::Stamp>,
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
    /// What was chosen in such a window, and the video that was open then.
    picks: (Sender<Choice>, Receiver<Choice>),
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
            pointed: None,
            head: None,
            copies: None,
            cutting: false,
            pasting: false,
            late: Vec::new(),
            edit_text: false,
            typing: None,
            text_box: None,
            scope: Scope::All,
            wanted_scope: Scope::All,
            dialog: None,
            tab: Tab::Caption,
            recent: existing(settings.recent.clone()),
            settings_saved: settings.clone(),
            language: timing::language(settings.language.as_deref()),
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
            writing: false,
            listener: None,
            voices: Voices::Off,
            sample: (0, 0),
            known_only: None,
            job: None,
            cards: Arc::default(),
            message: String::new(),
            message_at: None,
            copied: false,
            saved: Doc::default(),
            save_tried: Instant::now(),
            unsaved: None,
            disk: None,
            beside: None,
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
            let saved = self.settings.save(&self.settings_file);
            if self.settings.light != ui::is_light() {
                ui::theme(&self.ctx, self.settings.light);
            }
            if saved {
                self.settings_saved = self.settings.clone();
            }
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
            return format!("Opening {}", o.path.file_name().unwrap_or_default().to_string_lossy());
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
}

/// The digits, with 0 first.
const DIGITS: [Key; 10] = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];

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
    let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.as_chunks().0.iter().map(|c| f(*c)).collect::<Vec<_>>());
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
