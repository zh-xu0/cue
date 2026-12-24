//! Newer versions of CUE: looking for them on GitHub, fetching one, and
//! putting it in place of this one.
//!
//! The Windows zip can replace itself. The new files are unpacked in a folder
//! named "update" beside CUE.exe. Once CUE has closed, they change places with
//! the old ones. Elsewhere CUE is built from its source, so there it only tells.
use crate::download::{self, Download, CANCELLED};
use crate::tools;
use serde::Deserialize;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The code has changes that are not in the release with this number. Found
/// out by build.rs.
pub const UNRELEASED: bool = option_env!("CUE_UNRELEASED").is_some();
const LATEST: &str = "https://api.github.com/repos/zh-xu0/CUE/releases/latest";
/// Where people can fetch it themselves.
pub const PAGE: &str = "https://github.com/zh-xu0/CUE/releases/latest";
const PACKAGE: &str = "CUE-windows.zip";
/// The folder inside the zip, and the program inside that.
const FOLDER: &str = "CUE";
const PROGRAM: &str = "CUE.exe";

/// The version, as people see it.
pub fn label() -> String {
    format!("{VERSION}{}", if UNRELEASED { " + unreleased changes" } else { "" })
}

/// A version on GitHub.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub news: Vec<News>,
    file: Option<File>,
}

