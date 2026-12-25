//! What people do without thinking: holding keys, giving two people one name,
//! opening two windows, closing in the middle of something.
use super::fixes::ready;
use super::*;
use cue::app::Ask;
use cue::model;
use eframe::egui::Modifiers;

const FOUR: &str = "[00:01.00 - 00:01.60] Kai: we need money\n[00:01.80 - 00:02.40] Zach: no money\n\
    [00:02.60 - 00:03.20] Kai: give it\n[00:03.40 - 00:04.00] Josh: monkey\n";

fn texts(h: &mut H) -> Vec<String> {
    app(h).doc.captions.iter().map(|c| c.text.clone()).collect()
}

fn names(h: &mut H) -> Vec<String> {
    app(h).doc.speakers.iter().map(|s| s.name.clone()).collect()
}

fn pick(h: &mut H, i: usize) -> u64 {
    let id = app_id(h, i);
    app(h).select(id, true);
    h.run_steps(3);
    id
}

/// A key that is held sends more and more presses.
fn hold(h: &mut H, key: Key, more: usize) {
    for repeat in std::iter::once(false).chain(std::iter::repeat_n(true, more)) {
        h.event(egui::Event::Key { key, physical_key: None, pressed: true, repeat, modifiers: Modifiers::NONE });
        h.run_steps(2);
    }
    h.event(egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

#[test]
fn holding_a_key_acts_once() {
    let (mut h, _d, _v) = ready(6, FOUR);
    pick(&mut h, 0);
    hold(&mut h, Key::Delete, 5);
    assert_eq!(texts(&mut h).len(), 3);
    // Moving along is what holding is for.
    pick(&mut h, 0);
    hold(&mut h, Key::ArrowDown, 1);
    let last = app_id(&mut h, 2);
    assert_eq!(app(&mut h).selected, Some(last));
}

#[test]
fn other_keys_together_with_a_letter_do_nothing() {
    let (mut h, _d, _v) = ready(6, FOUR);
    pick(&mut h, 0);
    app(&mut h).seek(1.3);
    for m in [Modifiers::SHIFT, Modifiers::ALT] {
        h.key_press_modifiers(m, Key::S);
        h.run_steps(2);
    }
    assert_eq!(texts(&mut h).len(), 4);
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(2);
    assert!(texts(&mut h).len() == 4 && app(&mut h).message().contains("Saved"));
}

#[test]
fn the_usual_keys_work() {
    let (mut h, _d, _v) = ready(6, FOUR);
    pick(&mut h, 1);
    h.key_press(Key::End);
    h.run_steps(2);
    let end = app(&mut h).duration();
    assert_eq!(app(&mut h).t, end);
    h.key_press(Key::Home);
    h.run_steps(2);
    assert_eq!(app(&mut h).t, 0.0);
    for _ in 0..2 {
        h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
        h.run_steps(2);
    }
    assert_eq!(app(&mut h).chosen().len(), 3);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
    h.run_steps(2);
    assert_eq!(app(&mut h).chosen().len(), 2);
    let whole = app(&mut h).timeline.view();
    h.key_press_modifiers(Modifiers::COMMAND, Key::Plus);
    h.run_steps(2);
    let near = app(&mut h).timeline.view();
    assert!(near.1 - near.0 < (whole.1 - whole.0) * 0.8);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num0);
    h.run_steps(2);
    assert_eq!(app(&mut h).timeline.view(), whole);
    h.key_press_modifiers(Modifiers::COMMAND, Key::H);
    h.run_steps(2);
    assert!(app(&mut h).find.is_some());
    app(&mut h).find = None;
    h.run_steps(2);
    h.key_press(Key::N);
    h.run_steps(4);
    assert!(texts(&mut h).len() == 5 && h.ctx.text_edit_focused(), "a new caption, ready to type in");
    h.event(egui::Event::Text("new".into()));
    h.run_steps(3);
    assert!(texts(&mut h).contains(&"new".to_string()));
    h.key_press(Key::Enter);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::E);
    h.run_steps(2);
    assert_eq!(app(&mut h).dialog, Some(Dialog::Export));
}

