//! Captions of one person that touch share an edge, so both change with it.
use super::fixes::ready;
use super::losses::{press, replace, spans, texts};
use super::*;
use eframe::egui::Modifiers;

const ROW: &str = "[00:01.00 - 00:02.00] Kai: one two\n[00:02.00 - 00:03.00] Kai: three four\n[00:03.00 - 00:04.00] Kai: five six\n";

fn times(h: &mut H) -> Vec<(f64, f64)> {
    spans(h).into_iter().flatten().collect()
}
/// A place on the timeline beside an end of a caption, just inside of it.
fn end_of(h: &mut H, i: usize, start: bool) -> Pos2 {
    let id = app_id(h, i);
    let r = app(h).timeline.block(id).unwrap();
    pos2(if start { r.left() + 2.0 } else { r.right() - 2.0 }, r.center().y)
}
/// How many points of the timeline are one second.
fn second(h: &mut H) -> f32 {
    let id = app_id(h, 0);
    let ((a, b), r) = (times(h)[0], app(h).timeline.block(id).unwrap());
    r.width() / (b - a) as f32
}
fn alt(h: &mut H, down: bool) {
    h.event(egui::Event::ModifiersChanged(if down { Modifiers::ALT } else { Modifiers::NONE }));
    h.run_steps(2);
}

#[test]
fn a_split_can_be_moved_from_both_sides() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:05.00] Kai: we need so much more money\n");
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, false);
    app(&mut h).seek(3.0);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::S);
    assert_eq!(times(&mut h), [(1.0, 3.0), (3.0, 5.0)]);
    let mut was = 3.0;
    for (i, start, by) in [(0, false, 60.0), (0, false, -110.0), (1, true, 80.0), (1, true, -50.0)] {
        let from = end_of(&mut h, i, start);
        drag(&mut h, from, from + vec2(by, 0.0));
        let t = times(&mut h);
        assert_eq!((t[0].0, t[1].1), (1.0, 5.0), "the outer ends stay");
        assert_eq!(t[0].1, t[1].0, "they still touch");
        let moved = (t[0].1 - was) as f32 * second(&mut h);
        assert!((moved - by).abs() < 1.0, "{moved} instead of {by}");
        let id = app_id(&mut h, i);
        assert_eq!(app(&mut h).selected, Some(id), "the one under the mouse is the one that is taken");
        assert!(app(&mut h).message().contains("Alt"));
        was = t[0].1;
    }
    // Both ends are one step to undo. The playhead stays where that can be seen,
    // and so does the choice.
    let chosen = app(&mut h).selected;
    for _ in 0..4 {
        app(&mut h).undo(false);
        h.run_steps(3);
        let t = times(&mut h);
        assert!(t[0].1 == t[1].0 && (t[0].1 - was).abs() > 0.1, "{t:?}");
        assert_eq!((app(&mut h).t, app(&mut h).selected), (3.0, chosen));
        was = t[0].1;
    }
    assert_eq!(times(&mut h), [(1.0, 3.0), (3.0, 5.0)]);
}

#[test]
fn of_three_in_a_row_only_the_two_that_touch_there_change() {
    let (mut h, _d, _v) = ready(6, ROW);
    app(&mut h).seek(5.5);
    h.run_steps(3);
    let from = end_of(&mut h, 0, false);
    drag(&mut h, from, from + vec2(40.0, 0.0));
    let t = times(&mut h);
    assert!(t[0].1 > 2.1 && t[1] == (t[0].1, 3.0) && t[2] == (3.0, 4.0), "{t:?}");
    shot(&mut h, "83-shared-edge");
    // The one in the middle is never pushed away or lost.
    let from = end_of(&mut h, 0, false);
    drag(&mut h, from, from + vec2(700.0, 0.0));
    let t = times(&mut h);
    assert!((t[1].1 - t[1].0 - 0.05).abs() < 1e-9 && t[0].1 == t[1].0 && t[2] == (3.0, 4.0), "{t:?}");
    app(&mut h).undo(false);
    app(&mut h).undo(false);
    h.run_steps(3);
    let from = end_of(&mut h, 2, true);
    drag(&mut h, from, from - vec2(700.0, 0.0));
    let t = times(&mut h);
    assert!(t[0] == (1.0, 2.0) && (t[1].1 - 2.05).abs() < 1e-9 && t[2] == (t[1].1, 4.0), "{t:?}");
}

