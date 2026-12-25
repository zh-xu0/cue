//! Nothing that somebody typed, chose or saved may be lost or changed by
//! something else that happens.
use super::fixes::{ready, ready_in};
use super::*;
use cue::app::{Ask, Then};
use cue::model::{self, Doc};
use cue::transcript;
use eframe::egui::Modifiers;

const FOUR: &str = "[00:01.00 - 00:01.60] Kai: we need money\n[00:01.80 - 00:02.40] Zach: no money\n\
    [00:02.60 - 00:03.20] Kai: give it\n[00:03.40 - 00:04.00] Josh: monkey\n";
const CREW: &str = "[00:01.00 - 00:01.60] Kai: we need money\n[00:01.80 - 00:02.40] Speaker 2: no money\n\
    [00:02.60 - 00:03.20] Zach: give it\n[00:03.40 - 00:04.00] Josh: monkey\n";

pub fn texts(h: &mut H) -> Vec<String> {
    app(h).doc.captions.iter().map(|c| c.text.clone()).collect()
}
pub fn spans(h: &mut H) -> Vec<Option<(f64, f64)>> {
    app(h).doc.captions.iter().map(|c| c.span()).collect()
}
pub fn people(h: &mut H) -> Vec<String> {
    app(h).doc.speakers.iter().map(|s| s.name.clone()).collect()
}
pub fn press(h: &mut H, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}
pub fn write(h: &mut H, s: &str) {
    h.event(egui::Event::Text(s.into()));
    h.run_steps(3);
}
/// Instead of what is in the box.
pub fn replace(h: &mut H, s: &str) {
    press(h, Modifiers::COMMAND, Key::A);
    write(h, s);
}
pub fn click_at(h: &mut H, at: Pos2) {
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(4);
}
pub fn right_click(h: &mut H, at: Pos2) {
    h.hover_at(at);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
}

#[derive(Debug)]
struct Dropped(PathBuf);
impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}
pub fn drop_files(h: &mut H, files: &[&Path]) {
    for p in files {
        h.input_mut().dropped_files.push(std::sync::Arc::new(Dropped(p.to_path_buf())));
    }
    h.run_steps(4);
}
/// Somebody closes the window. Returns whether CUE stays open to ask.
pub fn close(h: &mut H) -> bool {
    let id = h.input().viewport_id;
    h.input_mut().viewports.entry(id).or_default().events.push(egui::ViewportEvent::Close);
    h.step();
    h.output().viewport_output.values().any(|v| v.commands.contains(&egui::ViewportCommand::CancelClose))
}
/// Another video, with a caption that is saved beside it.
fn another(dir: &Path, secs: u32) -> PathBuf {
    let video = clip(dir, "other.mp4", "640x360", secs);
    let mut doc = Doc::default();
    transcript::apply(&transcript::parse("[00:00.10 - 00:01.00] Mia: other video"), &mut doc);
    model::save(&doc, None, &model::project_path(&video)).unwrap();
    video
}
/// Opens the transcript window and types at its end.
fn type_transcript(h: &mut H) {
    click(h, "Transcript");
    settle(h);
    app(h).draft += "Kai: twenty minutes of typing\n";
    app(h).read_draft();
    h.run_steps(2);
}

// ---- a transcript that is being typed

#[test]
fn a_dropped_file_does_not_throw_a_typed_transcript_away() {
    let (mut h, d, _v) = ready(6, FOUR);
    let (other, words) = (another(d.path(), 2), d.path().join("s.txt"));
    std::fs::write(&words, "Mia: hi").unwrap();
    type_transcript(&mut h);
    let typed = app(&mut h).draft.clone();
    // Several files that are dropped together wait for the same answer.
    drop_files(&mut h, &[&other, &words]);
    assert!(matches!(&app(&mut h).ask, Some(Ask::Script(Then::Open(l))) if l.len() == 2));
    click(&mut h, "Go back");
    assert_eq!((app(&mut h).draft.clone(), app(&mut h).dialog), (typed, Some(Dialog::Transcript)));
    drop_files(&mut h, &[&words]);
    settle(&mut h);
    click(&mut h, "Throw them away");
    assert_eq!((app(&mut h).draft.clone(), app(&mut h).dialog), ("Mia: hi".to_string(), Some(Dialog::Transcript)));
    // What was only opened and not changed can go without a question.
    drop_files(&mut h, &[&other]);
    assert_eq!((app(&mut h).ask.clone(), texts(&mut h)), (None, vec!["other video".to_string()]));
}