#[test]
fn enter_presses_the_main_button_but_not_while_typing() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).dialog = Some(Dialog::Colours);
    h.run_steps(4);
    let name = h.get_all_by_label_contains("Name of person").next().unwrap().rect().center();
    h.hover_at(name);
    h.drag_at(name);
    h.drop_at(name);
    h.run_steps(3);
    assert!(h.ctx.text_edit_focused());
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(app(&mut h).dialog, Some(Dialog::Colours), "this Enter only ended the typing");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(app(&mut h).dialog, None);
}

#[test]
fn joining_keeps_to_one_person() {
    let (mut h, _d, _v) = ready(6, FOUR);
    pick(&mut h, 0);
    h.key_press(Key::M);
    h.run_steps(3);
    assert_eq!(texts(&mut h), ["we need money give it", "no money", "monkey"]);
    assert_eq!(app(&mut h).doc.captions[0].span(), Some((1.0, 3.2)));
    // Zach says nothing else.
    pick(&mut h, 1);
    h.key_press(Key::M);
    h.run_steps(3);
    assert_eq!(texts(&mut h).len(), 3);
}

#[test]
fn two_people_with_one_name_become_one() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).doc.speakers[1].name = " kai".into();
    assert!(app(&mut h).renamed(1));
    h.run_steps(3);
    assert_eq!(names(&mut h), ["Kai", "Josh"]);
    assert_eq!(app(&mut h).doc.captions.iter().map(|c| c.speaker).collect::<Vec<_>>(), [0, 0, 0, 1]);
    app(&mut h).undo(false);
    h.run_steps(3);
    assert_eq!(names(&mut h), ["Kai", "Zach", "Josh"]);
}

#[test]
fn undo_shows_what_came_back() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let third = pick(&mut h, 2);
    h.key_press(Key::Delete);
    h.run_steps(3);
    pick(&mut h, 0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert_eq!((texts(&mut h).len(), app(&mut h).selected), (4, Some(third)));
}

#[test]
fn a_click_on_a_name_selects_everything_they_say() {
    let (mut h, _d, _v) = ready(6, FOUR);
    click(&mut h, "Select all of Kai");
    let (a, b) = (app_id(&mut h, 0), app_id(&mut h, 2));
    assert_eq!(app(&mut h).chosen(), [a, b]);
    shot(&mut h, "50-all-of-one");
}

#[test]
fn the_selection_follows_the_video() {
    let (mut h, _d, _v) = ready(6, FOUR);
    pick(&mut h, 0);
    app(&mut h).seek(1.0);
    h.key_press(Key::Space);
    let second = app_id(&mut h, 1);
    wait(&mut h, "the second caption", |a| a.selected == Some(second));
    assert!((1.8..2.6).contains(&app(&mut h).t), "{}", app(&mut h).t);
    // So a number belongs to what is heard now.
    h.key_press(Key::Num3);
    h.run_steps(1);
    assert_eq!(app(&mut h).doc.captions[1].speaker, 2);
    assert!(app(&mut h).player.is_some());
}

#[test]
fn numbers_play_the_next_caption_once() {
    let (mut h, _d, _v) = ready(6, FOUR);
    pick(&mut h, 0);
    h.key_press(Key::Num2);
    h.run_steps(2);
    let next = app_id(&mut h, 1);
    assert_eq!((app(&mut h).doc.captions[0].speaker, app(&mut h).selected), (1, Some(next)));
    assert!(app(&mut h).player.is_some());
    wait(&mut h, "the end of the caption", |a| a.player.is_none());
    assert!((2.2..2.4).contains(&app(&mut h).t), "{}", app(&mut h).t);
    assert_eq!(app(&mut h).selected, Some(next));
}

