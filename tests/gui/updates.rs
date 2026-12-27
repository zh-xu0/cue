//! Hearing about a newer CUE, fetching it and restarting into it.
use super::fixes::ready;
use super::*;
use cue::app::Ask;
use cue::update::{self, Home, State, Updater};
use sha2::Digest;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

/// Plays GitHub: answers with this version, whose zip arrives in small pieces.
pub fn github(version: &str, zip: Vec<u8>) -> String {
    github_waiting(version, zip, Arc::default())
}

/// The same, but the zip stops halfway for as long as `hold` is on.
fn github_waiting(version: &str, zip: Vec<u8>, hold: Arc<AtomicBool>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let sha: String = sha2::Sha256::digest(&zip).iter().map(|b| format!("{b:02x}")).collect();
    let answer = serde_json::json!({
        "tag_name": format!("v{version}"),
        "body": "Captions can dance now.\n\n## Download\n**Windows:** get the zip.\n\n## New since 1.0.0\n\n**Captions**\n- Four ways to appear on the screen, with a preview of each one beside its name\n- Words light up as they are spoken\n\n**The app**\n- Updates itself\n",
        "assets": [{"name": format!("CUE-{version}-windows.zip"), "size": zip.len(), "digest": format!("sha256:{sha}"), "browser_download_url": format!("{url}/zip")}],
    })
    .to_string();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let mut c = c.unwrap();
            let mut ask = [0; 4096];
            let n = c.read(&mut ask).unwrap();
            let fetch = ask[..n].starts_with(b"GET /zip");
            // CUE shows how far it is four times a second, so the zip must take longer.
            let (body, rest) = if fetch { (&zip[..], 160) } else { (answer.as_bytes(), 60) };
            let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            for (i, part) in body.chunks((body.len() / 6).max(400)).enumerate() {
                while fetch && i == 3 && hold.load(Relaxed) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let _ = c.write_all(part);
                std::thread::sleep(Duration::from_millis(rest));
            }
        }
    });
    url
}

/// The next version, as a zip. Its program writes down what it was asked to open.
fn package() -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    // Does not get smaller in the zip.
    let mut x = 1u64;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 56) as u8
    })
    .take(600_000)
    .collect();
    for (name, data) in [("CUE/tools/ffmpeg.exe", &noise[..]), ("CUE/CUE.exe", b"#!/bin/sh\necho \"$1\" > \"$(dirname \"$0\")/opened.txt\"\n")] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn old_copy(dir: &Path) -> Home {
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("CUE.exe"), "old").unwrap();
    std::fs::write(dir.join("tools/ffmpeg.exe"), "old").unwrap();
    Home { folder: dir.into(), program: "CUE.exe".into() }
}

fn found(h: &mut H) {
    app(h).look_for_update();
    wait(h, "an answer", |a| !matches!(a.updates.state(), State::Unknown | State::Looking));
    h.run_steps(3);
}

#[test]
fn the_version_can_be_seen_and_checked() {
    let mut h = start();
    app(&mut h).updates = Updater::new(&github("0.0.1", vec![]), None);
    shot(&mut h, "update-welcome");
    click(&mut h, &format!("Version {}", update::label()));
    wait(&mut h, "an answer", |a| matches!(a.updates.state(), State::Newest));
    h.get_by_label(if update::UNRELEASED { "This is newer than the last release." } else { "This is the newest version." });
    shot(&mut h, "update-newest");
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Look for updates when CUE opens").click();
    h.run_steps(4);
    assert!(app(&mut h).settings.no_update_check);
    click(&mut h, "Close");
    // Without the internet it says so, but only to somebody who asked.
    app(&mut h).updates = Updater::new("http://127.0.0.1:9", None);
    found(&mut h);
    assert_eq!(app(&mut h).dialog, None);
    assert!(app(&mut h).error.is_none());
    click(&mut h, &format!("Version {}", update::label()));
    h.get_by_label("CUE could not look for updates. Check the internet connection.");
    shot(&mut h, "update-offline");
}

#[test]
fn a_newer_version_pops_up_once_and_forces_nobody() {
    let (mut h, _d, _v) = ready(4, "[00:01.00 - 00:01.60] Kai: we need money\n");
    let github = github("99.1.0", vec![]);
    app(&mut h).updates = Updater::new(&github, None);
    // Not while another window is open.
    app(&mut h).dialog = Some(Dialog::Shortcuts);
    settle(&mut h);
    found(&mut h);
    assert_eq!(app(&mut h).dialog, Some(Dialog::Shortcuts));
    click(&mut h, "Close");
    h.run_steps(3);
    assert_eq!(app(&mut h).dialog, Some(Dialog::Update));
    h.get_by_label("CUE 99.1.0 is here");
    h.get_by_label("Updates itself");
    assert!(h.query_by_label_contains("get the zip").is_none());
    // Built from the source, so this copy cannot replace itself.
    h.get_by_label(if cfg!(windows) { "Open the download page" } else { "git fetch --tags && git checkout v99.1.0 && ./open" });
    shot(&mut h, "update-source");
    click(&mut h, "Later");
    h.run_steps(5);
    assert_eq!(app(&mut h).dialog, None);
    shot(&mut h, "update-bar");
    click(&mut h, "Update");
    assert_eq!(app(&mut h).dialog, Some(Dialog::Update));
    h.key_press(Key::Escape);
    h.run_steps(5);
    assert_eq!(app(&mut h).dialog, None);

    // The next time CUE opens there is only the button.
    let shown = app(&mut h).settings.clone();
    let mut h = start();
    app(&mut h).settings = shown;
    app(&mut h).updates = Updater::new(&github, None);
    found(&mut h);
    assert_eq!(app(&mut h).dialog, None);
    h.get_by_label("Update");
    shot(&mut h, "update-welcome-found");
    menu_version(&mut h);
}

