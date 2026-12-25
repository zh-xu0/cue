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
