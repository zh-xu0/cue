//! Cutting and copying captions, and pasting them at the playhead.
use super::fixes::ready;
use super::losses::{press, right_click, spans, texts};
use super::*;
use cue::app::Tab;
use eframe::egui::{Event, Modifiers, OutputCommand};

const TWO: &str = "[00:01.00 - 00:02.50] Kai: we need money\n[00:03.00 - 00:04.00] Zach: no money\n";

/// Returns what this puts on the clipboard for other programs.
fn words(h: &mut H, e: Event) -> Option<String> {
    h.event(e);
    h.step();
    let words = h.output().platform_output.commands.iter().find_map(|c| match c {
        OutputCommand::CopyText(t) => Some(t.clone()),
        _ => None,
    });
    h.run_steps(2);
    words
}
/// What the window hears when Ctrl+C is pressed.
fn copy(h: &mut H) -> Option<String> {
    words(h, Event::Copy)
}
fn let_go(h: &mut H, key: Key) {
    h.event(Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::COMMAND });
    h.run_steps(3);
}
/// Ctrl+V, and Ctrl+X below. This comes again and again while they are held, and
/// the letter itself is only heard when it is let go.
fn paste(h: &mut H, times: usize) {
    for _ in 0..times {
        h.event(Event::Paste("anything".into()));
        h.step();
    }
    let_go(h, Key::V);
}
fn cut(h: &mut H, times: usize) {
    for _ in 0..times {
        h.event(Event::Cut);
        h.step();
    }
    let_go(h, Key::X);
}
fn choose(h: &mut H, i: usize) -> u64 {
    let id = app_id(h, i);
    app(h).select_only(Some(id));
    h.run_steps(2);
    id
}
fn go(h: &mut H, t: f64) {
    app(h).seek(t);
    h.run_steps(2);
}
fn near(a: Option<(f64, f64)>, b: (f64, f64)) -> bool {
    a.is_some_and(|a| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6)
}

#[test]
fn a_copy_begins_at_the_playhead_and_looks_the_same() {
    let (mut h, _d, _v) = ready(12, TWO);
    let id = choose(&mut h, 0);
    let c = app(&mut h).caption_mut(id).unwrap();
    (c.pos, c.scale, c.check) = (Some([0.3, 0.4]), Some(1.5), true);
    h.run_steps(3);
    assert_eq!(copy(&mut h).as_deref(), Some("we need money"));
    assert_eq!(app(&mut h).message(), "Copied \"we need money\". Ctrl+V puts it at the playhead.");
    let before = app(&mut h).doc.clone();
    go(&mut h, 6.0);
    paste(&mut h, 1);
    let new = app(&mut h).doc.captions[2].clone();
    assert_eq!((new.text.as_str(), new.speaker, new.pos, new.scale), ("we need money", 0, Some([0.3, 0.4]), Some(1.5)));
    assert_eq!((new.span(), new.check), (Some((6.0, 7.5)), false));
    assert_eq!((app(&mut h).chosen(), app(&mut h).t), (vec![new.id], 6.0));
    assert_eq!(app(&mut h).layout().iter().find(|p| p.start == 6.0).map(|p| p.lines.clone()), Some(vec!["we need money".into()]));
    settle(&mut h);
    shot(&mut h, "80-pasted");
    // The list stays in the order in which they are said.
    go(&mut h, 2.6);
    paste(&mut h, 1);
    assert_eq!(texts(&mut h), ["we need money", "we need money", "no money", "we need money"]);
    // Each one is a step to undo, and the playhead stays for another try.
    app(&mut h).undo(false);
    h.run_steps(3);
    assert_eq!((texts(&mut h).len(), app(&mut h).t), (3, 2.6));
    app(&mut h).undo(false);
    assert_eq!(app(&mut h).doc, before);
}

#[test]
fn a_caption_that_is_cut_moves_to_the_playhead() {
    let (mut h, _d, _v) = ready(12, TWO);
    let id = choose(&mut h, 0);
    let c = app(&mut h).caption_mut(id).unwrap();
    (c.pos, c.scale) = (Some([0.3, 0.4]), Some(1.5));
    h.run_steps(3);
    let before = app(&mut h).doc.clone();
    // The playhead may be on another one already: the selected one is meant.
    go(&mut h, 3.5);
    // However long the keys are held, the next one stays.
    cut(&mut h, 12);
    assert_eq!((texts(&mut h), app(&mut h).t), (vec!["no money".into()], 3.5));
    assert_eq!(app(&mut h).message(), "Cut \"we need money\". Ctrl+V puts it at the playhead.");
    paste(&mut h, 1);
    let new = app(&mut h).doc.captions[1].clone();
    assert_eq!((new.text.as_str(), new.speaker, new.pos, new.scale), ("we need money", 0, Some([0.3, 0.4]), Some(1.5)));
    assert_eq!((new.span(), app(&mut h).chosen()), (Some((3.5, 5.0)), vec![new.id]));
    // Two steps to undo.
    app(&mut h).undo(false);
    assert_eq!(texts(&mut h), ["no money"]);
    app(&mut h).undo(false);
    assert_eq!(app(&mut h).doc, before);
    // It is shown where it came back. The V may come before the X is let go.
    h.run_steps(3);
    assert!((1.0..2.5).contains(&app(&mut h).t));
    choose(&mut h, 0);
    go(&mut h, 6.0);
    assert_eq!(words(&mut h, Event::Cut).as_deref(), Some("we need money"));
    h.event(Event::Paste("anything".into()));
    h.step();
    let_go(&mut h, Key::X);
    let_go(&mut h, Key::V);
    assert_eq!((texts(&mut h).len(), app(&mut h).doc.captions[1].span()), (2, Some((6.0, 7.5))));
}

