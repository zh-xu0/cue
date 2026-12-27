//! Captions are saved somewhere, whatever happens to the video, its folder and
//! the files beside it, and nothing newer is written over.
use super::fixes::ready;
#[cfg(unix)]
use super::losses::*;
use super::*;
use cue::app::Ask;
use cue::model::{self, Doc};
use cue::settings::Settings;
use cue::transcript;

const FOUR: &str = "[00:01.00 - 00:01.60] Kai: we need money\n[00:01.80 - 00:02.40] Zach: no money\n\
    [00:02.60 - 00:03.20] Kai: give it\n[00:03.40 - 00:04.00] Josh: monkey\n";

fn on_disk(video: &Path) -> Doc {
    model::load(&model::project_path(video)).unwrap()
}
/// What the text of the first caption is in every project and copy in a folder.
fn versions(folder: &Path) -> Vec<String> {
    let all = std::fs::read_dir(folder).unwrap().flatten().filter_map(|e| model::load(&e.path()).ok());
    all.filter_map(|d| Some(d.captions.first()?.text.clone())).collect()
}
/// A second CUE changes the first caption and is closed.
fn another_window(video: &Path, text: &str) {
    std::thread::sleep(Duration::from_millis(20)); // or the file has the same date
    let mut two = App::with_settings(&egui::Context::default(), own_settings());
    two.patience = Duration::from_secs(20);
    two.open_video(video);
    two.doc.captions[0].text = text.into();
    two.shut_down();
}
/// The captions are saved in CUE's own folder, because this one is locked.
#[cfg(unix)]
fn save_elsewhere(h: &mut H, video: &Path, text: &str) {
    lock(video.parent().unwrap(), true);
    app(h).doc.captions[0].text = text.into();
    app(h).save_now();
    lock(video.parent().unwrap(), false);
    assert_eq!(model::load(&model::spare_path(video)).unwrap().captions[0].text, text);
}
#[cfg(unix)]
fn lock(folder: &Path, on: bool) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(if on { 0o555 } else { 0o755 })).unwrap();
}

#[cfg(unix)]
#[test]
fn another_version_is_seen_after_saving_elsewhere() {
    for mine in [true, false] {
        let (mut h, dir, video) = ready(6, FOUR);
        save_elsewhere(&mut h, &video, "first window");
        another_window(&video, "an hour of work");
        app(&mut h).doc.captions[1].text = "more".into();
        wait(&mut h, "the question", |a| a.ask == Some(Ask::Changed));
        assert_eq!(on_disk(&video).captions[0].text, "an hour of work");
        app(&mut h).answer(mine);
        let (kept, copy) = if mine { ("first window", "an hour of work") } else { ("an hour of work", "first window") };
        assert_eq!((texts(&mut h)[0].as_str(), on_disk(&video).captions[0].text.as_str()), (kept, kept));
        assert!(versions(dir.path()).iter().any(|t| t == copy), "a copy is kept");
    }
}

#[test]
fn keep_mine_writes_mine_without_a_new_change() {
    let (mut h, _d, video) = ready(6, FOUR);
    another_window(&video, "from the other window");
    app(&mut h).doc.captions[0].text = "changed".into();
    wait(&mut h, "the question", |a| a.ask == Some(Ask::Changed));
    app(&mut h).undo(false);
    app(&mut h).answer(true);
    app(&mut h).shut_down();
    assert_eq!(on_disk(&video).captions[0].text, "we need money");
}

/// The newest captions are in CUE's own folder, but the other file has a later
/// date, by the clock of another computer.
#[test]
fn both_versions_stay_when_a_clock_is_wrong() {
    let (h, dir, video) = ready(6, FOUR);
    drop(h);
    let mut newest = on_disk(&video);
    newest.captions[0].text = "the newest words".into();
    model::save_spare(&newest, Some(6.0), &video).unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(120);
    std::fs::File::options().write(true).open(model::project_path(&video)).unwrap().set_modified(later).unwrap();
    let mut h = start();
    app(&mut h).open_video(&video);
    assert!(app(&mut h).message().ends_with("was kept: v.mp4.cue.json.bak"), "{}", app(&mut h).message());
    app(&mut h).doc.captions[1].text = "one more change".into();
    app(&mut h).shut_down();
    assert!(versions(dir.path()).iter().any(|t| t == "the newest words"));
}

