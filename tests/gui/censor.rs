//! Stars in swear words and in words of one's own.
use super::fixes::{ready, ready_in};
use super::looks::pixels;
use super::losses::{press, replace, texts, write};
use super::*;
use cue::censor::{Censor, Level};
use cue::{model, transcript};
use eframe::egui::{accesskit::Role, Modifiers};

const RUDE: &str = "[00:01.00 - 00:02.00] Kai: what the fuck is that\n[00:02.20 - 00:03.20] Zach: oh shit, a pineapple\n\
    [00:03.40 - 00:04.40] Kai: damn, you stepped in poop\n";

/// What the video shows, line by line.
fn shown(h: &mut H) -> Vec<String> {
    app(h).layout().iter().map(|p| p.lines.join(" ")).collect()
}
fn choose(h: &mut H, i: usize) {
    let id = app_id(h, i);
    app(h).select(id, true);
    h.run_steps(3);
}
fn own_words(h: &mut H, words: &str) {
    click(h, "Words to censor");
    replace(h, words);
}

#[test]
fn swear_words_get_stars_where_others_see_them() {
    let (mut h, _d, _v) = ready(5, RUDE);
    choose(&mut h, 0);
    let real = texts(&mut h);
    assert_eq!(shown(&mut h), real, "nothing is hidden at first");
    click(&mut h, "Censor");
    settle(&mut h);
    shot(&mut h, "80-censor-off");
    click(&mut h, "Low");
    settle(&mut h);
    shot(&mut h, "81-censor-low");
    assert_eq!(shown(&mut h), ["what the f**k is that", "oh shit, a pineapple", "damn, you stepped in poop"]);
    h.get_by_label("Censored in this video: 1 word");
    click(&mut h, "Medium");
    click(&mut h, "High");
    h.get_by_label("Censored in this video: 3 words");
    for word in ["d**n: 1", "f**k: 1", "s**t: 1"] {
        h.get_by_label(word);
    }
    click(&mut h, "Close");
    settle(&mut h);
    shot(&mut h, "82-censored");
    assert_eq!(shown(&mut h), ["what the f**k is that", "oh s**t, a pineapple", "d**n, you stepped in poop"]);
    // The list says the same, and the bar that it is on.
    h.get_by_label("Kai: what the f**k is that");
    h.get_by_label("Censor: High");
    // The words themselves are still there, to change them.
    assert_eq!(texts(&mut h), real);
    h.get_by(|n| n.value().as_deref() == Some(&real[0]) && n.label().as_deref() == Some("Caption text"));
    h.get_by_label("The video shows stars in this one.");
    press(&mut h, Modifiers::COMMAND, Key::C);
    app(&mut h).copy(false);
    assert!(app(&mut h).message().contains("\"what the f**k is that\""), "{}", app(&mut h).message());
    // Undo and redo go through the levels, and leave the captions alone.
    app(&mut h).undo(false);
    assert_eq!((app(&mut h).doc.censor.level, texts(&mut h)), (Level::Medium, real.clone()));
    for _ in 0..2 {
        app(&mut h).undo(false);
    }
    assert_eq!((app(&mut h).doc.censor.clone(), shown(&mut h)), (Censor::default(), real));
    h.run_steps(3);
    assert!(h.query_by_label("The video shows stars in this one.").is_none());
}

#[test]
fn words_of_ones_own_can_be_added() {
    let (mut h, _d, _v) = ready(5, RUDE);
    click(&mut h, "Censor");
    own_words(&mut h, "poop, Pineapple,");
    settle(&mut h);
    shot(&mut h, "83-own-words");
    h.get_by_label("Censored in this video: 2 words");
    h.get_by_label("p**eapple: 1");
    // Enter is done with the box, and Esc closes the window after that.
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!h.ctx.text_edit_focused() && app(&mut h).dialog == Some(Dialog::Censor));
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(app(&mut h).dialog, None);
    h.get_by_label("Censor: On");
    assert_eq!(shown(&mut h), ["what the fuck is that", "oh shit, a p**eapple", "damn, you stepped in p**p"]);
    // All that was typed in the box is one step.
    app(&mut h).undo(false);
    assert_eq!(app(&mut h).doc.censor, Censor::default());
    app(&mut h).undo(true);
    assert_eq!(app(&mut h).doc.censor, Censor { level: Level::Own, words: "poop, Pineapple,".into(), ..Default::default() });
    // Switched off, every word is back, and the list stays for the next time.
    click(&mut h, "Censor: On");
    click(&mut h, "Off");
    assert_eq!(shown(&mut h), texts(&mut h));
    assert!(h.query_by_label_contains("Censored in this video").is_none());
    settle(&mut h);
    shot(&mut h, "88-switched-off");
    // Taking a word out of the list does not switch it on again.
    click(&mut h, "Words to censor");
    press(&mut h, Modifiers::COMMAND, Key::End);
    press(&mut h, Modifiers::NONE, Key::Backspace);
    assert_eq!(app(&mut h).doc.censor, Censor { level: Level::Off, words: "poop, Pineapple".into(), ..Default::default() });
    press(&mut h, Modifiers::NONE, Key::Enter);
    click(&mut h, "Close");
    h.get_by_label("Kai: damn, you stepped in poop");
    click(&mut h, "Censor");
    click(&mut h, "Own words");
    h.get_by_label("Censored in this video: 2 words");
    // Words that are not there are no mistake, but it says so.
    own_words(&mut h, "apple");
    h.get_by_label("Censored in this video: 0 words");
}

