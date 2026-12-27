//! Transcript, colours, timing, export and error windows.
use super::{accent, card, clock, heading, muted, named, note, plain, primary, small_heading, switch_row, tabs, tally, warn};
use crate::app::{App, Ask, Dialog, ExportAs, Tab};
use crate::censor::{self, Censor, Level};
use crate::credits::{CREDITS, LICENCES, SOURCE};
use crate::download::Download;
use crate::export::{Format, Kind, State, Video};
use crate::timing::{Model, Status, Voices, LANGUAGES};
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

/// Whether this window has been open for a moment. The second click of a
/// double-click on the button that opened it is not meant for it.
fn settled(ctx: &egui::Context, window: Id) -> bool {
    let (id, now) = (Id::unique("opened"), ctx.input(|i| i.time));
    ctx.data_mut(|d| {
        let old = d.get_temp_mut_or(id, (window, now));
        if old.0 != window {
            *old = (window, now);
        }
        now - old.1 > 0.5
    })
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
        let r = add(ui);
        super::follow_focus(ui);
        r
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
    if why.is_empty() {
        r.clicked() || enter
    } else {
        r.on_disabled_hover_text(why).clicked() || enter
    }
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
fn question(app: &mut App, ctx: &egui::Context, ask: &Ask, esc: bool) {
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
            "The style of the captions, the censoring, the theme, the panel sizes and every other choice go back to how CUE came. \
             Your captions, the people, their colours, your own words to censor and your recent videos stay."
                .into(),
            ("Go back", false),
            "Reset",
        ),
        Ask::Script(_) => ("Throw away your changes?", "You changed the transcript, but did not use it yet.".into(), ("Go back", false), "Throw them away"),
        Ask::Renamed(p) => {
            let name = p.file_name().unwrap_or_default().to_string_lossy().replace(".cue.json", "");
            (
                "Did you rename this video?",
                format!("It has no captions yet. But there are captions of \"{name}\", and that video is not in this folder any more."),
                ("Use these captions", true),
                "No",
            )
        }
        Ask::Newer(_, v) => (
            "Made with a newer CUE",
            format!(
                "These captions are from CUE {v}, and you have {}. They have something in them that this one does not know, such as a new effect.\n\n\
                 You can open them anyway: the words, the times and the people are all there. What CUE does not know is left out, or looks as usual. \
                 A copy of the file is kept beside it.",
                update::VERSION
            ),
            ("Update CUE", false),
            "Open anyway",
        ),
        Ask::Moved(_, name) => {
            let there = if app.doc.captions.is_empty() { "" } else { " They are newer than the ones beside this video, and a copy of those is kept." };
            (
                "Did you move or rename this video?",
                format!("CUE has captions of \"{name}\" in its own folder, and that video is not where it was.{there}"),
                ("Use these captions", true),
                "No",
            )
        }
    };
    let m = modal(Id::unique("ask")).show(ctx, |ui| {
        ui.set_width(440.0);
        heading(ui, title);
        match ask {
            // Its second part is no technical detail.
            Ask::Newer(..) => drop(ui.add(egui::Label::new(&text).wrap())),
            _ => problem(ui, &text),
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if main_button(ui, safe.0, true, "") {
                return Some(safe.1);
            }
            ui.add(plain(other)).clicked().then_some(!safe.1)
        })
        .inner
    });
    let settled = settled(ctx, Id::unique(title));
    let away = m.should_close() && (esc || settled) && *ask != Ask::Changed;
    if let Some(yes) = m.inner.or(away.then_some(false)) {
        app.answer(yes);
        if matches!(ask, Ask::Newer(..)) && m.inner == Some(false) {
            app.dialog = Some(Dialog::Update);
        }
    }
}

/// The box that was typed in as of the last frame. The first Esc only leaves
/// that one, and by the time anybody asks it is left.
pub fn was_typing(ctx: &egui::Context) -> Option<Id> {
    ctx.data(|d| d.get_temp::<Option<Id>>(Id::unique("typed"))).flatten()
}

