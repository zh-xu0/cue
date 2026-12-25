//! Captions that move, the sound track, and swear words that are allowed.
use super::fixes::ready;
use super::losses::press;
use super::*;
use cue::censor::Level;
use cue::effect::{Effect, Kind, Look};
use cue::model;
use eframe::egui::{accesskit::Role, Modifiers};

const TWO: &str = "[00:01.00 - 00:03.00] Kai: no way\n[00:03.20 - 00:04.40] Zach: what is that\n";

fn choose(h: &mut H, i: usize) {
    let id = app_id(h, i);
    app(h).select(id, true);
    h.run_steps(3);
}
fn kinds(all: &[Effect]) -> Vec<Kind> {
    all.iter().map(|e| e.kind).collect()
}
fn own(h: &mut H) -> Vec<Vec<Kind>> {
    app(h).doc.captions.iter().map(|c| kinds(&c.effects)).collect()
}
/// Adds one from the list, where "+ Add effect" is seen.
fn add(h: &mut H, name: &str) {
    h.get_by_label("Add effect").scroll_to_me();
    settle(h);
    click(h, "Add effect");
    settle(h);
    h.get_by_label(name).scroll_to_me();
    settle(h);
    click(h, name);
    settle(h);
}

#[test]
fn a_caption_can_shake() {
    let (mut h, _d, video) = ready(5, TWO);
    choose(&mut h, 0);
    h.hover_at(pos2(700.0, 5.0));
    settle(&mut h);
    let calm = h.render().unwrap();
    press(&mut h, Modifiers::NONE, Key::E);
    assert_eq!(own(&mut h), [vec![Kind::Shake], vec![]]);
    // It shows at once what that looks like, and then stands still again.
    assert!(app(&mut h).demo.is_some());
    std::thread::sleep(Duration::from_millis(400));
    h.step();
    let shaking = h.render().unwrap();
    shot(&mut h, "95-shake");
    wait(&mut h, "it is still again", |a| a.demo.is_none());
    settle(&mut h);
    let still = h.render().unwrap();
    let stage = app(&mut h).stage;
    let spots = || (stage.top() as u32..stage.bottom() as u32).flat_map(|y| (stage.left() as u32..stage.right() as u32).map(move |x| (x, y)));
    let moved = spots().filter(|&(x, y)| calm.get_pixel(x, y) != shaking.get_pixel(x, y)).count();
    let left = spots().filter(|&(x, y)| calm.get_pixel(x, y) != still.get_pixel(x, y)).count();
    assert!(moved > 500 && left < 50, "{moved} {left}");
    app(&mut h).save_now();
    assert_eq!(kinds(&model::load(&model::project_path(&video)).unwrap().captions[0].effects), [Kind::Shake]);
    // What is split keeps shaking in both halves.
    app(&mut h).seek(2.0);
    press(&mut h, Modifiers::NONE, Key::S);
    assert_eq!(own(&mut h), [vec![Kind::Shake], vec![Kind::Shake], vec![]]);
    app(&mut h).undo(false);
    h.run_steps(2);
    choose(&mut h, 0);
    press(&mut h, Modifiers::NONE, Key::E);
    assert_eq!((own(&mut h)[0].len(), app(&mut h).message()), (0, "It does not shake any more.".into()));
}