/// The menu shows the version too, once a video is open.
fn menu_version(h: &mut H) {
    let dir = TempDir::new().unwrap();
    let video = clip(dir.path(), "v.mp4", "640x360", 1);
    app(h).open_path(&video);
    h.run_steps(3);
    click(h, "Cancel");
    click(h, "Menu");
    h.get_by_label(&format!("Version {}", update::label()));
    shot(h, "update-menu");
    click(h, "Updates");
    assert_eq!(app(h).dialog, Some(Dialog::Update));
}

#[test]
fn an_update_is_fetched_and_installed_on_restart() {
    let (mut h, d, video) = ready(4, "[00:01.00 - 00:01.60] Kai: we need money\n");
    let home = old_copy(&d.path().join("My CUE"));
    let read = |name: &str| std::fs::read(home.folder.join(name)).unwrap_or_default();
    let hold = Arc::new(AtomicBool::new(true));
    app(&mut h).updates = Updater::new(&github_waiting("99.2.0", package(), hold.clone()), Some(home.clone()));
    found(&mut h);
    shot(&mut h, "update-found");
    click(&mut h, "Download (1 MB)");
    wait(&mut h, "progress", |a| matches!(a.updates.state(), State::Fetching(_, Some(d)) if d.got > 100_000));
    shot(&mut h, "update-fetching");
    // Work goes on meanwhile.
    click(&mut h, "Keep working");
    assert_eq!(app(&mut h).dialog, None);
    assert!(h.query_by_label_contains("Updating").is_some());
    shot(&mut h, "update-fetching-bar");
    hold.store(false, Relaxed);
    wait(&mut h, "the download", |a| matches!(a.updates.state(), State::Ready(_) | State::Failed(..)));
    assert_eq!(app(&mut h).dialog, None, "it does not interrupt");
    click(&mut h, "Restart to update");
    h.get_by_label("CUE 99.2.0 is here");
    shot(&mut h, "update-ready");
    assert_eq!(read("CUE.exe"), b"old", "nothing changes before the restart");

    // A question may stop it, whatever the answer is. When CUE is closed after
    // that, it does not come back with the update.
    for (ask, yes) in [(Ask::Close, false), (Ask::Changed, true)] {
        app(&mut h).restart_to_update();
        app(&mut h).ask = Some(ask);
        app(&mut h).answer(yes);
        app(&mut h).shut_down();
        update::finish(|e| panic!("{e}"));
        assert_eq!(read("CUE.exe"), b"old");
    }
    app(&mut h).dialog = Some(Dialog::Update);
    h.run_steps(3);

    h.get_all_by_label("Restart to update").last().unwrap().click();
    h.run_steps(2);
    app(&mut h).shut_down();
    #[cfg(windows)]
    let _ = video; // there it would have to be a real program
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let exe = home.folder.join("update/CUE-99.2.0/CUE.exe");
        std::fs::set_permissions(exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        update::finish(|e| panic!("{e}"));
        assert!(read("CUE.exe").starts_with(b"#!") && read("tools/ffmpeg.exe").len() == 600_000);
        // The new one opens the same video.
        let t = Instant::now();
        while read("opened.txt").is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(String::from_utf8(read("opened.txt")).unwrap().trim(), video.to_str().unwrap());
    }
}

#[test]
fn a_download_can_be_stopped_or_go_wrong() {
    let mut h = start();
    let dir = TempDir::new().unwrap();
    let home = old_copy(dir.path());
    app(&mut h).updates = Updater::new(&github("99.3.0", package()), Some(home.clone()));
    found(&mut h);
    click(&mut h, "Download (1 MB)");
    wait(&mut h, "progress", |a| matches!(a.updates.state(), State::Fetching(_, Some(d)) if d.got > 0));
    click(&mut h, "Cancel the download");
    wait(&mut h, "it to stop", |a| matches!(a.updates.state(), State::Found(_)));
    assert!(!home.folder.join("update/CUE-99.3.0").exists());

    // A zip without CUE in it is not installed.
    app(&mut h).updates = Updater::new(&github("99.4.0", b"not a zip at all".to_vec()), Some(home.clone()));
    found(&mut h);
    app(&mut h).dialog = Some(Dialog::Update);
    h.run_steps(3);
    click(&mut h, "Download (1 MB)");
    wait(&mut h, "the end", |a| matches!(a.updates.state(), State::Failed(..)));
    h.get_by_label_contains("could not be unpacked");
    shot(&mut h, "update-failed");
    h.get_by_label("Try again");
}
