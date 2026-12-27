//! CUE tells the voices apart, and captions from a newer CUE.
use super::fixes::ready;
use super::losses::*;
use super::*;
use cue::app::Ask;
use cue::model;
use cue::settings::Friend;
use cue::timing::{Listener, Status, Turn, Voices, Word};
use cue::update::{State, Updater};
use eframe::egui::Modifiers;
use std::sync::{Arc, Mutex};

fn words() -> Vec<Word> {
    let word = |t: &str, s: f64| Word { text: t.into(), joined: false, start: s, end: s + 0.3 };
    vec![word("No", 1.0), word("way!", 1.3), word("Go", 2.5), word("on.", 2.8), word("Okay.", 4.0), word("What?", 5.0)]
}

/// The third voice begins first. The second one only coughs. In "okay" two talk.
fn turns() -> Vec<Turn> {
    let t = |start, end, voice| Turn { start, end, voice };
    vec![t(2.4, 3.2, 0), t(4.0, 4.3, 0), t(5.0, 5.3, 0), t(0.2, 0.4, 1), t(0.9, 1.7, 2), t(4.02, 4.3, 2)]
}

/// A window for a video of 6 seconds in which CUE is still listening.
fn listening() -> (H, TempDir, Arc<Mutex<Status>>) {
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "640x360", 6);
    let mut h = start();
    load(&mut h, &video);
    let status = Arc::new(Mutex::new(Status::Voices(None)));
    app(&mut h).writing = true;
    app(&mut h).listener = Some(Listener { status: status.clone(), cancel: Arc::default() });
    h.run_steps(3);
    (h, dir, status)
}

fn heard(voices: Voices) -> (H, TempDir) {
    let (mut h, dir, status) = listening();
    *status.lock().unwrap() = Status::Heard(words(), "en".into(), voices);
    h.run_steps(4);
    assert_eq!((texts(&mut h).len(), app(&mut h).dialog), (4, Some(Dialog::Colours)));
    (h, dir)
}

fn who(h: &mut H) -> Vec<(String, bool)> {
    let doc = &app(h).doc;
    doc.captions.iter().map(|c| (doc.speakers[c.speaker].name.clone(), c.unsure)).collect()
}

#[test]
fn every_voice_becomes_a_person() {
    let (mut h, _d) = heard(Voices::Heard(turns()));
    let p = |n: usize, unsure| (format!("Person {n}"), unsure);
    // In the order in which they say something, without the one who coughs.
    assert_eq!(who(&mut h), [p(1, false), p(2, false), p(2, true), p(2, false)]);
    assert_eq!(people(&mut h), ["Person 1", "Person 2"]);
    assert!(h.query_by_label("Who is who?").is_some());
    settle(&mut h);
    shot(&mut h, "100-voices");
    // Hearing them: first one that is sure, then the others.
    click(&mut h, "Hear Person 2");
    assert!(app(&mut h).player.is_some() && (2.4..3.2).contains(&app(&mut h).t), "{}", app(&mut h).t);
    click(&mut h, "Hear Person 2");
    assert!((4.9..5.5).contains(&app(&mut h).t));
    click(&mut h, "Hear Person 2");
    assert!((3.9..4.5).contains(&app(&mut h).t), "the unsure one comes last");
    click(&mut h, "Continue");
    assert!(app(&mut h).dialog.is_none() && app(&mut h).player.is_none(), "nobody talks on");
    settle(&mut h);
    shot(&mut h, "101-who");
    // Pressing the number takes the mark away, also if it was right.
    let id = app(&mut h).doc.captions[2].id;
    app(&mut h).select_only(Some(id));
    h.key_press(Key::Num2);
    h.run_steps(3);
    assert_eq!(who(&mut h)[2], p(2, false));
    // One undo for the mark, and one for everything that CUE wrote.
    app(&mut h).undo(false);
    assert!(who(&mut h)[2].1);
    app(&mut h).undo(false);
    assert!(app(&mut h).doc.captions.is_empty());
    app(&mut h).undo(true);
    assert_eq!(who(&mut h)[1], p(2, false));
}

