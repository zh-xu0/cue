//! Transcript, colours, timing, export and error windows.
use super::{clock, heading, note, primary, muted, warn};
use crate::app::{App, Dialog};
use crate::credits::{CREDITS, LICENCES};
use crate::export::{Kind, State};
use crate::timing::{Model, Status, LANGUAGES};
use crate::{tools, transcript};
use eframe::egui::{self, vec2, Id, RichText};
use std::path::Path;
use std::sync::atomic::Ordering;

fn modal(id: Id) -> egui::Modal {
    let frame = egui::Frame::new().fill(super::panel()).corner_radius(8).inner_margin(18);
    egui::Modal::new(id).frame(frame.stroke(egui::Stroke::new(1.0, super::raised())))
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
    let busy = app.listener.is_some() || app.exporting();
    let m = modal(Id::unique("dialog").with(d as u8)).show(&ctx, |ui| match d {
        Dialog::Transcript => script(app, ui),
        Dialog::Colours => colours(app, ui),
        Dialog::Timing => timing(app, ui),
        Dialog::Export => export(app, ui),
        Dialog::Credits => credits(app, ui),
        Dialog::Shortcuts => shortcuts(ui),
    });
    // A long job must be stopped with its own button, not a stray click.
    let outside = m.should_close() && !busy && d != Dialog::Transcript;
    let escape = !busy && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if (m.inner || outside || escape) && app.dialog == Some(d) {
        app.dialog = None;
    }
}

fn script(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(680.0);
    heading(ui, "Add the transcript");
    note(ui, "Paste it below or open a file. Each line needs a name and what they said, like \"Kai: guys we haven't\". Times are optional. SRT files work too.");
    let mut close = false;
    ui.horizontal(|ui| {
        if ui.button("Open file").clicked() {
            app.pick_transcript();
        }
        if ui
            .button("Copy AI prompt")
            .on_hover_text("Paste it into ChatGPT, Claude or similar, followed by a rough transcript")
            .clicked()
        {
            ui.ctx().copy_text(transcript::LLM_PROMPT.to_string());
            app.message = "Prompt copied.".into();
        }
        if app.message == "Prompt copied." {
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
    ui.separator();
    heading(ui, "No transcript?");
    note(ui, "CUE can listen to the video on this computer and write the captions with their times. Expect to fix some words, above all where people shout or talk over each other. It cannot tell voices apart, so you mark who said each line afterwards.");
    ui.horizontal(|ui| {
        if ui.add_enabled(can_listen(app), egui::Button::new("Write captions from the video")).clicked() {
            app.start_whisper(true);
        }
        language(app, ui);
    });
    if app.whisper_model.ready() {
        why_not(app, ui);
    } else {
        note(ui, format!("The first time, this downloads a speech model. {}.", app.whisper_model.label()));
        why_not(app, ui);
    }
    ui.separator();
    if !app.doc.captions.is_empty() {
        note(ui, "This replaces the captions you have now. Undo brings them back.");
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(!app.parsed.lines.is_empty(), primary("Use this transcript")).clicked() {
            app.use_draft();
        }
        close = ui.button("Cancel").clicked();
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
    ui.set_width(460.0);
    heading(ui, "Pick a colour for each person");
    if app.writing {
        note(ui, "Add everyone who speaks. Next, click a caption and press 1, 2, 3 and so on to say who said it. CUE then moves to the next one.");
    }
    note(ui, "CUE remembers these by name for your next video.");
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
            ui.add(egui::ProgressBar::new(d.fraction()).show_percentage());
            ui.horizontal(|ui| {
                ui.label(d.amount());
                ui.label(RichText::new(d.pace()).color(muted()));
            });
            // Nothing wakes the window while the connection is stuck.
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        if let Status::Working(what, f) = s {
            ui.label(what);
            match f {
                Some(f) => {
                    ui.add(egui::ProgressBar::new(f).show_percentage());
                }
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("This can take as long as the video on a slower computer.").color(muted()));
                    });
                }
            }
        }
        let stopping = l.cancel.load(Ordering::Relaxed);
        if ui.add_enabled(!stopping, egui::Button::new("Cancel")).clicked() {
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
    ui.checkbox(&mut app.retime_all, "Redo the ones that already have a time too");
    let any = left > 0 || app.retime_all;
    ui.separator();
    heading(ui, "Tap along");
    note(ui, "Watch the video and hold Space while each line is spoken. Best for shouting and people talking over each other.");
    if ui.add_enabled(any, primary("Start tapping")).clicked() {
        app.start_tap(app.retime_all);
        return true;
    }
    ui.separator();
    heading(ui, "Auto-time");
    note(ui, "CUE listens to the video on this computer and matches the words to your lines. A good first pass. Lines it is unsure about are left for you.");
    for m in [Model::Small, Model::Base] {
        let label = if m.ready() { m.label().split(" (").next().unwrap() } else { m.label() };
        ui.radio_value(&mut app.whisper_model, m, label);
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(any && can_listen(app), primary("Auto-time")).clicked() {
            app.start_whisper(false);
        }
        language(app, ui);
    });
    why_not(app, ui);
    ui.separator();
    ui.button("Close").clicked()
}

