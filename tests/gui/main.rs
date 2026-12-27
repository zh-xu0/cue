//! Drives the real interface headlessly. Set CUE_SHOTS to a folder to keep
//! screenshots, and CUE_CLIP to use a particular landscape video.
mod censor;
mod copying;
mod daily;
mod effects;
mod features;
mod fixes;
mod gaps;
mod habits;
mod keys;
mod looks;
mod losses;
mod mending;
mod playing;
mod presses;
mod repairs;
mod saving;
mod switching;
mod touching;
mod typing;
mod updates;
mod voices;

use cue::app::{App, Dialog, Scope};
use cue::tools::TempDir;
use eframe::egui::{self, pos2, vec2, Key, Pos2};
use egui_kittest::{kittest::Queryable, Harness};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

type H = Harness<'static, Option<App>>;

fn setup() {
    // Keep the tests away from the real settings folder. CUE itself removes
    // folders with such a name after two days, so none is left behind.
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("cue-{}-0-0", std::process::id()));
        // An earlier run may have had the same number.
        let _ = std::fs::remove_dir_all(&d);
        std::env::set_var("XDG_DATA_HOME", &d);
        std::env::set_var("LOCALAPPDATA", &d);
        choose_driver();
    });
}

/// Many windows at once lock up the NVIDIA driver for Linux, and the tests would
/// never end. So they use another one if there is one. CUE itself does not draw this way.
fn choose_driver() {
    if !cfg!(target_os = "linux") || std::env::var_os("VK_DRIVER_FILES").is_some() {
        return;
    }
    let folders = ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d"];
    let all = folders.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path());
    let others: Vec<PathBuf> = all.filter(|p| !p.to_string_lossy().contains("nvidia")).collect();
    if !others.is_empty() {
        std::env::set_var("VK_DRIVER_FILES", std::env::join_paths(others).unwrap());
    }
}

