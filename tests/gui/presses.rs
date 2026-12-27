//! What a key or a mouse button does at the wrong moment.
use super::fixes::ready;
use super::losses::{press, right_click, spans, texts};
use super::*;
use eframe::egui::{Modifiers, PointerButton};

const TWO: &str = "[00:01.00 - 00:02.00] Kai: we need money\n[00:03.00 - 00:04.00] Zach: no money\nKai: not yet\n";
const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

fn choose(h: &mut H, i: usize) -> u64 {
    let id = app_id(h, i);
    app(h).select_only(Some(id));
    h.run_steps(3);
    id
}
fn event(key: Key, place: Key, repeat: bool) -> egui::Event {
    egui::Event::Key { key, physical_key: Some(place), pressed: true, repeat, modifiers: NONE }
}
fn message(h: &mut H) -> String {
    app(h).message().to_string()
}

#[test]
fn captions_without_a_time_are_joined_in_their_place() {
    for both in [false, true] {
        let (mut h, _d, _v) = ready(6, "Kai: one\n[00:03.00 - 00:04.00] Kai: two\n");
        choose(&mut h, 0);
        if both {
            app(&mut h).choose_all();
        }
        press(&mut h, NONE, Key::M);
        assert_eq!(texts(&mut h), ["one two"]);
    }
}

#[test]
fn a_caption_that_starts_at_the_very_end_can_be_seen() {
    let (mut h, _d, _v) = ready(5, TWO);
    choose(&mut h, 2);
    press(&mut h, NONE, Key::End);
    press(&mut h, NONE, Key::I);
    let (a, b) = spans(&mut h)[2].unwrap();
    let end = app(&mut h).duration();
    assert!(a < end - 0.25 && b <= end + 0.001, "{a} {b} {end}");
}

#[test]
fn keys_of_one_picture_are_done_as_they_were_pressed() {
    let (mut h, _d, _v) = ready(5, TWO);
    choose(&mut h, 0);
    for k in [Key::ArrowDown, Key::Delete] {
        h.input_mut().events.push(event(k, k, false));
    }
    h.run_steps(3);
    assert_eq!(texts(&mut h), ["we need money", "not yet"]);
    // A held key does not go on after it was let go.
    choose(&mut h, 0);
    app(&mut h).seek(2.0);
    for again in [false, true, true, true] {
        h.input_mut().events.push(event(Key::ArrowLeft, Key::ArrowLeft, again));
    }
    h.step();
    let t = app(&mut h).t;
    h.run_steps(5);
    assert!(t < 2.0 && app(&mut h).t == t);
}

#[test]
fn a_caption_that_was_only_chosen_is_not_split() {
    let (mut h, _d, _v) = ready(5, TWO);
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    h.run_steps(3);
    let t = app(&mut h).t;
    assert!(t > 1.05, "the playhead is inside of it");
    press(&mut h, NONE, Key::S);
    assert_eq!((message(&mut h).as_str(), texts(&mut h).len()), ("Put the playhead where the second part starts", 3));
    app(&mut h).seek(1.5);
    press(&mut h, NONE, Key::S);
    assert_eq!(texts(&mut h).len(), 4);
}

#[test]
fn the_play_button_names_its_key_while_tapping() {
    let (mut h, _d, _v) = ready(8, TWO);
    for (tapping, key) in [(false, "Play (Space)"), (true, "Play (P)")] {
        if tapping {
            app(&mut h).start_tap(true);
        }
        h.hover_at(pos2(5.0, 5.0));
        h.run_steps(3);
        let at = h.get_by_label("Play").rect().center();
        h.hover_at(at);
        h.run_steps(60);
        assert!(h.query_by_label(key).is_some(), "{key}");
    }
}

#[test]
fn the_keys_in_the_menu_of_a_caption_work() {
    let (mut h, _d, _v) = ready(5, TWO);
    let open = |h: &mut H, name: &str| {
        let at = h.get_by_label(name).rect().center();
        right_click(h, at);
        assert!(egui::Popup::is_any_open(&h.ctx));
    };
    open(&mut h, "Kai: we need money");
    press(&mut h, NONE, Key::Num2);
    assert_eq!(app(&mut h).doc.captions[0].speaker, 1);
    open(&mut h, "Zach: we need money");
    press(&mut h, NONE, Key::R);
    assert!(app(&mut h).player.is_some());
    app(&mut h).stop();
    h.run_steps(3);
    open(&mut h, "Zach: we need money");
    press(&mut h, NONE, Key::Delete);
    assert!(texts(&mut h).len() == 2 && !egui::Popup::is_any_open(&h.ctx));
}

#[test]
fn a_menu_does_not_stay_over_a_window() {
    let (mut h, _d, _v) = ready(5, TWO);
    for (m, k) in [(NONE, Key::F1), (CTRL, Key::E), (CTRL, Key::F)] {
        let at = h.get_by_label("Kai: we need money").rect().center();
        right_click(&mut h, at);
        press(&mut h, m, k);
        assert!(!egui::Popup::is_any_open(&h.ctx), "{k:?}");
        assert!(app(&mut h).dialog.is_some() || app(&mut h).find.is_some());
        press(&mut h, NONE, Key::Escape);
    }
}

#[test]
fn page_up_and_down_do_not_say_who() {
    let (mut h, _d, _v) = ready(5, TWO);
    choose(&mut h, 0);
    app(&mut h).say("-");
    h.event(event(Key::PageDown, Key::Num3, false));
    h.run_steps(3);
    assert_eq!(message(&mut h), "-");
    // A French keyboard has this sign on the key for 2.
    h.event(event(Key::Quote, Key::Num2, false));
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions[0].speaker, 1);
}