#[test]
fn effects_are_chosen_like_a_font_and_go_on_top_of_each_other() {
    let (mut h, _d, _v) = ready(5, TWO);
    choose(&mut h, 0);
    click(&mut h, "Style");
    settle(&mut h);
    // It begins with the bounce, and its sliders.
    assert_eq!(app(&mut h).doc.style.effects, [Effect::new(Kind::Pop)]);
    h.get_by_role_and_label(Role::Slider, "Pop: Bounce").scroll_to_me();
    settle(&mut h);
    shot(&mut h, "100-effects");
    // Another one in its place has other sliders.
    click(&mut h, "Pop");
    std::thread::sleep(Duration::from_millis(400));
    settle(&mut h);
    shot(&mut h, "101-choose-effect");
    click(&mut h, "Slide in");
    assert_eq!(app(&mut h).doc.style.effects, [Effect::new(Kind::SlideIn)]);
    assert!(app(&mut h).demo.is_some() && h.query_by_label("Pop: Bounce").is_none());
    h.get_by_role_and_label(Role::Slider, "Slide in: Distance");
    // One on top of the other.
    add(&mut h, "Sway");
    add(&mut h, "Fade out");
    let all = kinds(&app(&mut h).doc.style.effects);
    assert_eq!(all, [Kind::SlideIn, Kind::Sway, Kind::FadeOut]);
    // The new one is in view with its slider.
    assert!(h.get_by_role_and_label(Role::Slider, "Fade out: Length").rect().bottom() < app(&mut h).stage.bottom() + 100.0);
    shot(&mut h, "102-three-effects");
    let m = app(&mut h).layout()[0].motion(2.0);
    assert!(m.rise.0 > 0.0 && m.fade == (200, 200) && m.turn.len() > 10);
    h.get_by_label("Remove Sway").scroll_to_me();
    settle(&mut h);
    click(&mut h, "Remove Sway");
    assert_eq!(kinds(&app(&mut h).doc.style.effects), [Kind::SlideIn, Kind::FadeOut]);
    app(&mut h).undo(false);
    h.run_steps(2);
    assert_eq!(kinds(&app(&mut h).doc.style.effects), all);
    // Esc closes the list and changes nothing.
    h.get_by_label("Add effect").scroll_to_me();
    settle(&mut h);
    click(&mut h, "Add effect");
    h.run_steps(2);
    assert!(app(&mut h).effect_list.is_some());
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(app(&mut h).effect_list.is_none() && app(&mut h).selected.is_some() && app(&mut h).doc.style.effects.len() == 3);
    // Without any, they are just there. And there is an end to it.
    for name in ["Slide in", "Sway", "Fade out"] {
        h.get_by_label(&format!("Remove {name}")).scroll_to_me();
        settle(&mut h);
        click(&mut h, &format!("Remove {name}"));
    }
    assert_eq!(app(&mut h).layout()[0].motion(2.0).at(0.0), Look::STILL);
    for _ in 0..7 {
        app(&mut h).doc.style.effects.push(Effect::new(Kind::Shake));
    }
    choose(&mut h, 0);
    add(&mut h, "Shake");
    assert_eq!(app(&mut h).doc.style.effects.len(), 8);
    assert!(h.query_by_label("Add effect").is_none());
}

#[test]
fn an_effect_slider_shows_what_it_does() {
    let (mut h, _d, _v) = ready(5, TWO);
    choose(&mut h, 0);
    click(&mut h, "Style");
    settle(&mut h);
    h.get_by_role_and_label(Role::Slider, "Pop: Length").scroll_to_me();
    settle(&mut h);
    let s = h.get_by_role_and_label(Role::Slider, "Pop: Length").rect();
    h.drag_at(s.left_center() + vec2(8.0, 0.0));
    h.step();
    h.hover_at(s.center());
    h.step();
    // As if it had just begun: a slow computer may need a while for a picture.
    let began = std::time::Instant::now();
    app(&mut h).demo.as_mut().unwrap().1 = began;
    h.hover_at(s.center() + vec2(20.0, 0.0));
    h.step();
    // It goes on while the slider moves, and does not start over each time.
    assert_eq!(app(&mut h).demo.as_ref().unwrap().1, began);
    h.drop_at(s.center() + vec2(20.0, 0.0));
    h.run_steps(2);
    let e = app(&mut h).doc.style.effects[0];
    assert!(e.pace > 200.0 && e.amount == 120.0, "{e:?}");
    // The next video begins with it.
    assert_eq!(app(&mut h).settings.wide.as_ref().map(|s| s.effects.clone()), Some(vec![e]));
}

