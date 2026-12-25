//! One test for each problem that once lost or changed someone's work.
use super::*;
use cue::model;

const TWO: &str = "[00:01.00 - 00:02.00] Kai: one\n[00:03.00 - 00:04.00] Zach: two\n";

/// A window with a video and this transcript, ready to edit.
pub fn ready(secs: u32, script: &str) -> (H, TempDir, PathBuf) {
    ready_in(start(), secs, script)
}

pub fn ready_in(mut h: H, secs: u32, script: &str) -> (H, TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "640x360", secs);
    app(&mut h).open_video(&video);
    app(&mut h).parsed = cue::transcript::parse(script);
    app(&mut h).use_draft();
    app(&mut h).dialog = None;
    h.run_steps(4);
    // Saving waits its turn while another test writes to a slow drive.
    let project = model::project_path(&video);
    if !app(&mut h).doc.captions.is_empty() && !project.is_file() {
        wait(&mut h, "the first save", |_| project.is_file());
    }
    (h, dir, video)
}

fn on_disk(video: &Path) -> model::Doc {
    model::load(&model::project_path(video)).unwrap()
}

#[test]
fn choosing_a_caption_past_the_end_changes_nothing() {
    let (mut h, _d, video) = ready(6, "[00:01.00 - 00:02.00] Kai: one\n[00:40.00 - 00:43.00] Zach: two\n");
    let id = app_id(&mut h, 1);
    app(&mut h).selected = Some(id);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions[1].span(), Some((40.0, 43.0)));
    assert_eq!(on_disk(&video).captions[1].span(), Some((40.0, 43.0)));
    app(&mut h).undo(false);
    h.run_steps(3);
    assert!(app(&mut h).history.can_redo(), "looking must not use up the redo");
}

#[test]
fn a_new_person_always_appears() {
    let (mut h, _d, _v) = ready(3, TWO);
    for n in ["Person 1", "Person 3"] {
        app(&mut h).doc.speaker_index(n);
    }
    click(&mut h, "People");
    for _ in 0..2 {
        click(&mut h, "Add person");
    }
    let names: Vec<_> = app(&mut h).doc.speakers.iter().map(|s| s.name.clone()).collect();
    assert_eq!(names, ["Kai", "Zach", "Person 1", "Person 3", "Person 2", "Person 4"]);
}

#[test]
fn escape_closes_one_thing_at_a_time() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).dialog = Some(Dialog::Colours);
    settle(&mut h);
    h.get_all_by_label_contains("Colour of ").next().unwrap().click();
    h.run_steps(4);
    for (popup, dialog) in [(true, Some(Dialog::Colours)), (false, Some(Dialog::Colours)), (false, None)] {
        assert_eq!((egui::Popup::is_any_open(&h.ctx), app(&mut h).dialog), (popup, dialog));
        h.key_press(Key::Escape);
        h.run_steps(4);
    }
}

#[test]
fn keys_do_nothing_behind_an_open_menu() {
    let (mut h, _d, _v) = ready(3, TWO);
    let id = app_id(&mut h, 0);
    app(&mut h).selected = Some(id);
    click(&mut h, "Menu");
    h.key_press(Key::Delete);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions.len(), 2);
    h.key_press(Key::Escape);
    h.run_steps(3);
    // Backspace does the same as Delete, as in other editors.
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions.len(), 1);
}

#[test]
fn files_dropped_during_a_job_wait() {
    use cue::timing::{Listener, Status};
    let (mut h, d, _v) = ready(3, TWO);
    let status = std::sync::Arc::new(std::sync::Mutex::new(Status::Working("Listening".into())));
    let listener = Listener { status: status.clone(), cancel: Default::default() };
    app(&mut h).listener = Some(listener);
    app(&mut h).dialog = Some(Dialog::Timing);
    h.run_steps(3);
    let t = d.path().join("s.txt");
    std::fs::write(&t, "Kai: other").unwrap();
    app(&mut h).open_path(&t);
    h.run_steps(3);
    assert_eq!(app(&mut h).dialog, Some(Dialog::Timing), "the job must keep its Cancel button");
    click(&mut h, "Cancel");
    *status.lock().unwrap() = Status::Cancelled;
    h.run_steps(3);
    assert!(app(&mut h).listener.is_none());
}

#[test]
fn a_transcript_dropped_while_tapping_ends_the_tapping() {
    let (mut h, d, _v) = ready(3, "Kai: a\nZach: b\n");
    app(&mut h).start_tap(false);
    h.run_steps(3);
    let t = d.path().join("s.txt");
    std::fs::write(&t, TWO).unwrap();
    app(&mut h).open_path(&t);
    h.run_steps(3);
    assert!(app(&mut h).tap.is_none());
    click(&mut h, "Use this transcript");
    assert_eq!(app(&mut h).doc.captions.len(), 2);
}

