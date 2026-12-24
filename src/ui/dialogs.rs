//! Transcript, colours, timing, export and error windows.
use super::{accent, card, clock, heading, muted, named, note, plain, primary, small_heading, switch, tabs, warn};
use crate::app::{App, Ask, Dialog, ExportAs, Tab};
use crate::credits::{CREDITS, LICENCES};
use crate::export::{Format, Kind, State, Video};
use crate::timing::{Model, Status, LANGUAGES};
use crate::transcript::Form;
use crate::update::{self, News};
use crate::{tools, transcript};
use eframe::egui::{self, vec2, Id, RichText};
use std::path::Path;
use std::sync::atomic::Ordering;

fn modal(id: Id) -> egui::Modal {
    let frame = egui::Frame::new().fill(super::panel()).corner_radius(20).inner_margin(24);
    egui::Modal::new(id).frame(frame.stroke(egui::Stroke::new(1.0, super::line())))
}

/// The part of a window that scrolls if the screen is too low for all of it.
/// `other` is the height of everything above and below, with the margins.
fn middle<R>(ui: &mut egui::Ui, other: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let room = (ui.ctx().content_rect().height() - other).max(100.0);
    // The scroll bar lies on top, so that nothing moves when it appears.
    let gap = std::mem::replace(&mut ui.spacing_mut().scroll.floating_allocated_width, 0.0);
    let area = egui::ScrollArea::vertical().id_salt("middle").max_height(room).min_scrolled_height(room);
    let r = area.show(ui, |ui| {
        ui.spacing_mut().scroll.floating_allocated_width = gap;
        add(ui)
    });
    ui.spacing_mut().scroll.floating_allocated_width = gap;
    r.inner
}

/// The main button of a window. Enter presses it too, unless something else
/// has the keyboard.
fn main_button(ui: &mut egui::Ui, text: &str, on: bool, why: &str) -> bool {
    let r = ui.add_enabled(on, primary(text));
    let free = on && ui.data(|d| d.get_temp::<bool>(Id::unique("enter"))).unwrap_or(false);
    let mut enter = false;
    if free {
        ui.input_mut(|i| {
            i.events.retain(|e| {
                let hit = matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, .. });
                enter |= hit;
                !hit
            })
        });
    }
    if why.is_empty() { r.clicked() || enter } else { r.on_disabled_hover_text(why).clicked() || enter }
}

/// What went wrong in plain words, with the technical part folded away.
fn problem(ui: &mut egui::Ui, text: &str) {
    let (what, details) = text.split_once("\n\n").unwrap_or((text, ""));
    ui.add(egui::Label::new(what).wrap());
    if !details.trim().is_empty() {
        egui::CollapsingHeader::new(RichText::new("Details").color(muted())).id_salt(what).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(details.trim()).color(muted()).size(12.5)).wrap());
            });
        });
    }
}

/// A question with two answers. Esc and clicks outside mean the safe one.
fn question(app: &mut App, ctx: &egui::Context, ask: &Ask) {
    let lost = || format!("CUE could not save them. If you go on, the latest changes are lost.\n\n{}", app.unsaved.clone().unwrap_or_default());
    // The first button, and what it answers, is the safe one.
    let (title, text, safe, other) = match ask {
        Ask::Open(_) => ("Your captions are not saved", lost(), ("Go back", false), "Open anyway"),
        Ask::Close => ("Your captions are not saved", lost(), ("Go back", false), "Close anyway"),
        Ask::Busy if app.listener.is_some() => ("CUE is still listening", "If you close it now, that work is lost.".into(), ("Keep going", false), "Close CUE"),
        Ask::Busy => ("The export is not finished", "If you close CUE now, there will be no video.".into(), ("Keep going", false), "Close CUE"),
        Ask::Changed => (
            "Two different versions",
            "Another CUE window saved other captions for this video. Which ones do you want? A copy of the others is kept beside the video.".into(),
            ("Keep mine", true),
            "Use the others",
        ),
        Ask::Reset => (
            "Reset all settings?",
            "The style of the captions, the theme, the panel sizes and every other choice go back to how CUE came. \
             Your captions, the people, their colours and your recent videos stay.".into(),
            ("Go back", false),
            "Reset",
        ),
        Ask::Script => ("Throw away your changes?", "You changed the transcript, but did not use it yet.".into(), ("Go back", false), "Throw them away"),
    };
    let m = modal(Id::unique("ask")).show(ctx, |ui| {
        ui.set_width(440.0);
        heading(ui, title);
        problem(ui, &text);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if main_button(ui, safe.0, true, "") {
                return Some(safe.1);
            }
            ui.add(plain(other)).clicked().then_some(!safe.1)
        })
        .inner
    });
    let away = m.should_close() && *ask != Ask::Changed;
    if let Some(yes) = m.inner.or(away.then_some(false)) {
        app.answer(yes);
    }
}

