//! Typing in a caption on the video itself.
use super::fixes::{ready, ready_in};
use super::*;
use eframe::egui::Modifiers;

const TWO: &str = "[00:01.00 - 00:02.00] Kai: we need money\n[00:02.20 - 00:03.20] Zach: no money\n";

fn text(h: &mut H, i: usize) -> String {
    app(h).doc.captions[i].text.clone()
}
fn typing(h: &mut H) -> bool {
    app(h).typing.is_some()
}
fn press(h: &mut H, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}
fn write(h: &mut H, s: &str) {
    h.event(egui::Event::Text(s.into()));
    h.run_steps(3);
}
/// Where part of a caption's width is on the screen.
fn spot(h: &mut H, i: usize, part: f32) -> Pos2 {
    let (view, wide) = (app(h).stage, app(h).info.as_ref().unwrap().width as f32);
    let k = view.width() / wide;
    let p = app(h).layout().iter().find(|p| p.index == i).cloned().unwrap();
    view.min + vec2(p.x + p.width * (part - 0.5), p.y) * k
}
fn double(h: &mut H, at: Pos2) {
    h.hover_at(at);
    h.step();
    for _ in 0..2 {
        h.drag_at(at);
        h.step();
        h.drop_at(at);
        h.step();
    }
    h.run_steps(4);
}
fn begin(h: &mut H, i: usize, part: f32) {
    let id = app_id(h, i);
    app(h).select(id, true);
    h.run_steps(3);
    let at = spot(h, i, part);
    double(h, at);
}

#[test]
fn a_caption_can_be_typed_in_on_the_video() {
    let (mut h, _d, _v) = ready(5, TWO);
    // The cursor goes where the mouse is.
    begin(&mut h, 0, 0.0);
    assert!(typing(&mut h) && h.ctx.text_edit_focused());
    write(&mut h, "do ");
    shot(&mut h, "60-typing-on-the-video");
    assert_eq!(text(&mut h, 0), "do we need money");
    press(&mut h, Modifiers::NONE, Key::End);
    write(&mut h, "!");
    // The box at the side shows the same.
    h.get_by(|n| n.value().as_deref() == Some("do we need money!") && n.label().as_deref() == Some("Caption text"));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!typing(&mut h) && !h.ctx.text_edit_focused());
    assert_eq!(text(&mut h, 0), "do we need money!");
    app(&mut h).undo(false);
    assert_eq!(text(&mut h, 0), "we need money", "it is one step to undo");
}

#[test]
fn the_mouse_selects_letters_while_typing_and_moves_captions_after() {
    let (mut h, _d, _v) = ready(5, TWO);
    begin(&mut h, 0, 0.5);
    let (a, b) = (spot(&mut h, 0, 0.001), spot(&mut h, 0, 0.999));
    drag(&mut h, a, b);
    shot(&mut h, "61-letters-selected");
    assert_eq!(app(&mut h).doc.captions[0].pos, None, "it did not move");
    write(&mut h, "yes");
    assert_eq!(text(&mut h, 0), "yes");
    // A click beside it ends the typing.
    let out = on_video(&mut h, 0.5, 0.2);
    h.drag_at(out);
    h.step();
    h.drop_at(out);
    h.run_steps(3);
    assert!(!typing(&mut h) && !h.ctx.text_edit_focused());
    let (from, to) = (spot(&mut h, 0, 0.5), on_video(&mut h, 0.3, 0.4));
    let before = app(&mut h).layout()[0].y;
    drag(&mut h, from, to);
    assert!(app(&mut h).layout()[0].y < before - 50.0, "it can be dragged again");
}

#[test]
fn control_enter_goes_on_typing_on_the_video() {
    let (mut h, _d, _v) = ready(5, TWO);
    begin(&mut h, 0, 0.999);
    write(&mut h, "!");
    press(&mut h, Modifiers::COMMAND, Key::Enter);
    h.run_steps(3);
    assert!(typing(&mut h) && app(&mut h).player.is_some(), "it can be heard while it is typed");
    write(&mut h, "?");
    assert_eq!([text(&mut h, 0), text(&mut h, 1)], ["we need money!", "no money?"]);
    press(&mut h, Modifiers::COMMAND, Key::Enter);
    assert!(!typing(&mut h), "that was the last one");
}

#[test]
fn a_caption_without_words_can_still_be_typed_in() {
    let (mut h, _d, _v) = ready(5, TWO);
    begin(&mut h, 0, 0.5);
    let before = app(&mut h).layout()[0].y;
    press(&mut h, Modifiers::COMMAND, Key::A);
    press(&mut h, Modifiers::NONE, Key::Backspace);
    assert_eq!(text(&mut h, 0), "");
    h.run_steps(5);
    shot(&mut h, "62-no-words");
    assert!(typing(&mut h));
    write(&mut h, "ok");
    assert_eq!((text(&mut h, 0).as_str(), app(&mut h).layout()[0].y), ("ok", before));
}

#[test]
fn lines_and_spaces_can_be_typed_on_the_video() {
    let (mut h, _d, _v) = ready(5, TWO);
    begin(&mut h, 0, 0.999);
    press(&mut h, Modifiers::SHIFT, Key::Enter);
    shot(&mut h, "63-new-line");
    write(&mut h, "now  ");
    shot(&mut h, "63-new-line-with-words");
    press(&mut h, Modifiers::SHIFT, Key::Enter);
    press(&mut h, Modifiers::SHIFT, Key::Enter);
    write(&mut h, "please, this is a long line that has to go on to another");
    shot(&mut h, "64-many-lines");
    // Up goes to the line above, wherever that was wrapped.
    for _ in 0..6 {
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
    }
    press(&mut h, Modifiers::NONE, Key::Home);
    write(&mut h, "x");
    assert_eq!(text(&mut h, 0), "xwe need money\nnow  \n\nplease, this is a long line that has to go on to another");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!typing(&mut h));
}