#[test]
fn nothing_can_be_found_without_captions() {
    let (mut h, _d, _v) = ready(5, TWO);
    app(&mut h).choose_all();
    press(&mut h, NONE, Key::Delete);
    for (m, k) in [(CTRL, Key::F), (NONE, Key::F3)] {
        app(&mut h).say("-");
        press(&mut h, m, k);
        assert!(app(&mut h).find.is_none());
        assert_eq!(message(&mut h), "There are no captions yet.");
    }
}

#[test]
fn escape_closes_one_thing_at_a_time() {
    let (mut h, _d, _v) = ready(5, TWO);
    press(&mut h, CTRL, Key::F);
    app(&mut h).fonts.open = true;
    let id = app_id(&mut h, 0);
    for on_video in [false, true] {
        app(&mut h).edit(id);
        if on_video {
            app(&mut h).type_on_video(None);
        }
        app(&mut h).fonts.open = !on_video;
        h.run_steps(3);
        assert!(h.ctx.text_edit_focused());
        press(&mut h, NONE, Key::Escape);
        assert!(!h.ctx.text_edit_focused() && app(&mut h).find.is_some() && app(&mut h).fonts.open == !on_video);
    }
    app(&mut h).fonts.open = true;
    press(&mut h, NONE, Key::Escape);
    assert!(app(&mut h).find.is_some() && !app(&mut h).fonts.open);
    press(&mut h, NONE, Key::Escape);
    assert!(app(&mut h).find.is_none() && app(&mut h).selected.is_some());
}

#[test]
fn a_held_key_does_not_flicker() {
    let (mut h, _d, _v) = ready(5, TWO);
    let mut full = 0;
    for again in [false, true, true, true] {
        h.event(event(Key::F1, Key::F1, again));
        h.event(event(Key::F11, Key::F11, again));
        h.step();
        assert!(app(&mut h).dialog.is_some());
        let sent = h.output().viewport_output.values().flat_map(|v| &v.commands);
        full += sent.filter(|c| matches!(c, egui::ViewportCommand::Fullscreen(_))).count();
    }
    assert_eq!(full, 1);
}

#[test]
fn keys_are_found_by_their_whole_names() {
    let (mut h, _d, _v) = ready(3, TWO);
    press(&mut h, NONE, Key::F1);
    for typed in ["escape", "control z", "spacebar"] {
        app(&mut h).shortcuts.search = typed.into();
        h.run_steps(3);
        assert!(h.query_by_label_contains("No shortcut has these words").is_none(), "{typed}");
    }
}

#[test]
fn the_next_one_to_fix_can_be_reached_while_typing() {
    let (mut h, _d, _v) = ready(5, TWO);
    app(&mut h).doc.captions[1].check = true;
    let id = app_id(&mut h, 0);
    app(&mut h).edit_on_video(id, None);
    h.run_steps(3);
    for (i, k) in [(1, Key::ArrowDown), (2, Key::ArrowDown), (1, Key::ArrowUp)] {
        press(&mut h, CTRL, k);
        let id = app_id(&mut h, i);
        assert_eq!(app(&mut h).selected, Some(id));
        assert!(h.ctx.text_edit_focused(), "typing goes on there");
    }
}

#[test]
fn escape_puts_a_caption_back_on_the_video() {
    let (mut h, _d, _v) = ready(5, TWO);
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    settle(&mut h);
    let i = app(&mut h).info.as_ref().unwrap().clone();
    let p = app(&mut h).layout()[0].clone();
    let mut at = |x: f32, y: f32| on_video(&mut h, (p.x + x) / i.width as f32, (p.y + y) / i.height as f32);
    let (middle, corner) = (at(0.0, 0.0), at(p.width / 2.0, -p.height() / 2.0) + vec2(4.0, -4.0));
    let before = app(&mut h).doc.clone();
    let mut held = |from: Pos2, by: egui::Vec2| {
        h.hover_at(from);
        h.step();
        h.drag_at(from);
        h.step();
        for i in 1..=4 {
            h.hover_at(from + by * i as f32);
            h.step();
        }
        let changed = app(&mut h).doc != before;
        h.key_press(Key::Escape);
        h.step();
        h.hover_at(from + by * 6.0);
        h.step();
        h.drop_at(from + by * 6.0);
        h.run_steps(3);
        assert!(app(&mut h).doc == before && app(&mut h).selected == Some(id));
        changed
    };
    assert!(held(middle, vec2(0.0, -15.0)));
    assert!(held(corner, vec2(12.0, -12.0)));
}

#[test]
fn only_the_left_button_moves_a_caption() {
    let (mut h, _d, _v) = ready(5, TWO);
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    settle(&mut h);
    let [x, y] = app(&mut h).doc.style.pos;
    let at = on_video(&mut h, x, y);
    let before = app(&mut h).doc.clone();
    for button in [PointerButton::Secondary, PointerButton::Middle] {
        h.hover_at(at);
        h.step();
        for (by, pressed) in [(vec2(0.0, 0.0), true), (vec2(40.0, -30.0), false)] {
            h.hover_at(at + by);
            h.step();
            h.event(egui::Event::PointerButton { pos: at + by, button, pressed, modifiers: NONE });
            h.step();
        }
        h.run_steps(3);
        assert!(app(&mut h).doc == before, "{button:?}");
    }
}