#[test]
fn every_word_is_counted() {
    let script: String = ["fuck this", "FUCKING hell", "you motherfucker", "oh shit", "no poop, no poops", "fuck fuck"]
        .iter()
        .enumerate()
        .map(|(i, w)| format!("[00:0{i}.00 - 00:0{i}.90] Kai: {w}\n"))
        .collect();
    let (mut h, _d, _v) = ready(7, &script);
    click(&mut h, "Censor");
    click(&mut h, "Medium");
    own_words(&mut h, "poop, pineapple");
    settle(&mut h);
    h.get_by_label("Censored in this video: 8 words");
    for word in ["f**k: 5", "s**t: 1", "p**p: 2"] {
        h.get_by_label(word);
    }
    // The forms of a word are counted together, and it says which there are.
    let at = h.get_by_label("f**k: 5").rect().center();
    h.hover_at(at);
    settle(&mut h);
    shot(&mut h, "87-counted");
    h.get_by_label("f**k: 3\nf**king: 1\nmotherf**ker: 1");
    // Counted again once a caption has other words.
    click(&mut h, "Close");
    app(&mut h).doc.captions[0].text = "this shit".into();
    h.run_steps(2);
    click(&mut h, "Censor: Medium");
    for word in ["f**k: 4", "s**t: 2", "p**p: 2"] {
        h.get_by_label(word);
    }
}

#[test]
fn all_swear_words_can_be_seen() {
    let (mut h, _d, _v) = ready(5, RUDE);
    click(&mut h, "Censor");
    click(&mut h, "Medium");
    click(&mut h, "See all swear words");
    settle(&mut h);
    shot(&mut h, "89-all-words");
    // By level, as they are, and it says which are not hidden now.
    for (title, words) in [("Low", "fuck"), ("Medium", "wank"), ("High (off)", "bugger")] {
        let title = h.get_by_role_and_label(Role::Label, title).rect();
        assert!(title.bottom() < h.get_by_label(words).rect().top());
    }
    h.get_by_role_and_label(Role::RadioButton, "High").click();
    h.run_steps(4);
    assert!(h.query_by_label("High (off)").is_none() && app(&mut h).doc.censor.level == Level::High);
    // How they look in the video can be seen too.
    click(&mut h, "Show them with stars");
    settle(&mut h);
    shot(&mut h, "90-all-words-with-stars");
    for words in ["fuck", "wank", "bugger"] {
        h.get_by_label(words);
    }
    // The next time they are shown as they are again.
    click(&mut h, "Back");
    h.get_by_label("Censored in this video: 3 words");
    click(&mut h, "See all swear words");
    h.get_by_label("fuck");
    click(&mut h, "Close");
    click(&mut h, "Censor: High");
    h.get_by_label("Your own words");
}

#[test]
fn the_next_video_hides_the_same_words() {
    let (mut h, d, video) = ready(5, RUDE);
    click(&mut h, "Censor");
    click(&mut h, "Low");
    own_words(&mut h, "poop");
    click(&mut h, "Close");
    app(&mut h).save_now();
    let mine = Censor { level: Level::Low, words: "poop".into(), ..Default::default() };
    assert_eq!(model::load(&model::project_path(&video)).unwrap().censor, mine);
    let another = |name: &str| clip(d.path(), name, "320x180", 5);
    let (new, old) = (another("new.mp4"), another("old.mp4"));
    // An older CUE knew no censor, so its captions stay as they were.
    let mut project: serde_json::Value = serde_json::from_slice(&std::fs::read(model::project_path(&video)).unwrap()).unwrap();
    project["doc"].as_object_mut().unwrap().remove("censor").unwrap();
    std::fs::write(model::project_path(&old), project.to_string()).unwrap();
    for (video, censor) in [(&new, mine.clone()), (&old, Censor::default()), (&video, mine.clone())] {
        app(&mut h).open_video(video);
        h.run_steps(3);
        assert_eq!(app(&mut h).doc.censor, censor, "{video:?}");
    }
    let file = app(&mut h).settings_file.clone();
    assert_eq!(cue::settings::Settings::load(&file).censor, mine, "looking at an old one does not switch it off");
}