pub fn show(app: &mut App, root: &mut egui::Ui) {
    let ctx = root.ctx().clone();
    // The first Esc only leaves the box that is typed in, so remember whether
    // there was one: by now it is left.
    let typed = Id::unique("typed");
    let typing = ctx.data(|d| d.get_temp::<bool>(typed)).unwrap_or(false);
    let now = ctx.text_edit_focused();
    ctx.data_mut(|d| d.insert_temp(typed, now));
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    // Decided before anything is drawn: Enter that ends typing must not also
    // press a button.
    let free = ctx.memory(|m| m.focused().is_none()) && !egui::Popup::is_any_open(&ctx);
    ctx.data_mut(|d| d.insert_temp(Id::unique("enter"), free));
    if let Some(e) = app.error.clone() {
        let m = modal(Id::unique("error")).show(&ctx, |ui| {
            ui.set_width(440.0);
            heading(ui, "Something went wrong");
            problem(ui, &e);
            ui.add_space(6.0);
            main_button(ui, "OK", true, "")
        });
        if m.inner || m.should_close() {
            app.next_error();
        }
        return;
    }
    if let Some(ask) = app.ask.clone() {
        return question(app, &ctx, &ask);
    }
    let Some(d) = app.dialog else { return };
    let busy = app.locked();
    // Esc and clicks outside belong to an open menu first.
    let popup = egui::Popup::is_any_open(&ctx);
    let m = modal(Id::unique("dialog").with(d as u8)).show(&ctx, |ui| match d {
        Dialog::Transcript => script(app, ui),
        Dialog::Colours => colours(app, ui),
        Dialog::Timing => timing(app, ui),
        Dialog::Export => export(app, ui),
        Dialog::Credits => credits(app, ui),
        Dialog::Shortcuts => shortcuts(ui),
        Dialog::Update => updates(app, ui),
    });
    // A long job must be stopped with its own button, not a stray click.
    let outside = m.should_close() && !esc && !busy && !popup && d != Dialog::Transcript;
    let escape = esc && !typing && !busy && !popup;
    if (m.inner || outside || escape) && app.dialog == Some(d) {
        if d == Dialog::Transcript {
            return app.close_script();
        }
        if d == Dialog::Colours {
            app.remember_people();
        }
        app.dialog = None;
    }
}