#[test]
fn listening_and_closing_ask_about_a_typed_transcript_too() {
    let (mut h, _d, _v) = ready(6, FOUR);
    assert!(!close(&mut h), "nothing to ask about");
    type_transcript(&mut h);
    app(&mut h).write_from_video();
    assert_eq!(app(&mut h).ask, Some(Ask::Script(Then::Listen)));
    app(&mut h).answer(false);
    assert!(close(&mut h));
    assert_eq!(app(&mut h).ask, Some(Ask::Script(Then::Close)));
    settle(&mut h);
    click(&mut h, "Throw them away");
    assert!(!close(&mut h), "now it may close");
}

/// A transcript may be typed before there is a video.
#[test]
fn a_transcript_waits_for_its_video() {
    let mut h = start();
    let d = TempDir::new().unwrap();
    let video = clip(d.path(), "v.mp4", "640x360", 3);
    app(&mut h).dialog = Some(Dialog::Transcript);
    app(&mut h).draft = "Kai: typed first\n".into();
    app(&mut h).read_draft();
    app(&mut h).open_path(&video);
    h.run_steps(3);
    assert_eq!((app(&mut h).ask.clone(), app(&mut h).draft.clone()), (None, "Kai: typed first\n".to_string()));
    assert_eq!(app(&mut h).dialog, Some(Dialog::Transcript));
}

// ---- undo inside a text box

#[test]
fn undo_in_a_box_stays_with_its_words() {
    let (mut h, d, _v) = ready(6, "[00:01.00 - 00:03.00] Kai: words of the first video\n");
    let id = app_id(&mut h, 0);
    app(&mut h).edit(id);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::End);
    write(&mut h, " x");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let other = another(d.path(), 6);
    app(&mut h).open_video(&other);
    h.run_steps(3);
    let id = app_id(&mut h, 0);
    app(&mut h).edit(id);
    h.run_steps(3);
    write(&mut h, "y");
    for _ in 0..5 {
        press(&mut h, Modifiers::COMMAND, Key::Z);
        let now = texts(&mut h);
        assert!(!now[0].contains("first"), "{now:?}");
    }
    assert_eq!(texts(&mut h), ["other video"]);
}

#[test]
fn undo_in_a_name_box_stays_with_its_video() {
    let (mut h, d, _v) = ready(6, FOUR);
    let other = another(d.path(), 2);
    click(&mut h, "People");
    settle(&mut h);
    let boxes = |h: &H| h.get_all_by_label_contains("Name of person").map(|n| n.rect().center()).collect::<Vec<_>>();
    let at = boxes(&h)[0];
    click_at(&mut h, at);
    std::thread::sleep(Duration::from_millis(1100));
    h.run_steps(3);
    write(&mut h, "X");
    press(&mut h, Modifiers::NONE, Key::Enter);
    drop_files(&mut h, &[&other]);
    settle(&mut h);
    let at = boxes(&h)[0];
    click_at(&mut h, at);
    write(&mut h, "Y");
    press(&mut h, Modifiers::COMMAND, Key::Z);
    press(&mut h, Modifiers::NONE, Key::Enter);
    settle(&mut h);
    assert_eq!(people(&mut h), ["Mia"]);
}

// ---- the list of people

#[test]
fn a_name_goes_to_the_box_that_was_clicked() {
    for tab in [false, true] {
        let (mut h, _d, _v) = ready(6, CREW);
        click(&mut h, "People");
        settle(&mut h);
        let at: Vec<Pos2> = h.get_all_by_label_contains("Name of person").map(|n| n.rect().center()).collect();
        // The second person gets the name of the first, so they become one.
        click_at(&mut h, at[1]);
        replace(&mut h, "Kai");
        if tab {
            for _ in 0..8 {
                press(&mut h, Modifiers::NONE, Key::Tab);
                if app(&mut h).naming.as_ref().is_some_and(|n| n.old == "Zach") {
                    break;
                }
            }
        } else {
            click_at(&mut h, at[2]);
        }
        assert_eq!(people(&mut h), ["Kai", "Zach", "Josh"]);
        replace(&mut h, "Zachary");
        press(&mut h, Modifiers::NONE, Key::Enter);
        settle(&mut h);
        assert_eq!(people(&mut h), ["Kai", "Zachary", "Josh"], "with the Tab key: {tab}");
    }
}

