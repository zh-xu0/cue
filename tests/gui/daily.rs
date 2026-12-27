//! The first steps, the window, and small things of everyday work.
use super::fixes::ready;
use super::losses::{click_at, press, spans, texts, write};
use super::*;
use cue::app::Ask;
use cue::export::{Job, Kind, State};
use eframe::egui::{Modifiers, ViewportCommand};
use std::sync::{Arc, Mutex};

const TWO: &str = "[00:01.00 - 00:02.00] Kai: we need money\n[00:03.00 - 00:04.00] Zach: no money\n";
const THREE: &str = "[00:00.50 - 00:01.00] Kai: we need money\n[00:01.50 - 00:02.00] Zach: no money\n[00:02.50 - 00:03.00] Kai: give it\n";

/// What CUE asked the system to do with the window in the last step.
fn asked(h: &H) -> Vec<ViewportCommand> {
    h.output().viewport_output.values().flat_map(|v| v.commands.clone()).collect()
}
/// Opens CUE as if the system had given its window this size.
fn opened(size: egui::Vec2, screen: Option<egui::Vec2>, first: bool) -> Vec<ViewportCommand> {
    let mut h = start();
    let id = h.input().viewport_id;
    let v = h.input_mut().viewports.entry(id).or_default();
    (v.inner_rect, v.monitor_size) = (Some(egui::Rect::from_min_size(Pos2::ZERO, size)), screen);
    app(&mut h).new_window = Some(first);
    h.step();
    let done = asked(&h);
    h.step();
    assert!(asked(&h).is_empty(), "only once");
    done
}
fn message(h: &mut H) -> String {
    app(h).message().to_string()
}
/// An export that is made up.
fn job(state: State, seconds: u64) -> Job {
    Job {
        output: "v.mp4".into(),
        cancel: Arc::default(),
        state: Arc::new(Mutex::new(state)),
        kind: Kind::Overlay,
        without_card: Arc::default(),
        cut_off: Arc::default(),
        since: Arc::new(Mutex::new(Instant::now() - Duration::from_secs(seconds))),
    }
}

// ---- the window

#[test]
fn the_window_opens_at_a_size_that_can_be_used() {
    let (usual, large) = (vec2(1360.0, 860.0), Some(vec2(1920.0, 1080.0)));
    assert!(opened(usual, large, true).is_empty() && opened(usual, None, true).is_empty());
    // It was closed from the taskbar while it was minimised.
    assert!(opened(vec2(0.0, 0.0), large, false).contains(&ViewportCommand::InnerSize(usual)));
    // A laptop with 1920x1080 at 150%.
    let laptop = Some(vec2(1280.0, 720.0));
    assert_eq!(opened(usual, laptop, true), [ViewportCommand::Maximized(true)]);
    // Later it opens as it was closed.
    assert!(opened(vec2(1000.0, 600.0), laptop, false).is_empty());
}

#[test]
fn a_second_window_for_choosing_a_file_is_explained() {
    let mut h = start();
    let (done, wait) = std::sync::mpsc::channel::<()>();
    app(&mut h).pick(move |_| wait.recv().ok().and(None));
    assert_eq!(message(&mut h), "");
    app(&mut h).pick_video();
    assert_eq!(message(&mut h), "A window for choosing a file is open already. It may be behind this one.");
    drop(done);
}

#[test]
fn a_double_click_does_not_close_what_it_opened() {
    let (mut h, _d, _v) = ready(5, TWO);
    // Beside the window that opens.
    let aside = pos2(20.0, 400.0);
    for what in 0..3 {
        settle(&mut h);
        match what {
            0 => app(&mut h).dialog = Some(Dialog::Export),
            1 => app(&mut h).ask = Some(Ask::Reset),
            _ => app(&mut h).error = Some("no".into()),
        }
        let open = |h: &mut H| app(h).dialog.is_some() || app(h).ask.is_some() || app(h).error.is_some();
        h.run_steps(2);
        click_at(&mut h, aside);
        assert!(open(&mut h), "{what}: the second click of a double-click");
        h.run_steps(40);
        click_at(&mut h, aside);
        assert!(!open(&mut h), "{what}: a click that was meant");
    }
    // Esc is never an accident.
    app(&mut h).dialog = Some(Dialog::Export);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(app(&mut h).dialog, None);
}