#[test]
fn a_line_held_until_the_video_ends_is_kept() {
    let (mut h, _d, video) = ready(3, "Kai: the last line\n");
    app(&mut h).start_tap(false);
    h.run_steps(3);
    h.key_press(Key::Space);
    h.run_steps(2);
    wait(&mut h, "playing", |a| a.t > 1.5);
    h.key_down(Key::Space);
    h.run_steps(2);
    wait(&mut h, "end", |a| a.player.is_none());
    h.key_up(Key::Space);
    h.run_steps(4);
    let (a, b) = app(&mut h).doc.captions[0].span().expect("timed");
    assert!(a > 1.2 && b > 2.8, "{a} {b}");
    assert!(app(&mut h).tap.is_none());
    wait(&mut h, "the save", |_| on_disk(&video).captions[0].span().is_some());
}

#[test]
fn hold_here_starts_the_video_before_it_times_anything() {
    let (mut h, _d, _v) = ready(6, "Kai: first line\nZach: second\n");
    app(&mut h).start_tap(false);
    h.run_steps(3);
    let at = h.get_by_label("Hold here").rect().center();
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.run_steps(2);
    wait(&mut h, "playing", |a| a.t > 0.6);
    h.drop_at(at);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions[0].span(), None);
    let before = app(&mut h).t;
    h.drag_at(at);
    h.run_steps(2);
    let from = app(&mut h).t;
    wait(&mut h, "held", |a| a.t > from + 0.4);
    h.drop_at(at);
    h.run_steps(3);
    let (a, b) = app(&mut h).doc.captions[0].span().expect("timed");
    // The press came between these two, less the time it takes to react.
    assert!(a > before - 0.13 && a < from && b > from + 0.35, "{before} {from}: {a} {b}");
}

#[test]
fn a_long_press_does_not_move_a_block() {
    let (mut h, _d, _v) = ready(20, "[00:10.00 - 00:12.00] Kai: one\n");
    let id = app_id(&mut h, 0);
    app(&mut h).seek(10.2);
    h.run_steps(3);
    let r = app(&mut h).timeline.block(id).unwrap();
    h.hover_at(r.center());
    h.step();
    h.drag_at(r.center());
    h.run_steps(90);
    h.drop_at(r.center());
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions[0].span(), Some((10.0, 12.0)));
}

#[test]
fn work_is_saved_while_typing() {
    let (mut h, _d, video) = ready(3, TWO);
    let id = app_id(&mut h, 0);
    app(&mut h).edit(id);
    h.run_steps(3);
    h.event(egui::Event::Text(" typed".into()));
    let t = Instant::now();
    while on_disk(&video).captions[0].text != "one typed" {
        h.step();
        assert!(t.elapsed().as_secs() < 5, "never saved");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(h.ctx.text_edit_focused(), "still typing");
}

#[test]
fn a_failed_save_is_kept_elsewhere_and_tried_again() {
    let (mut h, _d, video) = ready(3, TWO);
    // Stand in for a folder that cannot be written to.
    let blocked = |p: PathBuf| {
        let mut p = p.into_os_string();
        p.push(format!(".{}.tmp", std::process::id()));
        PathBuf::from(p)
    };
    let (beside, spare) = (blocked(model::project_path(&video)), blocked(model::spare_path(&video)));
    std::fs::create_dir(&beside).unwrap();
    app(&mut h).doc.captions[0].text = "important".into();
    wait(&mut h, "the save", |a| a.message().contains("cannot write beside this video"));
    assert_eq!(app(&mut h).unsaved, None);
    app(&mut h).open_video(&video);
    assert_eq!(app(&mut h).doc.captions[0].text, "important", "found in CUE's own folder");
    app(&mut h).dialog = None;

    std::fs::create_dir(&spare).unwrap();
    app(&mut h).doc.captions[0].text = "more".into();
    wait(&mut h, "the save", |a| a.unsaved.is_some());
    h.get_by_label("Not saved");
    shot(&mut h, "40-not-saved");
    std::fs::remove_dir(&beside).unwrap();
    app(&mut h).shut_down();
    assert_eq!(on_disk(&video).captions[0].text, "more");
}

#[test]
fn another_video_starts_afresh() {
    let (mut h, d, _v) = ready(3, TWO);
    let other = clip(d.path(), "other.mp4", "640x360", 2);
    app(&mut h).draft = TWO.into();
    app(&mut h).writing = true;
    app(&mut h).open_video(&other);
    h.run_steps(3);
    let a = app(&mut h);
    assert!(a.draft.is_empty() && a.parsed.lines.is_empty() && !a.writing && a.doc.captions.is_empty());
}

#[test]
fn the_video_stays_visible_while_tapping() {
    let (mut h, _d, _v) = ready(3, "Kai: a\nZach: b\n");
    h.set_size(vec2(960.0, 620.0));
    app(&mut h).settings.sizes.timeline = Some(900.0);
    app(&mut h).start_tap(false);
    settle(&mut h);
    shot(&mut h, "41-small-tap");
    assert!(app(&mut h).stage.height() > 110.0, "{:?}", app(&mut h).stage);
}
