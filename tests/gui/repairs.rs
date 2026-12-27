//! What the big check before version 1.2.0 found, so that it stays repaired.
use super::fixes::ready;
use super::*;
use cue::app::{Ask, Tab, Then};
use cue::model::{self, Doc};
use cue::transcript;
use eframe::egui::Modifiers;

const FOUR: &str = "[00:01.00 - 00:01.60] Kai: we need money\n[00:01.80 - 00:02.40] Zach: no money\n\
    [00:02.60 - 00:03.20] Kai: give it\n[00:03.40 - 00:04.00] Josh: monkey\n";

fn texts(h: &mut H) -> Vec<String> {
    app(h).doc.captions.iter().map(|c| c.text.clone()).collect()
}
fn names(h: &mut H) -> Vec<String> {
    app(h).doc.speakers.iter().map(|s| s.name.clone()).collect()
}
fn span(h: &mut H, i: usize) -> (f64, f64) {
    app(h).doc.captions[i].span().unwrap()
}
fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.0015 && (a.1 - b.1).abs() < 0.0015
}
/// Changes the transcript as somebody would who types in its window.
fn rewrite(h: &mut H, change: impl Fn(String) -> String) {
    app(h).open_script();
    let s = change(app(h).draft.clone());
    app(h).draft = s;
    app(h).read_draft();
    app(h).use_draft();
    app(h).dialog = None;
    h.run_steps(3);
}
fn press(h: &mut H, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}
fn type_over(h: &mut H, text: &str) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.event(egui::Event::Text(text.into()));
    h.run_steps(2);
}
fn right_click(h: &mut H, at: Pos2) {
    h.hover_at(at);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
}

// ---- the transcript window

#[test]
fn a_new_end_time_counts() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).doc.captions[0].pos = Some([0.3, 0.3]);
    rewrite(&mut h, |s| s.replace("00:01.600", "00:01.750"));
    assert!(near(span(&mut h, 0), (1.0, 1.75)));
    assert_eq!(app(&mut h).doc.captions[0].pos, Some([0.3, 0.3]), "it stays where it was put");
    rewrite(&mut h, |s| s.replace("00:01.000", "00:00.500"));
    assert!(near(span(&mut h, 0), (0.5, 1.75)));
    assert_eq!(app(&mut h).doc.captions[0].pos, Some([0.3, 0.3]));
    // The same words again without the ends: those set by hand are kept.
    rewrite(&mut h, |s| s.replace(" - 00:01.750", ""));
    assert!(near(span(&mut h, 0), (0.5, 1.75)));
}

#[test]
fn a_repeated_line_takes_nothing_from_the_others() {
    let (mut h, _d, _v) = ready(6, "Kai: a\nKai: b\nKai: c\nKai: yeah\n");
    for c in &mut app(&mut h).doc.captions {
        c.pos = Some([0.3, 0.3]);
    }
    h.run_steps(3);
    rewrite(&mut h, |s| format!("Kai: yeah\n{s}"));
    let placed: Vec<bool> = app(&mut h).doc.captions.iter().map(|c| c.pos.is_some()).collect();
    assert_eq!(placed, [false, true, true, true, true]);
}

#[test]
fn names_and_empty_captions_survive_a_small_change() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let a = app(&mut h);
    for (s, n) in a.doc.speakers.iter_mut().zip(["_Kai_", "The guy: with the hat", "Josh"]) {
        s.name = n.into();
    }
    a.doc.captions[1].text = String::new();
    a.add_person();
    h.run_steps(3);
    let before = names(&mut h);
    rewrite(&mut h, |s| s.replace("give it", "give it now"));
    assert_eq!(texts(&mut h), ["we need money", "", "give it now", "monkey"]);
    assert_eq!(names(&mut h), before);
}