#[test]
fn an_unsure_person_is_no_caption_to_fix() {
    let (mut h, _d) = heard(Voices::Heard(turns()));
    click(&mut h, "Continue");
    assert!(app(&mut h).doc.captions[2].unsure && h.query_by_label_contains("to fix").is_none());
    let id = app(&mut h).doc.captions[2].id;
    app(&mut h).select_only(Some(id));
    settle(&mut h);
    click(&mut h, "Right person");
    assert!(!app(&mut h).doc.captions[2].unsure && h.query_by_label("Right person").is_none());
}

#[test]
fn two_voices_with_one_name_are_one_person() {
    let (mut h, _d) = heard(Voices::Heard(turns()));
    app(&mut h).settings.friends = vec![Friend { name: "Mia".into(), color: [1, 2, 3] }];
    h.run_steps(2);
    // The list is for this row, and not for the first person without a name.
    click(&mut h, "Who is Person 2?");
    settle(&mut h);
    shot(&mut h, "102-names");
    click(&mut h, "Mia");
    assert_eq!((people(&mut h), app(&mut h).doc.speakers[1].color), (vec!["Person 1".to_string(), "Mia".into()], [1, 2, 3]));
    // Now she is in the list of the others too.
    click(&mut h, "Who is Person 1?");
    settle(&mut h);
    click(&mut h, "Mia");
    assert_eq!(people(&mut h), ["Mia"]);
    assert!(who(&mut h).iter().all(|w| w.0 == "Mia"));
    assert!(h.query_by_label("Who is who?").is_some(), "the window stays");
    click(&mut h, "Continue");
    assert_eq!(app(&mut h).dialog, None);
}

#[test]
fn the_captions_stay_when_the_voices_fail() {
    for voices in [Voices::Failed("no such program\n\nmore".into()), Voices::Skipped, Voices::Off, Voices::Heard(Vec::new())] {
        let failed = matches!(voices, Voices::Failed(_));
        let (mut h, _d) = heard(voices);
        assert!(who(&mut h).iter().all(|w| *w == ("Person 1".to_string(), false)));
        assert!(h.query_by_label("Who is who?").is_none() && h.query_by_label("Hear Person 1").is_none());
        assert_eq!(h.query_by_label_contains("CUE could not tell the voices apart").is_some(), failed);
        assert_eq!(app(&mut h).error, None);
        if failed {
            settle(&mut h);
            shot(&mut h, "103-failed");
        }
    }
}

#[test]
fn people_from_before_can_be_chosen_again() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:01.60] Kai: we need money\n");
    let colour = app(&mut h).doc.speakers[0].color;
    app(&mut h).write_captions(&words(), "en", Voices::Heard(turns()));
    h.run_steps(3);
    assert_eq!(people(&mut h), ["Person 1", "Person 2"]);
    app(&mut h).name_person(1, "Kai");
    assert_eq!((people(&mut h)[1].as_str(), app(&mut h).doc.speakers[1].color), ("Kai", colour));
    app(&mut h).undo(false);
    app(&mut h).undo(false);
    assert_eq!((people(&mut h), texts(&mut h)), (vec!["Kai".to_string()], vec!["we need money".to_string()]));
}

#[test]
fn telling_voices_apart_can_be_skipped_and_switched_off() {
    let (mut h, _d, status) = listening();
    shot(&mut h, "104-telling");
    assert!(h.query_by_label_contains("The words are done").is_some());
    click(&mut h, "Skip");
    let cancel = app(&mut h).listener.as_ref().unwrap().cancel.clone();
    assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
    *status.lock().unwrap() = Status::Cancelled;
    h.run_steps(4);
    assert_eq!(app(&mut h).dialog, Some(Dialog::Transcript));
    settle(&mut h);
    shot(&mut h, "105-switch");
    // Neither of the two models is here.
    assert!(!app(&mut h).settings.no_voices && h.query_by_label_contains("two models the first time (444 MB)").is_some());
    click(&mut h, "Tell the voices apart");
    assert!(app(&mut h).settings.no_voices && h.query_by_label_contains("a speech model the first time (335 MB)").is_some());
}