#[test]
fn leaving_the_colours_goes_on_to_the_missing_times() {
    let (mut h, _d, _v) = ready(5, "[00:01.00 - 00:02.00] Kai: we need money\nZach: no money\n");
    for esc in [false, true] {
        app(&mut h).dialog = Some(Dialog::Colours);
        h.run_steps(40);
        if esc {
            press(&mut h, Modifiers::NONE, Key::Escape);
        } else {
            click_at(&mut h, pos2(20.0, 400.0));
        }
        assert_eq!(app(&mut h).dialog, Some(Dialog::Timing));
    }
}

#[test]
fn the_export_says_how_far_it_is() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).job = Some(job(State::Running(0.434), 120));
    app(&mut h).dialog = Some(Dialog::Export);
    h.step();
    assert!(asked(&h).contains(&ViewportCommand::Title("43% exported - CUE".into())));
    h.step();
    h.get_by_label("43%, about 3 minutes left");
    app(&mut h).job = Some(job(State::Running(0.999), 120));
    h.run_steps(2);
    h.get_by_label("Finishing…");
    app(&mut h).job = Some(job(State::Done("v.mp4".into()), 0));
    h.step();
    assert!(asked(&h).contains(&ViewportCommand::Title("Export finished - CUE".into())));
    h.step();
    h.get_by_label("Close").click();
    let titles: Vec<ViewportCommand> = (0..4)
        .flat_map(|_| {
            h.step();
            asked(&h)
        })
        .collect();
    assert_eq!(titles, [ViewportCommand::Title("CUE".into())]);
}

/// What CUE asks the system to do while its window is minimised.
fn minimised(h: &mut H, close: bool) -> Vec<ViewportCommand> {
    let mut raw = h.input().clone();
    let v = raw.viewports.entry(raw.viewport_id).or_default();
    v.minimized = Some(true);
    if close {
        v.events.push(egui::ViewportEvent::Close);
    }
    let out = h.ctx.clone().run_logic(&raw, |_| app(h).unseen());
    out.viewport_commands.into_iter().flat_map(|c| c.1).collect()
}

#[test]
fn a_minimised_window_still_tells_and_asks() {
    let (mut h, _d, video) = ready(3, TWO);
    app(&mut h).job = Some(job(State::Running(0.434), 120));
    app(&mut h).dialog = Some(Dialog::Export);
    assert_eq!(minimised(&mut h, false), [ViewportCommand::Title("43% exported - CUE".into())]);
    // Closed from the taskbar: the window comes back with the question.
    let done = minimised(&mut h, true);
    assert_eq!(done, [ViewportCommand::CancelClose, ViewportCommand::Minimized(false), ViewportCommand::Focus]);
    assert_eq!(app(&mut h).ask.take(), Some(Ask::Busy));
    app(&mut h).job = Some(job(State::Done("v.mp4".into()), 0));
    assert_eq!(minimised(&mut h, false), [ViewportCommand::Title("Export finished - CUE".into())]);
    assert_eq!(minimised(&mut h, true), [], "nothing keeps it open");
    // The last change is saved there too.
    app(&mut h).doc.captions[0].text = "changed".into();
    std::thread::sleep(Duration::from_millis(2100));
    minimised(&mut h, false);
    assert_eq!(cue::model::load(&cue::model::project_path(&video)).unwrap().captions[0].text, "changed");
}

// ---- the first captions