#[test]
fn typed_changes_are_not_thrown_away_unasked() {
    let (mut h, _d, _v) = ready(6, FOUR);
    click(&mut h, "Transcript");
    settle(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(app(&mut h).dialog, None, "nothing was typed, so Esc closes it");
    click(&mut h, "Transcript");
    settle(&mut h);
    h.get_by_role_and_label(egui::accesskit::Role::MultilineTextInput, "Transcript").click();
    h.run_steps(3);
    h.event(egui::Event::Text("Kai: more\n".into()));
    h.run_steps(3);
    let typed = app(&mut h).draft.clone();
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!((app(&mut h).dialog, app(&mut h).ask.is_none()), (Some(Dialog::Transcript), true), "Esc first leaves the box");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(app(&mut h).ask, Some(Ask::Script(Then::Nothing)));
    shot(&mut h, "repairs-throw-away");
    click(&mut h, "Go back");
    assert_eq!((app(&mut h).dialog, app(&mut h).draft.clone()), (Some(Dialog::Transcript), typed));
    settle(&mut h);
    click(&mut h, "Cancel");
    click(&mut h, "Throw them away");
    assert_eq!((app(&mut h).dialog, app(&mut h).ask.is_none()), (None, true));
    assert_eq!(texts(&mut h).len(), 4);
}

#[test]
fn a_very_long_transcript_is_replaced_at_once() {
    let (mut h, _d, _v) = ready(6, FOUR);
    for word in ["first", "second"] {
        let s: String = (0..4000).map(|i| format!("[{}:{:02}.00 - {}:{:02}.90] Kai: {word} {i}\n", i / 60, i % 60, i / 60, i % 60)).collect();
        app(&mut h).draft = s;
        app(&mut h).read_draft();
        let clock = Instant::now();
        app(&mut h).use_draft();
        assert!(clock.elapsed() < Duration::from_millis(900), "{:?}", clock.elapsed());
    }
}

// ---- selecting

#[test]
fn an_empty_click_clears_the_whole_selection() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select(1, true);
    settle(&mut h);
    press(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(app(&mut h).chosen().len(), 4);
    let at = on_video(&mut h, 0.1, 0.1);
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(3);
    app(&mut h).seek(0.7);
    h.key_press(Key::Space);
    wait(&mut h, "the first caption", |a| a.selected.is_some());
    assert_eq!(app(&mut h).chosen().len(), 1);
    h.key_press(Key::Space);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(texts(&mut h).len(), 3);
    // The same for the button that shows the first one without a time.
    app(&mut h).doc.captions[2].start = None;
    app(&mut h).choose_all();
    app(&mut h).dialog = Some(Dialog::Timing);
    settle(&mut h);
    click(&mut h, "Show me the first one");
    assert_eq!(app(&mut h).chosen().len(), 1);
}

#[test]
fn a_short_caption_is_shown_when_it_is_chosen() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:01.40] Kai: short\n");
    app(&mut h).doc.style.effects[0].pace = 600.0;
    app(&mut h).select(1, true);
    assert!((1.0..1.4).contains(&app(&mut h).t));
}

#[test]
fn unfinished_captions_are_found() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let a = app(&mut h);
    a.doc.captions[1].check = true;
    a.doc.captions[2].text = " ".into();
    (a.doc.captions[3].start, a.doc.captions[3].end) = (None, None);
    a.select_only(Some(1));
    h.run_steps(3);
    settle(&mut h);
    shot(&mut h, "repairs-to-fix");
    click(&mut h, "3 to fix");
    assert_eq!(app(&mut h).selected, Some(2));
    h.get_by_label("CUE was not sure about this time.");
    shot(&mut h, "repairs-check");
    click(&mut h, "Looks right");
    assert!(!app(&mut h).doc.captions[1].check);
    for want in [3, 4, 3] {
        press(&mut h, Modifiers::COMMAND, Key::ArrowDown);
        assert_eq!(app(&mut h).selected, Some(want));
    }
    press(&mut h, Modifiers::COMMAND, Key::ArrowUp);
    assert_eq!(app(&mut h).selected, Some(4));
}

// ---- keys

#[test]
fn control_enter_goes_on_to_the_next_caption() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).edit(1);
    h.run_steps(4);
    type_over(&mut h, "one");
    press(&mut h, Modifiers::COMMAND, Key::Enter);
    h.run_steps(3);
    assert_eq!(app(&mut h).selected, Some(2));
    assert!(h.ctx.text_edit_focused() && app(&mut h).player.is_some(), "it can be heard while it is typed");
    type_over(&mut h, "two");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(texts(&mut h), ["one", "two", "give it", "monkey"]);
    app(&mut h).undo(false);
    assert_eq!(texts(&mut h)[..2], ["one", "no money"], "each caption is a step of its own");
}

