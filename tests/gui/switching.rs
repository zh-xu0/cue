//! Another video opens in the middle of something. What was begun belongs to
//! the video before, and what comes with the new one belongs to that.
use super::fixes::ready;
use super::losses::*;
use super::*;
use cue::app::{Ask, Picked, Then};
use cue::model::{self, Doc};
use cue::transcript::{self, Form};
use eframe::egui::Modifiers;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

const FOUR: &str = "[00:01.00 - 00:01.60] Kai: we need money\n[00:01.80 - 00:02.40] Zach: no money\n\
    [00:02.60 - 00:03.20] Kai: give it\n[00:03.40 - 00:04.00] Josh: monkey\n";

/// Another video, whose caption is saved beside it.
fn other(dir: &Path) -> PathBuf {
    let video = clip(dir, "other.mp4", "640x360", 6);
    let mut doc = Doc::default();
    transcript::apply(&transcript::parse("[00:00.00 - 00:05.00] Mia: other video"), &mut doc);
    model::save(&doc, None, &model::project_path(&video)).unwrap();
    video
}
/// Opens a video from a drive that is slow to answer.
fn begin(h: &mut H, video: &Path) {
    app(h).patience = Duration::ZERO;
    app(h).open_path(video);
    assert!(app(h).is_opening());
}
fn shown(h: &mut H) -> PathBuf {
    app(h).info.as_ref().unwrap().path.clone()
}

#[test]
fn a_transcript_typed_meanwhile_is_asked_about() {
    for yes in [false, true] {
        let (mut h, d, v) = ready(6, FOUR);
        let (b, words) = (other(d.path()), d.path().join("s.txt"));
        std::fs::write(&words, "Mia: came with it").unwrap();
        begin(&mut h, &b);
        app(&mut h).open_path(&words);
        app(&mut h).open_script();
        app(&mut h).draft += "Kai: twenty minutes of typing\n";
        app(&mut h).read_draft();
        wait(&mut h, "the question", |a| a.ask.is_some());
        assert_eq!(app(&mut h).ask, Some(Ask::Script(Then::Open(vec![b.clone(), words]))));
        assert!(app(&mut h).draft.contains("twenty minutes") && shown(&mut h) == v);
        app(&mut h).answer(yes);
        if yes {
            wait(&mut h, "the other video", |a| a.info.as_ref().unwrap().path == b && a.draft == "Mia: came with it");
        } else {
            settle(&mut h);
            assert!(app(&mut h).draft.contains("twenty minutes") && shown(&mut h) == v);
        }
    }
}

#[test]
fn a_transcript_chosen_meanwhile_is_for_the_new_video() {
    let (mut h, d, _v) = ready(6, FOUR);
    // A transcript, whatever its name ends in.
    let (b, words) = (other(d.path()), d.path().join("words.log"));
    std::fs::write(&words, "Mia: chosen for it").unwrap();
    begin(&mut h, &b);
    app(&mut h).pick(move |_| Some(Picked::Transcript(words)));
    std::thread::sleep(Duration::from_millis(5));
    wait(&mut h, "the transcript", |a| !a.is_opening() && a.dialog == Some(Dialog::Transcript));
    assert_eq!((app(&mut h).draft.clone(), shown(&mut h)), ("Mia: chosen for it".to_string(), b));
}

#[test]
fn a_file_name_is_for_the_video_it_was_chosen_for() {
    for words in [true, false] {
        let (mut h, d, _v) = ready(6, FOUR);
        let (b, out) = (other(d.path()), d.path().join("v.out"));
        std::fs::write(&out, "an older export of v").unwrap();
        let (to, chosen) = (out.clone(), Arc::new(AtomicBool::new(false)));
        let wait_for = chosen.clone();
        // Somebody looks for the folder, and another video opens meanwhile.
        app(&mut h).pick(move |_| {
            while !wait_for.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Some(if words { Picked::Words(Form::Srt, to) } else { Picked::Export(cue::export::Kind::Burned(Default::default()), to) })
        });
        drop_files(&mut h, &[&b]);
        assert_eq!(texts(&mut h), ["other video"]);
        chosen.store(true, Relaxed);
        wait(&mut h, "the answer", |a| a.message().contains("Another video is open now"));
        assert!(app(&mut h).job.is_none());
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "an older export of v");
    }
}