pub fn show(app: &mut App, root: &mut egui::Ui) {
    let ctx = root.ctx().clone();
    let typing = was_typing(&ctx).is_some();
    let now = ctx.memory(|m| m.focused()).filter(|_| ctx.text_edit_focused());
    ctx.data_mut(|d| d.insert_temp(Id::unique("typed"), now));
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
        let settled = settled(&ctx, Id::unique(&e));
        if m.inner || m.should_close() && (esc || settled) {
            app.next_error();
        }
        return;
    }
    if let Some(ask) = app.ask.clone() {
        return question(app, &ctx, &ask, esc);
    }
    if app.dialog != Some(Dialog::Shortcuts) {
        app.shortcuts = ShortcutList::default();
    }
    if app.dialog != Some(Dialog::Credits) {
        app.show_licences = false;
    }
    let Some(d) = app.dialog else { return ctx.data_mut(|d| d.remove::<(Id, f64)>(Id::unique("opened"))) };
    let busy = app.locked();
    let settled = settled(&ctx, Id::unique("dialog").with(d as u8));
    // Esc and clicks outside belong to an open menu first.
    let popup = egui::Popup::is_any_open(&ctx);
    let m = modal(Id::unique("dialog").with(d as u8)).show(&ctx, |ui| match d {
        Dialog::Transcript => script(app, ui),
        Dialog::Colours => colours(app, ui),
        Dialog::Timing => timing(app, ui),
        Dialog::Censor => censor(app, ui),
        Dialog::Export => export(app, ui),
        Dialog::Credits => credits(app, ui),
        Dialog::Shortcuts => shortcuts(app, ui),
        Dialog::Update => updates(app, ui),
    });
    // A long job must be stopped with its own button, not a stray click.
    let outside = m.should_close() && settled && !esc && !busy && !popup && d != Dialog::Transcript;
    // The search for shortcuts is emptied first, and then it is no typing.
    let looking = d == Dialog::Shortcuts && typing;
    if looking && esc && !app.shortcuts.search.is_empty() {
        app.shortcuts = ShortcutList { tab: app.shortcuts.tab, ..Default::default() };
        return;
    }
    let escape = esc && (!typing || looking) && !busy && !popup;
    if (m.inner || outside || escape) && app.dialog == Some(d) {
        if d == Dialog::Transcript {
            return app.close_script();
        }
        if d == Dialog::Colours {
            return app.people_done();
        }
        app.dialog = None;
    }
}

