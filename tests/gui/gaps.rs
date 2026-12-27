//! Things that always worked, but that no test watched over.
use super::fixes::ready;
use super::losses::{close, drop_files, press, texts, write};
use super::*;
use cue::app::{Ask, ExportAs};
use cue::export::{Kind, State};
use cue::model;
use eframe::egui::Modifiers;

const TWO: &str = "[00:01.00 - 00:02.00] Kai: one two three\n[00:03.00 - 00:04.00] Zach: two\n";

#[test]
fn a_start_or_end_set_past_the_other_moves_the_other() {
    let (mut h, _d, _v) = ready(6, TWO);
    let id = app_id(&mut h, 0);
    for (key, t) in [(Key::I, 3.0), (Key::O, 0.5), (Key::I, 5.95), (Key::O, 0.0)] {
        app(&mut h).select_only(Some(id));
        app(&mut h).seek(t);
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, key);
        let end = app(&mut h).duration();
        let (a, b) = app(&mut h).caption(id).unwrap().span().unwrap_or_else(|| panic!("no time after {key:?} at {t}"));
        assert!(a >= 0.0 && b <= end + 0.11 && b - a >= 0.05, "{key:?} at {t}: {a} to {b}");
        let (set, wanted) = if key == Key::I { (a, t) } else { (b, t.max(0.1)) };
        assert!((set - wanted).abs() < 0.02, "{key:?} at {t}: {a} to {b}");
    }
}

#[test]
fn words_are_saved_also_if_somebody_goes_to_another_window() {
    let (mut h, _d, video) = ready(3, TWO);
    let saved = |v: &Path| model::load(&model::project_path(v)).unwrap().captions[0].text.clone();
    let id = app_id(&mut h, 0);
    app(&mut h).edit(id);
    h.run_steps(3);
    write(&mut h, " more");
    assert!(app(&mut h).doc.captions[0].text.contains("more") && !saved(&video).contains("more"));
    // The cursor does not blink there, so nothing else wakes CUE.
    h.input_mut().focused = false;
    h.run_steps(3);
    let since = Instant::now();
    while !saved(&video).contains("more") {
        let next = h.output().viewport_output.values().map(|v| v.repaint_delay).min().unwrap();
        assert!(next <= Duration::from_secs(2) && since.elapsed() < Duration::from_secs(6), "{next:?}");
        std::thread::sleep(next);
        h.step();
    }
}

#[test]
fn an_edge_dragged_past_the_other_leaves_a_caption() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:02.00] Kai: one\n");
    let id = app_id(&mut h, 0);
    for start in [true, false] {
        settle(&mut h);
        let r = app(&mut h).timeline.block(id).unwrap();
        let (from, to) = if start { (r.left() + 2.0, r.right() + 200.0) } else { (r.right() - 2.0, r.left() - 80.0) };
        drag(&mut h, pos2(from, r.center().y), pos2(to, r.center().y));
        assert!(app(&mut h).caption(id).unwrap().span().is_some(), "start: {start}");
        app(&mut h).undo(false);
        h.run_steps(3);
    }
}

/// Neither beside the video nor in CUE's own folder: then closing asks first.
#[test]
fn closing_asks_before_captions_are_lost() {
    let (mut h, _d, video) = ready(3, TWO);
    let both = [model::project_path(&video), model::spare_path(&video)];
    for p in &both {
        let _ = std::fs::remove_file(p);
        std::fs::create_dir_all(p.join("in the way")).unwrap();
    }
    app(&mut h).doc.captions[0].text = "important".into();
    assert!(close(&mut h), "it stays open");
    let asked = app(&mut h).ask.clone();
    // With a place to save them again, it just closes.
    for p in &both {
        std::fs::remove_dir_all(p).unwrap();
    }
    assert_eq!(asked, Some(Ask::Close));
    app(&mut h).ask = None;
    assert!(!close(&mut h));
    app(&mut h).shut_down();
    assert_eq!(model::load(&both[0]).unwrap().captions[0].text, "important");
}

/// If they were still in the file, they would all be back the next time.
#[test]
fn deleting_every_caption_is_saved() {
    let (mut h, _d, video) = ready(5, TWO);
    press(&mut h, Modifiers::COMMAND, Key::A);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert!(texts(&mut h).is_empty());
    app(&mut h).shut_down();
    assert!(model::load(&model::project_path(&video)).unwrap().captions.is_empty());
    let mut h = start();
    app(&mut h).open_video(&video);
    h.run_steps(4);
    assert!(texts(&mut h).is_empty());
}