#[test]
fn the_bin_removes_the_person_beside_it() {
    for (dialog, quick) in [(None, false), (None, true), (Some(Dialog::Colours), false)] {
        let (mut h, _d, _v) = ready(6, CREW);
        for _ in 0..2 {
            app(&mut h).add_person();
        }
        match dialog {
            Some(_) => app(&mut h).dialog = dialog,
            None => click(&mut h, "People"),
        }
        settle(&mut h);
        let at: Vec<Pos2> = h.get_all_by_label_contains("Name of person").map(|n| n.rect().center()).collect();
        click_at(&mut h, at[1]);
        replace(&mut h, "Kai");
        // Of the fifth person, the first of the two who say nothing.
        let row = at[4].y;
        let bin = h.get_all_by_label_contains("Remove ").map(|n| n.rect().center()).min_by(|a, b| (a.y - row).abs().total_cmp(&(b.y - row).abs())).unwrap();
        let last = people(&mut h)[5].clone();
        if quick {
            h.hover_at(bin);
            h.step();
            for pressed in [true, false] {
                h.event(egui::Event::PointerButton { pos: bin, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            }
            h.run_steps(4);
        } else {
            click_at(&mut h, bin);
        }
        settle(&mut h);
        assert_eq!(people(&mut h), ["Kai", "Zach", "Josh", last.as_str()], "{dialog:?} {quick}");
        assert_eq!(texts(&mut h).len(), 4);
    }
}

#[test]
fn a_new_person_can_be_named_at_once() {
    let (mut h, _d, _v) = ready(6, FOUR);
    click(&mut h, "People");
    settle(&mut h);
    click(&mut h, "Add person");
    settle(&mut h);
    write(&mut h, "Mia");
    press(&mut h, Modifiers::NONE, Key::Enter);
    settle(&mut h);
    assert_eq!(people(&mut h), ["Kai", "Zach", "Josh", "Mia"]);
}

// ---- times

#[test]
fn looking_at_a_time_does_not_change_it() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:03.00] Kai: we need money right now\n");
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, false);
    app(&mut h).seek(2.23678);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::S);
    let before = app(&mut h).doc.clone();
    for how in [Key::Enter, Key::Escape, Key::Tab] {
        app(&mut h).select(id, false);
        settle(&mut h);
        h.get_by_label("End time").click();
        h.run_steps(4);
        assert!(h.ctx.text_edit_focused());
        press(&mut h, Modifiers::NONE, how);
        h.run_steps(4);
        assert!(app(&mut h).doc == before, "{how:?}: {:?}", spans(&mut h));
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
}

#[test]
fn a_typed_time_counts_wherever_the_next_click_is() {
    for place in ["row", "block", "video", "enter", "ruler", "export"] {
        let (mut h, _d, _v) = ready(6, FOUR);
        let id = app_id(&mut h, 0);
        app(&mut h).select(id, true);
        settle(&mut h);
        h.get_by_label("End time").click();
        h.run_steps(4);
        replace(&mut h, "1.75");
        let a = app(&mut h);
        let id2 = a.doc.captions[2].id;
        let at = match place {
            "row" => a.rows[2].1.center(),
            "block" => a.timeline.block(id2).unwrap().center(),
            "video" => a.stage.left_top() + vec2(20.0, 20.0),
            _ => pos2(700.0, a.timeline.block_top() - 8.0),
        };
        match place {
            "enter" => press(&mut h, Modifiers::NONE, Key::Enter),
            "export" => click(&mut h, "Export"),
            _ => click_at(&mut h, at),
        }
        let s = spans(&mut h);
        assert_eq!(s[0], Some((1.0, 1.75)), "{place}");
        assert_eq!(s[1..], [Some((1.8, 2.4)), Some((2.6, 3.2)), Some((3.4, 4.0))], "{place}");
    }
}