fn script(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(680.0);
    let new = app.doc.captions.is_empty();
    heading(ui, if new { "Add captions" } else { "Change the transcript" });
    let mut close = false;
    middle(ui, 210.0, |ui| {
        if new {
            // Most people have no transcript, so this comes first.
            write(app, ui, "Let CUE write them");
            small_heading(ui, "Or use a transcript you already have");
        }
        note(ui, "Paste who said what, or open a file. Times are optional.");
        ui.horizontal(|ui| {
            if ui.add(plain("Open file")).clicked() {
                app.pick_transcript();
            }
            if ui.add(plain("Copy AI prompt")).on_hover_text("Paste it into ChatGPT, Claude or similar, followed by a rough transcript").clicked() {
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
        let edit = egui::TextEdit::multiline(&mut app.draft)
            .id(Id::unique("draft").with(app.drafts))
            .hint_text("For example:\n[00:13.50 - 00:14.40] Kai: guys we haven't-\nZach: no such thing");
        if long_box(ui, "Transcript", tall, edit).changed() {
            app.read_draft();
        }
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
                    ui.label(RichText::new(w).color(warn()));
                }
            });
        }
        if !new {
            write(app, ui, "Or let CUE write them again");
        }
    });
    ui.add_space(2.0);
    if !new {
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

/// A box for many words. It stands still, and only the words in it scroll.
fn long_box(ui: &mut egui::Ui, name: &str, tall: f32, edit: egui::TextEdit) -> egui::Response {
    let (usual, high) = (ui.spacing().scroll, tall - 6.0);
    let bar = &mut ui.spacing_mut().scroll;
    (bar.floating_allocated_width, bar.bar_outer_margin) = (0.0, 1.0);
    // What scrolls keeps away from the edge: the shade where the words go on,
    // and the scroll bar, would stick out of the round corners.
    let frame = egui::Frame::new().fill(super::ink()).corner_radius(10).inner_margin(3).show(ui, |ui| {
        let long = egui::Rect::from_min_size(ui.cursor().min + vec2(0.0, 5.0), vec2(0.0, high - 10.0));
        egui::ScrollArea::vertical().id_salt(name).max_height(high).scroll_bar_rect(long).show(ui, |ui| {
            let room = egui::Frame::NONE.inner_margin(egui::Margin { left: 7, right: 11, top: 3, bottom: 3 });
            ui.add(edit.frame(room).desired_rows(1).min_size(vec2(0.0, high)).desired_width(f32::INFINITY))
        })
    });
    ui.spacing_mut().scroll = usual;
    let edit = frame.inner.inner;
    let line = if edit.has_focus() { super::accent_text() } else { super::line() };
    ui.painter().rect_stroke(frame.response.rect, 10.0, egui::Stroke::new(1.0, line), egui::StrokeKind::Inside);
    named(edit, name)
}

/// CUE listens to the video and writes its captions.
fn write(app: &mut App, ui: &mut egui::Ui, title: &str) {
    card(ui, |ui| {
        small_heading(ui, title);
        let voices = !app.settings.no_voices;
        note(
            ui,
            if voices {
                "CUE listens and writes down what is said, and who says it. You then name the people, and fix what is wrong."
            } else {
                "CUE listens and writes down what is said. You then fix some words, and mark who said each caption."
            },
        );
        ui.horizontal(|ui| {
            let (text, can) = ("Write captions from the video", can_listen(app));
            // Only one button of a window is pink, and Enter presses that one.
            let go = if app.doc.captions.is_empty() && app.draft.trim().is_empty() {
                main_button(ui, text, can, "")
            } else {
                ui.add_enabled(can, plain(text)).clicked()
            };
            if go {
                app.write_from_video();
            }
            language(app, ui);
            let kinds = [(false, "Usual captions"), (true, "Short captions")];
            let brief = &mut app.settings.short_lines;
            let list = egui::ComboBox::from_id_salt("lines").selected_text(kinds[*brief as usize].1).show_ui(ui, |ui| {
                for (is, name) in kinds {
                    ui.selectable_value(brief, is, name);
                }
            });
            named(list.response, "Length of the captions").on_hover_text("Short ones have about 3 words, as on phones. Usual ones have about 6.");
        });
        sound_track(app, ui);
        let mut on = voices;
        switch_row(ui, &mut on, "Tell the voices apart").on_hover_text("CUE gives every caption its person. Best for up to eight people.");
        app.settings.no_voices = !on;
        if app.language == "auto" {
            note(ui, "Choose the language if you know it. CUE then hears it better.");
        }
        let m = app.speech_model();
        let (words, who) = (!m.ready(), on && !Model::Voices.ready());
        if words && who {
            let both = m.megabytes() + Model::Voices.megabytes();
            note(ui, format!("Downloads two models the first time ({both} MB): one for the words, and one for the voices."));
        } else if words {
            note(ui, format!("Downloads a speech model the first time ({} MB).", m.megabytes()));
        } else if who {
            note(ui, format!("Downloads a model for the voices the first time ({} MB).", Model::Voices.megabytes()));
        }
        why_not(app, ui);
    });
}

fn can_listen(app: &App) -> bool {
    reason(app).is_none()
}

/// Why CUE cannot listen to this video.
fn reason(app: &App) -> Option<String> {
    let program = app.speech_model().program();
    if !tools::available(program) {
        return Some(tools::missing(program));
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

/// Which sound track CUE listens to, if the video has more than one.
fn sound_track(app: &mut App, ui: &mut egui::Ui) {
    let Some(info) = app.info.as_ref().filter(|i| i.sounds().count() > 1) else { return };
    let all: Vec<(usize, String)> = info.sounds().map(|t| (t.0, info.sound_name(t.0))).collect();
    let (now, mut new) = (info.sound, info.sound);
    ui.horizontal(|ui| {
        ui.label("Listen to");
        let list = egui::ComboBox::from_id_salt("sound").selected_text(info.sound_name(now)).show_ui(ui, |ui| {
            for (n, name) in &all {
                ui.selectable_value(&mut new, *n, name);
            }
        });
        named(list.response, "Sound track").on_hover_text(
            "This video has more than one sound track. Choose the one with the voices. You hear it too, and the exported video keeps all of them.",
        );
    });
    if new != now {
        app.choose_sound(new);
    }
}

fn language(app: &mut App, ui: &mut egui::Ui) {
    let now = LANGUAGES.iter().find(|l| l.0 == app.language).map_or("", |l| l.1);
    let list = egui::ComboBox::from_id_salt("language").selected_text(now).show_ui(ui, |ui| {
        for (code, name) in LANGUAGES {
            if ui.selectable_value(&mut app.language, code, *name).clicked() {
                app.settings.language = Some(code.to_string());
            }
        }
    });
    named(list.response, "Language");
}

fn colours(app: &mut App, ui: &mut egui::Ui) -> bool {
    let voices = app.found_voices();
    ui.set_width(if voices { 600.0 } else { 520.0 });
    heading(ui, if voices { "Who is who?" } else { "Choose a colour for each person" });
    if voices {
        let n = app.doc.speakers.len();
        let one = "Press the triangle to hear one, then type the name. One person twice? Give both the same name.";
        note(ui, if n > 1 { format!("CUE heard {n} voices. {one}") } else { one.into() });
    } else if let Voices::Failed(why) = &app.voices {
        problem(ui, &format!("CUE could not tell the voices apart, so all captions are with one person for now.\n\n{why}"));
    } else if let Voices::Heard(_) = &app.voices {
        note(ui, "CUE heard only one voice. If there are more, add them, play the video, and press each person's number while they talk.");
    }
    if app.writing && !voices && !matches!(app.voices, Voices::Heard(_)) {
        note(ui, "Add everyone who speaks. Then say who said what: play the video, and press each person's number while they talk.");
    }
    ui.add_space(4.0);
    let tall = (ui.ctx().content_rect().height() - 290.0).clamp(90.0, 360.0);
    egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
        super::panels::speakers(app, ui, true);
        super::follow_focus(ui);
    });
    super::panels::add_person(app, ui, true);
    ui.add_space(6.0);
    main_button(ui, "Continue", true, "")
}

/// How far a download is.
fn progress(ui: &mut egui::Ui, d: &Download) {
    ui.add(egui::ProgressBar::new(d.fraction()).fill(accent()));
    ui.horizontal(|ui| {
        ui.label(d.amount());
        ui.label(RichText::new(d.pace()).color(muted()));
    });
    // Nothing wakes the window while the connection is stuck.
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
}

fn timing(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(480.0);
    if let Some(l) = &app.listener {
        heading(ui, if app.writing { "Writing captions" } else { "Auto-time" });
        let s = l.status.lock().unwrap().clone();
        if let Status::Downloading(d) = &s {
            ui.label("Downloading the speech model (only needed once)");
            progress(ui, d);
        }
        if let Status::Voices(d) = &s {
            ui.label(if d.is_some() {
                "The words are done. Downloading the model for voices (only needed once)"
            } else {
                "The words are done. Telling the voices apart"
            });
            if let Some(d) = d {
                progress(ui, d);
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("This takes a few seconds for each minute of video.").color(muted()));
                });
            }
            note(ui, "If you skip this, all captions are with one person, and you say who is who.");
            let stopping = l.cancel.load(Ordering::Relaxed);
            if ui.add_enabled(!stopping, plain("Skip")).clicked() {
                l.cancel.store(true, Ordering::Relaxed);
            }
            return false;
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
    switch_row(ui, &mut app.retime_all, "Redo the ones that have a time too");
    let any = left > 0 || app.retime_all;
    let who = app.tap_who;
    let mine = app.doc.captions.iter().filter(|c| who.is_none_or(|w| w == c.speaker));
    let some = mine.filter(|c| app.retime_all || c.span().is_none()).count() > 0;
    let mut tapping = false;
    card(ui, |ui| {
        small_heading(ui, "Tap along");
        note(ui, "Hold Space while each caption is spoken. Best when people shout, which Auto-time may miss.");
        if app.retime_all && app.selected.is_some() {
            note(ui, "Starts at the chosen caption.");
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
            let b = ui.add_enabled(any && can_listen(app), plain("Auto-time"));
            let why = reason(app).unwrap_or("Nothing is left to time".into());
            if b.on_disabled_hover_text(why).clicked() {
                app.start_listening(false);
            }
            language(app, ui);
        });
        sound_track(app, ui);
        why_not(app, ui);
    });
    false
}

