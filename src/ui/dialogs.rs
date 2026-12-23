//! Transcript, colours, timing, export and error windows.
use super::{accent, card, clock, heading, muted, named, note, plain, primary, small_heading, switch, tabs, warn};
use crate::app::{App, Dialog, ExportAs, Tab};
use crate::credits::{CREDITS, LICENCES};
use crate::export::{Format, Kind, State, Video};
use crate::timing::{Model, Status, LANGUAGES};
use crate::transcript::Form;
use crate::{tools, transcript};
use eframe::egui::{self, vec2, Id, RichText};
use std::path::Path;
use std::sync::atomic::Ordering;

fn modal(id: Id) -> egui::Modal {
    let frame = egui::Frame::new().fill(super::panel()).corner_radius(20).inner_margin(24);
    egui::Modal::new(id).frame(frame.stroke(egui::Stroke::new(1.0, super::line())))
}

pub fn show(app: &mut App, root: &mut egui::Ui) {
    let ctx = root.ctx().clone();
    if let Some(e) = app.error.clone() {
        let m = modal(Id::unique("error")).show(&ctx, |ui| {
            ui.set_width(440.0);
            heading(ui, "Something went wrong");
            ui.add(egui::Label::new(e).wrap());
            ui.add_space(6.0);
            ui.add(primary("OK")).clicked()
        });
        if m.inner || m.should_close() {
            app.error = None;
        }
        return;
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
    });
    // A long job must be stopped with its own button, not a stray click.
    let outside = m.should_close() && !busy && !popup && d != Dialog::Transcript;
    let escape = !busy && !popup && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if (m.inner || outside || escape) && app.dialog == Some(d) {
        app.dialog = None;
    }
}

fn script(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(680.0);
    heading(ui, "Add the transcript");
    note(ui, "Paste who said what, or open a file. Times are optional.");
    let mut close = false;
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
            ui.label(RichText::new("Copied. Paste it into an AI chat, then add your rough transcript after it.").color(muted()));
        }
    });
    let edit = egui::ScrollArea::vertical().id_salt("draft").max_height(220.0).show(ui, |ui| {
        ui.add(
            egui::TextEdit::multiline(&mut app.draft)
                .desired_rows(11)
                .desired_width(f32::INFINITY)
                .hint_text("[00:13.50 - 00:14.40] Kai: guys we haven't-\nZach: no such thing"),
        )
    });
    if edit.inner.changed() {
        app.parsed = transcript::parse(&app.draft);
    }
    named(edit.inner, "Transcript");
    let p = &app.parsed;
    if !p.lines.is_empty() {
        let mut names: Vec<String> = p.lines.iter().map(|l| l.speaker.to_lowercase()).collect();
        names.sort();
        names.dedup();
        let untimed = p.lines.iter().filter(|l| l.start.is_none()).count();
        let mut s = format!("{} captions, {} people", p.lines.len(), names.len());
        if names.len() == 1 {
            s = format!("{} captions, 1 person", p.lines.len());
        }
        if untimed > 0 {
            s += &format!(", {untimed} without a time (you can add times next)");
        }
        ui.label(s);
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
                app.start_whisper(true);
            }
            language(app, ui);
        });
        if !app.whisper_model.ready() {
            note(ui, "Downloads a speech model the first time (488 MB).");
        }
        why_not(app, ui);
    });
    ui.add_space(2.0);
    if !app.doc.captions.is_empty() {
        note(ui, "This replaces the captions you have now. Undo brings them back.");
    }
    ui.horizontal(|ui| {
        let used = ui.add_enabled(!app.parsed.lines.is_empty(), primary("Use this transcript"));
        if used.on_disabled_hover_text("Paste or open a transcript first").clicked() {
            app.use_draft();
        }
        close = ui.add(plain("Cancel")).clicked();
    });
    close
}

fn can_listen(app: &App) -> bool {
    tools::available("whisper-cli") && app.info.as_ref().is_some_and(|i| i.audio_codec.is_some())
}