#[test]
fn every_language_can_be_typed_from_the_video() {
    let (mut h, _d, _v) = ready_in(build(true), 5, TWO);
    for (i, words) in ["ที่นี่มีน้ำ กินข้าว", "नमस्ते दोस्त", "你好 👨\u{200D}👩\u{200D}👧 hi", "fiancé"].into_iter().enumerate()
    {
        app(&mut h).doc.captions[0].text = words.into();
        begin(&mut h, 0, 0.999);
        assert!(typing(&mut h), "{words}");
        write(&mut h, "!");
        shot(&mut h, &format!("65-language-{i}"));
        assert_eq!(text(&mut h, 0), format!("{words}!"));
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
    // From right to left, the box at the side does it.
    app(&mut h).doc.captions[0].text = "شكرا".into();
    begin(&mut h, 0, 0.5);
    assert!(!typing(&mut h) && h.ctx.text_edit_focused());
    write(&mut h, "!");
    assert_eq!(text(&mut h, 0).chars().count(), 5);
}

/// A corner of the first caption on the screen: -1 or 1 across, and down.
fn corner(h: &mut H, x: f32, y: f32) -> Pos2 {
    let middle = spot(h, 0, 0.5);
    let (view, wide) = (app(h).stage, app(h).info.as_ref().unwrap().width as f32);
    let p = app(h).layout()[0].clone();
    middle + (vec2(p.width, p.height()) / 2.0 * view.width() / wide + vec2(4.0, 4.0)) * vec2(x, y)
}

#[test]
fn the_corners_make_a_caption_larger_or_smaller() {
    let (mut h, _d, _v) = ready(5, TWO);
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    h.run_steps(2);
    app(&mut h).scope = Scope::Caption;
    h.run_steps(3);
    let size = |h: &mut H| app(h).layout().iter().map(|p| p.fs).collect::<Vec<_>>();
    let before = size(&mut h);
    shot(&mut h, "66-corners");
    // The corner stays under the mouse.
    let from = corner(&mut h, 1.0, -1.0);
    let left = corner(&mut h, -1.0, 1.0);
    let to = from + (from - pos2((from.x + left.x) / 2.0, left.y)) * 0.3;
    drag(&mut h, from, to);
    h.run_steps(3);
    let after = size(&mut h);
    assert!(after[0] > before[0] * 1.2 && after[1] == before[1], "only this one: {before:?} {after:?}");
    assert!(corner(&mut h, 1.0, -1.0).distance(to) < 9.0);
    assert_eq!(app(&mut h).doc.captions[0].pos, None, "it did not move");
    shot(&mut h, "67-larger");
    app(&mut h).undo(false);
    assert_eq!(size(&mut h), before, "it is one step to undo");

    // Smaller from another corner, and with a place of its own.
    app(&mut h).doc.captions[0].pos = Some([0.5, 0.4]);
    h.run_steps(3);
    let (from, middle) = (corner(&mut h, -1.0, 1.0), spot(&mut h, 0, 0.5));
    drag(&mut h, from, from + (middle - from) * 0.4);
    assert!(size(&mut h)[0] < before[0] * 0.7);
    // Everyone.
    app(&mut h).scope = Scope::All;
    let from = corner(&mut h, 1.0, 1.0);
    drag(&mut h, from, from + (from - middle) * 0.5);
    let all = size(&mut h);
    assert!(all[0] == all[1] && app(&mut h).doc.captions[0].scale.is_none(), "{all:?}");
}

#[test]
fn a_caption_can_be_resized_while_it_is_typed_in() {
    let (mut h, _d, _v) = ready(5, TWO);
    begin(&mut h, 0, 0.5);
    write(&mut h, "so ");
    let before = app(&mut h).layout()[0].fs;
    let from = corner(&mut h, -1.0, -1.0);
    drag(&mut h, from, from - vec2(40.0, 20.0));
    assert!(app(&mut h).layout()[0].fs > before * 1.1);
    assert!(text(&mut h, 0).contains("so "));
}

#[test]
fn the_cursor_on_the_video_blinks() {
    let (mut h, _d, _v) = ready(5, TWO);
    // Off in tests, so that pictures are always the same.
    h.ctx.all_styles_mut(|s| s.visuals.text_cursor.blink = true);
    begin(&mut h, 0, 0.999);
    write(&mut h, "!");
    settle(&mut h);
    write(&mut h, "!");
    // One picture right after typing, and one three quarters of a second later.
    let on = h.render().unwrap();
    h.run_steps(42);
    let off = h.render().unwrap();
    h.run_steps(30);
    let again = h.render().unwrap();
    let at = spot(&mut h, 0, 1.0);
    // The spot where the cursor is, and nothing else.
    let [on, off, again] = [on, off, again].map(|i| {
        let spots = (0..12).flat_map(|x| (0..20).map(move |y| (x, y)));
        spots.map(|(x, y)| i.get_pixel(at.x as u32 - 2 + x, at.y as u32 - 10 + y).0).collect::<Vec<_>>()
    });
    let changed = |a: &[[u8; 4]], b: &[[u8; 4]]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    assert!(changed(&on, &off) > 40, "it goes away");
    assert_eq!(changed(&on, &again), 0, "and comes back");
}
