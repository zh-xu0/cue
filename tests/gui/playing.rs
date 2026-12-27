//! Playing, stopping and going on: all of that has to feel instant.
use super::fixes::ready;
use super::losses::press;
use super::*;
use eframe::egui::Modifiers;

const TWO: &str = "[00:01.00 - 00:02.50] Kai: we need money\n[00:03.00 - 00:04.00] Zach: no money\n";
const NONE: Modifiers = Modifiers::NONE;

/// Where players are ready.
fn places(a: &App) -> Vec<f64> {
    a.standby.as_ref().unwrap().places()
}

/// The part of the window where the video is.
fn stage(h: &mut H) -> Vec<[u8; 4]> {
    let (r, whole) = (app(h).stage.shrink(12.0), h.render().unwrap());
    let (xs, ys) = (r.left() as u32..r.right() as u32, r.top() as u32..r.bottom() as u32);
    ys.flat_map(|y| xs.clone().map(move |x| (x, y))).map(|(x, y)| whole.get_pixel(x, y).0).collect()
}

#[test]
fn nothing_moves_any_more_once_the_video_has_stopped() {
    let (mut h, _d, _v) = ready(6, TWO);
    press(&mut h, NONE, Key::Space);
    for past in [1.3, 1.9] {
        wait(&mut h, "the video plays", |a| a.t > past);
        press(&mut h, NONE, Key::Space);
        let (t, before) = (app(&mut h).t, stage(&mut h));
        assert!(app(&mut h).player.is_none() && places(app(&mut h)) == [t], "{t}: {:?}", places(app(&mut h)));
        // The playhead is where this picture begins.
        assert!(((t * 30.0).round() / 30.0 - t).abs() < 1e-6, "{t}");
        for _ in 0..3 {
            settle(&mut h);
        }
        assert!(app(&mut h).t == t && stage(&mut h) == before, "the picture changed");
        assert_eq!(places(app(&mut h)), [t], "one is enough");
        // It goes on with the same player.
        press(&mut h, NONE, Key::Space);
        assert!(app(&mut h).player.is_some() && !places(app(&mut h)).contains(&t));
        assert!((t..t + 0.4).contains(&app(&mut h).t), "{t} to {}", app(&mut h).t);
    }
}

#[test]
fn a_picture_can_be_looked_at_closely_right_after_stopping() {
    let (mut h, _d, _v) = ready(6, TWO);
    app(&mut h).seek(2.0);
    press(&mut h, NONE, Key::Space);
    wait(&mut h, "the video plays", |a| a.t > 2.6);
    press(&mut h, NONE, Key::Space);
    let (t, one) = (app(&mut h).t, stage(&mut h));
    press(&mut h, NONE, Key::ArrowLeft);
    settle(&mut h);
    settle(&mut h);
    assert!((app(&mut h).t - (t - 1.0 / 30.0)).abs() < 1e-6 && stage(&mut h) != one, "one step back");
    press(&mut h, NONE, Key::ArrowRight);
    settle(&mut h);
    settle(&mut h);
    assert!(stage(&mut h) == one, "and here it is again");
}

#[test]
fn a_player_waits_for_whoever_uses_the_window() {
    let (mut h, _d, _v) = ready(6, TWO);
    app(&mut h).seek(3.7);
    wait(&mut h, "a player is ready", |a| places(a) == [3.7]);
    // Meanwhile somebody saves this video again with another program.
    h.input_mut().focused = false;
    wait(&mut h, "none is left", |a| places(a).is_empty());
    h.input_mut().focused = true;
    wait(&mut h, "it is ready again", |a| places(a) == [3.7]);
    // Or goes to have lunch.
    let long_ago = || Instant::now() - Duration::from_secs(130);
    app(&mut h).touched = long_ago();
    wait(&mut h, "none is left", |a| places(a).is_empty());
    h.hover_at(pos2(300.0, 300.0));
    wait(&mut h, "it is ready again", |a| places(a) == [3.7]);
    // Watching is no lunch.
    press(&mut h, NONE, Key::Space);
    app(&mut h).touched = long_ago();
    h.run_steps(2);
    h.key_down(Key::Space);
    h.run_steps(3);
    let t = app(&mut h).t;
    assert!(app(&mut h).player.is_none() && places(app(&mut h)) == [t], "{:?}", places(app(&mut h)));
    h.key_up(Key::Space);
    // Close to the start of a caption, one is enough to hear that as well.
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    wait(&mut h, "the start of the caption", |a| places(a) == [1.0]);
    press(&mut h, NONE, Key::Space);
    assert!(app(&mut h).t >= 1.1 && places(app(&mut h)).is_empty(), "{}", app(&mut h).t);
    press(&mut h, NONE, Key::Space);
    // Whoever has heard a caption may want to hear it once more.
    press(&mut h, NONE, Key::R);
    wait(&mut h, "it was heard", |a| a.player.is_none());
    let (t, one) = (app(&mut h).t, stage(&mut h));
    assert!((2.44..2.5).contains(&t), "{t}");
    wait(&mut h, "both are ready", |a| places(a) == [t, 1.0]);
    settle(&mut h);
    assert!(stage(&mut h) == one, "the last picture of the caption stays");
}