/// Which words get stars, and how many did.
fn censor(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(480.0);
    heading(ui, "Censor words");
    let list = app.word_list.is_some();
    // Each of the two pages scrolls by itself.
    ui.push_id(list, |ui| {
        middle(ui, 130.0, |ui| {
            note(ui, "Puts stars in them, as in f**k. Only the captions change, not the sound.");
            let c = &mut app.doc.censor;
            tabs(ui, &mut c.level, &[(Level::Off, "Off"), (Level::Own, "Own words"), (Level::Low, "Low"), (Level::Medium, "Medium"), (Level::High, "High")]);
            if let Some(stars) = &mut app.word_list {
                return word_list(ui, c, stars);
            }
            note(
                ui,
                match c.level {
                    Level::Off => "Every word is shown as it is.",
                    Level::Own => "No swear words, only the ones you add below.",
                    Level::Low => "Also the worst swear words: f**k, c**t and slurs.",
                    Level::Medium => "Also s**t, b**ch, a**hole, d**k and the like.",
                    Level::High => "Also mild ones: d**n, h**l, c**p, a*s.",
                },
            );
            let allowed = allowed(c);
            if c.level > Level::Own && allowed > 0 {
                note(ui, format!("You allowed {} of CUE's list.", tools::count(allowed, "word")));
            }
            ui.add_space(4.0);
            small_heading(ui, "Your own words");
            let before = c.words.len();
            let edit = egui::TextEdit::multiline(&mut c.words)
                .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                .hint_text("For example: poop, pineapple");
            let edit = long_box(ui, "Words to censor", 70.0, edit);
            if edit.gained_focus() {
                super::forget_undo(ui.ctx(), edit.id);
            }
            // Whoever adds a word wants it to have stars.
            if c.level == Level::Off && c.words.len() > before {
                c.level = Level::Own;
            }
            // Enter is done, as in the text of a caption.
            if edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
                edit.surrender_focus();
            }
            note(ui, "In any language, with commas between them. \"poop\" also finds \"poops\" and \"pooping\".");
            if !c.on() || app.doc.captions.is_empty() {
                return;
            }
            let found = app.censored();
            let all = found.iter().map(|f| f.times).sum();
            ui.add_space(4.0);
            small_heading(ui, &format!("Censored in this video: {}", tools::count(all, "word")));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for f in found.iter() {
                    let r = tally(ui, &f.word, f.times);
                    // Such as "f**king" and "motherf**ker", which count as one word.
                    if f.forms.len() > 1 || f.forms[0].0 != f.word {
                        r.on_hover_text(f.forms.iter().map(|(w, n)| format!("{w}: {n}")).collect::<Vec<_>>().join("\n"));
                    }
                }
            });
        })
    });
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        if ui.add(plain(if list { "Back" } else { "See all swear words" })).clicked() {
            app.word_list = (!list).then_some(false);
        }
        ui.add(plain("Close")).clicked()
    })
    .inner
}