#[test]
fn a_time_that_is_being_typed_is_saved_when_cue_goes_on_without_it() {
    for closes in [true, false] {
        let (mut h, d, video) = ready(6, FOUR);
        let other = another(d.path(), 2);
        let id = app_id(&mut h, 0);
        app(&mut h).select(id, true);
        settle(&mut h);
        h.get_by_label("End time").click();
        h.run_steps(4);
        replace(&mut h, "1.75");
        if closes {
            assert!(!close(&mut h));
            app(&mut h).shut_down();
        } else {
            drop_files(&mut h, &[&other]);
        }
        let saved = model::load(&model::project_path(&video)).unwrap().captions;
        assert_eq!((saved.len(), saved[0].span()), (4, Some((1.0, 1.75))));
    }
}

#[test]
fn a_hundredth_of_a_second_does_not_lift_a_caption() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:02.00] Kai: one\n[00:02.00 - 00:03.00] Zach: two\n");
    app(&mut h).seek(2.5);
    h.run_steps(3);
    let place = |h: &mut H| app(h).layout().iter().map(|p| p.y).collect::<Vec<_>>();
    let before = place(&mut h);
    app(&mut h).doc.captions[0].end = Some(2.0049);
    assert_eq!(place(&mut h), before);
    app(&mut h).doc.captions[0].end = Some(2.1);
    assert_ne!(place(&mut h), before);
}

// ---- which caption a key is for

#[test]
fn a_menu_is_for_the_caption_it_was_opened_on() {
    let (mut h, _d, _v) = ready(6, "[00:00.50 - 00:01.50] Kai: first\n[00:01.60 - 00:05.00] Zach: second\n");
    app(&mut h).play();
    wait(&mut h, "first is heard", |a| a.t > 0.8);
    let id = app_id(&mut h, 0);
    let at = app(&mut h).rows.iter().find(|r| r.0 == id).unwrap().1.center();
    right_click(&mut h, at);
    wait(&mut h, "second is heard", |a| a.t > 2.0);
    assert_eq!(app(&mut h).selected, Some(id));
    let at = app(&mut h).menu.unwrap().1;
    let near = |r: &egui::Rect| r.min.distance(at);
    let delete = h.get_all_by_label("Delete").map(|n| n.rect()).min_by(|a, b| near(a).total_cmp(&near(b))).unwrap();
    click_at(&mut h, delete.center());
    assert_eq!(texts(&mut h), ["second"]);
}

/// Presses a key while the video plays, and tells where that was.
fn press_by_ear(h: &mut H, key: Key) -> std::ops::Range<f64> {
    let before = app(h).t;
    press(h, Modifiers::NONE, key);
    before..app(h).t + 0.01
}

#[test]
fn start_and_end_by_ear_are_for_the_same_caption() {
    let (mut h, _d, _v) = ready(8, "Kai: a long line without a time yet\n[00:01.60 - 00:02.00] Zach: hey\n[00:06.00 - 00:07.00] Zach: later\n");
    let id = app(&mut h).doc.captions.iter().find(|c| c.start.is_none()).unwrap().id;
    app(&mut h).select(id, false);
    app(&mut h).seek(0.8);
    h.run_steps(3);
    app(&mut h).play();
    wait(&mut h, "the start", |a| a.t > 1.0);
    let start = press_by_ear(&mut h, Key::I);
    wait(&mut h, "the end", |a| a.t > 1.8);
    let end = press_by_ear(&mut h, Key::O);
    let a = app(&mut h);
    let of = |a: &App, text: &str| a.doc.captions.iter().find(|c| c.text == text).unwrap().span().unwrap();
    let (s, e) = of(a, "a long line without a time yet");
    assert!(start.contains(&s) && end.contains(&e), "{s} of {start:?}, {e} of {end:?}");
    assert_eq!(of(a, "hey"), (1.6, 2.0));
    // From then on the list follows what is said again.
    wait(&mut h, "the last one", |a| a.t > 6.3);
    let a = app(&mut h);
    assert_eq!(a.caption(a.selected.unwrap()).unwrap().text, "later");
}