#[test]
fn tapping_one_person_and_skipping() {
    let (mut h, _d, _v) = ready(6, FOUR);
    let before = app(&mut h).doc.captions.clone();
    app(&mut h).retime_all = true;
    app(&mut h).selected = None;
    app(&mut h).tap_who = Some(0);
    app(&mut h).start_tap(true);
    h.run_steps(3);
    assert_eq!(app(&mut h).tap.as_ref().unwrap().queue.len(), 2);
    settle(&mut h);
    shot(&mut h, "51-tap-one");
    click(&mut h, "Skip");
    assert_eq!(app(&mut h).tap.as_ref().unwrap().done, 1);
    h.key_press(Key::ArrowDown);
    h.run_steps(3);
    assert!(app(&mut h).tap.is_none());
    assert!(app(&mut h).doc.captions == before, "skipping changes nothing");
}

#[test]
fn long_captions_fit_the_strip_and_the_end_is_explained() {
    let long = format!("[00:01.00 - 00:02.00] Kai: {}\nKai: x\n", "a rather long sentence ".repeat(7));
    let (mut h, _d, _v) = ready(3, &long);
    app(&mut h).start_tap(true);
    settle(&mut h);
    shot(&mut h, "52-tap-long");
    let end = app(&mut h).duration();
    app(&mut h).seek(end);
    h.run_steps(3);
    h.get_by_label("The video has ended. Redo a caption, or finish.");
    // Space does not begin again at the start, far from the captions left.
    h.key_press(Key::Space);
    h.run_steps(3);
    assert!(app(&mut h).player.is_none() && app(&mut h).t == end);
}

#[test]
fn a_new_transcript_forgets_the_old_selection() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).choose_all();
    app(&mut h).parsed = cue::transcript::parse(FOUR);
    app(&mut h).use_draft();
    app(&mut h).dialog = None;
    h.run_steps(3);
    h.key_press(Key::Delete);
    h.run_steps(3);
    assert_eq!(texts(&mut h).len(), 3);
}

#[test]
fn the_transcript_window_shows_what_is_there() {
    let (mut h, _d, _v) = ready(6, FOUR);
    app(&mut h).doc.captions[1].pos = Some([0.2, 0.3]);
    h.run_steps(3);
    let before = app(&mut h).doc.captions.clone();
    click(&mut h, "Transcript");
    assert!(app(&mut h).draft.contains("Zach: no money"));
    settle(&mut h);
    shot(&mut h, "53-current-transcript");
    // One word is changed; everything else stays exactly as it was.
    let changed = app(&mut h).draft.replace("give it", "give me that");
    app(&mut h).draft = changed;
    app(&mut h).read_draft();
    app(&mut h).use_draft();
    h.run_steps(3);
    let after = app(&mut h).doc.captions.clone();
    assert_eq!(after[2].text, "give me that");
    assert_eq!((after[1].pos, after[1].span(), after[3].span()), (Some([0.2, 0.3]), before[1].span(), before[3].span()));
}

#[test]
fn every_kind_of_transcript_file_is_opened() {
    let (mut h, d, _v) = ready(6, FOUR);
    let files = [
        ("a.txt", "[00:01.00 - 00:02.50] we need money\n"),
        ("a.srt", "1\n00:00:01,000 --> 00:00:02,500\nwe need money\n"),
        ("a.vtt", "WEBVTT\n\n00:01.000 --> 00:02.500\nwe need money\n"),
        ("a.sbv", "0:00:01.000,0:00:02.500\nwe need money\n"),
        ("a.md", "**Kai:** we need money\n"),
    ];
    for (name, words) in files {
        app(&mut h).dialog = None;
        app(&mut h).parsed = Default::default();
        let file = d.path().join(name);
        std::fs::write(&file, words).unwrap();
        app(&mut h).open_path(&file);
        h.run_steps(3);
        assert_eq!(app(&mut h).dialog, Some(Dialog::Transcript), "{name}");
        let line = app(&mut h).parsed.lines[0].clone();
        assert_eq!(line.text, "we need money", "{name}");
        assert!(line.start == Some(1.0) || name == "a.md", "{name}");
    }
}