impl Release {
    pub fn megabytes(&self) -> Option<u64> {
        self.file.as_ref().map(|f| f.size.div_ceil(1_000_000))
    }
    /// What gets a source copy to exactly this version, typed in its folder.
    pub fn command(&self) -> String {
        format!("git fetch --tags && git checkout v{} && ./open", self.version)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct File {
    url: String,
    size: u64,
    sha: String,
}

/// One line about what changed.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Heading(String),
    Point(String),
    Text(String),
}

#[derive(Clone, Debug)]
pub enum State {
    /// Nobody has looked yet.
    Unknown,
    Looking,
    /// This is the newest version.
    Newest,
    /// GitHub could not be asked.
    NoAnswer,
    Found(Release),
    /// Nothing is known about the download until it is connected.
    Fetching(Release, Option<Download>),
    Unpacking(Release),
    /// Waiting for CUE to restart.
    Ready(Release),
    Failed(Release, String),
}

impl State {
    /// The newer version, if there is one.
    pub fn release(&self) -> Option<&Release> {
        match self {
            State::Found(r) | State::Fetching(r, _) | State::Unpacking(r) | State::Ready(r) | State::Failed(r, _) => Some(r),
            State::Unknown | State::Looking | State::Newest | State::NoAnswer => None,
        }
    }
    fn busy(&self) -> bool {
        matches!(self, State::Looking | State::Fetching(..) | State::Unpacking(_))
    }
}

/// A copy of CUE that can replace itself.
#[derive(Clone, Debug)]
pub struct Home {
    pub folder: PathBuf,
    /// What the program is called here. Somebody may have renamed it.
    pub program: OsString,
}

impl Home {
    /// Where this CUE runs from, if it came out of the zip.
    pub fn here() -> Option<Home> {
        let exe = std::env::current_exe().ok()?;
        let folder = exe.parent()?.to_path_buf();
        let zip = cfg!(windows) && folder.join("tools").join("ffmpeg.exe").is_file();
        zip.then(|| Home { program: exe.file_name().unwrap_or(OsStr::new(PROGRAM)).into(), folder })
    }
    fn update(&self) -> PathBuf {
        self.folder.join("update")
    }
    /// Where a version waits, complete, for CUE to restart.
    fn staged(&self, version: &str) -> PathBuf {
        self.update().join(format!("CUE-{version}"))
    }
}

pub struct Updater {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    source: String,
    home: Option<Home>,
}

impl Default for Updater {
    fn default() -> Self {
        Updater::new(LATEST, Home::here())
    }
}

impl Updater {
    pub fn new(source: &str, home: Option<Home>) -> Updater {
        Updater { state: Arc::new(Mutex::new(State::Unknown)), cancel: Arc::default(), source: source.into(), home }
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    /// Whether this copy can fetch and install that version by itself.
    pub fn can_install(&self, r: &Release) -> bool {
        self.home.is_some() && r.file.is_some()
    }

    /// Asks GitHub for the newest version.
    pub fn look(&self, wake: impl Fn() + Send + 'static) {
        {
            let mut state = self.state.lock().unwrap();
            if state.busy() || matches!(*state, State::Ready(_)) {
                return;
            }
            *state = State::Looking;
        }
        let (state, source, home) = (self.state.clone(), self.source.clone(), self.home.clone());
        std::thread::spawn(move || {
            let found = match download::read(&source).and_then(|text| parse(&text)) {
                Ok(r) if !newer(&r.version, VERSION) => State::Newest,
                Ok(r) if home.is_some_and(|h| h.staged(&r.version).is_dir()) => State::Ready(r),
                Ok(r) => State::Found(r),
                Err(_) => State::NoAnswer,
            };
            *state.lock().unwrap() = found;
            wake();
        });
    }

    /// Downloads and unpacks the version that was found.
    pub fn fetch(&self, wake: impl Fn() + Send + Sync + 'static) {
        let Some(home) = self.home.clone() else { return };
        let (release, file) = {
            let mut state = self.state.lock().unwrap();
            let (State::Found(r) | State::Failed(r, _)) = &*state else { return };
            let (r, Some(file)) = (r.clone(), r.file.clone()) else { return };
            *state = State::Fetching(r.clone(), None);
            (r, file)
        };
        self.cancel.store(false, Ordering::Relaxed);
        let (state, cancel) = (self.state.clone(), self.cancel.clone());
        std::thread::spawn(move || {
            let set = |s: State| {
                *state.lock().unwrap() = s;
                wake();
            };
            let work = || {
                // Better to find out now than after a long download.
                std::fs::create_dir_all(home.update()).and_then(|()| tools::TempDir::inside(&home.update())).map_err(|e| {
                    format!("CUE may not change its own folder. Move the CUE folder somewhere else, such as Documents, and try again.\n\n{e}")
                })?;
                let zip = tools::data_dir().join("updates").join(format!("CUE-{}.zip", release.version));
                download::download("The update", &file.url, &zip, &file.sha, &cancel, |d| set(State::Fetching(release.clone(), Some(d))))?;
                set(State::Unpacking(release.clone()));
                let done = unpack(&zip, &home, &release.version);
                let _ = std::fs::remove_file(&zip);
                done.map_err(|e| format!("The update could not be unpacked. Try again, and check that the drive is not full.\n\n{e}"))
            };
            set(match work() {
                Ok(()) => State::Ready(release.clone()),
                Err(e) if e == CANCELLED => State::Found(release.clone()),
                Err(e) => State::Failed(release.clone(), e),
            });
        });
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Has the waiting version installed as soon as CUE has closed. `open` is
    /// opened again after that.
    pub fn install_after_closing(&self, open: Option<PathBuf>) {
        if let (Some(home), State::Ready(r)) = (&self.home, self.state()) {
            *PLAN.lock().unwrap() = Some((home.clone(), r.version, open));
        }
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.cancel();
    }
}

static PLAN: Mutex<Option<(Home, String, Option<PathBuf>)>> = Mutex::new(None);

/// Called when the window is gone. Installs the update if somebody asked for
/// it, and starts CUE again. Returns what went wrong.
pub fn finish() -> Option<String> {
    let (home, version, open) = PLAN.lock().unwrap().take()?;
    let mut problem = install(&home, &version, Duration::from_secs(8)).err().map(|e| {
        format!("CUE {version} could not be installed, so you still have CUE {}. Close other CUE windows and try again.\n\n{e}", label())
    });
    if let Err(e) = std::process::Command::new(home.folder.join(&home.program)).args(open).spawn() {
        problem.get_or_insert(format!("CUE could not start again by itself. Please open it.\n\n{e}"));
    }
    problem
}

/// Removes what earlier updates left behind.
pub fn clean_up() {
    let Some(home) = Home::here() else { return };
    // The CUE that started this one may need a moment to be gone.
    for _ in 0..20 {
        if tidy(&home, VERSION) {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Returns whether everything old is gone.
fn tidy(home: &Home, version: &str) -> bool {
    let mut done = true;
    for e in std::fs::read_dir(home.update()).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let used = name.strip_prefix("CUE-").is_some_and(|v| number(v).is_some() && !newer(v, version));
        // Another window may be unpacking right now.
        let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let stale = name.starts_with("cue-") && age.is_some_and(|a| a > Duration::from_secs(86_400));
        if name.starts_with("old-") || used || stale {
            done &= std::fs::remove_dir_all(e.path()).is_ok();
        }
    }
    // Only goes if it is empty.
    let _ = std::fs::remove_dir(home.update());
    done
}

/// Such as "1.2.0" or "v1.2.0".
fn number(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let n = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(n)
}

fn newer(a: &str, b: &str) -> bool {
    number(a).zip(number(b)).is_some_and(|(a, b)| a > b)
}

/// Reads GitHub's answer.
fn parse(text: &str) -> Result<Release, String> {
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        body: Option<String>,
        #[serde(default)]
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        size: u64,
        digest: Option<String>,
        browser_download_url: String,
    }
    let a: Answer = serde_json::from_str(text).map_err(|e| e.to_string())?;
    number(&a.tag_name).ok_or("the version is not a number")?;
    let file = a.assets.into_iter().find(|f| f.name == PACKAGE).and_then(|f| {
        // Without this the file could not be checked, so it is not used.
        let sha = f.digest?.strip_prefix("sha256:")?.to_string();
        Some(File { url: f.browser_download_url, size: f.size, sha })
    });
    Ok(Release { version: a.tag_name.trim_start_matches('v').into(), news: news(&a.body.unwrap_or_default()), file })
}

/// What changed, from the text of a release. How to download it by hand is
/// left out.
fn news(body: &str) -> Vec<News> {
    let mut out = Vec::new();
    let mut skip = false;
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (kind, text): (fn(String) -> News, &str) = if line.starts_with('#') {
            (News::Heading, line.trim_start_matches('#'))
        } else if let Some(t) = line.strip_prefix("- ").or(line.strip_prefix("* ")) {
            (News::Point, t)
        } else if let Some(t) = line.strip_prefix("**").and_then(|l| l.strip_suffix("**")).filter(|t| !t.contains("**")) {
            (News::Heading, t)
        } else {
            (News::Text, line)
        };
        let text = plain(text.trim());
        if line.starts_with('#') {
            skip = text.eq_ignore_ascii_case("download");
        }
        if !skip {
            out.push(kind(text));
        }
    }
    out
}

/// Text without the signs that make it bold, code or a link.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        let link = rest[i + 1..].split_once("](").and_then(|(label, after)| Some((label, after.split_once(')')?.1)));
        let Some((label, after)) = link.filter(|l| !l.0.contains('[')) else {
            out += &rest[..=i];
            rest = &rest[i + 1..];
            continue;
        };
        out += &rest[..i];
        out += label;
        rest = after;
    }
    (out + rest).replace("**", "").replace('`', "")
}

/// Unpacks the zip to where it waits for the restart. It gets its final name
/// last, so a folder with that name is always complete.
fn unpack(zip: &Path, home: &Home, version: &str) -> Result<(), String> {
    let tmp = tools::TempDir::inside(&home.update()).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let new = tmp.path().join(FOLDER);
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        // Nothing may land outside the folder.
        let Some(name) = f.enclosed_name().filter(|n| n.starts_with(FOLDER)) else {
            return Err("it holds files that do not belong there".into());
        };
        let to = tmp.path().join(name);
        if f.is_dir() {
            std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            continue;
        }
        std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut out = std::fs::File::create(&to).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut out).and_then(|_| out.sync_all()).map_err(|e| e.to_string())?;
    }
    if !new.join(PROGRAM).is_file() || !new.join("tools").is_dir() {
        return Err("the zip is not complete".into());
    }
    let staged = home.staged(version);
    let _ = std::fs::remove_dir_all(&staged);
    patient(Duration::from_secs(5), || std::fs::rename(&new, &staged)).map_err(|e| e.to_string())
}