#[cfg(unix)]
#[test]
fn captions_in_cues_own_folder_find_their_video_again() {
    for (name, folder) in [("better name.mp4", "."), ("moved away.mp4", "elsewhere")] {
        let dir = TempDir::new().unwrap();
        let video = clip(dir.path(), "moved away.mp4", "640x360", 5);
        std::fs::create_dir(dir.path().join("elsewhere")).unwrap();
        let mut h = start();
        app(&mut h).open_video(&video);
        app(&mut h).parsed = transcript::parse(FOUR);
        app(&mut h).use_draft();
        app(&mut h).dialog = None;
        save_elsewhere(&mut h, &video, "kept elsewhere");
        drop(h);
        let _ = std::fs::remove_file(model::project_path(&video));
        let new = dir.path().join(folder).join(name);
        once_free(|| std::fs::rename(&video, &new));
        let mut h = start();
        app(&mut h).open_path(&new);
        h.run_steps(3);
        assert_eq!(app(&mut h).ask, Some(Ask::Moved(model::spare_path(&video), "moved away.mp4".into())));
        settle(&mut h);
        shot(&mut h, "saving-moved");
        click(&mut h, "Use these captions");
        assert_eq!((texts(&mut h)[0].as_str(), on_disk(&new).captions[0].text.as_str()), ("kept elsewhere", "kept elsewhere"));
        // It is not asked again.
        app(&mut h).open_path(&new);
        assert_eq!(app(&mut h).ask, None);
        let _ = std::fs::remove_file(format!("{}.bak", model::spare_path(&video).display()));
    }
}

#[cfg(unix)]
#[test]
fn a_folder_can_be_renamed_while_its_video_is_open() {
    let dir = TempDir::new().unwrap();
    let (old, new) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    let video = clip(&old, "in a folder.mp4", "640x360", 5);
    let mut h = start();
    app(&mut h).open_video(&video);
    app(&mut h).parsed = transcript::parse(FOUR);
    app(&mut h).use_draft();
    app(&mut h).dialog = None;
    app(&mut h).save_now();
    std::fs::rename(&old, &new).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    app(&mut h).doc.captions[0].text = "typed after that".into();
    app(&mut h).shut_down();
    drop(h);
    let video = new.join("in a folder.mp4");
    let mut h = start();
    app(&mut h).open_path(&video);
    h.run_steps(3);
    assert!(matches!(&app(&mut h).ask, Some(Ask::Moved(_, name)) if name == "in a folder.mp4"));
    settle(&mut h);
    shot(&mut h, "saving-moved-newer");
    app(&mut h).answer(true);
    assert_eq!(on_disk(&video).captions[0].text, "typed after that");
    assert!(versions(&new).iter().any(|t| t == "we need money"), "a copy of the others");
}

/// A name with which the project just fits on the drive.
#[test]
fn a_very_long_name_is_saved_beside_the_video() {
    let dir = TempDir::new().unwrap();
    // Windows has a limit for the whole path as well.
    let long = if cfg!(windows) { 80 } else { 236 };
    let video = clip(dir.path(), &format!("{}.mp4", "x".repeat(long)), "320x180", 5);
    let mut doc = Doc::default();
    transcript::apply(&transcript::parse(FOUR), &mut doc);
    model::save(&doc, None, &model::project_path(&video)).unwrap();
    let mut h = start();
    app(&mut h).open_video(&video);
    app(&mut h).doc.captions[0].text = "an edit".into();
    app(&mut h).save_now();
    assert_eq!((on_disk(&video).captions[0].text.as_str(), model::spare_path(&video).exists()), ("an edit", false));
}