fn script(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(680.0);
    heading(ui, if app.doc.captions.is_empty() { "Add the transcript" } else { "Change the transcript" });
    note(ui, "Paste who said what, or open a file. Times are optional.");
    let mut close = false;
    middle(ui, 210.0, |ui| {
    ui.horizontal(|ui| {
        if ui.add(plain("Open file")).clicked() {
            app.pick_transcript();
        }
        if ui
            .add(plain("Copy AI prompt"))
            .on_hover_text("Paste it into ChatGPT, Claude or similar, followed by a rough transcript")
            .clicked()
        {
            ui.ctx().copy_text(transcript::LLM_PROMPT.to_string());
            app.copied = true;
        }
        if app.copied {
            let text = RichText::new("Copied. Paste it into an AI chat, then add your rough transcript.").color(muted());
            ui.add(egui::Label::new(text).truncate());
        }
    });
    // Everything else must still fit under it in a small window.
    let warned = if app.parsed.warnings.is_empty() { 0.0 } else { 98.0 };
    let tall = (ui.ctx().content_rect().height() - 440.0 - warned).clamp(80.0, 220.0);
    let gap = std::mem::replace(&mut ui.spacing_mut().scroll.floating_allocated_width, 0.0);
    let edit = egui::ScrollArea::vertical().id_salt("draft").max_height(tall).show(ui, |ui| {
        ui.add(
            egui::TextEdit::multiline(&mut app.draft)
                .desired_rows((tall / 20.0) as usize)
                .desired_width(f32::INFINITY)
                .hint_text("[00:13.50 - 00:14.40] Kai: guys we haven't-\nZach: no such thing"),
        )
    });
    ui.spacing_mut().scroll.floating_allocated_width = gap;
    if edit.inner.changed() {
        app.read_draft();
    }
    named(edit.inner, "Transcript");
    let p = &app.parsed;
    if !p.lines.is_empty() {
        let mut names: Vec<String> = p.lines.iter().map(|l| l.speaker.to_lowercase()).collect();
        names.sort();
        names.dedup();
        let untimed = p.lines.iter().filter(|l| l.start.is_none()).count();
        let people = if names.len() == 1 { "1 person".into() } else { format!("{} people", names.len()) };
        let mut s = format!("{}, {people}", tools::count(p.lines.len(), "caption"));
        if untimed > 0 {
            s += &format!(", {untimed} without a time (you can add times next)");
        }
        ui.label(s);
        let end = app.duration();
        let late = p.lines.iter().filter(|l| end > 0.0 && l.start.is_some_and(|s| s >= end)).count();
        if late > 0 {
            let n = if late == 1 { "1 caption starts".into() } else { format!("{late} captions start") };
            ui.label(RichText::new(format!("{n} after the video has ended. Is this the right video?")).color(warn()));
        }
    }
    if !p.warnings.is_empty() {
        egui::ScrollArea::vertical().id_salt("warnings").max_height(90.0).show(ui, |ui| {
            for w in &p.warnings {
                ui.label(RichText::new(w).color(warn()).size(12.5));
            }
        });
    }
    card(ui, |ui| {
        small_heading(ui, "No transcript?");
        note(ui, "CUE can listen and write the captions for you. Expect to fix some words and to mark who said each line.");
        ui.horizontal(|ui| {
            if ui.add_enabled(can_listen(app), plain("Write captions from the video")).clicked() {
                app.start_listening(true);
            }
            language(app, ui);
        });
        let m = app.speech_model();
        if !m.ready() {
            note(ui, format!("Downloads a speech model the first time ({} MB).", m.megabytes()));
        }
        why_not(app, ui);
    });
    });
    ui.add_space(2.0);
    if !app.doc.captions.is_empty() {
        note(ui, "This replaces the captions you have now. Undo brings them back.");
    }
    ui.horizontal(|ui| {
        let why = if app.draft.trim().is_empty() { "Paste or open a transcript first" } else { "Nothing was changed" };
        if main_button(ui, "Use this transcript", !app.parsed.lines.is_empty(), why) {
            app.use_draft();
        }
        close = ui.add(plain("Cancel")).clicked();
    });
    close
}

fn can_listen(app: &App) -> bool {
    reason(app).is_none()
}

/// Why CUE cannot listen to this video.
fn reason(app: &App) -> Option<String> {
    let program = app.speech_model().program();
    if !tools::available(program) {
        return Some(format!("{program} was not found next to CUE, so this is switched off."));
    }
    let Some(info) = &app.info else { return Some("Open a video first.".into()) };
    match (&info.audio_codec, info.tracks.is_empty()) {
        (Some(_), _) => None,
        (None, true) => Some("This video has no sound.".into()),
        (None, false) => Some("CUE cannot read the sound of this video.".into()),
    }
}

fn why_not(app: &App, ui: &mut egui::Ui) {
    if let Some(why) = reason(app) {
        ui.add(egui::Label::new(RichText::new(why).color(if app.info.is_none() { muted() } else { warn() })).wrap());
    }
}

fn language(app: &mut App, ui: &mut egui::Ui) {
    let now = LANGUAGES.iter().find(|l| l.0 == app.language).map_or("", |l| l.1);
    let list = egui::ComboBox::from_id_salt("language").selected_text(now).show_ui(ui, |ui| {
        for (code, name) in LANGUAGES {
            ui.selectable_value(&mut app.language, code, *name);
        }
    });
    named(list.response, "Language");
}

fn colours(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(520.0);
    heading(ui, "Pick a colour for each person");
    if app.writing {
        note(ui, "Add everyone who speaks. Then select a caption and press a person's number to say who said it.");
    }
    ui.add_space(4.0);
    let tall = (ui.ctx().content_rect().height() - 290.0).clamp(90.0, 360.0);
    egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| super::panels::speakers(app, ui, true));
    super::panels::add_person(app, ui);
    ui.add_space(6.0);
    if main_button(ui, "Continue", true, "") {
        app.writing = false;
        app.remember_people();
        if app.info.is_none() {
            return true;
        }
        if app.doc.untimed() > 0 {
            app.dialog = Some(Dialog::Timing);
            return false;
        }
        if let Some(id) = app.doc.captions.iter().find(|c| c.span().is_some()).map(|c| c.id) {
            app.select(id, true);
        }
        return true;
    }
    false
}