#[test]
fn alt_and_the_arrows_move_captions_by_frames() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select(1, true);
    press(&mut h, Modifiers::COMMAND, Key::A);
    // Alt stays down between the presses.
    let alt = |h: &mut H, m: Modifiers, k: Key| {
        for pressed in [true, false] {
            h.event(egui::Event::ModifiersChanged(m));
            h.event(egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: m });
            h.step();
        }
    };
    alt(&mut h, Modifiers::ALT, Key::ArrowRight);
    alt(&mut h, Modifiers::ALT, Key::ArrowRight);
    alt(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::ArrowLeft);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(3);
    let by = -8.0 / 30.0;
    assert!(near(span(&mut h, 0), (1.0 + by, 1.6 + by)) && near(span(&mut h, 3), (3.4 + by, 4.0 + by)));
    app(&mut h).undo(false);
    assert!(near(span(&mut h, 0), (1.0, 1.6)), "one step to undo");
    // Never past the start.
    for _ in 0..5 {
        app(&mut h).choose_all();
        app(&mut h).nudge(-10.0);
    }
    assert!(near(span(&mut h, 0), (0.0, 0.6)) && near(span(&mut h, 3), (2.4, 3.0)));
}

#[test]
fn shift_i_and_o_go_to_the_ends() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select_only(Some(3));
    h.run_steps(2);
    for (k, t) in [(Key::I, 2.6), (Key::O, 3.2)] {
        press(&mut h, Modifiers::SHIFT, k);
        assert!((app(&mut h).t - t).abs() < 0.002);
    }
    assert!(near(span(&mut h, 2), (2.6, 3.2)), "nothing was moved");
}

#[test]
fn f3_goes_through_what_was_found() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select_only(None);
    press(&mut h, Modifiers::COMMAND, Key::F);
    h.event(egui::Event::Text("money".into()));
    h.run_steps(3);
    for (m, want) in [(Modifiers::NONE, 1), (Modifiers::NONE, 2), (Modifiers::NONE, 1), (Modifiers::SHIFT, 2), (Modifiers::SHIFT, 1)] {
        press(&mut h, m, Key::F3);
        assert_eq!(app(&mut h).selected, Some(want));
    }
    app(&mut h).find.as_mut().unwrap().with = "cash".into();
    h.run_steps(2);
    click(&mut h, "Replace all");
    h.get_by_label("2 changes made");
}

#[test]
fn number_keys_work_on_every_keyboard() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select_only(Some(1));
    // A French keyboard has a quotation mark where others have the 3.
    let key = |pressed| egui::Event::Key { key: Key::Quote, physical_key: Some(Key::Num3), pressed, repeat: false, modifiers: Modifiers::NONE };
    h.event(key(true));
    h.event(key(false));
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions[0].speaker, 2);
}

#[test]
fn tab_and_space_press_buttons() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select_only(Some(1));
    h.run_steps(2);
    let play = h.get_by_label("Play");
    play.focus();
    h.run_steps(2);
    // Reached without Tab, Space plays the video, whatever has the focus.
    let undo = h.get_by_label("Transcript");
    undo.focus();
    h.run_steps(2);
    h.key_press(Key::Space);
    h.run_steps(3);
    assert!(app(&mut h).player.is_some() && app(&mut h).dialog.is_none());
    h.key_press(Key::Space);
    h.run_steps(3);
    // With Tab the button gets it.
    h.key_press(Key::Tab);
    h.run_steps(2);
    h.get_by_label("Transcript").focus();
    h.run_steps(2);
    h.key_press(Key::Space);
    h.run_steps(3);
    assert!(app(&mut h).player.is_none());
    assert_eq!(app(&mut h).dialog, Some(Dialog::Transcript));
}