#[test]
fn letting_cue_write_the_captions_comes_first() {
    let dir = TempDir::new().unwrap();
    let mut h = start();
    app(&mut h).open_video(&clip(dir.path(), "v.mp4", "640x360", 2));
    h.run_steps(4);
    let y = |h: &H, label: &str| h.get_by_label(label).rect().top();
    assert!(y(&h, "Write captions from the video") < y(&h, "Or use a transcript you already have"));
    shot(&mut h, "90-first");
    // With a transcript, that is what Enter uses.
    app(&mut h).draft = "Kai: hi".into();
    app(&mut h).read_draft();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!((texts(&mut h), app(&mut h).dialog), (vec!["hi".to_string()], Some(Dialog::Colours)));
    // From now on it comes after the transcript.
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, Modifiers::NONE, Key::Escape);
    click(&mut h, "Transcript");
    assert!(y(&h, "Write captions from the video") > y(&h, "Open file"));
}

#[test]
fn people_are_marked_one_after_another() {
    let (mut h, _d, _v) = ready(5, THREE);
    app(&mut h).writing = true;
    app(&mut h).dialog = Some(Dialog::Colours);
    h.run_steps(3);
    click(&mut h, "Continue");
    let first = app_id(&mut h, 0);
    assert_eq!((app(&mut h).selected, app(&mut h).dialog), (Some(first), None));
    assert!(message(&mut h).starts_with("Who says this? Press their number"));
    assert!(app(&mut h).player.is_some(), "it plays the first one");
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Num2);
    }
    assert_eq!(message(&mut h), "That was the last caption.");
    let who = |h: &mut H| app(h).doc.captions.iter().map(|c| c.speaker).collect::<Vec<_>>();
    assert_eq!(who(&mut h), [1, 1, 1]);
}

// ---- moving

