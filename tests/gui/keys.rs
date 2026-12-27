//! The keys for hearing, splitting and resizing captions, and their window.
use super::fixes::ready;
use super::losses::{click_at, press, spans, texts, write};
use super::*;
use eframe::egui::Modifiers;

const TWO: &str = "[00:01.00 - 00:02.00] Kai: we need money\n[00:03.00 - 00:04.00] Zach: no money\nKai: not yet\n";
const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

fn message(h: &mut H) -> String {
    app(h).message().to_string()
}
fn chosen(h: &mut H, i: usize) -> u64 {
    let id = app_id(h, i);
    app(h).select_only(Some(id));
    h.run_steps(2);
    id
}

#[test]
fn a_caption_is_heard_once() {
    let (mut h, _d, _v) = ready(5, TWO);
    chosen(&mut h, 1);
    press(&mut h, NONE, Key::R);
    assert!(app(&mut h).player.is_some() && app(&mut h).t >= 3.0);
    wait(&mut h, "it stops at the end of the caption", |a| a.player.is_none());
    assert!(app(&mut h).t < 4.2);
    chosen(&mut h, 2);
    press(&mut h, NONE, Key::R);
    assert_eq!(message(&mut h), "This caption has no time yet.");
    // Like Space.
    for playing in [true, false] {
        press(&mut h, NONE, Key::K);
        assert_eq!(app(&mut h).player.is_some(), playing);
    }
}

#[test]
fn a_caption_is_heard_while_it_is_typed_in() {
    let (mut h, _d, _v) = ready(5, TWO);
    for on_video in [false, true] {
        let id = chosen(&mut h, 0);
        if on_video {
            app(&mut h).edit_on_video(id, None);
        } else {
            app(&mut h).edit(id);
        }
        h.run_steps(3);
        press(&mut h, CTRL, Key::Space);
        assert!(app(&mut h).player.is_some() && h.ctx.text_edit_focused());
        write(&mut h, "!");
        assert!(app(&mut h).player.is_some() && h.ctx.text_edit_focused(), "it plays on while words are typed");
        wait(&mut h, "it stops at the end of the caption", |a| a.player.is_none());
        assert!(h.ctx.text_edit_focused(), "typing goes on");
        press(&mut h, NONE, Key::Enter);
    }
    assert_eq!(texts(&mut h)[0], "we need money!!");
}

#[test]
fn the_left_arrow_goes_back_while_tapping() {
    let (mut h, _d, _v) = ready(8, TWO);
    app(&mut h).start_tap(false);
    app(&mut h).seek(5.0);
    h.run_steps(2);
    press(&mut h, NONE, Key::ArrowLeft);
    assert!((app(&mut h).t - 3.0).abs() < 0.3, "{}", app(&mut h).t);
    // A line that is being held is not timed by this.
    app(&mut h).tap_key(true);
    wait(&mut h, "the video plays", |a| a.player.is_some() && a.t > 3.2);
    app(&mut h).tap_key(true);
    press(&mut h, NONE, Key::ArrowLeft);
    assert!(app(&mut h).tap.as_ref().is_some_and(|t| t.pressed.is_none() && t.done == 0));
    assert!(app(&mut h).t < 2.5 && app(&mut h).player.is_some());
}

#[test]
fn shouting_is_bigger_and_can_be_taken_back() {
    let (mut h, _d, _v) = ready(5, TWO);
    chosen(&mut h, 0);
    app(&mut h).seek(1.5);
    h.run_steps(2);
    let before = app(&mut h).layout()[0].fs;
    press(&mut h, NONE, Key::H);
    let after = app(&mut h).layout()[0].fs;
    assert!((after / before - 1.35).abs() < 0.01, "{before} {after}");
    assert_eq!(app(&mut h).scope, Scope::Caption, "the slider is for this one now");
    app(&mut h).choose_all();
    h.run_steps(2);
    press(&mut h, NONE, Key::H);
    assert!(app(&mut h).doc.captions.iter().all(|c| c.scale == Some(1.35)));
    press(&mut h, NONE, Key::H);
    assert!(app(&mut h).doc.captions.iter().all(|c| c.scale.is_none()));
    // All of them have a slider too.
    let slider = h.get_all_by_label("Size").next().unwrap().rect();
    // The box with the number is at its right.
    click_at(&mut h, slider.right_center() - vec2(90.0, 0.0));
    let sizes: Vec<_> = app(&mut h).doc.captions.iter().map(|c| c.scale).collect();
    assert!(sizes[0].is_some_and(|s| s > 1.5) && sizes.iter().all(|s| *s == sizes[0]), "{sizes:?}");
}