#[test]
fn several_captions_get_an_effect_together() {
    let (mut h, _d, _v) = ready(5, TWO);
    choose(&mut h, 1);
    h.get_by_label("Add effect").scroll_to_me();
    settle(&mut h);
    add(&mut h, "Sway");
    assert_eq!(own(&mut h), [vec![], vec![Kind::Sway]]);
    settle(&mut h);
    shot(&mut h, "96-own-effect");
    // The list closes when another caption is chosen.
    click(&mut h, "Add effect");
    choose(&mut h, 0);
    assert!(app(&mut h).effect_list.is_none());
    app(&mut h).choose_all();
    settle(&mut h);
    shot(&mut h, "97-several-effects");
    assert_eq!(app(&mut h).own_effects(), None);
    add(&mut h, "Pulse");
    assert_eq!(own(&mut h), [vec![Kind::Pulse], vec![Kind::Sway, Kind::Pulse]]);
    // E gives it to those that do not have it yet, and then takes it from all.
    let id = app_id(&mut h, 1);
    app(&mut h).select_only(Some(id));
    press(&mut h, Modifiers::NONE, Key::E);
    app(&mut h).choose_all();
    press(&mut h, Modifiers::NONE, Key::E);
    assert_eq!(own(&mut h), [vec![Kind::Pulse, Kind::Shake], vec![Kind::Sway, Kind::Pulse, Kind::Shake]]);
    press(&mut h, Modifiers::NONE, Key::E);
    assert_eq!(own(&mut h), [vec![Kind::Pulse], vec![Kind::Sway, Kind::Pulse]]);
    // Those of all captions stay below them.
    let all = app(&mut h).layout();
    assert_eq!(kinds(&all[1].effects), [Kind::Pop, Kind::Sway, Kind::Pulse]);
}