fn why_not(app: &App, ui: &mut egui::Ui) {
    if !tools::available("whisper-cli") {
        ui.label(RichText::new("whisper-cli was not found next to CUE, so this is switched off.").color(warn()));
    } else if !can_listen(app) {
        ui.label(RichText::new("This video has no sound.").color(warn()));
    }
}

fn language(app: &mut App, ui: &mut egui::Ui) {
    let now = LANGUAGES.iter().find(|l| l.0 == app.language).map_or("", |l| l.1);
    egui::ComboBox::from_id_salt("language").selected_text(now).show_ui(ui, |ui| {
        for (code, name) in LANGUAGES {
            ui.selectable_value(&mut app.language, code, *name);
        }
    });
}

fn colours(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(520.0);
    heading(ui, "Pick a colour for each person");
    if app.writing {
        note(ui, "Add everyone who speaks. Then select a caption and press a person's number to say who said it.");
    }
    ui.add_space(4.0);
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| super::panels::speakers(app, ui, true));
    super::panels::add_person(app, ui);
    ui.add_space(6.0);
    if ui.add(primary("Continue")).clicked() {
        app.writing = false;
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
    heading(ui, "When is each line spoken?");
    ui.label(match left {
        0 => "Every caption has a time.".into(),
        1 => "1 caption has no time yet, so it will not show.".to_string(),
        n => format!("{n} captions have no time yet, so they will not show."),
    });
    if left > 0 && ui.add(plain("Show me the first one")).clicked() {
        let first = app.doc.captions.iter().find(|c| c.span().is_none()).map(|c| c.id);
        app.selected = first;
        app.reveal = true;
        app.tab = Tab::Caption;
        return true;
    }
    ui.horizontal(|ui| {
        switch(ui, &mut app.retime_all, "Redo the ones that have a time too");
        ui.label("Redo the ones that have a time too");
    });
    let any = left > 0 || app.retime_all;
    let mut tapping = false;
    card(ui, |ui| {
        small_heading(ui, "Tap along");
        note(ui, "Hold Space while each line is spoken. Best for shouting.");
        let b = ui.add_enabled(any, primary("Start tapping"));
        tapping = b.on_disabled_hover_text("Nothing is left to time").clicked();
    });
    if tapping {
        app.start_tap(app.retime_all);
        return true;
    }
    card(ui, |ui| {
    small_heading(ui, "Auto-time");
    note(ui, "CUE listens and finds the times. Lines it is unsure about are left for you.");
    tabs(ui, &mut app.whisper_model, &[(Model::Small, "Accurate"), (Model::Base, "Quick")]);
    let m = app.whisper_model;
    let about = if m == Model::Small { "Best for most videos." } else { "Faster, but misses shouting." };
    let size = if m.ready() { String::new() } else { format!(" Downloads {} MB the first time.", m.megabytes()) };
    note(ui, format!("{about}{size}"));
    ui.horizontal(|ui| {
        let b = ui.add_enabled(any && can_listen(app), primary("Auto-time"));
        if b.on_disabled_hover_text("Nothing is left to time").clicked() {
            app.start_whisper(false);
        }
        language(app, ui);
    });
    why_not(app, ui);
    });
    ui.add_space(2.0);
    ui.add(plain("Close")).clicked()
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
                    if ui.add(primary("Show in folder")).clicked() {
                        reveal(&out);
                    }
                    close = ui.add(plain("Close")).clicked();
                });
                return close;
            }
            State::Failed(e) => {
                heading(ui, "The export did not work");
                ui.add(egui::Label::new(e).wrap());
                if ui.add(plain("Back")).clicked() {
                    app.job = None;
                }
                return false;
            }
            State::Cancelled => app.job = None,
        }
    }
    heading(ui, "Export");
    let left = app.doc.untimed();
    if left > 0 && (app.export_as != ExportAs::Transcript || app.settings.words != Form::Text) {
        ui.label(RichText::new(format!("{left} without a time will be left out.")).color(warn()));
    }
    tabs(ui, &mut app.export_as, &[(ExportAs::Video, "Video"), (ExportAs::Captions, "Captions only"), (ExportAs::Transcript, "Transcript")]);
    ui.add_space(4.0);
    let mut pick = None;
    match app.export_as {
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
        if ui.add(primary("Export video")).clicked() {
            pick = Some(Kind::Burned(v));
        }
    }),
    ExportAs::Captions => card(ui, |ui| {
        note(ui, "A see-through .mov for DaVinci Resolve. Put it on the track above your edit. The file is large.");
        if ui.add(primary("Export captions")).clicked() {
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
        if ui.add(primary("Export transcript")).clicked() {
            app.pick_words(app.settings.words);
        }
    }),
    }
    if let Some(kind) = pick {
        app.pick_export(kind);
    }
    if let Some(i) = app.info.as_ref().filter(|_| app.export_as != ExportAs::Transcript) {
        note(ui, format!("{}x{}, {:.2} frames per second, {}", i.width, i.height, i.fps, clock(i.duration)));
    }
    ui.add(plain("Close")).clicked()
}