#[cfg(target_os = "linux")]
#[test]
fn a_font_with_a_name_that_cannot_be_read_does_not_stop_the_saving() {
    use std::os::unix::ffi::OsStrExt;
    let (mut h, d, video) = ready(6, FOUR);
    let font = d.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9.ttf"));
    std::fs::write(&font, include_bytes!("../../assets/NotoSans-Bold.ttf")).unwrap();
    drop_files(&mut h, &[&font]);
    assert!(app(&mut h).error.take().unwrap().starts_with("CUE cannot use this font"));
    app(&mut h).doc.captions[0].text = "work".into();
    app(&mut h).save_now();
    assert_eq!((on_disk(&video).captions[0].text.as_str(), app(&mut h).unsaved.clone()), ("work", None));
}

/// The settings could not be written, for example because the drive was full.
#[test]
fn settings_are_saved_when_that_is_possible_again() {
    let mut h = start();
    let file = app(&mut h).settings_file.clone();
    let _ = std::fs::remove_file(&file);
    std::fs::create_dir_all(file.join("in the way")).unwrap();
    app(&mut h).settings.remember_friend("Kai", [1, 2, 3]);
    app(&mut h).keep_settings();
    std::fs::remove_dir_all(&file).unwrap();
    app(&mut h).keep_settings();
    assert_eq!(Settings::load(&file).friends.len(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_full_drive_keeps_the_older_transcript() {
    let (mut h, d, _v) = ready(6, FOUR);
    let out = d.path().join("v.srt");
    std::fs::write(&out, "an older one").unwrap();
    // Everything that is written there fails, as on a full drive.
    std::os::unix::fs::symlink("/dev/full", d.path().join(format!("v.srt.{}.tmp", std::process::id()))).unwrap();
    app(&mut h).export_words(transcript::Form::Srt, &out);
    assert!(app(&mut h).error.take().unwrap().contains("the drive is not full"));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "an older one");
    app(&mut h).export_words(transcript::Form::Srt, &out);
    assert!(app(&mut h).error.is_none() && std::fs::read_to_string(&out).unwrap().contains("we need money"));
}

#[test]
fn a_copy_that_is_opened_does_not_replace_the_only_others() {
    let (mut h, dir, video) = ready(6, FOUR);
    let copy = model::backup_path(&model::project_path(&video));
    let mut old = app(&mut h).doc.clone();
    old.captions[0].text = "from last week".into();
    model::save(&old, Some(6.0), &copy).unwrap();
    app(&mut h).doc.captions[0].text = "an hour of work".into();
    app(&mut h).open_path(&copy);
    app(&mut h).shut_down();
    assert_eq!(on_disk(&video).captions[0].text, "from last week");
    assert!(versions(dir.path()).iter().any(|t| t == "an hour of work"));
}

#[test]
fn both_versions_stay_when_nobody_answers() {
    let (mut h, dir, video) = ready(6, FOUR);
    another_window(&video, "from the other window");
    app(&mut h).doc.captions[0].text = "from this window".into();
    wait(&mut h, "the question", |a| a.ask == Some(Ask::Changed));
    app(&mut h).shut_down();
    assert_eq!(on_disk(&video).captions[0].text, "from the other window");
    assert!(versions(dir.path()).iter().any(|t| t == "from this window"));
}

#[test]
fn closing_stops_an_export() {
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "1920x1080", 60);
    let mut h = start();
    app(&mut h).open_video(&video);
    app(&mut h).parsed = transcript::parse(FOUR);
    app(&mut h).use_draft();
    let parts = || std::fs::read_dir(dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".part.")).count();
    app(&mut h).start_export(cue::export::Kind::Overlay, &dir.path().join("out.mov"));
    wait(&mut h, "it has begun", |a| a.exporting() && parts() > 0);
    app(&mut h).shut_down();
    assert!(!app(&mut h).exporting() && parts() == 0);
}