#[test]
fn a_caption_that_is_added_while_the_video_plays_can_be_seen() {
    let (mut h, _d, _v) = ready(6, TWO);
    app(&mut h).seek(4.2);
    for _ in 0..3 {
        press(&mut h, NONE, Key::Space);
        let t = app(&mut h).t;
        wait(&mut h, "the video plays", |a| a.t > t + 0.15);
        press(&mut h, NONE, Key::N);
        let a = app(&mut h);
        let new = a.caption(a.selected.unwrap()).unwrap().span().unwrap();
        assert!(a.player.is_none() && new.0 <= a.t && a.t < new.1, "{new:?} at {}", a.t);
        press(&mut h, NONE, Key::Escape);
        app(&mut h).delete_selected();
        h.run_steps(2);
    }
}

#[test]
fn a_caption_that_is_repeated_begins_again_at_once() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:02.20] Kai: we need money\n");
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    press(&mut h, NONE, Key::L);
    for _ in 0..2 {
        wait(&mut h, "the next round is ready", |a| places(a) == [1.0]);
        wait(&mut h, "the end", |a| a.t > 2.1);
        wait(&mut h, "the start", |a| a.t < 1.5);
        assert!(app(&mut h).player.is_some() && app(&mut h).looping == Some(id));
    }
    press(&mut h, NONE, Key::L);
    assert!(app(&mut h).player.is_none());
}

/// The keyboard sends more than twenty a second.
#[test]
fn a_held_key_does_not_start_the_video_every_time() {
    let (mut h, _d, _v) = ready(12, TWO);
    app(&mut h).seek(10.0);
    press(&mut h, NONE, Key::Space);
    wait(&mut h, "the video plays", |a| a.t > 10.1);
    let begun = Instant::now();
    for repeat in std::iter::once(false).chain(std::iter::repeat_n(true, 6)) {
        h.event(egui::Event::Key { key: Key::ArrowLeft, physical_key: None, pressed: true, repeat, modifiers: Modifiers::SHIFT });
        h.step();
        assert!(app(&mut h).player.is_some() && (app(&mut h).again.is_some() || !repeat));
        std::thread::sleep(Duration::from_millis(30));
    }
    let (t, took) = (app(&mut h).t, begun.elapsed());
    assert!((3.0..3.6).contains(&t), "{t} after {took:?}");
    wait(&mut h, "it goes on from there", |a| a.t > t + 0.2);
    assert!(app(&mut h).t < t + 0.8 && app(&mut h).player.is_some());
    // Stopping while it waits for the key is no mistake either.
    for _ in 0..3 {
        press(&mut h, Modifiers::SHIFT, Key::ArrowLeft);
    }
    press(&mut h, NONE, Key::Space);
    assert!(app(&mut h).player.is_none());
    let t = app(&mut h).t;
    settle(&mut h);
    assert!(app(&mut h).t == t && t < 1.5, "{t}");
}

/// Those pictures are fetched in advance, so that nobody waits for them.
#[test]
fn cue_knows_where_somebody_may_go_next() {
    let (mut h, _d, _v) = ready(6, &format!("{TWO}[00:04.20 - 00:05.00] Kai: give it\n[00:05.10 - 00:05.60] Kai: now\n"));
    let ids: Vec<u64> = (0..4).map(|i| app_id(&mut h, i)).collect();
    app(&mut h).select_only(None);
    let first = app(&mut h).next_places();
    // It is where the playhead then really goes.
    press(&mut h, NONE, Key::ArrowDown);
    assert_eq!(first, [app(&mut h).t]);
    let next = app(&mut h).next_places();
    press(&mut h, NONE, Key::ArrowDown);
    assert_eq!((next.len(), next[0]), (2, app(&mut h).t));
    let next = app(&mut h).next_places();
    assert_eq!((next.len(), next[1]), (3, first[0]), "and back");
    app(&mut h).pointed = Some(ids[3]);
    let next = app(&mut h).next_places();
    app(&mut h).select(ids[3], true);
    assert_eq!((next.len(), next[0]), (3, app(&mut h).t), "the one under the mouse comes first, and only once");
    // The mouse says which one that is.
    app(&mut h).pointed = None;
    let row = app(&mut h).rows.iter().find(|r| r.0 == ids[1]).unwrap().1.center();
    h.hover_at(row - vec2(0.0, 5.0));
    h.step();
    h.hover_at(row);
    h.run_steps(2);
    assert_eq!(app(&mut h).pointed, Some(ids[1]));
    // What is seen in the end is the picture of the chosen caption.
    app(&mut h).select(ids[0], true);
    settle(&mut h);
    let one = stage(&mut h);
    press(&mut h, NONE, Key::ArrowDown);
    settle(&mut h);
    assert!(stage(&mut h) != one);
    press(&mut h, NONE, Key::ArrowUp);
    settle(&mut h);
    assert!(stage(&mut h) == one, "the picture of another place");
}