#[test]
fn alt_changes_one_of_them_only() {
    let (mut h, _d, _v) = ready(6, ROW);
    app(&mut h).seek(5.5);
    h.run_steps(3);
    alt(&mut h, true);
    let from = end_of(&mut h, 0, false);
    drag(&mut h, from, from - vec2(60.0, 0.0));
    alt(&mut h, false);
    let t = times(&mut h);
    assert!(t[0].1 < 1.9 && t[1..] == [(2.0, 3.0), (3.0, 4.0)], "{t:?}");
    app(&mut h).undo(false);
    h.run_steps(3);
    // It can also be pressed and let go while the mouse is down.
    let from = end_of(&mut h, 1, true);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(from + vec2(50.0, 0.0));
    h.run_steps(2);
    let t = times(&mut h);
    assert!(t[0].1 == t[1].0 && t[1].0 > 2.1, "{t:?}");
    alt(&mut h, true);
    let t = times(&mut h);
    assert!(t[0] == (1.0, 2.0) && t[1].0 > 2.1, "{t:?}");
    alt(&mut h, false);
    let t = times(&mut h);
    assert!(t[0].1 == t[1].0 && t[1].0 > 2.1, "{t:?}");
    // Esc puts both back.
    h.key_press(Key::Escape);
    h.step();
    h.drop_at(from + vec2(50.0, 0.0));
    h.run_steps(3);
    assert_eq!(times(&mut h), [(1.0, 2.0), (2.0, 3.0), (3.0, 4.0)]);
}

#[test]
fn others_are_left_alone() {
    let at = |a: &str, who: &str| format!("[00:01.000 - 00:02.000] Kai: one\n[{a} - 00:03.000] {who}: two\n");
    for (script, both) in [
        (at("00:02.000", "Kai"), true),
        // Many programs write the end a thousandth of a second too early or late.
        (at("00:02.001", "Kai"), true),
        (at("00:01.999", "Kai"), true),
        (at("00:02.100", "Kai"), false),
        (at("00:02.000", "Zach"), false),
    ] {
        let (mut h, _d, _v) = ready(6, &script);
        app(&mut h).seek(5.5);
        h.run_steps(3);
        let before = times(&mut h);
        let from = end_of(&mut h, 0, false);
        drag(&mut h, from, from - vec2(60.0, 0.0));
        let t = times(&mut h);
        assert!(t[0].1 < 1.9, "{script}: {t:?}");
        assert_eq!(t[1], if both { (t[0].1, 3.0) } else { before[1] }, "{script}");
    }
}

#[test]
fn a_group_and_a_whole_caption_move_as_before() {
    let (mut h, _d, _v) = ready(6, ROW);
    app(&mut h).seek(5.5);
    h.run_steps(3);
    let id = app_id(&mut h, 2);
    let at = app(&mut h).timeline.block(id).unwrap().center();
    drag(&mut h, at, at + vec2(60.0, 0.0));
    let t = times(&mut h);
    assert!(t[..2] == [(1.0, 2.0), (2.0, 3.0)] && t[2].0 > 3.1, "{t:?}");
    assert!((t[2].1 - t[2].0 - 1.0).abs() < 1e-9);
    // Alt means nothing for them.
    app(&mut h).choose_all();
    alt(&mut h, true);
    let was = times(&mut h);
    let at = app(&mut h).timeline.block(id).unwrap().center();
    drag(&mut h, at, at - vec2(60.0, 0.0));
    alt(&mut h, false);
    let now = times(&mut h);
    let by = was[2].0 - now[2].0;
    assert!(by > 0.1 && was.iter().zip(&now).all(|(a, b)| (a.0 - b.0 - by).abs() < 1e-9 && (a.1 - b.1 - by).abs() < 1e-9), "{now:?}");
}

#[test]
fn a_key_makes_room_but_leaves_a_pause() {
    for (i, key, at, want) in [
        // Longer than before, over the one beside it.
        (0, Key::O, 2.4, [(1.0, 2.4), (2.4, 3.0), (3.0, 4.0)]),
        (1, Key::I, 1.6, [(1.0, 1.6), (1.6, 3.0), (3.0, 4.0)]),
        // Shorter: nobody says anything there.
        (0, Key::O, 1.7, [(1.0, 1.7), (2.0, 3.0), (3.0, 4.0)]),
        (1, Key::I, 2.3, [(1.0, 2.0), (2.3, 3.0), (3.0, 4.0)]),
        // Nothing would be left of the one beside it.
        (0, Key::O, 2.97, [(1.0, 2.97), (2.0, 3.0), (3.0, 4.0)]),
        (1, Key::I, 1.02, [(1.0, 2.0), (1.02, 3.0), (3.0, 4.0)]),
    ] {
        let (mut h, _d, _v) = ready(6, ROW);
        let id = app_id(&mut h, i);
        app(&mut h).select_only(Some(id));
        app(&mut h).seek(at);
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, key);
        assert_eq!(times(&mut h), want, "{key:?} at {at}");
    }
}