/// How many words of the list are allowed.
fn allowed(c: &Censor) -> usize {
    censor::known().iter().filter(|k| c.allowed.contains(&k.word)).count()
}

/// All swear words that CUE knows. Those that get stars now stand out, and a
/// click allows one of them, or hides it again.
fn word_list(ui: &mut egui::Ui, c: &mut Censor, stars: &mut bool) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        switch_row(ui, stars, "Show them with stars");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if allowed(c) > 0 && ui.add(plain("Allow none")).on_hover_text("Every word of the list gets its stars again").clicked() {
                c.allowed.clear();
            }
        });
    });
    note(ui, "Click a word to allow it, and once more to hide it again. Its other forms go with it: \"shit\" is also \"shitty\".");
    let mut hit = None;
    for (level, name) in [(Level::Low, "Low"), (Level::Medium, "Medium"), (Level::High, "High")] {
        let (title, colour) = if c.level >= level { (name.into(), super::text()) } else { (format!("{name} (off)"), muted()) };
        ui.add_space(4.0);
        ui.label(super::bold(title, 14.0).color(colour));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 1.0);
            for k in censor::known().iter().filter(|k| k.level == level) {
                let allowed = c.allowed.contains(&k.word);
                let word = RichText::new(if *stars { &k.shown } else { &k.word });
                let word = if allowed { word.color(muted()).strikethrough() } else { word.color(colour) };
                let r = ui.add(egui::Label::new(word).selectable(false).sense(egui::Sense::click()).extend());
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, !allowed, &k.word));
                if r.hovered() || r.has_focus() {
                    ui.painter().rect_stroke(r.rect.expand2(vec2(4.0, 0.0)), 4.0, egui::Stroke::new(1.0, super::accent_text()), egui::StrokeKind::Inside);
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    hit = Some(&k.word);
                }
            }
        });
    }
    if let Some(word) = hit {
        c.toggle(word);
    }
    ui.add_space(4.0);
    note(ui, "Other forms are found too, such as f**ked, f**king and f****k. Ordinary words and names stay as they are, such as cocktail and Moby Dick.");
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
                ui.label(RichText::new(job.progress().unwrap_or_default()).color(muted()));
                // The time that is left goes on, also while the video is slow.
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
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
                let folder = out.parent().unwrap_or(&out).to_string_lossy();
                ui.add(egui::Label::new(RichText::new(format!("In {folder}")).size(12.5).color(muted())).truncate());
                if job.cut_off.load(Ordering::Relaxed) {
                    let text = "The end may be missing: CUE could not read all of your video. Check that the video plays to its end, then export it again.";
                    ui.label(RichText::new(text).color(warn()));
                }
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
    let words = app.settings.export_as == ExportAs::Transcript;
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
    tabs(ui, &mut app.settings.export_as, &[(ExportAs::Video, "Video"), (ExportAs::Captions, "Captions only"), (ExportAs::Transcript, "Transcript")]);
    ui.add_space(4.0);
    let mut pick = None;
    middle(ui, 215.0 + if hidden.is_empty() { 0.0 } else { 42.0 }, |ui| match app.settings.export_as {
        ExportAs::Video => card(ui, |ui| {
            let hdr = app.info.as_ref().is_some_and(|i| i.hdr.is_some());
            let v = &mut app.settings.export;
            tabs(ui, &mut v.format, &[(Format::H264, "MP4"), (Format::H265, "MP4 (H.265)"), (Format::ProRes, "MOV (ProRes)")]);
            note(
                ui,
                match v.format {
                    Format::H264 if hdr => "Plays everywhere. This video is HDR and becomes ordinary colour. H.265 keeps HDR.",
                    Format::H264 => "Plays everywhere. Best for uploading and sharing.",
                    Format::H265 => "Keeps HDR, and can make the smallest files. Takes longer, and some apps cannot open it.",
                    Format::ProRes => "For more editing in DaVinci Resolve. Top quality, but a very large file.",
                },
            );
            let card = app.cards.get().and_then(|c| c[(v.format == Format::H265) as usize]);
            if v.format != Format::ProRes {
                tabs(ui, &mut v.small, &[(false, "Best quality"), (true, "Smaller file")]);
                if let Some(card) = card {
                    switch_row(ui, &mut app.settings.use_card, &format!("Use the {} card (much faster, larger file)", card.name()));
                }
            }
            let v = Video { card: card.filter(|_| app.settings.use_card), ..*v };
            if main_button(ui, "Export video", true, "") {
                pick = Some(Kind::Burned(v));
            }
        }),
        ExportAs::Captions => card(ui, |ui| {
            let size = app.info.as_ref().map_or(0, Kind::overlay_bytes);
            note(ui, format!("A see-through .mov for DaVinci Resolve. Put it on the track above your edit. It takes about {}.", tools::size(size)));
            if main_button(ui, "Export captions", true, "") {
                pick = Some(Kind::Overlay);
            }
        }),
        ExportAs::Transcript => card(ui, |ui| {
            let s = &mut app.settings;
            tabs(ui, &mut s.words, &[(Form::Srt, "SRT"), (Form::Vtt, "VTT"), (Form::Text, "Text")]);
            note(
                ui,
                match s.words {
                    Form::Srt => "Subtitles for YouTube, DaVinci Resolve and most video apps.",
                    Form::Vtt => "Subtitles for websites.",
                    Form::Text => "Easy to read and change. CUE can open it again.",
                },
            );
            let mut names = !s.hide_names;
            switch_row(ui, &mut names, "Include who is speaking");
            s.hide_names = !names;
            if main_button(ui, "Export transcript", true, "") {
                app.pick_words(app.settings.words);
            }
        }),
    });
    if let Some(kind) = pick {
        app.pick_export(kind);
    }
    if let Some(i) = app.info.as_ref().filter(|_| app.settings.export_as != ExportAs::Transcript) {
        note(ui, format!("{}×{}, {:.2} frames per second, {}", i.width, i.height, i.fps, clock(i.duration)));
    }
    ui.add(plain("Close")).clicked()
}