#[test]
fn keys_that_cannot_act_say_why() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select_only(None);
    app(&mut h).seek(5.0);
    h.run_steps(2);
    for (k, why) in [
        (Key::I, "Choose a caption"),
        (Key::L, "Choose a caption"),
        (Key::Delete, "Choose a caption"),
        (Key::S, "Put the playhead"),
        (Key::M, "Choose a caption"),
    ] {
        app(&mut h).say("");
        press(&mut h, Modifiers::NONE, k);
        let said = app(&mut h).message();
        assert!(said.starts_with(why), "{k:?}: {said}");
    }
    app(&mut h).select_only(Some(1));
    press(&mut h, Modifiers::NONE, Key::Num7);
    assert_eq!(app(&mut h).message(), "There is no person number 7 yet. You can add people in the People tab.");
    assert_eq!(texts(&mut h).len(), 4);
}

// ---- moving things

#[test]
fn escape_puts_a_dragged_block_back() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).doc.captions[1].check = true;
    h.run_steps(3);
    let r = app(&mut h).timeline.block(2).unwrap();
    let a = r.center();
    h.hover_at(a);
    h.step();
    h.drag_at(a);
    h.step();
    for i in 1..=5 {
        h.hover_at(a + vec2(20.0 * i as f32, 0.0));
        h.step();
    }
    assert!(span(&mut h, 1).0 > 1.9);
    h.key_press(Key::Escape);
    h.step();
    h.hover_at(a + vec2(160.0, 0.0));
    h.step();
    h.drop_at(a + vec2(160.0, 0.0));
    h.run_steps(3);
    assert!(near(span(&mut h, 1), (1.8, 2.4)) && app(&mut h).doc.captions[1].check);
    // The next drag works again.
    drag(&mut h, a, a + vec2(60.0, 0.0));
    assert!(span(&mut h, 1).0 > 1.9);
}

#[test]
fn a_group_moves_together_on_the_video() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:02.00] Kai: up\n[00:03.00 - 00:04.00] Zach: down\n[00:04.50 - 00:05.00] Zach: stays\n");
    app(&mut h).doc.captions[0].pos = Some([0.4, 0.3]);
    app(&mut h).doc.captions[1].pos = Some([0.5, 0.7]);
    app(&mut h).select(1, true);
    app(&mut h).choose(2, Modifiers::COMMAND);
    app(&mut h).seek(1.5);
    settle(&mut h);
    let (a, b) = (on_video(&mut h, 0.4, 0.3), on_video(&mut h, 0.3, 0.4));
    // Even if one caption alone would move everyone.
    app(&mut h).scope = cue::app::Scope::All;
    let shared = app(&mut h).doc.style.pos;
    drag(&mut h, a, b);
    let pos = |h: &mut H, i: usize| app(h).doc.captions[i].pos.unwrap();
    let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.02 && (a[1] - b[1]).abs() < 0.02;
    let (one, two) = (pos(&mut h, 0), pos(&mut h, 1));
    assert!(close(one, [0.3, 0.4]) && close(two, [0.4, 0.8]), "{one:?} {two:?}");
    assert_eq!((app(&mut h).doc.captions[2].pos, app(&mut h).doc.style.pos), (None, shared));
    assert_eq!(app(&mut h).chosen().len(), 2);
}

#[test]
fn the_list_stays_in_time_order() {
    let (mut h, _d, _v) = ready(8, FOUR);
    let a = app(&mut h).timeline.block(1).unwrap().center();
    drag(&mut h, a, a + vec2(800.0, 0.0));
    assert_eq!(texts(&mut h), ["no money", "give it", "monkey", "we need money"]);
    assert_eq!(app(&mut h).selected, Some(1));
    app(&mut h).undo(false);
    assert_eq!(texts(&mut h)[0], "we need money", "one step to undo");
}

#[test]
fn a_start_typed_after_the_end_moves_the_caption() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select(1, true);
    app(&mut h).doc.captions[0].check = true;
    h.run_steps(4);
    let set = |h: &mut H, which: &str, to: &str| {
        h.get_by_label(which).click();
        h.run_steps(3);
        type_over(h, to);
        h.key_press(Key::Enter);
        h.run_steps(4);
    };
    set(&mut h, "Start time", "3");
    let i = app(&mut h).doc.captions.iter().position(|c| c.id == 1).unwrap();
    assert!(near(span(&mut h, i), (3.0, 3.6)), "{:?}", span(&mut h, i));
    assert!(!app(&mut h).doc.captions[i].check);
    set(&mut h, "End time", "1");
    assert!(near(span(&mut h, 0), (0.4, 1.0)), "{:?}", span(&mut h, 0));
    set(&mut h, "Start time", "0.7");
    assert!(near(span(&mut h, 0), (0.7, 1.0)), "an ordinary change moves one end only");
    set(&mut h, "Start time", "nan");
    assert!(near(span(&mut h, 0), (0.7, 1.0)));
}