// ---- captions from a newer CUE

/// Captions with an effect that this CUE does not know.
fn from_the_future(needs: &str) -> (TempDir, PathBuf, PathBuf, String) {
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "640x360", 3);
    let p = model::project_path(&video);
    let text = r#"{"version": 3, "saved_by": "99.1.0", "needs": "NEEDS", "doc": {
        "speakers": [{"name": "Kai", "color": [255, 0, 0]}], "style": {"size": 0.2, "effects": [{"kind": "Explode", "amount": 1, "pace": 1}]},
        "captions": [{"id": 1, "speaker": 0, "text": "boom", "start": 0.5, "end": 1.5, "effects": [{"kind": "Explode", "amount": 1, "pace": 1}]}]}}"#;
    let text = text.replace("NEEDS", needs);
    std::fs::write(&p, &text).unwrap();
    (dir, video, p, text)
}

#[test]
fn captions_from_a_newer_cue_open_without_what_is_new() {
    let (dir, video, p, text) = from_the_future("99.0.0");
    let mut h = start();
    app(&mut h).open_video(&video);
    settle(&mut h);
    shot(&mut h, "106-newer");
    assert_eq!(app(&mut h).ask, Some(Ask::Newer(video.clone(), "99.1.0".into())));
    assert!(app(&mut h).info.is_none());
    // Not now: nothing is opened and nothing is changed.
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(app(&mut h).ask.is_none() && app(&mut h).info.is_none() && app(&mut h).dialog.is_none());
    assert_eq!((std::fs::read_to_string(&p).unwrap(), std::fs::read_dir(dir.path()).unwrap().count()), (text.clone(), 2));
    // A file that is dropped with the video waits for the answer.
    let words = dir.path().join("s.txt");
    std::fs::write(&words, "Mia: hi").unwrap();
    drop_files(&mut h, &[&video, &words]);
    settle(&mut h);
    click(&mut h, "Open anyway");
    settle(&mut h);
    let a = app(&mut h);
    assert!(a.info.is_some() && a.error.is_none() && a.dialog == Some(Dialog::Transcript) && a.draft == "Mia: hi");
    assert_eq!((a.doc.captions[0].text.as_str(), a.doc.captions[0].effects.len(), a.doc.style.size), ("boom", 0, 0.2));
    assert_eq!(a.doc.style.effects, cue::effect::Effect::usual());
    a.dialog = None;
    // The file changes only with the captions, and there is a copy of it.
    assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
    app(&mut h).doc.captions[0].text = "bang".into();
    app(&mut h).save_now();
    assert_eq!(model::load(&p).unwrap().captions[0].text, "bang");
    assert_eq!(std::fs::read_to_string(dir.path().join("v.mp4.cue.json.bak")).unwrap(), text);
}

#[test]
fn a_newer_cue_is_offered_for_newer_captions() {
    let (_d, video, p, text) = from_the_future("99.0.0");
    let mut h = start();
    app(&mut h).open_video(&video);
    settle(&mut h);
    app(&mut h).updates = Updater::new(&super::updates::github("99.1.0", vec![]), None);
    click(&mut h, "Update CUE");
    assert_eq!((app(&mut h).ask.clone(), app(&mut h).dialog), (None, Some(Dialog::Update)));
    wait(&mut h, "an answer", |a| matches!(a.updates.state(), State::Found(_)));
    settle(&mut h);
    assert!(h.query_by_label("CUE 99.1.0 is here").is_some());
    assert_eq!(std::fs::read_to_string(p).unwrap(), text);
}

/// Most versions change nothing about the captions, so there is nothing to say.
#[test]
fn a_newer_cue_alone_is_no_reason_to_ask() {
    let (_d, video, ..) = from_the_future("1.6.0");
    let mut h = start();
    app(&mut h).open_video(&video);
    h.run_steps(3);
    assert!(app(&mut h).ask.is_none() && app(&mut h).info.is_some());
    assert_eq!(texts(&mut h), ["boom"]);
}