fn timing(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(480.0);
    if let Some(l) = &app.listener {
        heading(ui, if app.writing { "Writing captions" } else { "Auto-time" });
        let s = l.status.lock().unwrap().clone();
        if let Status::Downloading(d) = &s {
            ui.label("Downloading the speech model (only needed once)");
            ui.add(egui::ProgressBar::new(d.fraction()).fill(accent()));
            ui.horizontal(|ui| {
                ui.label(d.amount());
                ui.label(RichText::new(d.pace()).color(muted()));
            });
            // Nothing wakes the window while the connection is stuck.
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        if let Status::Working(what) = s {
            ui.label(what);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("This can take as long as the video on a slower computer.").color(muted()));
            });
        }
        let stopping = l.cancel.load(Ordering::Relaxed);
        if ui.add_enabled(!stopping, plain("Cancel")).clicked() {
            l.cancel.store(true, Ordering::Relaxed);
        }
        return false;
    }
    let left = app.doc.untimed();
    heading(ui, "When is each caption spoken?");
    ui.label(match left {
        0 => "Every caption has a time.".into(),
        1 => "1 caption has no time yet, so it will not show.".to_string(),
        n => format!("{n} captions have no time yet, so they will not show."),
    });
    if left > 0 && ui.add(plain("Show me the first one")).clicked() {
        let first = app.doc.captions.iter().find(|c| c.span().is_none()).map(|c| c.id);
        app.select_only(first);
        app.reveal = true;
        app.tab = Tab::Caption;
        return true;
    }
    if middle(ui, 190.0 + if left > 0 { 42.0 } else { 0.0 }, |ui| ways(app, ui, left)) {
        return true;
    }
    ui.add_space(2.0);
    ui.add(plain("Close")).clicked()
}

/// The two ways to find times. Returns whether tapping has begun.
fn ways(app: &mut App, ui: &mut egui::Ui, left: usize) -> bool {
    ui.horizontal(|ui| {
        switch(ui, &mut app.retime_all, "Redo the ones that have a time too");
        ui.label("Redo the ones that have a time too");
    });
    let any = left > 0 || app.retime_all;
    let who = app.tap_who;
    let mine = app.doc.captions.iter().filter(|c| who.is_none_or(|w| w == c.speaker));
    let some = mine.filter(|c| app.retime_all || c.span().is_none()).count() > 0;
    let mut tapping = false;
    card(ui, |ui| {
        small_heading(ui, "Tap along");
        note(ui, "Hold Space while each caption is spoken. Best for shouting.");
        if app.retime_all && app.selected.is_some() {
            note(ui, "Starts at the selected caption.");
        }
        ui.horizontal(|ui| {
            tapping = main_button(ui, "Start tapping", some, "Nothing is left to time");
            if app.doc.speakers.len() > 1 {
                let name = |k: Option<usize>| k.and_then(|k| app.doc.speakers.get(k)).map_or("Everyone".to_string(), |s| s.name.clone());
                let r = egui::ComboBox::from_id_salt("tap-who").selected_text(name(app.tap_who)).show_ui(ui, |ui| {
                    for k in std::iter::once(None).chain((0..app.doc.speakers.len()).map(Some)) {
                        ui.selectable_value(&mut app.tap_who, k, name(k));
                    }
                });
                named(r.response, "Who to tap for").on_hover_text("Tap one person at a time when people talk over each other");
            }
        });
    });
    if tapping {
        app.start_tap(app.retime_all);
        return true;
    }
    card(ui, |ui| {
    small_heading(ui, "Auto-time");
    note(ui, "CUE listens and finds the times. Captions it is unsure about are left for you, or keep the time they have.");
    let mut about = String::new();
    if app.speech_model() != Model::Nano {
        tabs(ui, &mut app.whisper_model, &[(Model::Small, "Accurate"), (Model::Base, "Quick")]);
        about += if app.whisper_model == Model::Small { "Best for most videos. " } else { "Faster, but misses shouting. " };
    }
    let m = app.speech_model();
    if !m.ready() {
        about += &format!("Downloads {} MB the first time.", m.megabytes());
    }
    if !about.is_empty() {
        note(ui, about.trim_end());
    }
    ui.horizontal(|ui| {
        let b = ui.add_enabled(any && can_listen(app), primary("Auto-time"));
        let why = reason(app).unwrap_or("Nothing is left to time".into());
        if b.on_disabled_hover_text(why).clicked() {
            app.start_listening(false);
        }
        language(app, ui);
    });
    why_not(app, ui);
    });
    false
}