#[test]
fn splitting_keeps_lines_and_knows_other_scripts() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let a = app(&mut h);
    a.doc.captions[0].text = "one two\nthree four".into();
    a.select_only(Some(1));
    a.seek(1.5);
    a.split();
    assert_eq!(texts(&mut h)[..2], ["one two\nthree", "four"]);
    let a = app(&mut h);
    a.doc.captions[2].text = "word".into();
    a.select_only(Some(2));
    a.seek(2.0);
    a.split();
    assert_eq!(a.message(), "A single word cannot be split");
    let a = app(&mut h);
    a.doc.captions[0].text = "\u{4f60}\u{597d}".into();
    a.doc.captions[1].text = "\u{4e16}\u{754c}".into();
    a.select_only(Some(1));
    a.merge();
    assert_eq!(texts(&mut h)[0], "\u{4f60}\u{597d}\u{4e16}\u{754c}");
}

// ---- the menu of a caption

#[test]
fn a_right_click_shows_what_can_be_done() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).select(3, true);
    settle(&mut h);
    let row = app(&mut h).rows.iter().find(|r| r.0 == 2).unwrap().1.center();
    right_click(&mut h, row);
    assert_eq!(app(&mut h).selected, Some(2));
    settle(&mut h);
    shot(&mut h, "repairs-menu");
    click(&mut h, "Give to Josh");
    assert_eq!((app(&mut h).doc.captions[1].speaker, app(&mut h).selected), (2, Some(2)));
    assert!(h.query_by_label("Give to Josh").is_none(), "it closes");
    // On the timeline, for a whole group.
    press(&mut h, Modifiers::COMMAND, Key::A);
    let block = app(&mut h).timeline.block(1).unwrap().center();
    right_click(&mut h, block);
    settle(&mut h);
    shot(&mut h, "repairs-menu-group");
    click(&mut h, "Delete 4 captions");
    assert!(texts(&mut h).is_empty());
    app(&mut h).undo(false);
    // On the video.
    app(&mut h).select(1, true);
    settle(&mut h);
    let placed = app(&mut h).layout();
    let at = on_video(&mut h, placed[0].x / 640.0, placed[0].y / 360.0);
    right_click(&mut h, at);
    click(&mut h, "Type in it");
    h.run_steps(3);
    assert!(h.ctx.text_edit_focused());
}

// ---- people

#[test]
fn a_name_is_finished_wherever_the_click_goes() {
    for (to, typed, want) in
        [("Style", "Kai", vec!["Kai", "Josh"]), ("Choose all of Josh", "Kai", vec!["Kai", "Josh"]), ("Style", " ", vec!["Kai", "Zach", "Josh"])]
    {
        let (mut h, _d, _v) = ready(6, FOUR);
        click(&mut h, "People");
        settle(&mut h);
        h.get_all_by_label_contains("Name of person").nth(1).unwrap().click();
        h.run_steps(3);
        type_over(&mut h, typed);
        click(&mut h, to);
        settle(&mut h);
        assert_eq!(names(&mut h), want, "{to}");
    }
}

#[test]
fn tapping_forgets_a_person_who_was_undone() {
    let (mut h, _d, _v) = ready(6, "Kai: a\nZach: b\n");
    app(&mut h).add_person();
    h.run_steps(3);
    app(&mut h).tap_who = Some(2);
    app(&mut h).undo(false);
    app(&mut h).start_tap(false);
    assert_eq!(app(&mut h).tap.as_ref().unwrap().queue.len(), 2);
}

#[test]
fn tapping_is_one_step_to_undo() {
    let (mut h, _d, _v) = ready(6, "Kai: a\nKai: b\nKai: c\n");
    app(&mut h).start_tap(false);
    h.run_steps(3);
    app(&mut h).play();
    for _ in 0..3 {
        for down in [true, false] {
            app(&mut h).tap_key(down);
            h.run_steps(3);
        }
    }
    assert!(app(&mut h).tap.is_none() && app(&mut h).doc.untimed() == 0);
    app(&mut h).undo(false);
    assert_eq!(app(&mut h).doc.untimed(), 3);
}