#[test]
fn several_can_be_cut() {
    let (mut h, _d, _v) = ready(12, TWO);
    app(&mut h).choose_all();
    h.run_steps(2);
    cut(&mut h, 3);
    assert_eq!((texts(&mut h).len(), app(&mut h).doc.speakers.len()), (0, 2));
    assert_eq!(app(&mut h).message(), "Cut 2 captions. Ctrl+V puts them at the playhead.");
    // Nothing is left, so this takes nothing away and forgets nothing.
    cut(&mut h, 1);
    go(&mut h, 5.0);
    paste(&mut h, 1);
    let (all, who) = (spans(&mut h), app(&mut h).doc.captions.iter().map(|c| c.speaker).collect::<Vec<_>>());
    assert!(near(all[0], (5.0, 6.5)) && near(all[1], (7.0, 8.0)) && who == [0, 1], "{all:?} {who:?}");
}

#[test]
fn several_keep_their_distances() {
    let (mut h, _d, _v) = ready(12, TWO);
    press(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(copy(&mut h).as_deref(), Some("we need money\nno money"));
    assert_eq!(app(&mut h).message(), "Copied 2 captions. Ctrl+V puts them at the playhead.");
    go(&mut h, 5.0);
    paste(&mut h, 1);
    let all = spans(&mut h);
    assert!(near(all[2], (5.0, 6.5)) && near(all[3], (7.0, 8.0)), "{all:?}");
    assert_eq!(app(&mut h).chosen(), [app_id(&mut h, 2), app_id(&mut h, 3)]);
    assert_eq!(app(&mut h).doc.captions[3].speaker, 1);
    // Close to the end of the video all of them are still seen.
    app(&mut h).undo(false);
    go(&mut h, 11.0);
    paste(&mut h, 1);
    let all = spans(&mut h);
    assert!(near(all[2], (9.7, 11.2)) && near(all[3], (11.7, 12.0)), "{all:?}");
    assert!(app(&mut h).message().starts_with("They begin before the playhead"));
}

#[test]
fn one_at_the_very_end_can_be_seen() {
    let (mut h, _d, _v) = ready(6, TWO);
    choose(&mut h, 0);
    copy(&mut h);
    for (t, want) in [(5.0, (5.0, 6.0)), (6.0, (5.7, 6.0))] {
        go(&mut h, t);
        paste(&mut h, 1);
        let new = app(&mut h).selected.unwrap();
        let span = app(&mut h).caption(new).unwrap().span();
        assert!(near(span, want), "{span:?}");
        app(&mut h).undo(false);
    }
}

#[test]
fn captions_without_a_time_get_one() {
    let (mut h, _d, _v) = ready(12, "Kai: we need money\nZach: no money\n");
    app(&mut h).choose_all();
    copy(&mut h);
    go(&mut h, 4.0);
    paste(&mut h, 1);
    let new: Vec<_> = spans(&mut h).into_iter().flatten().collect();
    assert_eq!((texts(&mut h).len(), new.len()), (4, 2));
    assert!(new[0].0 == 4.0 && new[0].1 > 4.5 && new[1].0 == new[0].1 && new[1].1 > new[1].0 + 0.5, "{new:?}");
}

#[test]
fn holding_the_keys_pastes_once() {
    for playing in [false, true] {
        let (mut h, _d, _v) = ready(12, TWO);
        choose(&mut h, 0);
        copy(&mut h);
        go(&mut h, 5.0);
        if playing {
            app(&mut h).play();
            wait(&mut h, "it plays", |a| a.t > 5.2);
        }
        paste(&mut h, 12);
        assert_eq!((texts(&mut h).len(), app(&mut h).player.is_some()), (3, playing));
        // Pressing them again is another one.
        paste(&mut h, 12);
        assert_eq!(texts(&mut h).len(), 4);
        // They were let go in another window.
        h.event(Event::Paste("anything".into()));
        h.step();
        h.input_mut().focused = false;
        h.run_steps(2);
        h.input_mut().focused = true;
        paste(&mut h, 1);
        assert_eq!(texts(&mut h).len(), 6);
    }
}

#[test]
fn the_keys_say_why_they_do_nothing() {
    let (mut h, _d, _v) = ready(6, TWO);
    app(&mut h).select_only(None);
    paste(&mut h, 1);
    assert_eq!(app(&mut h).message(), "Nothing is copied yet. Select a caption and press Ctrl+C.");
    for e in [Event::Copy, Event::Cut] {
        assert_eq!(words(&mut h, e), None);
        assert_eq!(app(&mut h).message(), "Select a caption first.");
    }
    assert_eq!(texts(&mut h).len(), 2);
    // CUE would never hear of Ctrl+V with nothing on the clipboard.
    choose(&mut h, 1);
    app(&mut h).doc.captions[1].text = String::new();
    h.run_steps(2);
    assert_eq!(copy(&mut h).as_deref(), Some(" "));
    assert_eq!(app(&mut h).message(), "Copied an empty caption. Ctrl+V puts it at the playhead.");
}

#[test]
fn letters_are_copied_while_somebody_types() {
    let (mut h, _d, _v) = ready(6, TWO);
    let id = choose(&mut h, 0);
    copy(&mut h);
    app(&mut h).edit(id);
    h.run_steps(3);
    press(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(copy(&mut h).as_deref(), Some("we need money"));
    press(&mut h, Modifiers::NONE, Key::End);
    h.event(Event::Paste(" now".into()));
    h.run_steps(3);
    assert_eq!(texts(&mut h), ["we need money now", "no money"]);
    // This cuts the letters, and not the caption.
    press(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(words(&mut h, Event::Cut).as_deref(), Some("we need money now"));
    assert_eq!(texts(&mut h), ["", "no money"]);
}

#[test]
fn a_copy_belongs_to_the_same_person_under_any_name() {
    for e in [Event::Copy, Event::Cut] {
        let (mut h, _d, _v) = ready(12, TWO);
        choose(&mut h, 0);
        words(&mut h, e);
        app(&mut h).doc.speakers[0].name = "Kaillion".into();
        h.run_steps(3);
        go(&mut h, 5.0);
        paste(&mut h, 1);
        let a = app(&mut h);
        assert_eq!((a.doc.speakers.len(), a.doc.captions.last().unwrap().speaker), (2, 0));
    }
}

#[test]
fn a_copy_can_go_to_another_video() {
    let (mut h, d, _v) = ready(12, TWO);
    let kai = &mut app(&mut h).doc.speakers[0];
    (kai.color, kai.scale) = ([1, 2, 3], Some(1.2));
    h.run_steps(3);
    choose(&mut h, 0);
    copy(&mut h);
    let other = clip(d.path(), "other.mp4", "640x360", 6);
    app(&mut h).open_video(&other);
    app(&mut h).parsed = cue::transcript::parse("[00:01.00 - 00:02.00] Mia: hello\n");
    app(&mut h).use_draft();
    app(&mut h).dialog = None;
    h.run_steps(4);
    go(&mut h, 3.0);
    // Twice, but the person comes along only once.
    for n in [2, 3] {
        paste(&mut h, 1);
        let doc = app(&mut h).doc.clone();
        assert_eq!((doc.captions.len(), doc.speakers.len()), (n, 2));
        let (new, who) = (&doc.captions[n - 1], &doc.speakers[1]);
        assert_eq!((new.speaker, new.span()), (1, Some((3.0, 4.5))));
        assert_eq!((who.name.as_str(), who.color, who.scale), ("Kai", [1, 2, 3], Some(1.2)));
    }
}

#[test]
fn the_menu_copies_too() {
    let (mut h, _d, _v) = ready(12, TWO);
    settle(&mut h);
    let row = |h: &mut H, i: usize| app(h).rows[i].1.center();
    let at = row(&mut h, 1);
    right_click(&mut h, at);
    settle(&mut h);
    shot(&mut h, "81-menu");
    // There is nothing to paste yet.
    click(&mut h, "Paste at the playhead");
    assert_eq!(texts(&mut h).len(), 2);
    right_click(&mut h, at);
    click(&mut h, "Copy");
    go(&mut h, 6.0);
    let at = row(&mut h, 0);
    right_click(&mut h, at);
    click(&mut h, "Paste at the playhead");
    assert_eq!(texts(&mut h), ["we need money", "no money", "no money"]);
    app(&mut h).choose_all();
    h.run_steps(2);
    let at = row(&mut h, 0);
    right_click(&mut h, at);
    click(&mut h, "Copy 3 captions");
    assert_eq!(app(&mut h).message(), "Copied 3 captions. Ctrl+V puts them at the playhead.");
    right_click(&mut h, at);
    click(&mut h, "Cut 3 captions");
    assert!(texts(&mut h).is_empty());
}

/// Also with many people in the smallest window.
#[test]
fn the_whole_menu_fits_a_low_window() {
    let script: String = (0..9).map(|i| format!("[00:0{i}.00 - 00:0{i}.90] Friend {i}: hello\n")).collect();
    let (mut h, _d, _v) = ready(12, &script);
    h.set_size(vec2(960.0, 480.0));
    app(&mut h).tab = Tab::Style;
    settle(&mut h);
    let at = app(&mut h).rows[0].1.center();
    right_click(&mut h, at);
    settle(&mut h);
    shot(&mut h, "82-menu-low");
    for line in ["Give to Friend 0", "Cut", "Copy", "Paste at the playhead", "Delete"] {
        let r = h.get_by_label(line).rect();
        assert!(r.top() >= 0.0 && r.bottom() <= 480.0, "{line} is at {r:?}");
    }
}