#[test]
fn a_typed_time_makes_room_too() {
    let (mut h, _d, _v) = ready(6, ROW);
    let set = |h: &mut H, i: usize, which: &str, to: &str| {
        let id = app_id(h, i);
        app(h).select_only(Some(id));
        h.run_steps(3);
        click(h, which);
        replace(h, to);
        press(h, Modifiers::NONE, Key::Enter);
    };
    set(&mut h, 0, "End time", "2.5");
    assert_eq!(times(&mut h), [(1.0, 2.5), (2.5, 3.0), (3.0, 4.0)]);
    set(&mut h, 2, "Start time", "2.75");
    assert_eq!(times(&mut h), [(1.0, 2.5), (2.5, 2.75), (2.75, 4.0)]);
    set(&mut h, 2, "Start time", "3");
    assert_eq!(times(&mut h), [(1.0, 2.5), (2.5, 2.75), (3.0, 4.0)], "a pause can be made");
}

/// The numbers can be dragged as well. Too far and back again is as if nothing
/// had happened.
#[test]
fn a_dragged_number_moves_the_shared_edge() {
    let (mut h, _d, _v) = ready(6, ROW);
    let id = app_id(&mut h, 0);
    app(&mut h).select_only(Some(id));
    settle(&mut h);
    let at = h.get_by_label("End time").rect().center();
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    let mut far = 2.0;
    for x in [10.0, 20.0, 40.0, 60.0] {
        h.hover_at(at + vec2(x, 0.0));
        h.step();
        let t = times(&mut h);
        assert!(t[0].1 == t[1].0 && t[2] == (3.0, 4.0), "{t:?}");
        far = t[0].1;
    }
    assert!(far > 2.2, "{far}");
    for x in [40.0, 20.0, 0.0] {
        h.hover_at(at + vec2(x, 0.0));
        h.step();
    }
    h.drop_at(at);
    h.run_steps(3);
    let t = times(&mut h);
    assert!(t[0].1 == t[1].0 && (t[0].1 - 2.0).abs() < 0.02, "{t:?}");
}

#[test]
fn two_that_are_too_short_to_share_stay_as_they_are() {
    let (mut h, _d, _v) = ready(3, "[00:01.000 - 00:01.040] Kai: a\n[00:01.040 - 00:01.080] Kai: b\n");
    app(&mut h).seek(2.5);
    h.run_steps(3);
    let id = app_id(&mut h, 0);
    let was = times(&mut h);
    let beside = app(&mut h).touching(id, false);
    assert!(beside.is_some());
    for t in [0.0, 1.0, 1.05, 3.0] {
        app(&mut h).pull(id, false, t, beside);
        assert_eq!(times(&mut h), was);
    }
    assert_eq!(texts(&mut h), ["a", "b"]);
}

/// Right after a split the playhead stands on it, and ends stick to the playhead.
#[test]
fn a_split_can_be_corrected_a_little() {
    let (mut h, _d, _v) = ready(60, "[00:10.00 - 00:20.00] Kai: we need so much more money\n");
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, false);
    app(&mut h).seek(15.0);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::S);
    let from = end_of(&mut h, 0, false);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    let mut seen = Vec::new();
    for x in [15.0, 4.0, -5.0, 60.0, 5.0] {
        h.hover_at(from + vec2(x, 0.0));
        h.run_steps(2);
        let t = times(&mut h);
        assert_eq!(t[0].1, t[1].0);
        seen.push(t[0].1);
    }
    h.drop_at(from + vec2(5.0, 0.0));
    h.run_steps(3);
    let point = 1.0 / second(&mut h) as f64;
    for (t, x) in seen.iter().zip([15.0, 4.0, -5.0, 60.0]) {
        assert!((t - 15.0 - x * point).abs() < point / 2.0, "{x} points: {seen:?}");
    }
    assert_eq!(seen[4], 15.0, "but it can be put back there exactly");
}