#[test]
fn a_caption_is_split_at_the_text_cursor() {
    let (mut h, _d, _v) = ready(5, TWO);
    // Without typing it is the playhead, like S.
    chosen(&mut h, 1);
    app(&mut h).seek(3.4);
    h.run_steps(2);
    press(&mut h, CTRL, Key::B);
    assert_eq!(texts(&mut h), ["we need money", "no", "money", "not yet"]);
    app(&mut h).undo(false);
    for on_video in [false, true] {
        let id = chosen(&mut h, 0);
        if on_video {
            app(&mut h).edit_on_video(id, None);
        } else {
            app(&mut h).edit(id);
        }
        h.run_steps(3);
        press(&mut h, CTRL, Key::ArrowLeft);
        press(&mut h, CTRL, Key::B);
        assert_eq!(texts(&mut h)[..2], ["we need", "money"]);
        let s = spans(&mut h);
        assert_eq!((s[0].unwrap().0, s[1].unwrap().1), (1.0, 2.0));
        assert!(s[0].unwrap().1 == s[1].unwrap().0 && (1.2..1.8).contains(&s[1].unwrap().0), "{s:?}");
        h.run_steps(3);
        assert!(h.ctx.text_edit_focused(), "typing goes on in the second part");
        write(&mut h, "!");
        assert!(texts(&mut h)[1].contains('!'), "{:?}", texts(&mut h));
        press(&mut h, NONE, Key::Enter);
        // The words that were typed after it are a step of their own.
        for all in [&["we need", "money", "no money", "not yet"][..], &["we need money", "no money", "not yet"]] {
            app(&mut h).undo(false);
            h.run_steps(2);
            assert_eq!(texts(&mut h), all);
        }
    }
    // At the playhead, if somebody put it there.
    let id = chosen(&mut h, 0);
    app(&mut h).seek(1.7);
    app(&mut h).edit(id);
    h.run_steps(3);
    press(&mut h, CTRL, Key::ArrowLeft);
    press(&mut h, CTRL, Key::B);
    assert!((spans(&mut h)[1].unwrap().0 - 1.7).abs() < 0.001);
    // One without a time is only cut in two.
    app(&mut h).undo(false);
    h.run_steps(2);
    let id = chosen(&mut h, 2);
    app(&mut h).edit(id);
    h.run_steps(3);
    press(&mut h, CTRL, Key::B);
    assert_eq!(message(&mut h), "Put the cursor between two words to split there.");
    press(&mut h, CTRL, Key::ArrowLeft);
    press(&mut h, CTRL, Key::B);
    assert_eq!(texts(&mut h)[2..], ["not", "yet"]);
    assert_eq!(spans(&mut h)[2..], [None, None]);
}

#[test]
fn a_caption_that_was_heard_is_split_between_its_words() {
    // Hearing one leaves the playhead near its end. Nobody put it there.
    for how in ["while typing", "before typing", "as the next one"] {
        let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:02.00] Kai: we need money\n[00:03.00 - 00:04.00] Zach: no money here\n");
        let id = chosen(&mut h, if how == "as the next one" { 0 } else { 1 });
        if how != "before typing" {
            app(&mut h).edit(id);
            h.run_steps(3);
        }
        match how {
            "while typing" => press(&mut h, CTRL, Key::Space),
            "before typing" => press(&mut h, NONE, Key::R),
            _ => press(&mut h, CTRL, Key::Enter),
        }
        assert!(app(&mut h).player.is_some(), "{how}");
        wait(&mut h, "the end", |a| a.player.is_none());
        if how == "before typing" {
            press(&mut h, NONE, Key::Enter);
        }
        press(&mut h, NONE, Key::End);
        press(&mut h, CTRL, Key::ArrowLeft);
        press(&mut h, CTRL, Key::B);
        assert_eq!(texts(&mut h), ["we need money", "no money", "here"], "{how}");
        let cut = spans(&mut h)[2].unwrap().0;
        assert!((3.5..3.8).contains(&cut), "{how}: {cut}");
    }
}

#[test]
fn splitting_leaves_no_part_too_short_to_see() {
    for (to, parts) in [(1.2, 2), (1.1, 1), (1.02, 1)] {
        for put in [None, Some(to - 0.01)] {
            let script = format!("[00:01.00 - 00:0{to:.2}] Kai: we absolutely\n");
            let (mut h, _d, _v) = ready(5, &script);
            let id = chosen(&mut h, 0);
            if let Some(t) = put {
                app(&mut h).seek(t);
            }
            app(&mut h).edit(id);
            h.run_steps(3);
            press(&mut h, CTRL, Key::ArrowLeft);
            press(&mut h, CTRL, Key::B);
            let s = spans(&mut h);
            assert_eq!(s.len(), parts, "{to} {put:?}");
            assert!(s.iter().flatten().all(|(a, b)| b - a > 0.0499 || parts == 1), "{s:?}");
            if parts == 1 {
                assert_eq!(message(&mut h), "This caption is too short to split.");
            }
        }
    }
}