#[test]
fn a_transcript_before_its_video_is_not_lost() {
    let (h, d, video) = ready(6, FOUR);
    drop(h);
    let file = d.path().join("new.txt");
    std::fs::write(&file, "Mia: something else").unwrap();
    // This video has captions already, so the new ones are only offered.
    let mut h = start();
    app(&mut h).open_transcript(&file);
    app(&mut h).open_video(&video);
    h.run_steps(3);
    assert_eq!((texts(&mut h).len(), app(&mut h).dialog), (4, Some(Dialog::Transcript)));
    assert_eq!(app(&mut h).parsed.lines.len(), 1);
}

#[test]
fn an_unsaved_project_is_not_left_without_asking() {
    let (mut h, d, video) = ready(6, FOUR);
    for p in [model::project_path(&video), model::spare_path(&video)] {
        let _ = std::fs::remove_file(&p);
        std::fs::create_dir_all(p.join("in the way")).unwrap();
    }
    app(&mut h).doc.captions[0].text = "important".into();
    h.run_steps(3);
    let other = clip(d.path(), "other.mp4", "640x360", 1);
    app(&mut h).open_video(&other);
    h.run_steps(3);
    assert!(matches!(app(&mut h).ask, Some(Ask::Open(_))));
    settle(&mut h);
    shot(&mut h, "54-ask-unsaved");
    click(&mut h, "Go back");
    assert_eq!(texts(&mut h)[0], "important");
    app(&mut h).open_video(&other);
    h.run_steps(3);
    click(&mut h, "Open anyway");
    assert!(app(&mut h).info.as_ref().unwrap().path.ends_with("other.mp4"));
    std::fs::remove_dir_all(model::spare_path(&video)).unwrap();
}

#[test]
fn two_windows_on_one_video_keep_both_versions() {
    for mine in [true, false] {
        let (mut h, d, video) = ready(6, FOUR);
        let project = model::project_path(&video);
        let mut theirs = model::load(&project).unwrap();
        theirs.captions[0].text = "from the other window".into();
        std::thread::sleep(Duration::from_millis(20));
        model::save(&theirs, None, &project).unwrap();
        app(&mut h).start_tap(true);
        app(&mut h).doc.captions[0].text = "from this window".into();
        wait(&mut h, "the question", |a| a.ask == Some(Ask::Changed));
        settle(&mut h);
        shot(&mut h, "55-ask-changed");
        click(&mut h, if mine { "Keep mine" } else { "Use the others" });
        let (kept, copy) = if mine { ("from this window", "from the other window") } else { ("from the other window", "from this window") };
        assert_eq!(texts(&mut h)[0], kept);
        assert_eq!(app(&mut h).tap.is_some(), mine, "the lines of the other version are not the ones that were tapped");
        assert_eq!(model::load(&project).unwrap().captions[0].text, kept);
        let files = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.path());
        let others: Vec<_> = files.filter(|p| *p != project).filter_map(|p| model::load(&p).ok()).collect();
        assert!(others.iter().any(|o| o.captions[0].text == copy), "a copy is kept");
    }
}

#[test]
fn a_damaged_project_is_kept() {
    let (h, d, video) = ready(6, FOUR);
    drop(h);
    let project = model::project_path(&video);
    std::fs::write(&project, "{ half of").unwrap();
    let mut h = start();
    app(&mut h).open_video(&video);
    h.run_steps(3);
    assert!(app(&mut h).error.as_ref().unwrap().contains("damaged"));
    settle(&mut h);
    shot(&mut h, "56-damaged");
    let copies = std::fs::read_dir(d.path()).unwrap().flatten().filter(|e| std::fs::read(e.path()).is_ok_and(|b| b == b"{ half of"));
    assert_eq!(copies.count(), 2);
}