// ---- files

#[test]
fn a_look_that_was_undone_is_not_remembered() {
    let (mut h, d, _v) = ready(6, FOUR);
    let before = app(&mut h).doc.style.size;
    app(&mut h).doc.style.size = 0.25;
    h.run_steps(3);
    app(&mut h).undo(false);
    let other = clip(d.path(), "v2.mp4", "640x360", 2);
    app(&mut h).open_video(&other);
    assert_eq!(app(&mut h).doc.style.size, before);
}

/// One that no older version can read at all. For all others see `voices.rs`.
#[test]
fn a_project_from_a_newer_cue_is_left_alone() {
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "640x360", 2);
    let p = model::project_path(&video);
    let mut d = Doc::default();
    transcript::apply(&transcript::parse(FOUR), &mut d);
    model::save(&d, None, &p).unwrap();
    let newer = std::fs::read_to_string(&p).unwrap().replace("\"version\": 1", "\"version\": 4");
    std::fs::write(&p, &newer).unwrap();
    let mut h = start();
    app(&mut h).open_video(&video);
    h.run_steps(3);
    assert!(app(&mut h).error.as_ref().unwrap().contains("Update CUE") && app(&mut h).info.is_none());
    app(&mut h).shut_down();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), newer);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn a_project_damaged_meanwhile_does_not_stop_the_saving() {
    let (mut h, dir, video) = ready(6, FOUR);
    let p = model::project_path(&video);
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&p, "{ half").unwrap();
    app(&mut h).doc.captions[0].text = "my work".into();
    wait(&mut h, "the save", |_| model::load(&p).is_ok_and(|d| d.captions[0].text == "my work"));
    assert_eq!((app(&mut h).unsaved.clone(), app(&mut h).ask.is_none()), (None, true));
    assert_eq!(std::fs::read_to_string(dir.path().join("v.mp4.cue.json.bak")).unwrap(), "{ half");
}

#[test]
fn another_date_is_not_another_version() {
    let (mut h, _dir, video) = ready(6, FOUR);
    for (i, c) in app(&mut h).doc.captions.iter_mut().enumerate() {
        let t = i as f64 * 1001.0 / 30000.0 + 0.0123456789;
        (c.start, c.end) = (Some(t), Some(t + 1.0 / 3.0));
    }
    h.run_steps(3);
    let p = model::project_path(&video);
    std::thread::sleep(Duration::from_millis(20));
    let same = std::fs::read(&p).unwrap();
    std::fs::write(&p, same).unwrap();
    app(&mut h).doc.captions[0].text = "edit".into();
    h.run_steps(3);
    assert!(app(&mut h).ask.is_none());
}

#[cfg(unix)]
#[test]
fn old_captions_do_not_come_back() {
    use std::os::unix::fs::PermissionsExt;
    let (mut h, dir, video) = ready(6, FOUR);
    let spare = model::spare_path(&video);
    let mode = |m| std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    app(&mut h).doc.captions[0].text = "older".into();
    wait(&mut h, "the save", |_| spare.is_file());
    mode(0o755);
    app(&mut h).doc.captions[0].text = "newest".into();
    wait(&mut h, "the save", |_| !spare.exists());
}

#[test]
fn a_slow_drive_does_not_freeze_the_window() {
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "640x360", 2);
    let script = dir.path().join("words.txt");
    std::fs::write(&script, FOUR).unwrap();
    let mut h = start();
    app(&mut h).patience = Duration::ZERO;
    app(&mut h).open_path(&video);
    app(&mut h).open_path(&script);
    assert!(app(&mut h).info.is_none() && app(&mut h).message().starts_with("Opening"));
    h.step();
    shot(&mut h, "repairs-opening");
    wait(&mut h, "the video", |a| a.info.is_some());
    assert_eq!(app(&mut h).parsed.lines.len(), 4, "the transcript waited for it");
}