#[test]
fn a_corrected_start_does_not_hold_the_caption_when_it_is_over() {
    let (mut h, _d, _v) = ready(8, "[00:01.00 - 00:02.00] Kai: first\n[00:03.00 - 00:04.00] Kai: second\n[00:05.00 - 00:06.00] Kai: third\n");
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, false);
    app(&mut h).seek(0.9);
    h.run_steps(3);
    app(&mut h).play();
    wait(&mut h, "the first", |a| a.t > 1.1);
    let there = press_by_ear(&mut h, Key::I);
    wait(&mut h, "the second", |a| a.t > 3.2);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(texts(&mut h), ["first", "third"]);
    assert!(there.contains(&spans(&mut h)[0].unwrap().0), "{there:?}");
}

#[test]
fn a_key_changes_the_caption_that_can_be_seen() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    h.run_steps(3);
    // The playhead is moved to the third one, which was never clicked.
    app(&mut h).seek(2.9);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(texts(&mut h), ["we need money", "no money", "monkey"]);
    assert_eq!(app(&mut h).message(), "Deleted \"give it\". Ctrl+Z brings it back.");
    // One that is chosen where it cannot be seen is meant.
    app(&mut h).seek(2.0);
    h.run_steps(3);
    let last = app_id(&mut h, 2);
    let at = app(&mut h).rows.iter().find(|r| r.0 == last).unwrap().1.center();
    app(&mut h).select_only(None);
    app(&mut h).seek(0.2);
    h.run_steps(3);
    click_at(&mut h, at);
    app(&mut h).seek(5.0);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(texts(&mut h), ["we need money", "no money"], "nothing else shows at 5 s");
}

#[test]
fn a_caption_that_is_chosen_again_is_the_one_that_is_meant() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let ids: Vec<u64> = (0..4).map(|i| app_id(&mut h, i)).collect();
    // It was selected, and then the playhead went to the third one.
    let away = |h: &mut H, id: u64| {
        app(h).select_only(None);
        app(h).select(id, true);
        h.run_steps(3);
        app(h).seek(2.9);
        h.run_steps(3);
        app(h).rows.iter().find(|r| r.0 == id).unwrap().1.center()
    };
    // Its menu was opened, and closed again.
    let at = away(&mut h, ids[0]);
    right_click(&mut h, at);
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(texts(&mut h), ["no money", "give it", "monkey"]);
    // The only one of a person, chosen by the name.
    away(&mut h, ids[3]);
    click(&mut h, "Select all of Josh");
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(texts(&mut h), ["no money", "give it"]);
    let at = away(&mut h, ids[1]);
    h.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    click_at(&mut h, at);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(texts(&mut h), ["give it"]);
}

#[test]
fn a_key_is_for_the_caption_that_was_changed_in_the_panel() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let first = app_id(&mut h, 0);
    app(&mut h).select(first, true);
    h.run_steps(3);
    app(&mut h).seek(2.9);
    h.run_steps(3);
    let text = h.get_by_label("Caption text").rect().center();
    click_at(&mut h, text);
    replace(&mut h, "we need cash");
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, Modifiers::NONE, Key::H);
    let shouted = |h: &mut H| app(h).doc.captions.iter().filter(|c| c.scale.is_some()).map(|c| c.text.clone()).collect::<Vec<_>>();
    assert_eq!(shouted(&mut h), ["we need cash"]);
    // Until the playhead is moved again.
    app(&mut h).seek(3.0);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::H);
    assert_eq!(shouted(&mut h), ["we need cash", "give it"]);
}

/// The place of a time on the ruler above the captions.
fn ruler(h: &mut H, t: f64) -> Pos2 {
    let a = app(h);
    let left = |n: usize| a.timeline.block(a.doc.captions[n].id).unwrap().left() as f64;
    pos2((left(1) + (t - 1.8) * (left(3) - left(1)) / 1.6) as f32, a.timeline.block_top() - 8.0)
}
/// Types something while the first caption is selected.
fn type_in(h: &mut H, place: &str) {
    let first = app_id(h, 0);
    app(h).select(first, true);
    h.run_steps(3);
    match place {
        "panel" => {
            let at = h.get_by_label("Caption text").rect().center();
            click_at(h, at);
            replace(h, "we need cash");
        }
        "video" => {
            app(h).edit_on_video(first, None);
            h.run_steps(3);
            replace(h, "we need cash");
        }
        "time" => {
            click(h, "End time");
            replace(h, "1.55");
        }
        _ => {
            press(h, Modifiers::COMMAND, Key::F);
            write(h, "zebra");
        }
    }
    assert!(h.ctx.text_edit_focused(), "{place}");
}