#[test]
fn what_phone_apps_cover_can_stay_in_view() {
    let (mut h, _d, _v) = ready(3, TWO);
    press(&mut h, NONE, Key::G);
    assert!(message(&mut h).contains("tall videos only") && !app(&mut h).settings.guide);
    let i = app(&mut h).info.as_mut().unwrap();
    (i.width, i.height) = (360, 640);
    press(&mut h, NONE, Key::G);
    assert!(app(&mut h).settings.guide);
    settle(&mut h);
    shot(&mut h, "71-guide");
    app(&mut h).tab = cue::app::Tab::Style;
    settle(&mut h);
    h.get_by_label("Show what phone apps cover").scroll_to_me();
    settle(&mut h);
    click(&mut h, "Show what phone apps cover");
    assert!(!app(&mut h).settings.guide);
}

#[test]
fn shortcuts_begin_with_a_few_and_all_can_be_found() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).drops = true;
    menu(&mut h, "Keyboard shortcuts");
    settle(&mut h);
    shot(&mut h, "72-shortcuts");
    h.get_by_label("Everything you can do with it");
    assert!(h.query_by_label("Skip this one").is_none());
    // Each tab is seen without scrolling, and the window keeps its size.
    let close = h.get_by_label("Close").rect();
    for (tab, last) in [
        ("Play", "Start or end of the video"),
        ("Words", "Previous or next one to fix"),
        ("Captions", "Choose none, or close"),
        ("Timing", "Stop"),
        ("Mouse", "Open a video or a transcript"),
        ("Other", "Fullscreen, this list"),
    ] {
        h.get_by_role_and_label(egui::accesskit::Role::RadioButton, tab).click();
        settle(&mut h);
        shot(&mut h, &format!("72-shortcuts-{tab}"));
        assert!(h.get_by_label(last).rect().bottom() < close.top() && h.get_by_label("Close").rect() == close, "{last}");
    }
    // All of them are searched, by what they do, by another word and by key.
    let mut find = |typed: &str| {
        app(&mut h).shortcuts.search = typed.into();
        h.run_steps(3);
        ["Split it at the playhead", "Join it with their next one", "Undo, redo", "Skip this one", "Zoom the timeline"].map(|l| h.query_by_label(l).is_some())
    };
    assert_eq!(find("spl"), [true, false, false, false, false]);
    assert_eq!(find("Merge"), [false, true, false, false, false]);
    assert_eq!(find("ctrl+z"), [false, false, true, false, false]);
    assert_eq!(find("tap skip"), [false, false, false, true, false]);
    assert_eq!(find("zoom"), [false, false, false, false, true]);
    assert_eq!(find("banana"), [false; 5]);
    h.get_by_label_contains("No shortcut has these words");
    app(&mut h).shortcuts.search.clear();
    h.run_steps(2);
    press(&mut h, NONE, Key::F1);
    assert_eq!(app(&mut h).dialog, None);
}

#[test]
fn the_shortcut_search_is_ready_to_type_in() {
    let (mut h, _d, _v) = ready(3, TWO);
    press(&mut h, NONE, Key::F1);
    h.run_steps(3);
    h.input_mut().events.push(egui::Event::Text("split".into()));
    h.run_steps(3);
    assert_eq!(app(&mut h).shortcuts.search, "split");
    settle(&mut h);
    shot(&mut h, "72-shortcuts-search");
    h.get_by_label("Split it at the text cursor");
    // Esc empties it, and then closes the window. A tab empties it as well.
    press(&mut h, NONE, Key::Escape);
    assert!(app(&mut h).shortcuts.search.is_empty() && app(&mut h).dialog == Some(Dialog::Shortcuts));
    h.run_steps(2);
    h.input_mut().events.push(egui::Event::Text("undo".into()));
    h.run_steps(3);
    click(&mut h, "Mouse");
    h.run_steps(2);
    assert!(app(&mut h).shortcuts.search.is_empty());
    h.get_by_label("Zoom the timeline");
    press(&mut h, NONE, Key::Escape);
    assert_eq!(app(&mut h).dialog, None);
    // The next time it begins with the few again, and one Esc is enough.
    press(&mut h, NONE, Key::F1);
    h.run_steps(3);
    h.get_by_label("Everything you can do with it");
    press(&mut h, NONE, Key::Escape);
    assert_eq!(app(&mut h).dialog, None);
}

/// Files cannot be dropped on a window on Wayland.
#[test]
fn dropping_a_file_is_offered_only_where_it_works() {
    for drops in [true, false] {
        let mut h = start();
        app(&mut h).drops = drops;
        h.run_steps(2);
        assert_eq!(h.query_by_label("or drop a video here").is_some(), drops);
        app(&mut h).dialog = Some(Dialog::Shortcuts);
        settle(&mut h);
        click(&mut h, "Mouse");
        h.run_steps(2);
        assert_eq!(h.query_by_label("Open a video or a transcript").is_some(), drops);
    }
}

#[test]
fn a_file_over_the_window_is_expected() {
    let mut h = start();
    h.input_mut().hovered_files.push(Default::default());
    h.step();
    shot(&mut h, "73-drop");
}