fn export(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(480.0);
    if let Some(job) = &app.job {
        let name = job.output.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match job.state() {
            State::Running(f) => {
                heading(ui, "Exporting");
                ui.label(name);
                ui.add(egui::ProgressBar::new(f).fill(accent()));
                if job.without_card.load(Ordering::Relaxed) {
                    note(ui, "The graphics card could not make this video, so your processor is doing it. This takes longer.");
                }
                let stopping = job.cancel.load(Ordering::Relaxed);
                if ui.add_enabled(!stopping, plain("Cancel")).clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
                return false;
            }
            State::Done(out) => {
                heading(ui, "Export finished");
                ui.label(out.file_name().unwrap_or_default().to_string_lossy());
                if job.kind == Kind::Overlay {
                    note(ui, "In DaVinci Resolve, put it on the track above your edit. If the edges look wrong, right-click it, choose Clip Attributes, and set Alpha Mode to Straight.");
                }
                let mut close = false;
                ui.horizontal(|ui| {
                    if main_button(ui, "Show in folder", true, "") {
                        reveal(&out);
                    }
                    close = ui.add(plain("Close")).clicked();
                });
                return close;
            }
            State::Failed(e) => {
                heading(ui, "The export did not work");
                problem(ui, &e);
                if main_button(ui, "Back", true, "") {
                    app.job = None;
                }
                return false;
            }
            State::Cancelled => app.job = None,
        }
    }
    heading(ui, "Export");
    let words = app.export_as == ExportAs::Transcript;
    let mut hidden = app.hidden();
    // A text file has every caption in it.
    hidden.retain(|h| !words || app.settings.words != Form::Text && !h.1.starts_with("after"));
    if let Some(&(first, _)) = hidden.first() {
        let mut show = false;
        ui.horizontal(|ui| {
            let mut why: Vec<&str> = hidden.iter().map(|h| h.1).collect();
            why.dedup();
            why.sort();
            why.dedup();
            let n = tools::count(hidden.len(), "caption");
            ui.label(RichText::new(format!("{n} will be left out: {}.", why.join(", "))).color(warn()));
            show = ui.add(plain("Show me")).clicked();
        });
        if show {
            app.select_only(None);
            app.select(first, true);
            app.reveal = true;
            app.tab = Tab::Caption;
            return true;
        }
    }
    tabs(ui, &mut app.export_as, &[(ExportAs::Video, "Video"), (ExportAs::Captions, "Captions only"), (ExportAs::Transcript, "Transcript")]);
    ui.add_space(4.0);
    let mut pick = None;
    middle(ui, 215.0 + if hidden.is_empty() { 0.0 } else { 42.0 }, |ui| match app.export_as {
    ExportAs::Video => card(ui, |ui| {
        let hdr = app.info.as_ref().is_some_and(|i| i.hdr.is_some());
        let v = &mut app.settings.export;
        tabs(ui, &mut v.format, &[(Format::H264, "MP4"), (Format::H265, "MP4 (H.265)"), (Format::ProRes, "MOV (ProRes)")]);
        note(ui, match v.format {
            Format::H264 if hdr => "Plays everywhere. This video is HDR and becomes ordinary colour. H.265 keeps HDR.",
            Format::H264 => "Plays everywhere. Best for uploading and sharing.",
            Format::H265 => "Keeps HDR, and can make the smallest files. Takes longer, and some apps cannot open it.",
            Format::ProRes => "For more editing in DaVinci Resolve. Top quality, but a very large file.",
        });
        let card = app.cards.get().and_then(|c| c[(v.format == Format::H265) as usize]);
        if v.format != Format::ProRes {
            tabs(ui, &mut v.small, &[(false, "Best quality"), (true, "Smaller file")]);
            if let Some(card) = card {
                ui.horizontal(|ui| {
                    let label = format!("Use the {} card", card.name());
                    switch(ui, &mut app.settings.use_card, &label);
                    ui.label(format!("{label} (much faster, larger file)"));
                });
            }
        }
        let v = Video { card: card.filter(|_| app.settings.use_card), ..*v };
        if main_button(ui, "Export video", true, "") {
            pick = Some(Kind::Burned(v));
        }
    }),
    ExportAs::Captions => card(ui, |ui| {
        note(ui, "A see-through .mov for DaVinci Resolve. Put it on the track above your edit. The file is large.");
        if main_button(ui, "Export captions", true, "") {
            pick = Some(Kind::Overlay);
        }
    }),
    ExportAs::Transcript => card(ui, |ui| {
        let s = &mut app.settings;
        tabs(ui, &mut s.words, &[(Form::Srt, "SRT"), (Form::Vtt, "VTT"), (Form::Text, "Text")]);
        note(ui, match s.words {
            Form::Srt => "Subtitles for YouTube, DaVinci Resolve and most video apps.",
            Form::Vtt => "Subtitles for websites.",
            Form::Text => "Easy to read and change. CUE can open it again.",
        });
        ui.horizontal(|ui| {
            let mut names = !s.hide_names;
            switch(ui, &mut names, "Include names");
            ui.label("Include who is speaking");
            s.hide_names = !names;
        });
        if main_button(ui, "Export transcript", true, "") {
            app.pick_words(app.settings.words);
        }
    }),
    });
    if let Some(kind) = pick {
        app.pick_export(kind);
    }
    if let Some(i) = app.info.as_ref().filter(|_| app.export_as != ExportAs::Transcript) {
        note(ui, format!("{}x{}, {:.2} frames per second, {}", i.width, i.height, i.fps, clock(i.duration)));
    }
    ui.add(plain("Close")).clicked()
}