/// What the mouse did last counts, and not what was typed before.
#[test]
fn moving_the_playhead_with_the_mouse_ends_typing() {
    for place in ["panel", "video", "time", "search"] {
        for (dragged, key) in [(false, Key::Delete), (true, Key::Delete), (false, Key::Num3)] {
            let (mut h, _d, _v) = ready(6, FOUR);
            type_in(&mut h, place);
            let (from, to) = (ruler(&mut h, 1.2), ruler(&mut h, 2.9));
            if dragged {
                drag(&mut h, from, to);
            } else {
                click_at(&mut h, to);
            }
            let what = format!("{place}, dragged: {dragged}");
            assert!((app(&mut h).t - 2.9).abs() < 0.05, "{what}: {}", app(&mut h).t);
            assert!(!h.ctx.text_edit_focused(), "{what}");
            press(&mut h, Modifiers::NONE, key);
            let first = if matches!(place, "panel" | "video") { "we need cash" } else { "we need money" };
            let left = texts(&mut h);
            if key == Key::Delete {
                assert_eq!(left, [first, "no money", "monkey"], "{what}");
            } else {
                assert_eq!(left[0], first, "{what}");
                assert_eq!(app(&mut h).doc.captions.iter().map(|c| c.speaker).collect::<Vec<_>>(), [0, 1, 2, 2], "{what}");
            }
            assert_eq!(app(&mut h).doc.captions[0].end, Some(if place == "time" { 1.55 } else { 1.6 }), "{what}");
        }
    }
}

#[test]
fn searching_does_not_change_whom_a_key_is_for() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let first = app_id(&mut h, 0);
    app(&mut h).select(first, true);
    h.run_steps(3);
    let at = ruler(&mut h, 2.9);
    click_at(&mut h, at);
    press(&mut h, Modifiers::COMMAND, Key::F);
    write(&mut h, "zebra");
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(texts(&mut h), ["we need money", "no money", "monkey"]);
}

#[test]
fn taking_hold_of_a_caption_ends_typing() {
    for place in ["timeline", "video"] {
        let (mut h, _d, _v) = ready(6, FOUR);
        type_in(&mut h, "panel");
        let from = if place == "timeline" {
            let first = app_id(&mut h, 0);
            app(&mut h).timeline.block(first).unwrap().center()
        } else {
            let (view, p) = (app(&mut h).stage, app(&mut h).layout()[0].clone());
            let wide = app(&mut h).info.as_ref().unwrap().width as f32;
            view.min + vec2(p.x, p.y) * view.width() / wide
        };
        let before = (spans(&mut h), app(&mut h).layout()[0].x);
        drag(&mut h, from, from + vec2(12.0, 0.0));
        assert_ne!((spans(&mut h), app(&mut h).layout()[0].x), before, "{place}: it was dragged");
        assert!(!h.ctx.text_edit_focused(), "{place}");
        // It is chosen, and not only a letter of it.
        press(&mut h, Modifiers::NONE, Key::Delete);
        assert_eq!(texts(&mut h), ["no money", "give it", "monkey"], "{place}");
    }
}

#[test]
fn everyone_stays_chosen_when_the_same_caption_is_clicked() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let first = app_id(&mut h, 0);
    app(&mut h).caption_mut(first).unwrap().pos = Some([0.5, 0.4]);
    app(&mut h).select_only(None);
    h.run_steps(3);
    app(&mut h).select(first, true);
    h.run_steps(3);
    assert_eq!(app(&mut h).scope, Scope::Caption, "it has a place of its own");
    click(&mut h, "Everyone");
    assert_eq!(app(&mut h).scope, Scope::All);
    let at = app(&mut h).rows.iter().find(|r| r.0 == first).unwrap().1.center();
    click_at(&mut h, at);
    assert_eq!(app(&mut h).scope, Scope::All);
}