#[test]
fn no_file_is_opened_during_an_export() {
    let (mut h, dir, video) = ready(20, TWO);
    let other = clip(dir.path(), "other.mp4", "640x360", 1);
    app(&mut h).start_export(Kind::Burned(Default::default()), &dir.path().join("out.mp4"));
    drop_files(&mut h, &[&other]);
    let (busy, open) = (app(&mut h).exporting(), app(&mut h).info.as_ref().unwrap().path.clone());
    wait(&mut h, "the export", |a| !a.exporting());
    assert!(busy, "the export was over too soon for this test");
    assert_eq!(open, video);
    assert!(matches!(app(&mut h).job.as_ref().unwrap().state(), State::Done(_)));
    drop_files(&mut h, &[&other]);
    assert_eq!(app(&mut h).info.as_ref().unwrap().path, other, "afterwards it is");
}

#[test]
fn play_at_the_end_starts_again() {
    let (mut h, _d, _v) = ready(3, TWO);
    let end = app(&mut h).duration();
    app(&mut h).seek(end);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(app(&mut h).player.is_some() && app(&mut h).t < 1.0, "{}", app(&mut h).t);
}

#[test]
fn the_caption_being_typed_in_stays_while_the_video_plays() {
    let (mut h, _d, _v) = ready(6, TWO);
    let (first, second) = (app_id(&mut h, 0), app_id(&mut h, 1));
    app(&mut h).select_only(Some(first));
    app(&mut h).seek(2.7);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Enter);
    app(&mut h).play();
    wait(&mut h, "the second caption", |a| a.t > 3.3);
    assert_eq!(app(&mut h).selected, Some(first));
    app(&mut h).stop();
    // Without a text box the selection goes along.
    press(&mut h, Modifiers::NONE, Key::Enter);
    app(&mut h).seek(2.7);
    app(&mut h).play();
    wait(&mut h, "the second caption", |a| a.selected == Some(second));
}

#[test]
fn of_two_that_overlap_the_later_one_is_followed() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:05.00] Kai: long\n[00:02.00 - 00:04.00] Zach: inside\n");
    let (first, second) = (app_id(&mut h, 0), app_id(&mut h, 1));
    app(&mut h).select_only(Some(first));
    app(&mut h).seek(1.5);
    press(&mut h, Modifiers::NONE, Key::Space);
    wait(&mut h, "the inner caption", |a| a.selected == Some(second));
}

/// The mouse on the timeline above the captions.
fn over(h: &mut H, t: f64) -> Pos2 {
    let a = app(h);
    let (first, last) = (a.doc.captions[0].clone(), a.doc.captions.iter().rfind(|c| c.span().is_some()).unwrap().clone());
    let left = |id: u64| a.timeline.block(id).unwrap().left() as f64;
    let ((x, from), (y, to)) = ((left(first.id), first.start.unwrap()), (left(last.id), last.start.unwrap()));
    pos2((x + (t - from) * (y - x) / (to - from)) as f32, a.timeline.block_top() - 8.0)
}

