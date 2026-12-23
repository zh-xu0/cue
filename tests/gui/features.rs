//! Splitting, joining, groups, repeating, finding, and what is remembered.
use super::fixes::ready;
use super::*;

const FOUR: &str = "[00:01.00 - 00:02.00] Kai: we need money right now\n[00:02.20 - 00:03.00] Zach: no Money\n\
    [00:03.20 - 00:04.00] Kai: give it\n[00:04.20 - 00:05.00] Josh: monkey money\n";

fn ids(h: &mut H) -> Vec<u64> {
    app(h).doc.captions.iter().map(|c| c.id).collect()
}

#[test]
fn split_and_join() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let before = app(&mut h).doc.clone();
    let id = app_id(&mut h, 0);
    app(&mut h).selected = Some(id);
    app(&mut h).seek(1.5);
    h.run_steps(3);
    h.key_press(Key::S);
    h.run_steps(3);
    let c = app(&mut h).doc.captions.clone();
    assert_eq!((c.len(), c[0].text.as_str(), c[1].text.as_str()), (5, "we need money", "right now"));
    assert_eq!((c[0].span(), c[1].span()), (Some((1.0, 1.5)), Some((1.5, 2.0))));
    h.key_press(Key::M);
    h.run_steps(3);
    assert!(app(&mut h).doc.captions == before.captions, "joining undoes the split");
    // Outside the caption there is nothing to split.
    app(&mut h).seek(3.0);
    h.key_press(Key::S);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions.len(), 4);
}

#[test]
fn groups_move_change_hands_and_go() {
    let (mut h, _d, _v) = ready(8, FOUR);
    let all = ids(&mut h);
    let row = |h: &mut H, i: usize| app(h).rows[i].1.center();
    let at = row(&mut h, 0);
    drag(&mut h, at, at);
    // Shift takes everything in between, and Ctrl one more.
    for (i, keys) in [(1, egui::Modifiers::SHIFT), (3, egui::Modifiers::COMMAND)] {
        let at = row(&mut h, i);
        h.hover_at(at);
        h.step();
        for pressed in [true, false] {
            h.event_modifiers(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: keys }, keys);
            h.step();
        }
        h.event(egui::Event::ModifiersChanged(Default::default()));
        h.run_steps(3);
    }
    assert_eq!(app(&mut h).chosen(), [all[0], all[1], all[3]]);
    h.get_by_label("3 captions");
    settle(&mut h);
    shot(&mut h, "42-group");

    let spans = |h: &mut H| app(h).doc.captions.iter().map(|c| c.span().unwrap()).collect::<Vec<_>>();
    let was = spans(&mut h);
    let r = app(&mut h).timeline.block(all[1]).unwrap();
    drag(&mut h, r.center(), r.center() + vec2(90.0, 0.0));
    let now = spans(&mut h);
    let by = now[1].0 - was[1].0;
    assert!(by > 0.3 && now[2] == was[2]);
    for i in [0, 1, 3] {
        assert!((now[i].0 - was[i].0 - by).abs() < 1e-9 && (now[i].1 - was[i].1 - by).abs() < 1e-9);
    }
    h.key_press(Key::Num2);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc.captions.iter().map(|c| c.speaker).collect::<Vec<_>>(), [1, 1, 0, 1]);
    h.key_press(Key::Delete);
    h.run_steps(3);
    assert_eq!(ids(&mut h), [all[2]]);
    app(&mut h).undo(false);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.run_steps(3);
    assert_eq!(app(&mut h).chosen().len(), 4);
    // An ordinary click is about one caption again.
    let r = app(&mut h).timeline.block(all[2]).unwrap();
    drag(&mut h, r.center(), r.center());
    assert_eq!(app(&mut h).chosen(), [all[2]]);
}

#[test]
fn a_caption_can_be_repeated() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let id = app_id(&mut h, 1);
    app(&mut h).selected = Some(id);
    h.key_press(Key::L);
    h.run_steps(2);
    let (mut last, mut rounds) = (0.0, 0);
    wait(&mut h, "two rounds", |a| {
        assert!(a.t >= 2.1 && a.t < 3.3, "{}", a.t);
        rounds += (a.t < last - 0.3) as u32;
        last = a.t;
        rounds == 2
    });
    h.key_press(Key::Space);
    h.run_steps(3);
    assert!(app(&mut h).looping.is_none() && app(&mut h).player.is_none());
}

#[test]
fn find_and_replace() {
    let (mut h, _d, _v) = ready(6, FOUR);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::F);
    h.run_steps(4);
    assert!(h.ctx.text_edit_focused());
    h.event(egui::Event::Text("MONEY".into()));
    h.run_steps(3);
    h.get_by_label("3 found. Enter goes to the next.");
    let all = ids(&mut h);
    app(&mut h).selected = Some(all[0]);
    for want in [all[1], all[3], all[0]] {
        h.key_press(Key::Enter);
        h.run_steps(3);
        assert_eq!(app(&mut h).selected, Some(want));
    }
    settle(&mut h);
    shot(&mut h, "43-find");
    app(&mut h).find.as_mut().unwrap().with = "cash".into();
    h.run_steps(2);
    click(&mut h, "All");
    let texts: Vec<_> = app(&mut h).doc.captions.iter().map(|c| c.text.clone()).collect();
    assert_eq!(texts, ["we need cash right now", "no cash", "give it", "monkey cash"]);
    app(&mut h).undo(false);
    assert_eq!(app(&mut h).doc.captions[1].text, "no Money", "one undo puts it all back");
    click(&mut h, "Close");
    assert!(app(&mut h).find.is_none());
}