/// Tries again for a while: a virus scanner, or a helper that is just closing,
/// may still hold a file.
fn patient(wait: Duration, mut go: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let start = std::time::Instant::now();
    loop {
        match go() {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && start.elapsed() < wait => std::thread::sleep(Duration::from_millis(200)),
            done => return done,
        }
    }
}

/// Swaps the files of this CUE for those of the waiting version. Either all of
/// them change places or none. Other files in the folder are left alone.
fn install(home: &Home, version: &str, wait: Duration) -> Result<(), String> {
    let staged = home.staged(version);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let old = home.update().join(format!("old-{nanos}"));
    let mut names: Vec<OsString> = std::fs::read_dir(&staged)
        .and_then(|dir| dir.map(|e| e.map(|e| e.file_name())).collect())
        .map_err(|e| format!("{}: {e}", staged.display()))?;
    // The program goes last: until then the old one still starts.
    names.sort_by_key(|n| n == PROGRAM);
    if names.last().is_none_or(|n| n != PROGRAM) {
        return Err("the new version is not complete".into());
    }
    std::fs::create_dir(&old).map_err(|e| e.to_string())?;
    // Each move that was made, as (from, to).
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut swap = || {
        for name in &names {
            let here = home.folder.join(if name == PROGRAM { &home.program } else { name });
            let mut steps = vec![(staged.join(name), here.clone())];
            if here.symlink_metadata().is_ok() {
                steps.insert(0, (here, old.join(name)));
            }
            for (from, to) in steps {
                patient(wait, || std::fs::rename(&from, &to)).map_err(|e| format!("{}: {e}", from.display()))?;
                moved.push((from, to));
            }
        }
        Ok(())
    };
    let result = swap();
    if result.is_err() {
        for (from, to) in moved.iter().rev() {
            let _ = patient(wait, || std::fs::rename(to, from));
        }
        let _ = std::fs::remove_dir(&old);
    } else {
        let _ = std::fs::remove_dir(&staged);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::TempDir;
    use std::io::Write;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("v1.10.0", "1.9.9") && newer("2.0.0", "1.99.99"));
        assert!(!newer("1.0.0", "1.0.0") && !newer("0.9.0", "1.0.0"));
        assert!(!newer("nightly", "1.0.0") && !newer("1.1.0-beta", "1.0.0") && !newer("1.1", "1.0.0"));
        assert!(number(VERSION).is_some());
    }

    #[test]
    fn github_answers_are_read() {
        let body = "Hello, a **new** one.\n\n## Download\nGet `CUE-windows.zip`.\n\n## New since 1.0.0\n\n**Captions**\n- See [the page](https://x.y/z) or [this].\n* Two\n";
        let answer = |digest: &str| {
            serde_json::json!({"tag_name": "v9.1.0", "body": body, "assets": [
                {"name": "CUE-windows.zip.sha256", "size": 82, "digest": "sha256:00", "browser_download_url": "https://x/a"},
                {"name": "CUE-windows.zip", "size": 109_000_001, "digest": digest, "browser_download_url": "https://x/b"}]})
            .to_string()
        };
        let r = parse(&answer("sha256:ab")).unwrap();
        assert_eq!((r.version.as_str(), r.megabytes()), ("9.1.0", Some(110)));
        assert_eq!(r.file.as_ref().map(|f| (f.url.as_str(), f.sha.as_str())), Some(("https://x/b", "ab")));
        assert_eq!(r.news, [
            News::Text("Hello, a new one.".into()),
            News::Heading("New since 1.0.0".into()),
            News::Heading("Captions".into()),
            News::Point("See the page or [this].".into()),
            News::Point("Two".into()),
        ]);
        // A file that cannot be checked is not offered.
        assert_eq!(parse(&answer("md5:ab")).unwrap().file, None);
        assert!(parse(r#"{"message": "Not Found"}"#).is_err() && parse("").is_err());
        assert_eq!(parse(r#"{"tag_name": "v1.2.3", "body": null}"#).unwrap().news, []);
    }

    fn put(folder: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let p = folder.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
    }
    fn get(folder: &Path, name: &str) -> String {
        std::fs::read_to_string(folder.join(name)).unwrap_or_default()
    }
    fn make_zip(path: &Path, files: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, text) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }
    /// A copy of CUE that somebody renamed, with a file of their own in it.
    fn old_copy(folder: &Path) -> Home {
        put(folder, &[("Captions.exe", "old"), ("tools/a.dll", "old"), ("tools/gone.dll", "old"), ("mine.mp4", "video")]);
        Home { folder: folder.into(), program: "Captions.exe".into() }
    }

    #[test]
    fn an_update_replaces_the_old_files_and_no_others() {
        let tmp = TempDir::new().unwrap();
        let home = old_copy(&tmp.path().join("My CUE é"));
        std::fs::create_dir(home.update()).unwrap();
        let zip = tmp.path().join("u.zip");
        make_zip(&zip, &[("CUE/CUE.exe", "new"), ("CUE/tools/a.dll", "new"), ("CUE/tools/sub/b.dll", "new"), ("CUE/READ ME.txt", "new")]);
        unpack(&zip, &home, "9.0.0").unwrap();
        // Not until CUE restarts.
        assert_eq!(get(&home.folder, "Captions.exe"), "old");
        assert!(tidy(&home, "1.0.0") && home.staged("9.0.0").is_dir(), "a waiting update is kept");

        install(&home, "9.0.0", Duration::ZERO).unwrap();
        for f in ["Captions.exe", "tools/a.dll", "tools/sub/b.dll", "READ ME.txt"] {
            assert_eq!(get(&home.folder, f), "new", "{f}");
        }
        assert!(!home.folder.join("tools/gone.dll").exists() && !home.folder.join("CUE.exe").exists());
        assert_eq!(get(&home.folder, "mine.mp4"), "video");
        assert!(tidy(&home, "9.0.0") && !home.update().exists());
    }

    #[test]
    fn a_failed_update_leaves_the_old_version_working() {
        let tmp = TempDir::new().unwrap();
        let home = old_copy(&tmp.path().join("CUE"));
        put(&home.staged("9.0.0"), &[("CUE.exe", "new"), ("tools/a.dll", "new")]);
        // The program's place cannot be taken, after the tools were swapped already.
        let blocked = Home { program: "no/such/folder.exe".into(), ..home.clone() };
        assert!(install(&blocked, "9.0.0", Duration::ZERO).is_err());
        assert_eq!((get(&home.folder, "Captions.exe"), get(&home.folder, "tools/a.dll")), ("old".into(), "old".into()));
        assert_eq!(get(&home.folder, "tools/gone.dll"), "old");
        // It can be tried again.
        install(&home, "9.0.0", Duration::ZERO).unwrap();
        assert_eq!((get(&home.folder, "Captions.exe"), get(&home.folder, "tools/a.dll")), ("new".into(), "new".into()));
        assert!(install(&home, "9.0.0", Duration::ZERO).is_err(), "nothing is waiting any more");
        assert_eq!(get(&home.folder, "Captions.exe"), "new");
    }

    #[test]
    fn a_wrong_zip_is_refused() {
        let tmp = TempDir::new().unwrap();
        let home = old_copy(&tmp.path().join("CUE"));
        std::fs::create_dir(home.update()).unwrap();
        let zip = tmp.path().join("u.zip");
        for files in [&[("CUE/CUE.exe", "new")][..], &[("CUE/../../evil", "x")], &[("other/CUE.exe", "x")]] {
            make_zip(&zip, files);
            assert!(unpack(&zip, &home, "9.0.0").is_err());
            assert_eq!(std::fs::read_dir(home.update()).unwrap().count(), 0);
        }
        assert!(!tmp.path().join("evil").exists());
    }
}