type Shortcut = (&'static [&'static str], &'static str);

/// What most people need. All of these are in the full list as well.
const BASICS: [Shortcut; 11] = [
    (&["Space"], "Play or pause"),
    (&["R"], "Hear this caption once"),
    (&["Enter"], "Start or finish typing"),
    (&["Ctrl", "+", "Enter"], "Finish, and go to the next"),
    (&["1", "to", "9"], "Who said it"),
    (&["I", "O"], "Start or end it here"),
    (&["S"], "Split it at the playhead"),
    (&["H", "E"], "Bigger, or shaking"),
    (&["Delete"], "Delete it"),
    (&["Ctrl", "+", "Z"], "Undo"),
    (&["Right-click"], "Everything you can do with it"),
];

/// The first one has the basics.
const TABS: [&str; 7] = ["Basics", "Play", "Words", "Captions", "Timing", "Mouse", "Other"];

/// Every shortcut, as (keys, what they do), with the tab and the name of its
/// group. `app.rs` and `timeline.rs` act on them.
const SHORTCUTS: [(usize, &str, &[Shortcut]); 8] = [
    (
        1,
        "Play and listen",
        &[
            (&["Space", "K"], "Play or pause"),
            (&["R"], "Hear this caption once"),
            (&["L"], "Repeat this caption, or stop"),
            (&["Left", "Right"], "One frame back or forward"),
            (&["Shift", "+", "Left", "Right"], "One second back or forward"),
            (&["Home", "End"], "Start or end of the video"),
        ],
    ),
    (
        2,
        "Fix the words",
        &[
            (&["Enter"], "Start or finish typing"),
            (&["Ctrl", "+", "Enter"], "Finish, and go to the next"),
            (&["Shift", "+", "Enter"], "New line"),
            (&["Ctrl", "+", "Space"], "Hear it while you type"),
            (&["Ctrl", "+", "B"], "Split it at the text cursor"),
            (&["Ctrl", "+", "F"], "Find and replace"),
            (&["F3", "Shift", "+", "F3"], "Next one found, or before"),
            (&["Ctrl", "+", "Up", "Down"], "Previous or next one to fix"),
        ],
    ),
    (
        3,
        "Say who, and change captions",
        &[
            (&["1", "to", "9"], "Who said it, also while it plays"),
            (&["N"], "Add a caption here"),
            (&["S"], "Split it at the playhead"),
            (&["M"], "Join it with their next one"),
            (&["H"], "Bigger, for shouting"),
            (&["E"], "Shake, or stop shaking"),
            (&["Ctrl", "+", "X", "C", "V"], "Cut, copy, and paste it here"),
            (&["Delete"], "Delete (also Backspace)"),
        ],
    ),
    (
        4,
        "Time",
        &[
            (&["I", "O"], "Start or end it here"),
            (&["Shift", "+", "I", "O"], "Go to its start or end"),
            (&["Alt", "+", "Left", "Right"], "Move it one frame (Shift: ten)"),
        ],
    ),
    (
        4,
        "Tap along (begins in \"Timing\")",
        &[
            (&["Space"], "Hold while it is said"),
            (&["Backspace"], "Do the last one again"),
            (&["Down"], "Skip this one"),
            (&["Left"], "2 seconds back"),
            (&["P"], "Play or pause"),
            (&["Esc"], "Stop"),
        ],
    ),
    (
        5,
        "Mouse",
        &[
            (&["Double-click"], "Type in it, on the video too"),
            (&["Right-click"], "Everything you can do with it"),
            (&["Drag", "on the video"], "Move it. Its corners resize it"),
            (&["Drag", "on the timeline"], "Move it. Its ends resize it"),
            (&["Drag", "where two touch"], "Change both (Alt: only one)"),
            (&["Shift", "Ctrl", "+", "Click"], "Choose more"),
            (&["Click", "a name"], "Choose all of that person"),
            (&["Scroll", "Middle-drag"], "Move along the timeline"),
            (&["Ctrl", "+", "Scroll"], "Zoom the timeline"),
            (&["Drop", "a file"], "Open a video or a transcript"),
        ],
    ),
    (
        6,
        "View and file",
        &[
            (&["G"], "What phone apps cover"),
            (&["Ctrl", "+", "Plus", "Minus", "0"], "Zoom in, out, whole video"),
            (&["Ctrl", "+", "Z", "Y"], "Undo, redo"),
            (&["Ctrl", "+", "O", "S", "E"], "Open, save, export"),
            (&["F11", "F1"], "Fullscreen, this list"),
        ],
    ),
    (
        3,
        "Choose captions",
        &[
            (&["Up", "Down"], "Previous or next one"),
            (&["Shift", "+", "Up", "Down"], "One more, or one less"),
            (&["Ctrl", "+", "A"], "All. M joins what is chosen"),
            (&["Esc"], "Choose none, or close"),
        ],
    ),
];