#[test]
fn a_caption_past_the_end_does_not_pull_the_others_away() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:01.60] Kai: one\n[00:02.80 - 00:03.40] Zach: two\n[00:05.00 - 00:08.50] Kai: ends late\n");
    app(&mut h).choose_all();
    h.run_steps(3);
    let id = app_id(&mut h, 0);
    let r = app(&mut h).timeline.block(id).unwrap();
    let before = spans(&mut h);
    drag(&mut h, r.center(), r.center() + vec2(30.0, 0.0));
    let after = spans(&mut h);
    assert!(before.iter().zip(&after).all(|(a, b)| b.unwrap().0 >= a.unwrap().0 - 0.001), "{after:?}");
    drag(&mut h, r.center(), r.center() - vec2(20.0, 0.0));
    let after = spans(&mut h);
    assert!(before.iter().zip(&after).all(|(a, b)| b.unwrap().0 < a.unwrap().0), "{after:?}");
}

// ---- files

#[test]
fn a_renamed_video_finds_its_captions() {
    let (h, d, video) = ready(6, FOUR);
    drop(h);
    let better = d.path().join("better name.mp4");
    once_free(|| std::fs::rename(&video, &better));
    let mut h = start();
    app(&mut h).open_path(&model::project_path(&video));
    h.run_steps(3);
    assert!(app(&mut h).error.take().is_some_and(|e| e.contains("open the video itself")));
    app(&mut h).open_path(&better);
    h.run_steps(3);
    assert_eq!(app(&mut h).ask, Some(Ask::Renamed(model::project_path(&video))));
    settle(&mut h);
    shot(&mut h, "losses-renamed");
    click(&mut h, "Use these captions");
    settle(&mut h);
    assert_eq!((texts(&mut h).len(), app(&mut h).dialog), (4, None));
    assert_eq!(model::load(&model::project_path(&better)).unwrap().captions.len(), 4);
    assert!(!model::project_path(&video).exists());
    // The old file stays as a copy, in case it was another video.
    assert_eq!(model::load(&PathBuf::from(format!("{}.bak", model::project_path(&video).display()))).unwrap().captions.len(), 4);
    // Another video beside it is not asked about.
    let other = clip(d.path(), "new.mp4", "640x360", 6);
    app(&mut h).open_path(&other);
    h.run_steps(3);
    assert_eq!(app(&mut h).ask, None);
    // Nor is a longer one, when the video is deleted and its captions stay.
    once_free(|| std::fs::remove_file(&better));
    let longer = clip(d.path(), "next month.mp4", "640x360", 8);
    app(&mut h).open_path(&longer);
    h.run_steps(3);
    assert_eq!((app(&mut h).ask.clone(), app(&mut h).info.as_ref().unwrap().path.clone()), (None, longer));
}

#[test]
fn a_transcript_that_came_with_the_video_waits_for_the_question() {
    for renamed in [false, true] {
        let (h, d, video) = ready(6, FOUR);
        drop(h);
        let better = d.path().join("better name.mp4");
        once_free(|| std::fs::rename(&video, &better));
        let words = d.path().join("words.txt");
        std::fs::write(&words, "Mia: hi there").unwrap();
        let mut h = start();
        drop_files(&mut h, &[&better, &words]);
        assert!(matches!(app(&mut h).ask, Some(Ask::Renamed(_))));
        app(&mut h).answer(renamed);
        h.run_steps(4);
        assert_eq!((app(&mut h).dialog, app(&mut h).draft.trim()), (Some(Dialog::Transcript), "Mia: hi there"));
        assert_eq!(texts(&mut h).len(), if renamed { 4 } else { 0 });
    }
}

#[test]
fn a_copy_without_its_video_is_told_once() {
    let (h, _d, video) = ready(4, FOUR);
    drop(h);
    let project = model::project_path(&video);
    let copy = PathBuf::from(format!("{}.bak", project.display()));
    std::fs::rename(&project, &copy).unwrap();
    once_free(|| std::fs::remove_file(&video));
    let mut h = start();
    app(&mut h).patience = Duration::ZERO; // the drive is slow
    app(&mut h).open_path(&copy);
    wait(&mut h, "the reason", |a| a.error.is_some());
    app(&mut h).next_error();
    for _ in 0..60 {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!((app(&mut h).error.take(), app(&mut h).is_opening()), (None, false));
    }
}