#[test]
fn undoing_a_bigger_caption_does_not_leave_it_alone() {
    let (mut h, _d, _v) = ready(5, TWO);
    let first = app_id(&mut h, 0);
    app(&mut h).select(first, true);
    h.run_steps(3);
    assert_eq!(app(&mut h).scope, Scope::All);
    press(&mut h, Modifiers::NONE, Key::H);
    assert_eq!(app(&mut h).scope, Scope::Caption);
    press(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!((app(&mut h).doc.captions[0].scale, app(&mut h).scope), (None, Scope::All));
    press(&mut h, Modifiers::COMMAND, Key::Y);
    assert_eq!(app(&mut h).scope, Scope::Caption);
}

#[test]
fn moving_everyone_is_said_and_a_place_of_its_own_is_kept() {
    let (mut h, _d, _v) = ready(5, TWO);
    let first = app_id(&mut h, 0);
    app(&mut h).select(first, true);
    app(&mut h).seek(1.5);
    settle(&mut h);
    let at = |h: &mut H| {
        let (p, i) = (app(h).layout()[0].clone(), app(h).info.clone().unwrap());
        on_video(h, p.x / i.width as f32, p.y / i.height as f32)
    };
    let a = at(&mut h);
    click_at(&mut h, a);
    assert!(!message(&mut h).starts_with("Moved"));
    drag(&mut h, a, a - vec2(0.0, 60.0));
    assert!(message(&mut h).starts_with("Moved every caption."), "{}", message(&mut h));
    assert!(app(&mut h).doc.captions.iter().all(|c| c.pos.is_none()));

    // One with a place of its own keeps it for itself.
    app(&mut h).doc.captions[0].pos = Some([0.5, 0.3]);
    app(&mut h).select_only(None);
    app(&mut h).say(".");
    settle(&mut h);
    let (style, a) = (app(&mut h).doc.style.pos, at(&mut h));
    drag(&mut h, a, a + vec2(40.0, 40.0));
    let d = &app(&mut h).doc;
    assert!(d.captions[0].pos.is_some_and(|p| p[1] > 0.35) && d.style.pos == style);
    assert_eq!((message(&mut h).as_str(), app(&mut h).scope), (".", Scope::Caption));
    // Without that place it is one of all again.
    click(&mut h, "Reset");
    assert_eq!((app(&mut h).doc.captions[0].pos, app(&mut h).scope), (None, Scope::All));
    // The next one is for everyone too, as chosen.
    let second = app_id(&mut h, 1);
    app(&mut h).select_only(Some(second));
    h.run_steps(2);
    assert_eq!(app(&mut h).scope, Scope::All);
    // What is chosen by hand stays chosen.
    click(&mut h, "Zach");
    app(&mut h).select_only(None);
    h.run_steps(2);
    app(&mut h).select_only(Some(second));
    h.run_steps(2);
    assert_eq!(app(&mut h).scope, Scope::Speaker);
}

// ---- small things

#[test]
fn escape_does_one_thing_at_a_time() {
    let (mut h, _d, _v) = ready(5, THREE);
    let all: Vec<u64> = (0..3).map(|i| app_id(&mut h, i)).collect();
    app(&mut h).select_only(Some(all[0]));
    app(&mut h).choose(all[2], Modifiers::COMMAND);
    press(&mut h, Modifiers::COMMAND, Key::F);
    press(&mut h, Modifiers::NONE, Key::Escape);
    if app(&mut h).find.is_some() {
        press(&mut h, Modifiers::NONE, Key::Escape); // the first one left the text box
    }
    assert!(app(&mut h).find.is_none() && app(&mut h).chosen().len() == 2);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(app(&mut h).chosen().len(), 1);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(app(&mut h).selected, None);
}

#[test]
fn escape_only_ends_typing_and_keeps_the_caption_chosen() {
    let (mut h, _d, _v) = ready(5, THREE);
    let id = app_id(&mut h, 0);
    app(&mut h).edit(id);
    h.run_steps(3);
    assert!(h.ctx.text_edit_focused());
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!((h.ctx.text_edit_focused(), app(&mut h).selected), (false, Some(id)), "in the panel");
    app(&mut h).edit_on_video(id, None);
    h.run_steps(3);
    assert!(app(&mut h).typing.is_some());
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!((app(&mut h).typing.is_some(), app(&mut h).selected), (false, Some(id)), "on the video");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(app(&mut h).selected, None);
}

#[test]
fn chosen_captions_are_joined_with_each_other() {
    let (mut h, _d, _v) =
        ready(6, "[00:00.50 - 00:01.00] Kai: one\n[00:01.50 - 00:02.00] Kai: two\n[00:02.50 - 00:03.00] Zach: no\n[00:04.50 - 00:05.00] Kai: three\n");
    let id: Vec<u64> = (0..4).map(|i| app_id(&mut h, i)).collect();
    app(&mut h).select_only(Some(id[3]));
    app(&mut h).choose(id[0], Modifiers::COMMAND);
    press(&mut h, Modifiers::NONE, Key::M);
    // The two that were chosen, in the order of the video.
    assert_eq!(texts(&mut h), ["one three", "two", "no"]);
    assert_eq!((spans(&mut h)[0], message(&mut h).as_str()), (Some((0.5, 5.0)), "2 captions joined."));
    app(&mut h).undo(false);
    app(&mut h).select_only(Some(id[1]));
    app(&mut h).choose(id[2], Modifiers::COMMAND);
    press(&mut h, Modifiers::NONE, Key::M);
    assert_eq!((texts(&mut h).len(), message(&mut h).as_str()), (4, "Only captions of the same person can be joined."));
}

#[test]
fn enter_types_in_one_of_the_chosen_captions() {
    let (mut h, _d, _v) = ready(5, THREE);
    let id: Vec<u64> = (0..3).map(|i| app_id(&mut h, i)).collect();
    app(&mut h).select_only(Some(id[0]));
    app(&mut h).choose(id[1], Modifiers::COMMAND);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(app(&mut h).chosen().len(), 1);
    write(&mut h, "3");
    assert!(texts(&mut h).iter().any(|t| t.contains('3')), "it is typed in at once: {:?}", texts(&mut h));
}

#[test]
fn undo_shows_what_it_changes_and_keeps_the_choice() {
    let (mut h, _d, _v) = ready(6, THREE);
    let id: Vec<u64> = (0..3).map(|i| app_id(&mut h, i)).collect();
    app(&mut h).select(id[2], true);
    h.run_steps(2);
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    settle(&mut h);
    app(&mut h).seek(0.0);
    app(&mut h).select_only(None);
    h.run_steps(3);
    app(&mut h).undo(false);
    h.run_steps(3);
    assert!((2.4..3.1).contains(&app(&mut h).t) && app(&mut h).selected == Some(id[2]), "{}", app(&mut h).t);
    // Several stay chosen.
    app(&mut h).select_only(Some(id[0]));
    app(&mut h).choose(id[1], Modifiers::COMMAND);
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    settle(&mut h);
    app(&mut h).undo(false);
    h.run_steps(3);
    assert_eq!(app(&mut h).chosen().len(), 2);
}

#[test]
fn words_are_found_over_a_line_break() {
    let (mut h, _d, _v) = ready(5, TWO);
    app(&mut h).doc.captions[0].text = "we need\nmoney now".into();
    press(&mut h, Modifiers::COMMAND, Key::F);
    write(&mut h, "NEED MONEY");
    assert_eq!(app(&mut h).found(), 1);
    app(&mut h).find.as_mut().unwrap().with = "want cash".into();
    app(&mut h).replace_all();
    assert_eq!(texts(&mut h)[0], "we want\ncash now", "the line still breaks there");
    (app(&mut h).find.as_mut().unwrap().what, app(&mut h).find.as_mut().unwrap().with) = ("want cash".into(), "got it".into());
    app(&mut h).replace_all();
    assert_eq!(texts(&mut h)[0], "we got\nit now");
    app(&mut h).find.as_mut().unwrap().what = "got it".into();
    app(&mut h).find.as_mut().unwrap().with = "won".into();
    app(&mut h).replace_all();
    assert_eq!(texts(&mut h)[0], "we won now");
}

#[test]
fn closing_while_tapping_saves_the_captions_in_order() {
    let (mut h, _d, video) = ready(8, "[00:03.00 - 00:04.00] Kai: later\nZach: tapped\n");
    app(&mut h).start_tap(false);
    h.run_steps(2);
    let id = app_id(&mut h, 1);
    let c = app(&mut h).doc.captions.iter_mut().find(|c| c.id == id).unwrap();
    (c.start, c.end) = (Some(1.0), Some(2.0));
    app(&mut h).shut_down();
    let saved = cue::model::load(&cue::model::project_path(&video)).unwrap();
    assert_eq!(saved.captions.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["tapped", "later"]);
}

#[test]
fn a_caption_after_the_end_does_not_start_the_whole_video() {
    let (mut h, _d, _v) = ready(3, "[00:01.00 - 00:02.00] Kai: hi\n[00:08.00 - 00:09.00] Zach: gone\n");
    let id: Vec<u64> = (0..2).map(|i| app_id(&mut h, i)).collect();
    let said = "This caption is after the end of the video.";
    app(&mut h).select_only(Some(id[1]));
    press(&mut h, Modifiers::NONE, Key::L);
    assert!(app(&mut h).player.is_none() && message(&mut h) == said);
    app(&mut h).select(id[0], true);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Num2);
    assert!(app(&mut h).player.is_none() && message(&mut h) == said, "{}", message(&mut h));
}