#[test]
fn errors_wait_their_turn() {
    let (mut h, _d, _v) = ready(4, FOUR);
    for e in ["first", "second", "first"] {
        app(&mut h).fail(e);
    }
    h.run_steps(3);
    for e in ["first", "second"] {
        assert_eq!(app(&mut h).error.as_deref(), Some(e));
        settle(&mut h);
        click(&mut h, "OK");
    }
    assert_eq!(app(&mut h).error, None);
}

// ---- the window

#[test]
fn everything_can_be_reached_on_a_low_screen() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:01.60] Kai: we need money\nZach: no money\nJosh: hm\n");
    h.set_size(vec2(960.0, 480.0));
    let low = Pos2::new(960.0, 480.0);
    for (dialog, buttons) in [
        (Dialog::Transcript, vec!["Use this transcript", "Cancel"]),
        (Dialog::Colours, vec!["Continue"]),
        (Dialog::Timing, vec!["Start tapping", "Close"]),
        (Dialog::Censor, vec!["Close"]),
        (Dialog::Export, vec!["Close"]),
        (Dialog::Shortcuts, vec!["Close"]),
        (Dialog::Credits, vec!["Close"]),
    ] {
        app(&mut h).dialog = Some(dialog);
        settle(&mut h);
        shot(&mut h, &format!("repairs-low-{dialog:?}"));
        for b in buttons {
            let r = h.get_by_label(b).rect();
            assert!(r.top() >= 0.0 && r.bottom() <= low.y, "{b} in {dialog:?} is at {r:?}");
        }
    }
    app(&mut h).dialog = None;
    app(&mut h).start_tap(false);
    settle(&mut h);
    shot(&mut h, "repairs-low-tap");
    let r = h.get_by_label("Hold here").rect();
    assert!(r.left() >= 0.0 && r.right() <= h.get_by_label("Skip").rect().left());
}

#[test]
fn both_themes_with_everything_new() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).doc.captions[1].check = true;
    app(&mut h).select(2, true);
    app(&mut h).tab = Tab::Caption;
    for light in [false, true] {
        app(&mut h).set_light(light);
        settle(&mut h);
        shot(&mut h, &format!("repairs-theme-{light}"));
        app(&mut h).dialog = Some(Dialog::Shortcuts);
        settle(&mut h);
        shot(&mut h, &format!("repairs-shortcuts-{light}"));
        app(&mut h).dialog = None;
    }
    app(&mut h).set_light(false);
}

// ---- other languages, and the graphics card

#[test]
fn borrowed_letters_are_explained_and_drawn() {
    let dir = TempDir::new().unwrap();
    let mut h = build(true);
    app(&mut h).open_video(&clip(dir.path(), "v.mp4", "640x360", 6));
    app(&mut h).parsed = transcript::parse("[00:01.00 - 00:02.00] Kai: hello\n");
    app(&mut h).use_draft();
    app(&mut h).dialog = None;
    h.run_steps(4);
    app(&mut h).font = cue::font::Font::bundled();
    let id = app(&mut h).doc.captions[0].id;
    app(&mut h).select_only(Some(id));
    app(&mut h).seek(1.5);
    h.run_steps(3);
    let borrowed = "come from another font";
    assert!(h.query_by_label_contains(borrowed).is_none());
    app(&mut h).doc.captions[0].text = "\u{E27}\u{E31}\u{E19}\u{E19}\u{E35}\u{E49}\u{E40}\u{E23}\u{E32}\u{E44}\u{E1B}\u{E17}\u{E30}\u{E40}\u{E25} ok".into();
    h.run_steps(4);
    assert!(h.query_by_label_contains(borrowed).is_some());
    shot(&mut h, "repairs-thai");
}

#[test]
fn the_card_can_be_switched_off_for_large_videos() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let label = "Play with graphics card";
    click(&mut h, "Menu");
    assert!(h.query_by_label(label).is_none(), "small videos do not use it");
    press(&mut h, Modifiers::NONE, Key::Escape);
    let info = app(&mut h).info.as_mut().unwrap();
    (info.width, info.height, info.fps) = (3840, 2160, 60.0);
    menu(&mut h, label);
    assert!(app(&mut h).settings.no_card_playback);
    menu(&mut h, label);
    assert!(!app(&mut h).settings.no_card_playback);
}