/// Other words that people may look for, and what they are called here.
const MEANS: [(&str, &[&str]); 17] = [
    ("merge", &["join"]),
    ("combine", &["join"]),
    ("loop", &["repeat"]),
    ("stop", &["pause"]),
    ("person", &["who"]),
    ("speaker", &["who"]),
    ("people", &["who"]),
    ("select", &["choose"]),
    ("remove", &["delete"]),
    ("larger", &["bigger"]),
    ("search", &["find"]),
    ("edit", &["typ"]),
    ("effect", &["shak"]),
    ("arrow", &["left", "right", "up", "down"]),
    ("escape", &["esc"]),
    ("control", &["ctrl"]),
    ("spacebar", &["space"]),
];

/// Where somebody is in the list of shortcuts. It begins anew each time.
#[derive(Default)]
pub struct ShortcutList {
    tab: usize,
    pub search: String,
    opened: bool,
}

/// Whether this is what somebody typed: a few words, or keys like "ctrl+z".
fn finds(typed: &str, group: &str, (keys, what): &Shortcut) -> bool {
    let keys = keys.join(" ").to_lowercase();
    let all = format!("{keys} {group} {what}").to_lowercase();
    typed.to_lowercase().split(|c: char| c == '+' || c.is_whitespace()).filter(|w| !w.is_empty()).all(|w| {
        // One letter is a key. It would be in almost every line otherwise.
        if w.chars().count() == 1 {
            return keys.split(' ').any(|k| k == w);
        }
        all.contains(w) || MEANS.iter().any(|(other, here)| other.starts_with(w) && here.iter().any(|h| all.contains(h)))
    })
}