fn clip(dir: &Path, name: &str, size: &str, secs: u32) -> PathBuf {
    let p = dir.join(name);
    assert!(Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", &format!("testsrc2=s={size}:r=30:d={secs}")])
        .args(["-f", "lavfi", "-i", &format!("sine=300:d={secs}"), "-c:v", "libx264", "-preset", "ultrafast"])
        .args(["-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&p)
        .status()
        .unwrap()
        .success());
    p
}

/// Renames or deletes a video. Windows does that only when the last ffmpeg that
/// had it open is gone, which is a moment after its window.
fn once_free(mut what: impl FnMut() -> std::io::Result<()>) {
    let begun = Instant::now();
    while let Err(e) = what() {
        assert!(begun.elapsed().as_secs() < 10, "{e}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn start() -> H {
    build(false)
}

/// Tests share this lock, except the one that measures playback speed: that
/// one holds it alone, so the others cannot slow it down.
static COMPUTER: RwLock<()> = RwLock::new(());
thread_local! {
    static SHARE: RefCell<Option<RwLockReadGuard<'static, ()>>> = const { RefCell::new(None) };
}

fn build(foreign: bool) -> H {
    // Given back first: a test may open a second window.
    SHARE.set(None);
    SHARE.set(Some(COMPUTER.read().unwrap_or_else(|e| e.into_inner())));
    build_alone(foreign)
}

/// Every test remembers things in a file of its own.
fn own_settings() -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    cue::tools::data_dir().join(format!("settings-{n}.json"))
}

fn build_alone(foreign: bool) -> H {
    setup();
    // Short steps, or two clicks would be too far apart to be a double-click.
    let b = Harness::builder().with_step_dt(1.0 / 60.0);
    let b = if foreign { b.allow_missing_glyphs() } else { b };
    let mut h = b.with_size(vec2(1360.0, 860.0)).with_max_steps(30).wgpu().build_ui_state(
        |ui, app: &mut Option<App>| {
            let app = app.get_or_insert_with(|| {
                let mut a = App::with_settings(ui.ctx(), own_settings());
                a.volume = 0.0;
                a.patience = Duration::from_secs(20);
                a
            });
            app.frame(ui);
        },
        None,
    );
    h.run_steps(3);
    h
}

fn app(h: &mut H) -> &mut App {
    h.state_mut().as_mut().unwrap()
}

/// Steps until something is true, for work done on other threads.
fn wait(h: &mut H, what: &str, mut ok: impl FnMut(&mut App) -> bool) {
    let t = Instant::now();
    loop {
        h.step();
        if ok(app(h)) {
            h.run_steps(2);
            return;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn settle(h: &mut H) {
    for _ in 0..40 {
        h.step();
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn shot(h: &mut H, name: &str) {
    if let Some(d) = std::env::var_os("CUE_SHOTS") {
        h.render().unwrap().save(Path::new(&d).join(format!("{name}.png"))).unwrap();
    }
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(4);
}

fn menu(h: &mut H, label: &str) {
    click(h, "Menu");
    // It lies over what may have the same name.
    h.get_all_by_label(label).last().unwrap().click();
    h.run_steps(4);
}

fn drag(h: &mut H, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.step();
    h.drag_at(a);
    h.step();
    for i in 1..=6 {
        h.hover_at(a + (b - a) * (i as f32 / 6.0));
        h.step();
    }
    h.drop_at(b);
    h.run_steps(3);
}

/// Screen position of a point given in video fractions.
fn on_video(h: &mut H, x: f32, y: f32) -> Pos2 {
    let r = app(h).stage;
    r.min + vec2(r.width() * x, r.height() * y)
}

const SCRIPT: &str = "[00:01.00 - 00:03.00] Kai: yo go sell that\n[00:01.50 - 00:03.00] Zach: 30K!!!!!!!\n\
    [00:04.00 - 00:05.00] Kai: we need money\nJosh: OH MY GOD!?\nZach: no such thing\n";

fn load(h: &mut H, video: &Path) {
    app(h).open_video(video);
    h.run_steps(4);
    assert_eq!(app(h).dialog, Some(Dialog::Transcript));
    app(h).draft = SCRIPT.into();
    app(h).parsed = cue::transcript::parse(SCRIPT);
    h.run_steps(4);
}

#[test]
fn landscape_flow() {
    let tmp = TempDir::new().unwrap();
    let made = clip(tmp.path(), "my vidéo 日本.mp4", "1280x720", 8);
    let video = std::env::var_os("CUE_CLIP").map_or(made, |c| {
        let to = tmp.path().join("clip.mp4");
        std::fs::copy(c, &to).unwrap();
        to
    });
    let mut h = build(true);
    shot(&mut h, "1-welcome");
    click(&mut h, "Credits and licences");
    shot(&mut h, "11-credits");
    click(&mut h, "Show all licence texts");
    shot(&mut h, "12-licences");
    click(&mut h, "Back to credits");
    click(&mut h, "Close");
    assert_eq!(app(&mut h).dialog, None);
    load(&mut h, &video);
    shot(&mut h, "2-transcript");
    click(&mut h, "Use this transcript");
    shot(&mut h, "3-colours");
    app(&mut h).doc.speakers[0].color = [120, 230, 255];
    app(&mut h).doc.speakers[1].color = [255, 255, 255];
    app(&mut h).doc.speakers[2].color = [0, 255, 0];
    click(&mut h, "Continue");
    assert_eq!(app(&mut h).dialog, Some(Dialog::Timing), "two lines have no time");
    shot(&mut h, "4-timing");
    click(&mut h, "Close");
    assert_eq!(app(&mut h).dialog, None);

    // Both speakers show at once, stacked.
    app(&mut h).seek(2.0);
    let first = app(&mut h).doc.captions[0].id;
    app(&mut h).selected = Some(first);
    wait(&mut h, "first picture", |a| a.picture.is_some());
    settle(&mut h);
    shot(&mut h, "5-main");

    // Switching the theme is remembered and leaves the project alone.
    let doc = app(&mut h).doc.clone();
    menu(&mut h, "Light theme");
    assert!(app(&mut h).settings.light && app(&mut h).doc == doc);
    let file = app(&mut h).settings_file.clone();
    assert!(App::with_settings(&egui::Context::default(), file).settings.light);
    cue::ui::theme(&app(&mut h).ctx.clone(), true);
    h.run_steps(2);
    shot(&mut h, "13-light");
    click(&mut h, "Keyboard shortcuts");
    settle(&mut h);
    shot(&mut h, "25-shortcuts-light");
    click(&mut h, "Close");
    app(&mut h).dialog = Some(Dialog::Export);
    settle(&mut h);
    shot(&mut h, "14-light-export");
    app(&mut h).dialog = None;
    h.run_steps(2);
    menu(&mut h, "Dark theme");
    assert!(!app(&mut h).settings.light);

    assert_eq!(app(&mut h).doc.style, cue::model::Style::default(), "looking must not edit");

    // Drag one caption, then undo.
    assert_eq!(app(&mut h).scope, Scope::All, "everyone moves unless something else is chosen");
    click(&mut h, "This one");
    let before = app(&mut h).doc.clone();
    let info = app(&mut h).info.clone().unwrap();
    let a = app(&mut h);
    let spots = cue::layout::place(&a.doc, &a.font, info.width, info.height);
    let at = [spots[0].x / info.width as f32, spots[0].y / info.height as f32];
    let from = on_video(&mut h, at[0], at[1]);
    let to = on_video(&mut h, at[0] - 0.2, at[1] - 0.4);
    drag(&mut h, from, to);
    let p = app(&mut h).doc.captions[0].pos.expect("moved");
    assert!((p[0] - (at[0] - 0.2)).abs() < 0.01 && (p[1] - (at[1] - 0.4)).abs() < 0.01, "{p:?}");
    shot(&mut h, "6-dragged");
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc, before);

    // Moving everyone changes the shared position and leaves captions alone.
    click(&mut h, "Everyone");
    drag(&mut h, from, from - vec2(0.0, 60.0));
    let d = &app(&mut h).doc;
    assert!(d.captions.iter().all(|c| c.pos.is_none()) && d.style.pos[1] < before.style.pos[1]);
    app(&mut h).undo(false);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc, before, "one undo reverts the whole drag");

    // Drag a timeline block: later by the same amount at both ends.
    let id = app_id(&mut h, 2);
    let r = app(&mut h).timeline.block(id).unwrap();
    drag(&mut h, r.center(), r.center() + vec2(60.0, 0.0));
    let (s, e) = app(&mut h).doc.captions[2].span().unwrap();
    assert!(s > 4.05 && (e - s - 1.0).abs() < 1e-6, "{s} {e}");
    // And its end edge alone.
    let id = app_id(&mut h, 2);
    let r = app(&mut h).timeline.block(id).unwrap();
    drag(&mut h, pos2(r.right() - 2.0, r.center().y), pos2(r.right() + 40.0, r.center().y));
    let (s2, e2) = app(&mut h).doc.captions[2].span().unwrap();
    assert!(s2 == s && e2 > e, "{s2} {e2}");

    // Everything was saved: reopening restores it without asking for a transcript.
    let doc = app(&mut h).doc.clone();
    app(&mut h).open_video(&video);
    h.run_steps(3);
    assert_eq!(app(&mut h).doc, doc);
    assert_eq!(app(&mut h).dialog, None);

    // As if this computer had an AMD card.
    app(&mut h).cards = std::sync::Arc::new([Some(cue::export::Card::Amd); 2].into());
    click(&mut h, "Export");
    settle(&mut h);
    shot(&mut h, "7-export");
    click(&mut h, "MOV (ProRes)");
    assert!(h.query_by_label("Smaller file").is_none(), "ProRes has one quality");
    shot(&mut h, "7-export-prores");
    click(&mut h, "MP4 (H.265)");
    click(&mut h, "Smaller file");
    click(&mut h, "Use the AMD card (much faster, larger file)");
    assert!(app(&mut h).settings.use_card);
    shot(&mut h, "7-export-h265");
    let v = app(&mut h).settings.export;
    assert_eq!((v.format, v.small), (cue::export::Format::H265, true));
    let out = tmp.path().join("done.mp4");
    app(&mut h).start_export(cue::export::Kind::Burned(Default::default()), &out);
    wait(&mut h, "export", |a| !a.exporting());
    assert_eq!(app(&mut h).job.as_ref().unwrap().state(), cue::export::State::Done(out.clone()));
    assert!(out.is_file());
    shot(&mut h, "8-exported");
    h.get_by_label(&format!("In {}", tmp.path().display()));
    assert!(h.query_by_label_contains("The end may be missing").is_none());
    app(&mut h).job.as_ref().unwrap().cut_off.store(true, std::sync::atomic::Ordering::Relaxed);
    settle(&mut h);
    h.get_by_label_contains("The end may be missing");
    shot(&mut h, "8-exported-cut-off");
}

fn app_id(h: &mut H, i: usize) -> u64 {
    app(h).doc.captions[i].id
}

#[test]
fn vertical_tap_to_time() {
    let tmp = TempDir::new().unwrap();
    let video = clip(tmp.path(), "tall.mp4", "720x1280", 9);
    let mut h = start();
    load(&mut h, &video);
    click(&mut h, "Use this transcript");
    click(&mut h, "Continue");
    click(&mut h, "Start tapping");
    assert_eq!(app(&mut h).tap.as_ref().unwrap().queue.len(), 2);
    settle(&mut h);
    h.key_press(Key::Space); // starts the video
    h.run_steps(2);
    wait(&mut h, "playback", |a| a.player.is_some() && a.t > 4.6);
    h.key_down(Key::Space);
    h.run_steps(2);
    let pressed = app(&mut h).tap.as_ref().unwrap().pressed.expect("key is down");
    wait(&mut h, "half a second", |a| a.t > pressed + 0.5);
    shot(&mut h, "9-vertical-tap");
    if std::env::var_os("CUE_SHOTS").is_some() {
        let ctx = app(&mut h).ctx.clone();
        cue::ui::theme(&ctx, true);
        h.run_steps(2);
        shot(&mut h, "15-light-tap");
        cue::ui::theme(&ctx, false);
    }
    h.step();
    let released = app(&mut h).t;
    h.key_up(Key::Space);
    h.run_steps(2);
    let (a, b) = app(&mut h).doc.captions[3].span().expect("timed by tapping");
    assert!((a - (pressed - 0.12)).abs() < 1e-6 && b >= released && b - released < 0.5, "{pressed} {released}: {a} {b}");
    h.key_press(Key::Backspace);
    h.run_steps(2);
    assert!(app(&mut h).doc.captions[3].span().is_none(), "redo clears the line");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(app(&mut h).tap.is_none() && app(&mut h).player.is_none());
    app(&mut h).seek(2.0);
    settle(&mut h);
    shot(&mut h, "10-vertical");
}

#[test]
fn playback_keeps_real_time() {
    let tmp = TempDir::new().unwrap();
    let video = clip(tmp.path(), "v.mp4", "640x360", 6);
    let _alone = COMPUTER.write().unwrap_or_else(|e| e.into_inner());
    let mut h = build_alone(false);
    app(&mut h).open_video(&video);
    app(&mut h).dialog = None;
    app(&mut h).play();
    wait(&mut h, "start", |a| a.t > 0.3);
    let (t0, clock) = (app(&mut h).t, Instant::now());
    wait(&mut h, "two seconds", |a| a.t > t0 + 2.0);
    let real = clock.elapsed().as_secs_f64();
    assert!((real - 2.0).abs() < 0.25, "2 s of video took {real:.2} s");
    wait(&mut h, "stops at the end", |a| a.player.is_none());
    assert_eq!(app(&mut h).error, None);
}

#[test]
fn written_captions_and_number_keys() {
    let tmp = TempDir::new().unwrap();
    let video = clip(tmp.path(), "v.mp4", "640x360", 8);
    let mut h = start();
    app(&mut h).open_video(&video);
    h.run_steps(4);
    shot(&mut h, "16-no-transcript");
    let word = |t: &str, s: f64| cue::timing::Word { text: t.into(), joined: false, start: s, end: s + 0.3 };
    let words = [word("No", 1.0), word("way!", 1.3), word("Go", 3.0), word("on.", 3.3), word("Okay.", 5.0)];
    app(&mut h).writing = true;
    app(&mut h).write_captions(&words, "en", Default::default());
    h.run_steps(3);
    assert_eq!(app(&mut h).dialog, Some(Dialog::Colours));
    for _ in 0..2 {
        h.get_all_by_label("Add person").last().unwrap().click();
        h.run_steps(4);
    }
    shot(&mut h, "17-people");
    h.get_all_by_label_contains("Remove ").last().unwrap().click();
    h.run_steps(4);
    assert_eq!(app(&mut h).doc.speakers.len(), 2);
    click(&mut h, "Continue");
    assert_eq!(app(&mut h).dialog, None);
    let texts: Vec<_> = app(&mut h).doc.captions.iter().map(|c| c.text.clone()).collect();
    assert_eq!(texts, ["no way!", "go on", "okay"]);
    for k in [Key::Num2, Key::Num1, Key::Num2, Key::Num7] {
        h.key_press(k);
        h.run_steps(3);
    }
    let who: Vec<_> = app(&mut h).doc.captions.iter().map(|c| c.speaker).collect();
    assert_eq!(who, [1, 0, 1]);
}

/// The tests use a stand-in clipboard, so make sure the real one is built in.
#[test]
fn text_can_be_edited_from_anywhere() {
    let mut h = start();
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "1280x720", 6);
    load(&mut h, &video);
    click(&mut h, "Use this transcript");
    app(&mut h).dialog = None;
    settle(&mut h);
    let type_in = |h: &mut H, s: &str| {
        h.event(egui::Event::Text(s.into()));
        h.run_steps(3);
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(!h.ctx.text_edit_focused());
    };
    let double = |h: &mut H, at: Pos2| {
        h.hover_at(at);
        h.step();
        for _ in 0..2 {
            h.drag_at(at);
            h.step();
            h.drop_at(at);
            h.step();
        }
        h.run_steps(4);
        assert!(h.ctx.text_edit_focused(), "a double-click at {at:?} did not start editing");
    };
    // Enter, on the selected caption.
    let id = app_id(&mut h, 0);
    app(&mut h).select(id, true);
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert!(h.ctx.text_edit_focused());
    shot(&mut h, "21-edit-text");
    type_in(&mut h, " 1");
    assert_eq!(app(&mut h).doc.captions[0].text, "yo go sell that 1");

    // The caption on the video.
    app(&mut h).selected = None;
    app(&mut h).t = 1.4;
    settle(&mut h);
    let at = on_video(&mut h, 0.5, 0.85);
    double(&mut h, at);
    h.key_press(Key::End);
    h.step();
    type_in(&mut h, "2");
    assert_eq!(app(&mut h).doc.captions[0].text, "yo go sell that 12");

    // Its block on the timeline.
    settle(&mut h);
    let id = app_id(&mut h, 2);
    let at = app(&mut h).timeline.block(id).unwrap().center();
    double(&mut h, at);
    type_in(&mut h, " now");
    assert_eq!(app(&mut h).doc.captions[2].text, "we need money now");

    // Its row in the list.
    settle(&mut h);
    let at = app(&mut h).rows[1].1.center();
    double(&mut h, at);
    type_in(&mut h, "!");
    assert_eq!(app(&mut h).doc.captions[1].text, "30K!!!!!!!!");
}

#[test]
fn shortcuts_are_listed() {
    let mut h = start();
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "a longer file name for the video.mp4", "640x360", 2);
    load(&mut h, &video);
    app(&mut h).dialog = None;
    h.run_steps(3);
    click(&mut h, "Keyboard shortcuts");
    assert_eq!(app(&mut h).dialog, Some(Dialog::Shortcuts));
    h.get_by_label("Who said it");
    settle(&mut h);
    shot(&mut h, "22-shortcuts");
    click(&mut h, "Close");
    assert_eq!(app(&mut h).dialog, None);
    for open in [Some(Dialog::Shortcuts), None] {
        h.key_press(Key::F1);
        h.run_steps(3);
        assert_eq!(app(&mut h).dialog, open);
    }
    // The smallest window CUE allows.
    h.set_size(vec2(960.0, 620.0));
    settle(&mut h);
    shot(&mut h, "23-small-window");
    click(&mut h, "Keyboard shortcuts");
    settle(&mut h);
    shot(&mut h, "24-shortcuts-small");
}

#[test]
fn panels_can_be_resized() {
    let mut h = start();
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "1280x720", 6);
    load(&mut h, &video);
    click(&mut h, "Use this transcript");
    app(&mut h).dialog = None;
    app(&mut h).seek(2.0);
    settle(&mut h);
    click(&mut h, "Menu");
    shot(&mut h, "27-menu");
    // Large videos have one more choice, the longest of all.
    let small = app(&mut h).info.clone();
    app(&mut h).info.as_mut().unwrap().width = 7680;
    h.run_steps(3);
    let (row, other) = (h.get_by_label("Play with graphics card").rect(), h.get_by_label("Credits").rect());
    assert!(row.width() == other.width() && row.width() >= 250.0);
    shot(&mut h, "27-menu-large-video");
    h.set_size(vec2(960.0, 480.0));
    h.run_steps(4);
    shot(&mut h, "27-menu-small-window");
    let end = h.get_by_label_contains("Version ").rect().bottom();
    assert!(end < 476.0, "all of it fits in the smallest window: {end}");
    h.set_size(vec2(1360.0, 860.0));
    app(&mut h).info = small;
    h.run_steps(3);
    h.key_press(Key::Escape);
    click(&mut h, "People");
    shot(&mut h, "28-people");
    h.get_all_by_label_contains("Colour of ").next().unwrap().click();
    settle(&mut h);
    shot(&mut h, "29-colour");
    h.key_press(Key::Escape);
    click(&mut h, "Style");
    click(&mut h, "Shadow settings");
    shot(&mut h, "30-style");

    let window = egui::Rect::from_min_size(Pos2::ZERO, vec2(1360.0, 860.0));
    let now = |h: &mut H| cue::ui::places(app(h), window);
    let (a, picture) = (now(&mut h), app(&mut h).stage);
    let edge = a.timeline.center_top() - vec2(0.0, 5.0);
    drag(&mut h, edge, edge - vec2(0.0, 250.0));
    let b = now(&mut h);
    assert!((b.timeline.height() - a.timeline.height() - 250.0).abs() < 3.0, "the timeline grows upwards");
    assert!(app(&mut h).stage.height() < picture.height(), "the video makes room");
    settle(&mut h);
    shot(&mut h, "31-tall-timeline");

    for (from, by) in [(a.left.right() + 5.0, 60.0), (a.right.left() - 5.0, -60.0)] {
        drag(&mut h, pos2(from, 300.0), pos2(from + by, 300.0));
    }
    let c = now(&mut h);
    assert!((c.left.width() - a.left.width() - 60.0).abs() < 3.0 && (c.right.width() - a.right.width() - 60.0).abs() < 3.0);

    // Pulled far too far, everything still fits.
    let top = c.timeline.center_top() - vec2(0.0, 5.0);
    drag(&mut h, top, pos2(top.x, 0.0));
    let d = now(&mut h);
    assert!(d.middle.height() >= 200.0 && d.middle.width() >= 250.0);
    h.set_size(vec2(960.0, 620.0));
    settle(&mut h);
    let small = cue::ui::places(app(&mut h), egui::Rect::from_min_size(Pos2::ZERO, vec2(960.0, 620.0)));
    assert!(small.middle.width() >= 250.0 && small.middle.height() >= 200.0);
    shot(&mut h, "32-small");
}

#[test]
fn timeline_scrolls() {
    let mut h = start();
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "320x180", 60);
    load(&mut h, &video);
    app(&mut h).draft = "[00:01.00 - 00:02.00] Kai: first\n[00:50.00 - 00:51.00] Zach: last\n".into();
    let draft = app(&mut h).draft.clone();
    app(&mut h).parsed = cue::transcript::parse(&draft);
    click(&mut h, "Use this transcript");
    app(&mut h).dialog = None;
    settle(&mut h);
    let view = |h: &mut H| app(h).timeline.view();
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    assert!(near(view(&mut h).0, 0.0) && near(view(&mut h).1, 60.0));
    for _ in 0..4 {
        click(&mut h, "Zoom in");
    }
    let (a, b) = view(&mut h);
    assert!(b - a < 10.0, "zoomed in to {a}..{b}");
    shot(&mut h, "26-timeline");

    // The scroll bar: drag to the far end, then click its left end.
    let bar = app(&mut h).timeline.handle();
    drag(&mut h, bar.center(), bar.center() + vec2(3000.0, 0.0));
    assert!(near(view(&mut h).1, 60.0));
    let left = pos2(bar.left() + 2.0, bar.center().y);
    drag(&mut h, left, left);
    assert!(near(view(&mut h).0, 0.0));
    assert_eq!(app(&mut h).t, 0.0, "the scroll bar must not move the playhead");

    // Choosing a caption out of view brings it in, and so does Shift+arrow.
    let last = app_id(&mut h, 1);
    app(&mut h).select(last, true);
    h.run_steps(3);
    let r = app(&mut h).timeline.block(last).expect("the chosen caption is in view");
    let before = app(&mut h).t;
    h.key_press_modifiers(egui::Modifiers::SHIFT, Key::ArrowRight);
    h.run_steps(3);
    assert!((app(&mut h).t - before - 1.0).abs() < 0.01);

    // The wheel moves it, and zooming with the buttons keeps the playhead still.
    let from = view(&mut h).0;
    h.hover_at(r.center());
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, 40.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Default::default(),
    });
    settle(&mut h);
    assert!(view(&mut h).0 < from - 0.3);

    // Scrolled away while playing, it stays where it was put.
    app(&mut h).seek(5.0);
    h.run_steps(3);
    app(&mut h).play();
    wait(&mut h, "start", |a| a.player.is_some() && a.t > 5.1);
    let bar = app(&mut h).timeline.handle();
    drag(&mut h, bar.center(), bar.center() + vec2(3000.0, 0.0));
    settle(&mut h);
    assert!(near(view(&mut h).1, 60.0), "jumped back to {:?}", view(&mut h));
    app(&mut h).stop();

    // Dragging the playhead to the edge moves the timeline along.
    app(&mut h).seek(5.0);
    settle(&mut h);
    let (from, bar) = (view(&mut h).0, app(&mut h).timeline.handle());
    let ruler = app(&mut h).timeline.block_top() - 6.0;
    h.hover_at(pos2(700.0, ruler));
    h.step();
    h.drag_at(pos2(700.0, ruler));
    h.step();
    h.hover_at(pos2(1350.0, ruler));
    settle(&mut h);
    assert!(view(&mut h).0 > from + 0.5 && bar != app(&mut h).timeline.handle());
    h.drop_at(pos2(1350.0, ruler));
    h.run_steps(3);
}