#[test]
fn enter_finishes_and_shift_enter_adds_a_line() {
    let (mut h, _d, _v) = ready(3, FOUR);
    let id = app_id(&mut h, 2);
    app(&mut h).select(id, false);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert!(h.ctx.text_edit_focused());
    h.key_press_modifiers(egui::Modifiers::SHIFT, Key::Enter);
    h.run_steps(2);
    h.event(egui::Event::Text("back".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(!h.ctx.text_edit_focused());
    assert_eq!(app(&mut h).doc.captions[2].text, "give it\nback");
}

#[test]
fn looks_friends_sizes_and_videos_are_remembered() {
    let (mut h, d, video) = ready(3, FOUR);
    app(&mut h).doc.speakers[0].color = [1, 2, 3];
    app(&mut h).doc.style.size = 0.15;
    app(&mut h).settings.sizes.left = Some(300.0);
    h.run_steps(3);
    app(&mut h).shut_down();
    let file = app(&mut h).settings_file.clone();

    let mut again = App::with_settings(&egui::Context::default(), file);
    assert_eq!((again.recent.as_slice(), again.settings.sizes.left), (&[video][..], Some(300.0)));
    let tall = clip(d.path(), "tall.mp4", "360x640", 1);
    let wide = clip(d.path(), "wide.mp4", "640x360", 1);
    again.open_video(&tall);
    assert_eq!(again.doc.style, cue::model::Style::for_frame(360, 640), "vertical videos have their own look");
    again.open_video(&wide);
    assert_eq!(again.doc.style.size, 0.15);
    // Written by Whisper, everyone starts as "Speaker 1". One click names them.
    again.doc.speaker_index("Speaker 1");
    let friends = again.absent_friends();
    assert_eq!(friends.len(), 3);
    let kai = friends.iter().find(|f| f.name == "Kai").unwrap();
    again.add_friend(kai);
    assert_eq!((again.doc.speakers.len(), again.doc.speakers[0].name.as_str(), again.doc.speakers[0].color), (1, "Kai", [1, 2, 3]));
}

#[test]
fn recent_videos_are_offered() {
    let (mut h, _d, video) = ready(2, FOUR);
    app(&mut h).info = None;
    app(&mut h).recent = vec![video];
    h.run_steps(3);
    shot(&mut h, "44-recent");
    click(&mut h, "v.mp4");
    assert!(app(&mut h).info.is_some() && app(&mut h).doc.captions.len() == 4);
}

#[test]
fn the_phone_guide_shows_only_on_vertical_video() {
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "tall.mp4", "720x1280", 2);
    let mut h = start();
    load(&mut h, &video);
    click(&mut h, "Use this transcript");
    app(&mut h).dialog = None;
    app(&mut h).doc.style.outline = true;
    app(&mut h).seek(1.3);
    settle(&mut h);
    let at = on_video(&mut h, 0.5, 0.68);
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.hover_at(at + vec2(30.0, 60.0));
    settle(&mut h);
    shot(&mut h, "45-guide");
    assert!(app(&mut h).drag.is_some());
    h.drop_at(at + vec2(30.0, 60.0));
    h.run_steps(3);
}

/// Emoji show in colour in the video, the list and the box for typing.
#[test]
fn emoji_can_be_typed() {
    let (mut h, _d, _v) = ready(3, "[00:00.00 - 00:02.00] Kai: no way 😂🍉 👨‍👩‍👧 bro 🇹🇭\n[00:01.00 - 00:02.00] Zach: yo 🫨\n");
    let id = app(&mut h).doc.captions[1].id;
    app(&mut h).edit(id);
    h.run_steps(3);
    h.event(egui::Event::Text("🩷👍🏽".into()));
    h.run_steps(3);
    assert!(app(&mut h).doc.captions[1].text.contains("🩷👍🏽"));
    assert!(h.query_by_label_contains("missing some of these").is_none(), "no warning about emoji");
    app(&mut h).seek(1.5);
    settle(&mut h);
    shot(&mut h, "emoji");
}

/// The spot in each video and the volume are there again next time.
#[test]
fn continues_where_it_was_left() {
    let (mut h, _d, video) = ready(6, FOUR);
    let other = clip(video.parent().unwrap(), "other.mp4", "320x240", 2);
    app(&mut h).volume = 0.3;
    app(&mut h).seek(2.5);
    app(&mut h).open_video(&other);
    h.run_steps(3);
    assert_eq!(app(&mut h).t, 0.0, "a new video starts at the start");
    app(&mut h).seek(2.0);
    app(&mut h).shut_down();
    let file = app(&mut h).settings_file.clone();

    let mut again = App::with_settings(&eframe::egui::Context::default(), file);
    assert_eq!(again.volume, 0.3);
    again.open_video(&video);
    assert_eq!(again.t, 2.5);
    again.open_video(&other);
    assert_eq!(again.t, 0.0, "watched to the end, so from the start");
}

#[test]
fn f11_goes_fullscreen_even_while_typing() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let id = app_id(&mut h, 0);
    app(&mut h).edit(id);
    h.run_steps(3);
    // Only the press: the answer has to be read in the same frame.
    h.event(egui::Event::Key { key: Key::F11, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
    h.step();
    let asked = h.output().viewport_output.values().flat_map(|v| &v.commands).any(|c| *c == egui::ViewportCommand::Fullscreen(true));
    assert!(asked);
}

#[test]
fn start_screen_fits_a_small_window() {
    let mut h = start();
    app(&mut h).recent = (1..=5).map(|i| format!("/videos/clip {i}.mp4").into()).collect();
    h.set_size(vec2(960.0, 620.0));
    h.run_steps(3);
    shot(&mut h, "33-start-small");
    let last = h.get_by_label("clip 5.mp4").rect();
    assert!(last.bottom() < 615.0, "{last:?}");
}