#[test]
fn the_kind_of_export_is_remembered() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).dialog = Some(Dialog::Export);
    h.run_steps(3);
    click(&mut h, "Captions only");
    click(&mut h, "Close");
    app(&mut h).shut_down();
    let file = app(&mut h).settings_file.clone();
    assert_eq!(App::with_settings(&egui::Context::default(), file).settings.export_as, cue::app::ExportAs::Captions);
}

#[test]
fn a_new_caption_is_shown_in_full_size() {
    let (mut h, _d, _v) = ready(5, TWO);
    app(&mut h).seek(2.5);
    settle(&mut h);
    let ink = |h: &mut H| {
        let (stage, picture) = (app(h).stage, h.render().unwrap());
        // White letters of the caption, over the picture that moves.
        let (mut n, k) = (0, picture.width() as f32 / 1360.0);
        for y in (stage.center().y * k) as u32..(stage.bottom() * k) as u32 {
            for x in (stage.left() * k) as u32..(stage.right() * k) as u32 {
                n += (picture.get_pixel(x, y).0[..3] == [255, 255, 255]) as usize;
            }
        }
        n
    };
    app(&mut h).doc.speakers[0].color = [255, 255, 255];
    let empty = ink(&mut h);
    app(&mut h).select_only(None);
    press(&mut h, Modifiers::NONE, Key::N);
    let id = app(&mut h).selected.unwrap();
    let c = app(&mut h).doc.captions.iter_mut().find(|c| c.id == id).unwrap();
    (c.text, c.speaker) = ("MONEY".into(), 0);
    press(&mut h, Modifiers::NONE, Key::Escape);
    app(&mut h).select_only(Some(id));
    settle(&mut h);
    let new = ink(&mut h);
    app(&mut h).seek(2.8);
    settle(&mut h);
    let later = ink(&mut h);
    assert!(new > empty + 300 && new * 10 > later * 8, "{empty} {new} {later}");
}