/// A video with a quiet game on the first track, and a voice on the second.
fn game(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    let ok = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=5", "-f", "lavfi", "-i", "anullsrc=d=5", "-f", "lavfi", "-i", "sine=300:d=5"])
        .args(["-map", "0", "-map", "1", "-map", "2", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .args(["-metadata:s:a:0", "title=Game", "-metadata:s:a:1", "title=Mic"])
        .arg(&p)
        .status();
    assert!(ok.unwrap().success());
    p
}

fn loud(h: &mut H) -> bool {
    app(h).wave.as_ref().is_some_and(|w| w.shape(1.0, 2.0, 1)[0] > 0.05)
}

#[test]
fn the_sound_track_can_be_chosen() {
    let tmp = TempDir::new().unwrap();
    let video = game(tmp.path(), "game.mkv");
    let mut h = start();
    load(&mut h, &video);
    settle(&mut h);
    // The first track is used until somebody chooses, and nothing is saved about it.
    assert!(app(&mut h).info.as_ref().unwrap().sound == 0 && app(&mut h).doc.sound.is_none() && !loud(&mut h));
    shot(&mut h, "92-sound-track");
    click(&mut h, "Sound track");
    settle(&mut h);
    shot(&mut h, "93-sound-tracks");
    click(&mut h, "Track 2: Mic");
    wait(&mut h, "the other sound", |a| a.wave.as_ref().is_some_and(|w| w.shape(1.0, 2.0, 1)[0] > 0.05));
    assert_eq!((app(&mut h).info.as_ref().unwrap().sound, app(&mut h).doc.sound), (1, Some(1)));
    click(&mut h, "Use this transcript");
    click(&mut h, "Continue");
    settle(&mut h);
    shot(&mut h, "94-timing-with-sound-track");
    h.get_by_label("Sound track");
    click(&mut h, "Close");
    // The menu has it as well, and a video that plays goes on playing.
    app(&mut h).play();
    wait(&mut h, "it plays", |a| a.player.is_some() && a.t > 0.2);
    app(&mut h).next_sound();
    h.run_steps(2);
    assert!(app(&mut h).info.as_ref().unwrap().sound == 0 && app(&mut h).player.is_some());
    app(&mut h).stop();
    settle(&mut h);
    click(&mut h, "Menu");
    settle(&mut h);
    shot(&mut h, "98-menu-with-sound-track");
    click(&mut h, "Next sound track");
    assert_eq!(app(&mut h).info.as_ref().unwrap().sound, 1);
    // Undone like everything else.
    app(&mut h).undo(false);
    h.run_steps(2);
    assert_eq!(app(&mut h).info.as_ref().unwrap().sound, 0);
    app(&mut h).undo(true);
    h.run_steps(2);
    app(&mut h).save_now();
    assert_eq!(model::load(&model::project_path(&video)).unwrap().sound, Some(1));
    // The next recording begins with the same one, and one without it is fine.
    let (next, plain) = (game(tmp.path(), "next.mkv"), clip(tmp.path(), "plain.mp4", "640x360", 5));
    app(&mut h).open_video(&next);
    h.run_steps(3);
    assert_eq!(app(&mut h).info.as_ref().unwrap().sound, 1);
    app(&mut h).open_video(&plain);
    h.run_steps(3);
    assert_eq!(app(&mut h).info.as_ref().unwrap().sound, 0);
    assert!(h.query_by_label("Sound track").is_none(), "there is nothing to choose");
}

#[test]
fn a_swear_word_can_be_allowed() {
    let (mut h, _d, _v) = ready(5, "[00:01.00 - 00:02.00] Kai: my ass\n[00:02.20 - 00:03.20] Zach: damn, you dumbass\n");
    let shown = |h: &mut H| app(h).layout().iter().map(|p| p.lines.join(" ")).collect::<Vec<_>>();
    click(&mut h, "Censor");
    click(&mut h, "High");
    click(&mut h, "See all swear words");
    h.get_by_label("ass").scroll_to_me();
    settle(&mut h);
    click(&mut h, "ass");
    assert_eq!(shown(&mut h), ["my ass", "d**n, you dumbass"], "with its forms");
    assert!(h.query_by_label("dumbass").is_none(), "only the main words are in the list");
    // Another one, and that one gets its stars again.
    click(&mut h, "damn");
    assert_eq!(shown(&mut h)[1], "damn, you dumbass");
    click(&mut h, "damn");
    assert_eq!(shown(&mut h)[1], "d**n, you dumbass");
    settle(&mut h);
    shot(&mut h, "99-allowed-words");
    click(&mut h, "Back");
    h.get_by_label("You allowed 1 word of CUE's list.");
    h.get_by_label("Censored in this video: 1 word");
    // Undone, and all at once.
    app(&mut h).undo(false);
    assert_eq!(shown(&mut h)[1], "damn, you dumbass");
    h.run_steps(2);
    click(&mut h, "See all swear words");
    h.get_by_label("Allow none").scroll_to_me();
    settle(&mut h);
    click(&mut h, "Allow none");
    assert!(app(&mut h).doc.censor.allowed.is_empty() && app(&mut h).doc.censor.level == Level::High);
    assert_eq!(shown(&mut h), ["my a*s", "d**n, you dumba*s"]);
    assert!(h.query_by_label("Allow none").is_none());
}

#[test]
fn the_list_of_effects_fits_in_a_small_window() {
    let (mut h, _d, _v) = ready(5, TWO);
    h.set_size(vec2(960.0, 480.0));
    app(&mut h).set_light(true);
    choose(&mut h, 0);
    h.get_by_label("Add effect").scroll_to_me();
    settle(&mut h);
    click(&mut h, "Add effect");
    settle(&mut h);
    shot(&mut h, "103-effects-small");
    // The last one can be reached, and the way back stays in view.
    h.get_by_label("Fade out").scroll_to_me();
    settle(&mut h);
    let (last, close) = (h.get_by_label("Fade out").rect(), h.get_by_label("Close the list of effects").rect());
    assert!(last.top() > close.bottom() && last.bottom() < 480.0, "{last:?} {close:?}");
    click(&mut h, "Fade out");
    settle(&mut h);
    shot(&mut h, "104-effect-small");
    assert_eq!(own(&mut h)[0], [Kind::FadeOut]);
}