#[test]
fn the_export_says_what_is_left_out() {
    let (mut h, _d, _v) = ready(6, &format!("{FOUR}Kai: no time\n[00:20.00 - 00:21.00] Kai: too late\n"));
    app(&mut h).doc.captions[1].text = " ".into();
    app(&mut h).open_export();
    settle(&mut h);
    shot(&mut h, "57-export-check");
    h.get_by_label_contains("3 captions will be left out");
    click(&mut h, "Show me");
    let id = app_id(&mut h, 1);
    assert_eq!((app(&mut h).dialog, app(&mut h).selected), (None, Some(id)));
}

#[test]
fn everything_fits_a_small_window_and_many_people() {
    let script: String = (0..14).map(|i| format!("[00:0{}.00 - 00:0{}.90] Person number {i}: caption {i}\n", i % 5, i % 5)).collect();
    let (mut h, _d, _v) = ready(6, &script);
    h.set_size(vec2(960.0, 620.0));
    pick(&mut h, 13);
    app(&mut h).reveal = true;
    settle(&mut h);
    shot(&mut h, "58-many-people");
    let id = app_id(&mut h, 13);
    let block = app(&mut h).timeline.block(id).expect("the row of the selected caption is in view");
    assert!(block.height() >= 12.0 && block.bottom() < 620.0, "{block:?}");
    click(&mut h, "Transcript");
    settle(&mut h);
    shot(&mut h, "59-transcript-small");
    let all = h.ctx.content_rect();
    for name in ["Use this transcript", "Cancel"] {
        let r = h.get_by_label(name).rect();
        assert!(all.contains_rect(r), "{name} is cut off: {r:?}");
    }
}

#[test]
fn transcript_and_timing_are_one_click_away() {
    let (mut h, _d, _v) = ready(6, FOUR);
    settle(&mut h);
    shot(&mut h, "60-bar");
    click(&mut h, "Timing");
    assert_eq!(app(&mut h).dialog, Some(Dialog::Timing));
    app(&mut h).dialog = None;
    let doc = &mut app(&mut h).doc;
    (doc.captions[0].start, doc.captions[0].end) = (None, None);
    settle(&mut h);
    assert!(h.query_by_label("Timing").is_none(), "one button, not two");
    shot(&mut h, "61-bar-untimed");
    click(&mut h, "1 without a time");
    assert_eq!(app(&mut h).dialog, Some(Dialog::Timing));
    app(&mut h).dialog = None;
    click(&mut h, "Transcript");
    assert_eq!(app(&mut h).dialog, Some(Dialog::Transcript));
}

#[test]
fn the_pause_button_is_symmetrical() {
    let (mut h, _d, _v) = ready(6, FOUR);
    for scale in [1.0, 1.25, 1.5, 2.0] {
        h.ctx.set_pixels_per_point(scale);
        settle(&mut h);
        app(&mut h).play();
        h.step();
        h.step();
        let r = h.get_by_label("Pause").rect();
        let img = h.render().unwrap();
        let at = |x: i32, y: i32| img.get_pixel(x as u32, y as u32).0;
        let mid = |v: f32| (v * scale).round() as i32;
        let (cx, cy) = (mid(r.center().x), mid(r.center().y));
        for y in 0..mid(12.0) {
            for x in 0..mid(12.0) {
                let same = [at(cx + x, cy + y), at(cx - 1 - x, cy + y), at(cx + x, cy - 1 - y)];
                assert!(same.iter().all(|p| p.iter().zip(same[0]).all(|(a, b)| a.abs_diff(b) <= 6)), "{x},{y} at {scale}: {same:?}");
            }
        }
        if scale == 1.0 {
            shot(&mut h, "62-pause");
        }
        app(&mut h).stop();
    }
}