/// Every shortcut, as (keys, what they do). `app.rs` and `timeline.rs` act on them.
const SHORTCUTS: &[(&str, &[(&[&str], &str)])] = &[
    ("Captions", &[
        (&["Up", "Down"], "Go to the previous or next caption"),
        (&["Enter"], "Start or finish typing"),
        (&["Shift", "+", "Enter"], "New line while typing"),
        (&["1", "to", "9"], "Set who said it, then go on"),
        (&["I"], "Start the caption here"),
        (&["O"], "End the caption here"),
        (&["S"], "Split the caption here"),
        (&["M"], "Join it with the next one"),
        (&["Delete"], "Delete the caption"),
        (&["Shift", "+", "Click"], "Choose all up to this one"),
        (&["Ctrl", "+", "Click"], "Choose one more caption"),
        (&["Ctrl", "+", "A"], "Choose every caption"),
    ]),
    ("Video", &[
        (&["Space"], "Play or pause"),
        (&["Left", "Right"], "Go back or forward one frame"),
        (&["Shift", "+", "Left"], "Go back one second"),
        (&["Shift", "+", "Right"], "Go forward one second"),
        (&["L"], "Repeat the caption until paused"),
    ]),
    ("Tapping along", &[
        (&["Space"], "Hold while the line is spoken"),
        (&["Backspace"], "Redo the last line"),
        (&["P"], "Play or pause"),
        (&["Esc"], "Stop tapping"),
    ]),
    ("Other", &[
        (&["Ctrl", "+", "Z"], "Undo"),
        (&["Ctrl", "+", "Y"], "Redo"),
        (&["Ctrl", "+", "F"], "Find and replace words"),
        (&["Scroll"], "Move along the timeline"),
        (&["Ctrl", "+", "Scroll"], "Zoom the timeline"),
        (&["F11"], "Fullscreen, or back to a window"),
        (&["F1"], "Show this list"),
    ]),
];

fn shortcuts(ui: &mut egui::Ui) -> bool {
    ui.set_width(740.0);
    heading(ui, "Keyboard shortcuts");
    ui.add_space(4.0);
    let height = (ui.ctx().content_rect().height() - 190.0).max(160.0);
    egui::ScrollArea::vertical().id_salt("shortcuts").max_height(height).show(ui, |ui| {
        // Captions on the left, and the rest on the right.
        ui.columns(2, |cols| {
            for (i, (group, list)) in SHORTCUTS.iter().enumerate() {
                let ui = &mut cols[i.min(1)];
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.add_space(8.0);
                ui.label(super::bold(*group, 14.0).color(super::accent_text()));
                ui.add_space(2.0);
                for (keys, what) in *list {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(vec2(126.0, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(126.0);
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
    if matches!(name, "to" | "+") {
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

fn reveal(p: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }
    #[cfg(not(windows))]
    if let Some(d) = p.parent() {
        let _ = std::process::Command::new("xdg-open").arg(d).spawn();
    }
}