type Group = (&'static str, &'static [(&'static [&'static str], &'static str)]);

/// Every shortcut, as (keys, what they do), in the left and the right column.
/// `app.rs` and `timeline.rs` act on them.
const SHORTCUTS: [&[Group]; 2] = [&[
    ("Write and say who", &[
        (&["Enter"], "Start or finish typing"),
        (&["Ctrl", "+", "Enter"], "Finish, and type in the next one"),
        (&["Shift", "+", "Enter"], "New line while typing"),
        (&["1", "to", "9"], "Set who said it, then play the next"),
        (&["N"], "Add a caption here"),
        (&["S"], "Split the caption here"),
        (&["M"], "Join it with that person's next one"),
        (&["Delete", "Backspace"], "Delete the caption"),
    ]),
    ("Time", &[
        (&["I"], "Start the caption here"),
        (&["O"], "End the caption here"),
        (&["Shift", "+", "I"], "Go to where it starts"),
        (&["Shift", "+", "O"], "Go to where it ends"),
        (&["Alt", "+", "Left", "Right"], "Move it by one frame"),
        (&["Alt", "+", "Shift", "+", "Left"], "Move it ten frames back"),
        (&["Alt", "+", "Shift", "+", "Right"], "Move it ten frames ahead"),
    ]),
    ("Select", &[
        (&["Up", "Down"], "Go to the previous or next caption"),
        (&["Ctrl", "+", "Up", "Down"], "The previous or next one to fix"),
        (&["Shift", "+", "Up", "Down"], "Select more, or less"),
        (&["Shift", "+", "Click"], "Select all up to this one"),
        (&["Ctrl", "+", "Click"], "Select one more, or one less"),
        (&["Ctrl", "+", "A"], "Select every caption"),
        (&["Click", "a name"], "Select all of that person's captions"),
        (&["Double-click"], "Type in it, also on the video itself"),
        (&["Right-click"], "Show what you can do with a caption"),
    ]),
], &[
    ("Play", &[
        (&["Space"], "Play or pause"),
        (&["Left", "Right"], "Go back or forward one frame"),
        (&["Shift", "+", "Left", "Right"], "Go back or forward one second"),
        (&["Home", "End"], "Go to the start or end"),
        (&["L"], "Repeat the selected caption, or stop"),
    ]),
    ("Tapping along", &[
        (&["Space"], "Hold while the caption is spoken"),
        (&["Backspace"], "Redo the last caption"),
        (&["Down"], "Skip this caption"),
        (&["P"], "Play or pause"),
        (&["Esc"], "Stop tapping"),
    ]),
    ("Find, view and file", &[
        (&["Ctrl", "+", "F"], "Find and replace words (also Ctrl+H)"),
        (&["F3"], "Go to the next one found"),
        (&["Shift", "+", "F3"], "Go to the one before"),
        (&["Esc"], "Clear the selection, or close"),
        (&["Scroll"], "Move along the timeline"),
        (&["Middle-drag"], "Move along the timeline"),
        (&["Ctrl", "+", "Scroll"], "Zoom the timeline"),
        (&["Ctrl", "+", "Plus", "Minus"], "Zoom the timeline"),
        (&["Ctrl", "+", "0"], "Show the whole video"),
        (&["Ctrl", "+", "Z"], "Undo"),
        (&["Ctrl", "+", "Y"], "Redo (also Ctrl+Shift+Z)"),
        (&["Ctrl", "+", "O"], "Open a video"),
        (&["Ctrl", "+", "S"], "Save now (CUE also saves by itself)"),
        (&["Ctrl", "+", "E"], "Export"),
        (&["F11"], "Fullscreen, or back to a window"),
        (&["F1"], "Show this list"),
    ]),
]];

fn shortcuts(ui: &mut egui::Ui) -> bool {
    ui.set_width(860.0);
    heading(ui, "Keyboard shortcuts");
    ui.add_space(4.0);
    let height = (ui.ctx().content_rect().height() - 190.0).max(160.0);
    egui::ScrollArea::vertical().id_salt("shortcuts").max_height(height).show(ui, |ui| {
        ui.columns(2, |cols| {
            for (i, (group, list)) in SHORTCUTS.iter().enumerate().flat_map(|(i, c)| c.iter().map(move |g| (i, g))) {
                let ui = &mut cols[i];
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.add_space(8.0);
                ui.label(super::bold(*group, 14.0).color(super::accent_text()));
                ui.add_space(2.0);
                for (keys, what) in *list {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(vec2(168.0, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(168.0);
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for k in *keys {
                                key(ui, k);
                            }
                        });
                        ui.label(*what);
                    });
                }
            }
        });
    });
    ui.add_space(6.0);
    ui.add(plain("Close")).clicked()
}