#[test]
fn the_selection_follows_the_mouse_on_the_timeline() {
    let (mut h, _d, _v) = ready(8, "[00:01.00 - 00:05.00] Kai: long\n[00:02.00 - 00:03.00] Zach: inside\n[00:06.00 - 00:07.00] Zach: later\n");
    let ids: Vec<u64> = (0..3).map(|i| app_id(&mut h, i)).collect();
    app(&mut h).select_only(None);
    h.run_steps(2);
    let start = over(&mut h, 0.4);
    h.hover_at(start);
    h.step();
    h.drag_at(start);
    h.step();
    let mut to = |t: f64| {
        let at = over(&mut h, t);
        h.hover_at(at);
        h.run_steps(2);
        let a = app(&mut h);
        assert!((a.t - t).abs() < 0.03 && a.timeline.scrubbing(), "{} instead of {t}", a.t);
        a.selected.map(|id| ids.iter().position(|i| *i == id).unwrap())
    };
    // Of two at the same moment it is the one that began last, both ways, and
    // where nobody speaks the last one stays.
    let seen = [0.6, 1.5, 2.5, 4.0, 5.5, 6.5, 5.5, 4.0, 2.5, 1.5, 0.6].map(&mut to);
    assert_eq!(seen, [None, Some(0), Some(1), Some(0), Some(0), Some(2), Some(2), Some(0), Some(1), Some(0), Some(0)]);
    to(2.5);
    let end = over(&mut h, 2.5);
    h.drop_at(end);
    h.run_steps(3);
    assert!(!app(&mut h).timeline.scrubbing());

    // One that was clicked stays, although the other one began later.
    app(&mut h).select_only(Some(ids[0]));
    let (a, b) = (over(&mut h, 2.3), over(&mut h, 2.8));
    drag(&mut h, a, b);
    assert_eq!(app(&mut h).selected, Some(ids[0]));
    // A click there selects as well.
    let at = over(&mut h, 6.5);
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(3);
    assert_eq!(app(&mut h).selected, Some(ids[2]));
    // A group stays together, and one without a time waits for it.
    app(&mut h).choose_all();
    let (a, b) = (over(&mut h, 1.5), over(&mut h, 2.5));
    drag(&mut h, a, b);
    assert_eq!(app(&mut h).chosen().len(), 3);
    app(&mut h).group.clear();
    (app(&mut h).doc.captions[2].start, app(&mut h).doc.captions[2].end) = (None, None);
    app(&mut h).select_only(Some(ids[2]));
    h.run_steps(2);
    let (a, b) = (over(&mut h, 1.2), over(&mut h, 1.8));
    drag(&mut h, a, b);
    assert_eq!(app(&mut h).selected, Some(ids[2]));
}

/// The caption is selected on the way, but it still moves as in the video.
#[test]
fn effects_can_be_seen_while_the_mouse_looks_through_the_video() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:03.00] Kai: money\n[00:04.00 - 00:05.00] Kai: later\n");
    app(&mut h).doc.style.effects = vec![cue::effect::Effect::new(cue::effect::Kind::FadeOut)];
    app(&mut h).doc.style.effects[0].pace = 600.0;
    app(&mut h).select_only(None);
    h.run_steps(2);
    let (a, b) = (over(&mut h, 2.0), over(&mut h, 2.97));
    h.hover_at(a);
    h.step();
    h.drag_at(a);
    h.step();
    h.hover_at(b);
    settle(&mut h);
    let held = h.render().unwrap();
    shot(&mut h, "105-scrub");
    h.drop_at(b);
    settle(&mut h);
    let rests = h.render().unwrap();
    let p = app(&mut h).layout()[0].clone();
    let stage = app(&mut h).stage;
    let k = stage.width() / 640.0;
    let (x, y) = ((stage.left() + p.x * k) as u32, (stage.top() + p.y * k) as u32);
    let white = |img: &dyn Fn(u32, u32) -> [u8; 4]| (x - 40..x + 40).filter(|x| img(*x, y)[..3].iter().all(|v| *v > 235)).count();
    let (gone, there) = (white(&|x, y| held.get_pixel(x, y).0), white(&|x, y| rests.get_pixel(x, y).0));
    assert!(app(&mut h).selected.is_some() && gone == 0 && there > 10, "{gone} {there}");
}

#[test]
fn a_new_name_does_not_bring_a_colour_that_somebody_has() {
    let (mut h, _d, _v) = ready(3, TWO);
    let a = app(&mut h);
    let taken = a.doc.speakers[0].color;
    a.settings.friends.push(cue::settings::Friend { name: "Mint".into(), color: taken });
    a.doc.speakers[1].name = "Mint".into();
    a.finish_name(cue::app::Naming { who: 1, wide: false, old: "Zach".into() });
    assert_ne!(a.doc.speakers[1].color, taken);
}

#[test]
fn choices_are_remembered_for_the_next_time() {
    let (mut h, _d, _v) = ready(3, TWO);
    let s = &mut app(&mut h).settings;
    (s.short_lines, s.guide, s.hide_names, s.export_as) = (true, true, true, ExportAs::Transcript);
    app(&mut h).shut_down();
    let file = app(&mut h).settings_file.clone();
    let s = App::with_settings(&egui::Context::default(), file).settings;
    assert!(s.short_lines && s.guide && s.hide_names && s.export_as == ExportAs::Transcript);
}

#[test]
fn the_app_says_whose_it_is_and_where_its_source_is() {
    let mut h = start();
    app(&mut h).dialog = Some(Dialog::Credits);
    h.run_steps(4);
    h.get_by_label_contains("Copyright (C) 2026 Zachary Xu");
    h.get_by_label("Source code of CUE");
    click(&mut h, "Show all licence texts");
    h.get_by_label_contains("GNU GENERAL PUBLIC LICENSE");
}