fn shortcuts(app: &mut App, ui: &mut egui::Ui) -> bool {
    let (list, drops) = (&mut app.shortcuts, app.drops);
    ui.set_width(600.0);
    heading(ui, "Keyboard shortcuts");
    let hint = "Search, for example: split";
    let edit = egui::TextEdit::singleline(&mut list.search).hint_text(hint).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0));
    let edit = named(ui.add(edit), "Search the shortcuts");
    // Ready to type in from the start.
    if !std::mem::replace(&mut list.opened, true) {
        edit.request_focus();
    }
    let typed = list.search.trim().to_string();
    // While something is looked for, it is found in all of them.
    let before = if typed.is_empty() { list.tab } else { TABS.len() };
    let mut now = before;
    let names: Vec<(usize, &str)> = TABS.into_iter().enumerate().collect();
    tabs(ui, &mut now, &names);
    if now != before {
        list.tab = now;
        list.search.clear();
    }
    let mut groups: Vec<(&str, Vec<&Shortcut>)> = match now {
        0 => vec![("", BASICS.iter().collect())],
        _ => SHORTCUTS.iter().filter(|g| now == TABS.len() || g.0 == now).map(|g| (g.1, g.2.iter().collect())).collect(),
    };
    for (name, all) in &mut groups {
        all.retain(|l| (drops || l.0[0] != "Drop") && (now < TABS.len() || finds(&typed, name, l)));
    }
    groups.retain(|g| !g.1.is_empty());
    let one = groups.len() == 1 && now < TABS.len();
    // As tall for every tab, so that nothing jumps.
    let tall = (ui.ctx().content_rect().height() - 262.0).clamp(100.0, 456.0);
    egui::ScrollArea::vertical().id_salt(("shortcuts", now)).max_height(tall).min_scrolled_height(tall).auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if groups.is_empty() {
            ui.add_space(6.0);
            note(ui, "No shortcut has these words. A right-click on a caption shows what you can do with it.");
        }
        for (name, all) in groups {
            ui.add_space(7.0);
            if !one {
                ui.label(super::bold(name, 14.0).color(super::accent_text()));
                ui.add_space(2.0);
            }
            for (keys, what) in all {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(vec2(215.0, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(215.0);
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for k in *keys {
                            key(ui, k);
                        }
                    });
                    ui.add(egui::Label::new(*what).truncate());
                });
            }
        }
    });
    ui.add_space(2.0);
    ui.add(plain("Close")).clicked()
}

/// One key, drawn as a key cap. The words between keys are plain text.
fn key(ui: &mut egui::Ui, name: &str) {
    // Those of the mouse go on in small letters: "Click a name".
    if name == "+" || name == "to" || name.contains(' ') {
        ui.label(RichText::new(name).color(muted()));
        return;
    }
    egui::Frame::new()
        .fill(super::raised())
        .stroke(egui::Stroke::new(1.0, super::line()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| ui.label(RichText::new(name).color(super::text())));
}

fn credits(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(620.0);
    let height = (ui.ctx().content_rect().height() - 264.0).max(200.0);
    if app.show_licences {
        heading(ui, "Licence texts");
        let row = ui.text_style_height(&egui::TextStyle::Small);
        egui::ScrollArea::both().id_salt("texts").max_height(height).auto_shrink(false).show_rows(ui, row, LICENCES.len(), |ui, range| {
            for l in &LICENCES[range] {
                ui.add(egui::Label::new(RichText::new(*l).small()).extend());
            }
        });
    } else {
        heading(ui, "Credits");
        note(ui, "CUE (Captioning Utility Engine). Copyright (C) 2026 Zachary Xu. It is free software under the GNU GPL, version 3 or later: you may share and change it under that licence, and it comes with no warranty.");
        ui.hyperlink_to("Source code of CUE", SOURCE);
        note(ui, "It is built on the work of these people, who did not make or endorse CUE. Thank you.");
        egui::ScrollArea::vertical().id_salt("credits").max_height(height).min_scrolled_height(height).auto_shrink(false).show(ui, |ui| {
            for (group, list) in CREDITS {
                ui.add_space(10.0);
                small_heading(ui, group);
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
            super::follow_focus(ui);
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
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Looking for updates")
                })
                .inner
            }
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
            note(
                ui,
                match app.info {
                    Some(_) => "CUE saves your captions, closes for a moment, and opens this video again.",
                    None => "CUE closes for a moment and opens again.",
                },
            );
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
                    app.say("Copied.");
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
    let mut on = !app.settings.no_update_check;
    if switch_row(ui, &mut on, "Look for updates when CUE opens").changed() {
        app.settings.no_update_check = !on;
        app.keep_settings();
    }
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