/// One key, drawn as a key cap. The words between keys are plain text.
fn key(ui: &mut egui::Ui, name: &str) {
    if matches!(name, "to" | "+" | "a name") {
        ui.label(RichText::new(name).color(muted()));
        return;
    }
    egui::Frame::new()
        .fill(super::raised())
        .stroke(super::edge())
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| ui.label(RichText::new(name).color(super::text())));
}

fn credits(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(620.0);
    let height = (ui.ctx().content_rect().height() - 220.0).max(200.0);
    if app.show_licences {
        heading(ui, "Licence texts");
        let lines: Vec<&str> = LICENCES.lines().collect();
        let row = ui.text_style_height(&egui::TextStyle::Small);
        egui::ScrollArea::both().id_salt("texts").max_height(height).auto_shrink(false).show_rows(
            ui,
            row,
            lines.len(),
            |ui, range| {
                for l in &lines[range] {
                    ui.add(egui::Label::new(RichText::new(*l).small()).extend());
                }
            },
        );
    } else {
        heading(ui, "Credits");
        note(ui, "CUE (Captioning Utility Engine) is made by Zachary Xu, under the GNU GPL, version 3 or later. You may share and change it under that licence, and it comes with no warranty. It is built on the work of these people. Thank you.");
        egui::ScrollArea::vertical().id_salt("credits").max_height(height).min_scrolled_height(height).auto_shrink(false).show(ui, |ui| {
            for (group, list) in CREDITS {
                ui.add_space(6.0);
                heading(ui, group);
                for c in *list {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui.hyperlink_to(c.name, c.url);
                        ui.label(format!("by {}", c.by));
                    });
                    note(ui, format!("For {}. Licence: {}.", c.used_for, c.licence));
                }
            }
        });
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let other = if app.show_licences { "Back to credits" } else { "Show all licence texts" };
        if ui.add(plain(other)).clicked() {
            app.show_licences = !app.show_licences;
        }
        ui.add(plain("Close")).clicked()
    })
    .inner
}