fn export(app: &mut App, ui: &mut egui::Ui) -> bool {
    ui.set_width(480.0);
    if let Some(job) = &app.job {
        let name = job.output.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match job.state() {
            State::Running(f) => {
                heading(ui, "Exporting");
                ui.label(name);
                ui.add(egui::ProgressBar::new(f).show_percentage());
                let stopping = job.cancel.load(Ordering::Relaxed);
                if ui.add_enabled(!stopping, egui::Button::new("Cancel")).clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
                return false;
            }
            State::Done => {
                heading(ui, "Export finished");
                ui.label(name);
                let out = job.output.clone();
                let mut close = false;
                ui.horizontal(|ui| {
                    if ui.add(primary("Show in folder")).clicked() {
                        reveal(&out);
                    }
                    close = ui.button("Close").clicked();
                });
                return close;
            }
            State::Failed(e) => {
                heading(ui, "The export did not work");
                ui.add(egui::Label::new(e).wrap());
                if ui.button("Back").clicked() {
                    app.job = None;
                }
                return false;
            }
            State::Cancelled => app.job = None,
        }
    }
    heading(ui, "Export");
    let left = app.doc.untimed();
    if left > 0 {
        ui.label(RichText::new(format!("{left} without a time will be left out.")).color(warn()));
    }
    ui.separator();
    heading(ui, "Finished video (.mp4)");
    note(ui, "The video with the captions in it, ready to upload.");
    if app.nvenc_ok.get() == Some(&true) {
        ui.checkbox(&mut app.nvenc, "Use the NVIDIA graphics card (faster, slightly larger file)");
    }
    if ui.add(primary("Export video").min_size(vec2(170.0, 0.0))).clicked() {
        app.pick_export(Kind::Burned { nvenc: app.nvenc && app.nvenc_ok.get() == Some(&true) });
    }
    ui.separator();
    heading(ui, "Captions only, for DaVinci Resolve (.mov)");
    note(ui, "A see-through video the same length as yours. Put it on the track above your edit, lined up with the start. The file is large.");
    if ui.add(primary("Export captions").min_size(vec2(170.0, 0.0))).clicked() {
        app.pick_export(Kind::Overlay);
    }
    ui.separator();
    if let Some(i) = &app.info {
        note(ui, format!("{}x{}, {:.2} frames per second, {}", i.width, i.height, i.fps, clock(i.duration)));
    }
    ui.button("Close").clicked()
}

/// Every shortcut, as (keys, what they do). `app.rs` and `timeline.rs` act on them.
const SHORTCUTS: &[(&str, &[(&[&str], &str)])] = &[
    ("Video", &[
        (&["Space"], "Play or pause"),
        (&["Left", "Right"], "Go back or forward one frame"),
        (&["Shift", "+", "Left"], "Go back one second"),
        (&["Shift", "+", "Right"], "Go forward one second"),
    ]),
    ("Captions", &[
        (&["Up", "Down"], "Go to the previous or next caption"),
        (&["Enter"], "Change the words (Esc when done)"),
        (&["1", "to", "9"], "Set who said it, then go to the next"),
        (&["I"], "Start the caption here"),
        (&["O"], "End the caption here"),
        (&["Delete"], "Delete the caption"),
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
        (&["Scroll"], "Move along the timeline"),
        (&["Ctrl", "+", "Scroll"], "Zoom the timeline"),
        (&["F1"], "Show this list"),
    ]),
];

fn shortcuts(ui: &mut egui::Ui) -> bool {
    ui.set_width(700.0);
    ui.label(RichText::new("Keyboard shortcuts").size(20.0).color(super::text()));
    ui.add_space(4.0);
    let height = (ui.ctx().content_rect().height() - 200.0).max(160.0);
    egui::ScrollArea::vertical().id_salt("shortcuts").max_height(height).show(ui, |ui| {
        // Two columns that fill downwards: video and captions, then the rest.
        ui.columns(2, |cols| {
            for (i, (group, list)) in SHORTCUTS.iter().enumerate() {
                let ui = &mut cols[i / 2];
                ui.add_space(8.0);
                ui.label(RichText::new(*group).size(15.0).color(super::accent_text()));
                ui.add_space(2.0);
                for (keys, what) in *list {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(vec2(118.0, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(118.0);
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
    ui.add_space(10.0);
    ui.add(primary("Close")).clicked()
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
        .corner_radius(4)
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
        if ui.button(other).clicked() {
            app.show_licences = !app.show_licences;
        }
        ui.add(primary("Close")).clicked()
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