#[test]
fn background_can_be_switched_on() {
    let mut h = start();
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "1280x720", 3);
    load(&mut h, &video);
    let a = app(&mut h);
    a.dialog = None;
    a.doc.speakers.clear();
    let text = "[00:00.00 - 00:03.00] Kai: guys we haven't really made any money today, bro\n[00:00.00 - 00:03.00] Zach: no such thing";
    cue::transcript::apply(&cue::transcript::parse(text), &mut a.doc);
    a.t = 1.0;
    settle(&mut h);
    click(&mut h, "Style");
    click(&mut h, "Background");
    let st = &app(&mut h).doc.style;
    assert!(st.back && st.back_color == [0, 0, 0] && st.back_opacity == 0.6);
    h.get_by_label("Effects settings");
    shot(&mut h, "19-background");
    let st = &mut app(&mut h).doc.style;
    (st.back_color, st.back_round, st.back_opacity) = ([60, 20, 120], 0.6, 0.8);
    settle(&mut h);
    shot(&mut h, "20-background-round");
}

#[test]
fn some_languages_have_one_speech_model() {
    use cue::timing::{Model, LANGUAGES};
    let mut h = start();
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "640x360", 3);
    load(&mut h, &video);
    app(&mut h).dialog = Some(Dialog::Timing);
    settle(&mut h);
    assert_eq!(app(&mut h).speech_model(), Model::Nano);
    assert!(h.query_by_label("Quick").is_none(), "there is only one model for English");
    shot(&mut h, "18-english");
    app(&mut h).language = "de";
    settle(&mut h);
    assert_eq!(app(&mut h).speech_model(), Model::Nano);
    assert!(h.query_by_label("Quick").is_none(), "nor for German");
    assert_eq!(LANGUAGES.iter().filter(|l| Model::nano_hears(l.0)).count(), 13);
    app(&mut h).language = "th";
    settle(&mut h);
    assert_eq!(app(&mut h).speech_model(), Model::Small);
    click(&mut h, "Quick");
    assert_eq!(app(&mut h).speech_model(), Model::Base);
    shot(&mut h, "18-thai");
    app(&mut h).language = "auto";
    assert_eq!(app(&mut h).speech_model(), Model::Base);
    app(&mut h).dialog = Some(Dialog::Transcript);
    settle(&mut h);
    assert!(h.query_by_label_contains("Choose the language if you know it").is_some());
    app(&mut h).language = "en";
    assert_eq!(app(&mut h).speech_model(), Model::Nano);
}