/// The version that is running, and a newer one if there is.
fn updates(app: &mut App, ui: &mut egui::Ui) -> bool {
    use update::State;
    ui.set_width(480.0);
    let state = app.updates.state();
    let Some(r) = state.release() else {
        if matches!(state, State::Unknown) {
            app.look_for_update();
        }
        heading(ui, &format!("CUE {}", update::label()));
        match state {
            State::NoAnswer => ui.label(RichText::new("CUE could not look for updates. Check the internet connection.").color(warn())),
            State::Newest if update::UNRELEASED => ui.label("This is newer than the last release."),
            State::Newest => ui.label("This is the newest version."),
            _ => ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Looking for updates")
            })
            .inner,
        };
        look_by_itself(app, ui);
        return ui
            .horizontal(|ui| {
                let done = matches!(state, State::Newest | State::NoAnswer);
                if ui.add_enabled(done, plain("Look again")).clicked() {
                    app.look_for_update();
                }
                ui.add(plain("Close")).clicked()
            })
            .inner;
    };
    heading(ui, &format!("CUE {} is here", r.version));
    note(ui, format!("You have {}.", update::label()));
    if !r.news.is_empty() {
        let tall = (ui.ctx().content_rect().height() - 380.0).clamp(80.0, 300.0);
        card(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("news").max_height(tall).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for n in &r.news {
                    match n {
                        News::Heading(t) => small_heading(ui, t),
                        News::Text(t) => drop(ui.add(egui::Label::new(t).wrap())),
                        News::Point(t) => drop(ui.horizontal_top(|ui| {
                            ui.label(RichText::new("\u{2022}").color(accent()));
                            ui.add(egui::Label::new(t).wrap());
                        })),
                    }
                }
            });
        });
    }
    if matches!(state, State::Found(_)) {
        look_by_itself(app, ui);
    }
    let mut close = false;
    match &state {
        State::Fetching(_, d) => {
            ui.add(egui::ProgressBar::new(d.as_ref().map_or(0.0, |d| d.fraction())).fill(accent()));
            ui.horizontal(|ui| match d {
                Some(d) => {
                    ui.label(d.amount());
                    ui.label(RichText::new(d.pace()).color(muted()));
                }
                None => drop(ui.label("Connecting")),
            });
            // Nothing wakes the window while the connection is stuck.
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            ui.horizontal(|ui| {
                close = main_button(ui, "Keep working", true, "");
                if ui.add_enabled(!app.updates.cancelling(), plain("Cancel the download")).clicked() {
                    app.updates.cancel();
                }
            });
        }
        State::Unpacking(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Almost ready");
            });
            close = ui.add(plain("Keep working")).clicked();
        }
        State::Ready(_) => {
            note(ui, match app.info {
                Some(_) => "CUE saves your captions, closes for a moment, and opens this video again.",
                None => "CUE closes for a moment and opens again.",
            });
            ui.horizontal(|ui| {
                if main_button(ui, "Restart to update", true, "") {
                    app.restart_to_update();
                }
                close = ui.add(plain("Later")).clicked();
            });
        }
        _ if app.updates.can_install(r) => {
            if let State::Failed(_, e) = &state {
                problem(ui, e);
            }
            ui.horizontal(|ui| {
                let size = r.megabytes().map_or(String::new(), |m| format!(" ({m} MB)"));
                let text = if matches!(state, State::Failed(..)) { "Try again".into() } else { format!("Download{size}") };
                if main_button(ui, &text, true, "") {
                    app.fetch_update();
                }
                close = ui.add(plain("Later")).clicked();
                ui.hyperlink_to("Website", update::PAGE);
            });
        }
        // This copy was built from the source, which is what has to be renewed.
        _ if cfg!(not(windows)) => {
            note(ui, "To update, close CUE and run this in its folder:");
            let command = r.command();
            ui.add(egui::Label::new(RichText::new(&command).monospace()).wrap());
            ui.horizontal(|ui| {
                if main_button(ui, "Copy", true, "") {
                    ui.ctx().copy_text(command);
                    app.say("Copied");
                }
                close = ui.add(plain("Later")).clicked();
                ui.hyperlink_to("Website", update::PAGE);
            });
        }
        _ => {
            ui.horizontal(|ui| {
                if main_button(ui, "Open the download page", true, "") {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(update::PAGE));
                }
                close = ui.add(plain("Later")).clicked();
            });
        }
    }
    close
}

fn look_by_itself(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let mut on = !app.settings.no_update_check;
        let label = "Look for updates when CUE opens";
        if switch(ui, &mut on, label).changed() {
            app.settings.no_update_check = !on;
            app.keep_settings();
        }
        ui.label(label);
    });
    ui.add_space(2.0);
}

fn reveal(p: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }
    #[cfg(not(windows))]
    if let Some(d) = p.parent() {
        if let Ok(mut c) = std::process::Command::new("xdg-open").arg(d).spawn() {
            // Waited for, or it stays in the list of programs after it ends.
            std::thread::spawn(move || c.wait());
        }
    }
}