#[test]
fn a_typed_transcript_is_not_lost_to_a_kept_copy() {
    let (h, _d, video) = ready(4, FOUR);
    drop(h);
    let project = model::project_path(&video);
    let copy = PathBuf::from(format!("{}.bak", project.display()));
    std::fs::copy(&project, &copy).unwrap();
    let mut h = start();
    app(&mut h).dialog = Some(Dialog::Transcript);
    app(&mut h).draft = "Kai: twenty minutes of typing\n".into();
    app(&mut h).read_draft();
    h.run_steps(2);
    drop_files(&mut h, &[&copy]);
    assert_eq!(app(&mut h).ask, Some(Ask::Script(cue::app::Then::Open(vec![copy]))));
    app(&mut h).answer(false);
    assert!(app(&mut h).draft.contains("twenty") && app(&mut h).info.is_none());
}

#[test]
fn a_kept_copy_can_be_opened() {
    let (mut h, _d, video) = ready(6, FOUR);
    let project = model::project_path(&video);
    let copy = PathBuf::from(format!("{}.bak", project.display()));
    std::fs::copy(&project, &copy).unwrap();
    app(&mut h).doc.captions.truncate(1);
    h.run_steps(3);
    app(&mut h).open_path(&copy);
    h.run_steps(3);
    assert_eq!((app(&mut h).error.clone(), texts(&mut h).len()), (None, 4));
    app(&mut h).undo(false);
    assert_eq!(texts(&mut h), ["we need money"]);
    // Without its video open, and from the start screen.
    drop(h);
    let mut h = start();
    app(&mut h).open_path(&copy);
    wait(&mut h, "the copy", |a| a.doc.captions.len() == 4);
}

#[test]
fn windows_about_the_video_before_go_away() {
    let (mut h, d, video) = ready(6, FOUR);
    let other = another(d.path(), 2);
    for dialog in [Dialog::Colours, Dialog::Timing, Dialog::Shortcuts] {
        app(&mut h).open_video(&video);
        app(&mut h).dialog = Some(dialog);
        h.run_steps(2);
        drop_files(&mut h, &[&other]);
        assert_eq!((app(&mut h).dialog, texts(&mut h)), (None, vec!["other video".to_string()]));
    }
    app(&mut h).start_export(cue::export::Kind::Burned(Default::default()), &d.path().join("done.mp4"));
    wait(&mut h, "export", |a| !a.exporting());
    drop_files(&mut h, &[&video]);
    assert!(app(&mut h).job.is_none() && app(&mut h).dialog.is_none());
}

#[test]
fn a_dropped_transcript_stops_the_video() {
    let (mut h, d, _v) = ready(6, FOUR);
    let words = d.path().join("s.txt");
    std::fs::write(&words, "Mia: hi").unwrap();
    app(&mut h).play();
    wait(&mut h, "playing", |a| a.t > 0.3);
    drop_files(&mut h, &[&words]);
    assert!(app(&mut h).player.is_none() && app(&mut h).dialog == Some(Dialog::Transcript));
}

// ---- the edge of the picture

#[test]
fn a_caption_at_the_edge_is_not_cut_off() {
    for back in [false, true] {
        let (mut h, _d, _v) = ready_in(start(), 6, FOUR);
        app(&mut h).doc.style.back = back;
        let id = app_id(&mut h, 0);
        app(&mut h).select(id, true);
        settle(&mut h);
        for (down, scope) in [(true, Scope::Caption), (false, Scope::Caption), (true, Scope::All)] {
            app(&mut h).scope = scope;
            app(&mut h).doc.captions[0].pos = None;
            h.run_steps(3);
            let wide = app(&mut h).info.as_ref().unwrap().width as f32;
            let at = |h: &mut H| {
                let (view, p) = (app(h).stage, app(h).layout()[0].clone());
                view.min + vec2(p.x, p.y) * view.width() / wide
            };
            let (from, view) = (at(&mut h), app(&mut h).stage);
            drag(&mut h, from, pos2(from.x, if down { view.bottom() + 40.0 } else { view.top() - 40.0 }));
            let p = app(&mut h).layout()[0].clone();
            let half = p.height() / 2.0;
            assert!(p.y - half >= -0.1 && p.y + half <= 360.1, "{back} {down} {scope:?}: {p:?}");
            // It comes back at once, however far the mouse went.
            let from = at(&mut h);
            drag(&mut h, from, from + vec2(0.0, if down { -30.0 } else { 30.0 }));
            assert!((at(&mut h).y - from.y).abs() > 25.0, "{back} {down} {scope:?}: {} {}", at(&mut h).y, from.y);
        }
    }
}