#[test]
fn model_download_shows_amount_and_speed() {
    use cue::download::Download;
    use cue::timing::{Listener, Status};
    let mut h = start();
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "640x360", 3);
    load(&mut h, &video);
    let at = Instant::now() + Duration::from_secs(60);
    let d = Download { got: 120_000_000, total: 487_601_967, speed: Some(5_200_000.0), at };
    let status = std::sync::Arc::new(std::sync::Mutex::new(Status::Downloading(d)));
    let a = app(&mut h);
    a.listener = Some(Listener { status, cancel: Default::default() });
    a.dialog = Some(Dialog::Timing);
    settle(&mut h);
    h.get_by_label("120 / 488 MB");
    h.get_by_label("5.2 MB/s, about 1 min left");
    shot(&mut h, "18-download");
}

#[test]
fn system_clipboard_and_links_are_built_in() {
    let out =
        Command::new(env!("CARGO")).args(["tree", "--offline", "-e", "normal", "--prefix", "none"]).current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
    let tree = String::from_utf8_lossy(&out.stdout);
    for lib in ["arboard ", "webbrowser ", "egui_system_font_provider "] {
        assert!(tree.contains(lib), "missing {lib}");
    }
}

#[test]
fn bad_files_show_an_error() {
    let tmp = TempDir::new().unwrap();
    let junk = tmp.path().join("junk.mp4");
    std::fs::write(&junk, b"not a video").unwrap();
    let mut h = start();
    app(&mut h).open_video(&junk);
    h.run_steps(3);
    assert!(app(&mut h).error.is_some() && app(&mut h).info.is_none());
    click(&mut h, "OK");
    assert!(app(&mut h).error.is_none());
}