/// The safe answer of the question about closing keeps CUE and the captions.
#[test]
fn go_back_keeps_cue_open_when_captions_cannot_be_saved() {
    let (mut h, _d, video) = ready(3, TWO);
    let both = [model::project_path(&video), model::spare_path(&video)];
    for p in &both {
        let _ = std::fs::remove_file(p);
        std::fs::create_dir_all(p.join("in the way")).unwrap();
    }
    app(&mut h).doc.captions[0].text = "important".into();
    assert!(close(&mut h));
    settle(&mut h);
    click(&mut h, "Go back");
    let (asked, open) = (app(&mut h).ask.clone(), close(&mut h));
    for p in &both {
        std::fs::remove_dir_all(p).unwrap();
    }
    assert_eq!(asked, None);
    assert!(open, "it was not told to close all the same");
}

/// Undo must never bring the captions of one video into another.
#[test]
fn undo_in_the_next_video_does_not_bring_the_captions_of_the_one_before() {
    let (mut h, d, _v) = ready(3, TWO);
    let other = clip(d.path(), "other.mp4", "640x360", 3);
    let mut doc = model::Doc::default();
    cue::transcript::apply(&cue::transcript::parse("[00:00.10 - 00:01.00] Mia: other video"), &mut doc);
    model::save(&doc, None, &model::project_path(&other)).unwrap();
    app(&mut h).open_video(&other);
    h.run_steps(4);
    press(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(texts(&mut h), ["other video"]);
}

/// A transcript may be used before its video is there. The video that is opened
/// then gets the captions, and they are saved beside it.
#[test]
fn captions_made_before_the_video_are_kept_and_saved() {
    let mut h = start();
    let d = TempDir::new().unwrap();
    let video = clip(d.path(), "v.mp4", "640x360", 3);
    app(&mut h).parsed = cue::transcript::parse(TWO);
    app(&mut h).use_draft();
    app(&mut h).dialog = None;
    h.run_steps(3);
    app(&mut h).open_video(&video);
    h.run_steps(4);
    assert_eq!(texts(&mut h), ["one two three", "two"]);
    let project = model::project_path(&video);
    wait(&mut h, "the captions are saved", |_| project.is_file());
    assert_eq!(model::load(&project).unwrap().captions.len(), 2);
}

/// Neither answer is taken for Esc: one of the two versions would be put aside.
#[test]
fn esc_does_not_answer_which_version_to_keep() {
    let (mut h, _d, video) = ready(6, TWO);
    let project = model::project_path(&video);
    let mut theirs = model::load(&project).unwrap();
    theirs.captions[0].text = "from the other window".into();
    model::save(&theirs, None, &project).unwrap();
    app(&mut h).doc.captions[0].text = "from this window".into();
    wait(&mut h, "the question", |a| a.ask == Some(Ask::Changed));
    settle(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    settle(&mut h);
    assert_eq!(app(&mut h).ask, Some(Ask::Changed));
    assert_eq!(texts(&mut h)[0], "from this window");
}

/// A slip of the finger: there is no third person.
#[test]
fn the_number_after_the_last_person_changes_nothing() {
    let (mut h, _d, _v) = ready(3, TWO);
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Num3);
    assert_eq!(app(&mut h).doc.captions[0].speaker, 0);
}

#[test]
fn hearing_nothing_keeps_the_captions() {
    let (mut h, _d, _v) = ready(3, TWO);
    let before = app(&mut h).doc.clone();
    app(&mut h).write_captions(&[], "en", Default::default());
    h.run_steps(3);
    assert!(app(&mut h).error.is_some());
    assert_eq!(app(&mut h).doc, before);
}

/// Using nothing would take every caption away.
#[test]
fn a_transcript_that_nobody_can_read_cannot_be_used() {
    let (mut h, _d, _v) = ready(3, TWO);
    let before = app(&mut h).doc.clone();
    app(&mut h).open_script();
    for draft in ["", "  \n\n"] {
        app(&mut h).draft = draft.into();
        app(&mut h).read_draft();
        settle(&mut h);
        assert!(app(&mut h).parsed.lines.is_empty(), "{draft:?}");
        click(&mut h, "Use this transcript");
        h.run_steps(3);
        assert_eq!((app(&mut h).doc.clone(), app(&mut h).dialog), (before.clone(), Some(Dialog::Transcript)), "{draft:?}");
    }
}