#[test]
fn the_loudspeaker_switches_the_sound_off_and_on() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).set_volume(0.4);
    h.run_steps(2);
    click(&mut h, "Sound off");
    assert_eq!(app(&mut h).volume, 0.0);
    click(&mut h, "Sound on");
    assert_eq!(app(&mut h).volume, 0.4);
}

#[test]
fn enter_takes_the_font_that_was_found() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).tab = cue::app::Tab::Style;
    app(&mut h).fonts.show();
    wait(&mut h, "fonts", |a| a.fonts.families.is_some());
    write(&mut h, "anton");
    h.key_press(Key::Enter);
    h.run_steps(3);
    let font = app(&mut h).doc.style.font.clone().unwrap();
    assert!(font.to_string_lossy().contains("Anton"), "{font:?}");
}

#[test]
fn somebody_with_captions_has_a_bin_that_explains_itself() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).tab = cue::app::Tab::People;
    h.run_steps(3);
    let bin = h.get_all_by_label_contains("Remove ").next().unwrap();
    let at = bin.rect().center();
    h.hover_at(at);
    h.run_steps(60);
    assert!(h.query_by_label_contains("Somebody with captions cannot be removed").is_some());
    click_at(&mut h, at);
    assert_eq!(app(&mut h).doc.speakers.len(), 2);
}

#[test]
fn captions_of_one_person_at_the_same_time_are_all_seen() {
    let script =
        "[00:00.50 - 00:01.50] Kai: we need money\n[00:01.00 - 00:02.00] Kai: no money\n[00:02.00 - 00:02.80] Kai: give it\n[00:01.00 - 00:02.00] Zach: what\n";
    let (mut h, _d, _v) = ready(3, script);
    let block = |h: &mut H, text: &str| {
        let id = app(h).doc.captions.iter().find(|c| c.text == text).unwrap().id;
        (id, app(h).timeline.block(id).unwrap())
    };
    let (first, a) = block(&mut h, "we need money");
    let (second, b) = block(&mut h, "no money");
    let (_, after) = block(&mut h, "give it");
    let (_, other) = block(&mut h, "what");
    assert!(a.bottom() <= b.top() && a.top() < b.top(), "{a:?} {b:?}");
    assert!((after.height() - other.height()).abs() < 0.1 && after.height() > a.height() * 1.8, "the others keep the whole row");
    // Both can be clicked where they overlap.
    let x = b.left() + 12.0;
    for (id, r) in [(first, a), (second, b)] {
        click_at(&mut h, pos2(x, r.center().y));
        assert_eq!(app(&mut h).selected, Some(id));
    }
}