#[test]
fn exports_have_stars_and_the_transcript_window_has_the_words() {
    let (mut h, d, _v) = ready(5, &RUDE.replace("Zach", "Dickhead"));
    app(&mut h).doc.censor = Censor { level: Level::Medium, ..Default::default() };
    h.run_steps(3);
    for form in [transcript::Form::Srt, transcript::Form::Vtt, transcript::Form::Text] {
        let out = d.path().join("out.txt");
        app(&mut h).export_words(form, &out);
        let text = std::fs::read_to_string(&out).unwrap();
        for word in ["f**k", "s**t", "D**khead", "Kai", "pineapple"] {
            assert!(text.contains(word), "{word}: {text}");
        }
        assert!(!text.to_lowercase().contains("fuck") && !text.contains("shit") && !text.contains("Dick"), "{text}");
    }
    // What is changed there comes back into the captions.
    let before = texts(&mut h);
    click(&mut h, "Transcript");
    assert!(app(&mut h).draft.contains("Dickhead: oh shit, a pineapple"), "{}", app(&mut h).draft);
    app(&mut h).read_draft();
    app(&mut h).use_draft();
    assert_eq!(texts(&mut h), before);
    assert_eq!(app(&mut h).doc.censor.level, Level::Medium);
}

#[test]
fn the_real_words_can_be_typed_and_found() {
    let (mut h, _d, _v) = ready(5, RUDE);
    app(&mut h).doc.censor.level = Level::Medium;
    choose(&mut h, 0);
    let id = app_id(&mut h, 0);
    // The caption that is typed in shows its words, and no other one does.
    app(&mut h).edit_on_video(id, None);
    h.run_steps(3);
    assert!(app(&mut h).typing.is_some());
    assert_eq!(shown(&mut h)[..2], ["what the fuck is that", "oh s**t, a pineapple"]);
    write(&mut h, " fucking");
    shot(&mut h, "84-typing-a-hidden-word");
    assert_eq!(shown(&mut h)[0], "what the fuck is that fucking");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(shown(&mut h)[0], "what the f**k is that f**king");
    assert_eq!(texts(&mut h)[0], "what the fuck is that fucking");
    // Searching is for the words, not for the stars.
    app(&mut h).find = Some(cue::app::Find { what: "shit".into(), ..Default::default() });
    app(&mut h).find_next(false);
    let second = app_id(&mut h, 1);
    assert_eq!(app(&mut h).selected, Some(second));
}

#[test]
fn the_window_fits_when_cue_is_small() {
    let many: String = (0..40).map(|i| format!("Kai: shit damn piss crap dick cock ass hell fuck {i}\n")).collect();
    let (mut h, _d, _v) = ready_in(start(), 5, &many);
    h.set_size(vec2(960.0, 480.0));
    app(&mut h).doc.censor.level = Level::High;
    h.run_steps(3);
    shot(&mut h, "85-small-bar");
    // Nothing in the bar lies on something else.
    let of = |h: &mut H, label: &str| h.get_by_label(label).rect();
    let said = app(&mut h).message();
    let (censor, said, export) = (of(&mut h, "Censor: On"), of(&mut h, &said), of(&mut h, "Export"));
    assert!(censor.right() < said.left() && said.right() < export.left() && export.right() <= 960.0, "{censor:?} {said:?} {export:?}");
    click(&mut h, "Censor: On");
    own_words(&mut h, &"pineapple, ".repeat(60));
    settle(&mut h);
    shot(&mut h, "86-small-censor");
    let close = of(&mut h, "Close");
    assert!(of(&mut h, "Censor words").top() >= 0.0 && close.bottom() <= 480.0, "{close:?}");
    h.get_by_label("Censored in this video: 360 words");
    // Neither the scroll bar of the box nor the shade where its words go on
    // sticks out of the round corners: the box begins lower at its sides than in
    // its middle, and ends higher.
    let (left, above) = (of(&mut h, "See all swear words").left(), of(&mut h, "Your own words").bottom());
    let below = h.get_by_label_contains("In any language").rect().top();
    let mut around = |x: f32| {
        let line = pixels(&mut h, pos2(x, above), pos2(x, below));
        let window = |c: &&egui::Color32| **c == line[0];
        (line.iter().take_while(window).count(), line.iter().rev().take_while(window).count())
    };
    let middle = around(left + 200.0);
    for x in [left + 1.5, left + 478.5] {
        let side = around(x);
        assert!(side.0 > middle.0 + 2 && side.1 > middle.1 + 2, "at {x}: {side:?}, in the middle: {middle:?}");
    }
    // The list of all swear words scrolls, and the buttons stay in view.
    click(&mut h, "See all swear words");
    settle(&mut h);
    shot(&mut h, "91-small-all-words");
    let (top, back, close) = (of(&mut h, "Censor words").top(), of(&mut h, "Back"), of(&mut h, "Close"));
    assert!(top >= 0.0 && back.right() < close.left() && close.bottom() <= 480.0, "{top} {back:?} {close:?}");
}