#[test]
fn a_font_dropped_with_a_video_is_for_that_video() {
    let (mut h, d, v) = ready(6, FOUR);
    let (b, font) = (other(d.path()), d.path().join("mine.ttf"));
    std::fs::write(&font, include_bytes!("../../assets/NotoSans-Bold.ttf")).unwrap();
    drop_files(&mut h, &[&font, &b]);
    let new = app(&mut h).doc.style.font.clone();
    let old = model::load(&model::project_path(&v)).unwrap().style.font;
    assert_eq!((old, new), (None, Some(font)));
}

#[test]
fn what_the_mouse_holds_stays_with_its_video() {
    for corner in [false, true] {
        let (mut h, d, _v) = ready(6, FOUR);
        let b = other(d.path());
        let id = app_id(&mut h, 0);
        app(&mut h).select(id, true);
        settle(&mut h);
        let p = app(&mut h).layout()[0].clone();
        let (x, y) = if corner { (p.x + p.width / 2.0, p.y + p.height() / 2.0) } else { (p.x, p.y) };
        // The corners are a little outside.
        let from = on_video(&mut h, x / 640.0, y / 360.0) + if corner { vec2(4.0, 4.0) } else { vec2(0.0, 0.0) };
        h.hover_at(from);
        h.step();
        h.drag_at(from);
        h.step();
        h.hover_at(from - vec2(20.0, 40.0));
        h.run_steps(2);
        assert!(if corner { app(&mut h).resize.is_some() } else { app(&mut h).drag.is_some() });
        app(&mut h).open_video(&b);
        let before = app(&mut h).doc.clone();
        for i in 1..5 {
            h.hover_at(from - vec2(20.0, 40.0 + 20.0 * i as f32));
            h.step();
        }
        h.drop_at(from - vec2(20.0, 120.0));
        h.run_steps(4);
        assert_eq!(app(&mut h).doc, before, "the corner: {corner}");
    }
}

#[test]
fn a_name_that_is_being_typed_stays_with_its_video() {
    let (mut h, d, _v) = ready(6, FOUR);
    let b = other(d.path());
    click(&mut h, "People");
    settle(&mut h);
    let at = h.get_all_by_label_contains("Name of person").next().unwrap().rect().center();
    click_at(&mut h, at);
    write(&mut h, " Jo");
    app(&mut h).open_video(&b);
    h.run_steps(2);
    write(&mut h, "hnson");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(people(&mut h), ["Mia"]);
}

#[test]
fn what_waits_for_a_video_goes_with_it() {
    let (mut h, d, _v) = ready(6, FOUR);
    let (first, words) = (other(d.path()), d.path().join("s.txt"));
    let (second, third) = (clip(d.path(), "b.mp4", "640x360", 2), clip(d.path(), "c.mp4", "640x360", 2));
    std::fs::write(&words, "Mia: words for the first video").unwrap();
    begin(&mut h, &first);
    app(&mut h).open_path(&words);
    // Somebody wants another one instead, which opens at once.
    app(&mut h).patience = Duration::from_secs(20);
    app(&mut h).open_path(&second);
    assert_eq!(shown(&mut h), second);
    begin(&mut h, &third);
    wait(&mut h, "the third", |a| a.info.as_ref().unwrap().path == third);
    assert_eq!(app(&mut h).draft, "");
}

/// The captions of the other one are from a newer CUE, and are opened anyway.
#[test]
fn what_is_typed_until_the_other_video_opens_is_saved() {
    let (mut h, d, v) = ready(6, FOUR);
    let b = other(d.path());
    let p = model::project_path(&b);
    let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
    (file["needs"], file["saved_by"]) = ("99.0.0".into(), "99.0.0".into());
    std::fs::write(&p, file.to_string()).unwrap();
    app(&mut h).open_video(&b);
    assert!(matches!(app(&mut h).ask, Some(Ask::Newer(..))) && shown(&mut h) == v);
    app(&mut h).patience = Duration::ZERO;
    app(&mut h).answer(true);
    assert!(app(&mut h).is_opening());
    // The last letters come just before the other video does, and no picture is drawn in between.
    app(&mut h).doc.captions[0].text = "typed at the last moment".into();
    std::thread::sleep(Duration::from_millis(1000));
    wait(&mut h, "the other video", |a| a.info.as_ref().unwrap().path == b);
    assert_eq!((texts(&mut h), app(&mut h).ask.clone()), (vec!["other video".to_string()], None));
    assert_eq!(model::load(&model::project_path(&v)).unwrap().captions[0].text, "typed at the last moment");
}
