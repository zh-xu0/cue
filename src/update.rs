//! Newer versions of CUE: looking for them on GitHub, fetching one, and
//! putting it in place of this one.
//!
//! The Windows zip can replace itself. The new files are unpacked in a folder
//! named "update" beside CUE.exe. Once CUE has closed, they change places with
//! the old ones. Elsewhere CUE is built from its source, so there it only tells.
use crate::download::{self, Download, CANCELLED};
use crate::tools;
use serde::Deserialize;
use std::ffi::OsString;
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
/// The folder inside the zip, and the program inside that.
const FOLDER: &str = "CUE";
const PROGRAM: &str = "CUE.exe";

/// What the zip of a version is called on GitHub. scripts/package-windows.sh
/// gives it this name. Versions before 1.4.0 look for "CUE-windows.zip".
fn package(version: &str) -> String {
    format!("CUE-{version}-windows.zip")
}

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
        let zip = cfg!(windows) && exe.parent()?.join("tools").join("ffmpeg.exe").is_file();
        zip.then(|| Home::of(&exe)).flatten()
    }
    fn of(exe: &Path) -> Option<Home> {
        // Started by the name that it has only while it is replaced.
        let name = exe.file_name()?.to_str().map(|n| n.replace(BEFORE, ""));
        Some(Home { folder: exe.parent()?.into(), program: name.map_or(PROGRAM.into(), OsString::from) })
    }
    /// The old program while the new one takes its place, so that there always
    /// is one that can be started.
    fn before(&self) -> PathBuf {
        let p = Path::new(&self.program);
        let mut name = p.file_stem().unwrap_or_default().to_os_string();
        name.push(BEFORE);
        name.push(".");
        name.push(p.extension().unwrap_or_default());
        self.folder.join(name)
    }
    fn update(&self) -> PathBuf {
        self.folder.join("update")
    }
    /// Where a version waits, complete, for CUE to restart.
    fn staged(&self, version: &str) -> PathBuf {
        self.update().join(format!("CUE-{version}"))
    }
    /// The size and name of every file of that version, written last.
    fn list(&self, version: &str) -> PathBuf {
        self.update().join(format!("CUE-{version}.list"))
    }
    /// Whether every file of the waiting version is still there. It may have
    /// waited for days, and virus scanners like to take new files away.
    fn complete(&self, version: &str) -> bool {
        let Ok(list) = std::fs::read_to_string(self.list(version)) else { return false };
        let there = |line: &str| {
            let (size, name) = line.split_once(' ')?;
            let file = std::fs::metadata(self.staged(version).join(name)).ok()?;
            (file.is_file() && file.len() == size.parse::<u64>().ok()?).then_some(())
        };
        !list.is_empty() && list.lines().all(|l| there(l).is_some())
    }
    /// Removes a waiting version, so that it can be fetched again.
    fn discard(&self, version: &str) {
        let _ = std::fs::remove_file(self.list(version));
        let _ = std::fs::remove_dir_all(self.staged(version));
    }
    /// Another CUE is putting a version in place right now, so some of its
    /// files are not here any more. The old ones are in a new folder then.
    fn installing(&self) -> bool {
        let fresh = |e: &std::fs::DirEntry| age(e).is_some_and(|a| a < Duration::from_secs(60));
        std::fs::read_dir(self.update()).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().starts_with("old-") && fresh(&e))
    }
    /// Whether that version waits for CUE to restart. One with missing files
    /// does not.
    fn waits(&self, version: &str) -> bool {
        let there = || self.staged(version).is_dir();
        if there() && !self.complete(version) && !self.installing() {
            self.discard(version);
        }
        there()
    }
}

const BEFORE: &str = " (before the update)";

/// How long ago it was changed.
fn age(e: &std::fs::DirEntry) -> Option<Duration> {
    e.metadata().and_then(|m| m.modified()).ok()?.elapsed().ok()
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
                Ok(r) if home.is_some_and(|h| h.waits(&r.version)) => State::Ready(r),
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
                    format!("CUE is not allowed to change its own folder. Move the CUE folder somewhere else, such as Documents, and try again.\n\n{e}")
                })?;
                let zip = tools::data_dir().join("updates").join(format!("CUE-{}.zip", release.version));
                download::download("The update", &file.url, &zip, (file.size, &file.sha), &cancel, |d| set(State::Fetching(release.clone(), Some(d))))?;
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
/// it, and starts CUE again. What went wrong is told before that, or the new
/// window would hide it.
pub fn finish(tell: impl Fn(&str)) {
    let Some((home, version, open)) = PLAN.lock().unwrap().take() else { return };
    if let Err(e) = put_in_place(&home, &version, Duration::from_secs(8)) {
        tell(&e);
    }
    if let Err(e) = std::process::Command::new(home.folder.join(&home.program)).args(open).spawn() {
        tell(&format!("CUE could not start again by itself. Please open it.\n\n{e}"));
    }
}

fn put_in_place(home: &Home, version: &str, wait: Duration) -> Result<(), String> {
    let start = std::time::Instant::now();
    while home.installing() && start.elapsed() < wait {
        std::thread::sleep(Duration::from_millis(100));
    }
    if !home.staged(version).is_dir() {
        return Ok(()); // another CUE window has installed it already
    }
    if !home.complete(version) {
        if !home.installing() {
            home.discard(version);
        }
        return Err(format!(
            "Some files of CUE {version} are gone, so it was not installed and you still have CUE {}. Perhaps a virus scanner took them away. \
             You can download it again: click \"Update\" at the top of the window.",
            label()
        ));
    }
    install(home, version, wait)
        .map_err(|e| format!("CUE {version} could not be installed, so you still have CUE {}. Close other CUE windows and try again.\n\n{e}", label()))
}

/// If the computer went off while an update was installed, some of CUE's files
/// may be gone. Called before anything else needs them.
pub fn repair() {
    if let Some(home) = std::env::current_exe().ok().filter(|_| cfg!(windows)).and_then(|exe| Home::of(&exe)) {
        put_back(&home, Duration::from_secs(10));
    }
}

fn put_back(home: &Home, wait: Duration) {
    let dir = |p: PathBuf| std::fs::read_dir(p).into_iter().flatten().flatten();
    let old = || dir(home.update()).filter(|e| e.file_name().to_string_lossy().starts_with("old-")).flat_map(|e| dir(e.path()));
    let place = |e: &std::fs::DirEntry| home.folder.join(if e.file_name() == PROGRAM { home.program.clone() } else { e.file_name() });
    let gone =
        || old().map(|e| (e.path(), place(&e))).chain([(home.before(), home.folder.join(&home.program))]).filter(|(from, to)| from.exists() && !to.exists());
    // Another window that closes may be installing it right now.
    let start = std::time::Instant::now();
    while gone().next().is_some() && home.installing() && start.elapsed() < wait {
        std::thread::sleep(Duration::from_millis(100));
    }
    for (from, to) in gone().collect::<Vec<_>>() {
        let _ = std::fs::rename(from, to);
    }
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
        let used = name.strip_prefix("CUE-").map(|v| v.trim_end_matches(".list")).is_some_and(|v| number(v).is_some() && !newer(v, version));
        // Another window may be unpacking or installing right now. It may still
        // need the old files, to put them back.
        let stale = (name.starts_with("cue-") || name.starts_with("old-")) && age(&e).is_some_and(|a| a > Duration::from_secs(86_400));
        if name.starts_with("done-") || used || stale {
            let gone = if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
            done &= gone.is_ok();
        }
    }
    // Only goes if it is empty.
    let _ = std::fs::remove_dir(home.update());
    if home.before().is_file() && home.folder.join(&home.program).is_file() && !home.installing() {
        done &= std::fs::remove_file(home.before()).is_ok();
    }
    done
}

/// Such as "1.2.0" or "v1.2.0".
fn number(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let n = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(n)
}

/// Whether version `a` came after version `b`.
pub fn newer(a: &str, b: &str) -> bool {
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
    let version = a.tag_name.trim_start_matches('v').to_string();
    let file = a.assets.into_iter().find(|f| f.name == package(&version)).and_then(|f| {
        // Without this the file could not be checked, so it is not used.
        let sha = f.digest?.strip_prefix("sha256:")?.to_string();
        Some(File { url: f.browser_download_url, size: f.size, sha })
    });
    Ok(Release { version, news: news(&a.body.unwrap_or_default()), file })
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
    let mut list = String::new();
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
        let size = std::io::copy(&mut f, &mut out).and_then(|n| out.sync_all().map(|()| n)).map_err(|e| e.to_string())?;
        if let Some(name) = to.strip_prefix(&new).ok().and_then(Path::to_str) {
            list += &format!("{size} {name}\n");
        }
    }
    if !new.join(PROGRAM).is_file() || !new.join("tools").is_dir() {
        return Err("the zip is not complete".into());
    }
    home.discard(version);
    std::fs::write(home.list(version), list).map_err(|e| e.to_string())?;
    patient(Duration::from_secs(5), || std::fs::rename(&new, home.staged(version))).map_err(|e| {
        home.discard(version);
        e.to_string()
    })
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
    let mut names: Vec<OsString> =
        std::fs::read_dir(&staged).and_then(|dir| dir.map(|e| e.map(|e| e.file_name())).collect()).map_err(|e| format!("{}: {e}", staged.display()))?;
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
            let new = (staged.join(name), here.clone());
            let steps = match here.symlink_metadata() {
                Err(_) => vec![new],
                Ok(_) if name == PROGRAM => vec![(here, home.before()), new, (home.before(), old.join(name))],
                Ok(_) => vec![(here, old.join(name)), new],
            };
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
        let _ = std::fs::remove_file(home.list(version));
        // Only now does nobody need the old files any more.
        let _ = std::fs::rename(&old, home.update().join(format!("done-{nanos}")));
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
        let body = "Hello, a **new** one.\n\n## Download\nGet `CUE-9.1.0-windows.zip`.\n\n## New since 1.0.0\n\n**Captions**\n- See [the page](https://x.y/z) or [this].\n* Two\n";
        let answer = |digest: &str| {
            serde_json::json!({"tag_name": "v9.1.0", "body": body, "assets": [
                {"name": "CUE-9.1.0-windows.zip.sha256", "size": 82, "digest": "sha256:00", "browser_download_url": "https://x/a"},
                {"name": "CUE-9.1.0-linux.zip", "size": 1, "digest": "sha256:00", "browser_download_url": "https://x/c"},
                {"name": "CUE-9.1.0-windows.zip", "size": 109_000_001, "digest": digest, "browser_download_url": "https://x/b"}]})
            .to_string()
        };
        let r = parse(&answer("sha256:ab")).unwrap();
        assert_eq!((r.version.as_str(), r.megabytes()), ("9.1.0", Some(110)));
        assert_eq!(r.file.as_ref().map(|f| (f.url.as_str(), f.sha.as_str())), Some(("https://x/b", "ab")));
        assert_eq!(
            r.news,
            [
                News::Text("Hello, a new one.".into()),
                News::Heading("New since 1.0.0".into()),
                News::Heading("Captions".into()),
                News::Point("See the page or [this].".into()),
                News::Point("Two".into()),
            ]
        );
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
        // The second of two windows that both offered it says nothing.
        assert_eq!(put_in_place(&home, "9.0.0", Duration::ZERO), Ok(()));
    }

    #[test]
    fn a_waiting_update_that_lost_a_file_is_not_installed() {
        let tmp = TempDir::new().unwrap();
        let zip = tmp.path().join("u.zip");
        make_zip(&zip, &[("CUE/CUE.exe", "new"), ("CUE/tools/a.dll", "new"), ("CUE/tools/sub/b.dll", "new")]);
        for lost in ["CUE.exe", "tools/sub/b.dll"] {
            let home = old_copy(&tmp.path().join(lost.replace('/', "-")));
            std::fs::create_dir(home.update()).unwrap();
            unpack(&zip, &home, "9.0.0").unwrap();
            assert!(home.complete("9.0.0"));
            std::fs::remove_file(home.staged("9.0.0").join(lost)).unwrap();
            assert!(!home.complete("9.0.0"));
            assert!(put_in_place(&home, "9.0.0", Duration::ZERO).unwrap_err().contains("download it again"));
            assert_eq!((get(&home.folder, "Captions.exe"), get(&home.folder, "tools/a.dll")), ("old".into(), "old".into()));
            assert!(!home.staged("9.0.0").exists(), "it can be fetched again");
            unpack(&zip, &home, "9.0.0").unwrap();
            assert_eq!(put_in_place(&home, "9.0.0", Duration::ZERO), Ok(()));
            assert_eq!(get(&home.folder, "Captions.exe"), "new");
        }
    }

    /// The first window has moved some of the files, and waits for the next one.
    #[test]
    fn a_second_window_leaves_an_update_alone_that_is_being_installed() {
        let tmp = TempDir::new().unwrap();
        let home = old_copy(&tmp.path().join("CUE"));
        std::fs::create_dir(home.update()).unwrap();
        let zip = tmp.path().join("u.zip");
        make_zip(&zip, &[("CUE/CUE.exe", "new"), ("CUE/READ ME.txt", "new"), ("CUE/tools/a.dll", "new")]);
        unpack(&zip, &home, "9.0.0").unwrap();
        let old = home.update().join("old-1");
        std::fs::create_dir(&old).unwrap();
        std::fs::rename(home.staged("9.0.0").join("READ ME.txt"), home.folder.join("READ ME.txt")).unwrap();
        assert!(home.waits("9.0.0") && home.staged("9.0.0").join("CUE.exe").is_file());
        assert!(put_in_place(&home, "9.0.0", Duration::ZERO).is_err() && home.staged("9.0.0").join("CUE.exe").is_file());
        // The second one is closed as well, and installs nothing before the first is done.
        let first = std::thread::spawn({
            let (home, old) = (home.clone(), old.clone());
            move || {
                std::thread::sleep(Duration::from_millis(300));
                home.discard("9.0.0");
                std::fs::rename(old, home.update().join("done-1")).unwrap();
            }
        });
        assert_eq!(put_in_place(&home, "9.0.0", Duration::from_secs(20)), Ok(()));
        first.join().unwrap();
        // One that was given up long ago is fetched again.
        unpack(&zip, &home, "9.0.0").unwrap();
        std::fs::create_dir(&old).unwrap();
        std::fs::remove_file(home.staged("9.0.0").join("READ ME.txt")).unwrap();
        tools::age(&old, 1);
        assert!(!home.waits("9.0.0") && !home.staged("9.0.0").exists());
    }

    /// The new program cannot be moved yet, because something holds it.
    #[cfg(unix)]
    #[test]
    fn there_is_always_a_program_that_starts() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new().unwrap();
        let home = old_copy(&tmp.path().join("CUE"));
        put(&home.staged("9.0.0"), &[("CUE.exe", "new")]);
        let mode = |m| std::fs::set_permissions(home.staged("9.0.0"), std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o555);
        let installs = std::thread::spawn({
            let home = home.clone();
            move || install(&home, "9.0.0", Duration::from_secs(20))
        });
        while home.folder.join("Captions.exe").exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let old = "Captions (before the update).exe";
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!((get(&home.folder, old), get(&home.folder, "Captions.exe")), ("old".into(), "".into()));
        mode(0o755);
        installs.join().unwrap().unwrap();
        assert!(get(&home.folder, "Captions.exe") == "new" && !home.folder.join(old).exists());
    }

    /// The computer went off in the middle of an update.
    #[test]
    fn what_an_update_took_away_is_put_back() {
        let tmp = TempDir::new().unwrap();
        let home = old_copy(&tmp.path().join("CUE"));
        // Before the new tools came, and before the new program did.
        std::fs::create_dir_all(home.update().join("old-1")).unwrap();
        std::fs::rename(home.folder.join("tools"), home.update().join("old-1/tools")).unwrap();
        std::fs::rename(home.folder.join("Captions.exe"), home.before()).unwrap();
        // It was started by the name that it has now.
        let home = Home::of(&home.before()).unwrap();
        assert_eq!(home.program, "Captions.exe");
        put_back(&home, Duration::ZERO);
        assert_eq!((get(&home.folder, "Captions.exe"), get(&home.folder, "tools/a.dll")), ("old".into(), "old".into()));
        assert!(!home.before().exists());
        // What is there already stays, and the old program goes once there is a new one.
        put(&home.folder, &[("Captions (before the update).exe", "older"), ("update/old-1/tools/a.dll", "older")]);
        put_back(&home, Duration::ZERO);
        assert_eq!((get(&home.folder, "Captions.exe"), get(&home.folder, "tools/a.dll")), ("old".into(), "old".into()));
        tidy(&home, "1.0.0");
        assert!(home.before().exists(), "it may still be needed");
        tools::age(&home.update().join("old-1"), 1);
        tidy(&home, "1.0.0");
        assert!(!home.before().exists());
    }

    /// Somebody opens CUE again while the update still waits for a file.
    #[test]
    fn cleaning_up_leaves_the_old_files_of_an_unfinished_update() {
        let tmp = TempDir::new().unwrap();
        let home = old_copy(&tmp.path().join("CUE"));
        put(&home.update(), &[("old-1/tools/ffmpeg.exe", "old"), ("done-2/tools/ffmpeg.exe", "old")]);
        assert!(tidy(&home, "1.0.0"));
        assert!(home.update().join("old-1/tools/ffmpeg.exe").is_file() && !home.update().join("done-2").exists());
        tools::age(&home.update().join("old-1"), 7);
        assert!(tidy(&home, "1.0.0") && !home.update().exists());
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

    #[test]
    fn a_waiting_update_with_a_cut_short_file_is_not_installed() {
        let tmp = TempDir::new().unwrap();
        let zip = tmp.path().join("u.zip");
        make_zip(&zip, &[("CUE/CUE.exe", "new program"), ("CUE/tools/a.dll", "new library")]);
        let home = old_copy(&tmp.path().join("CUE"));
        std::fs::create_dir(home.update()).unwrap();
        unpack(&zip, &home, "9.0.0").unwrap();
        std::fs::write(home.staged("9.0.0").join("tools/a.dll"), "new").unwrap();
        assert!(!home.complete("9.0.0"));
        assert!(put_in_place(&home, "9.0.0", Duration::ZERO).is_err());
        assert_eq!((get(&home.folder, "Captions.exe"), get(&home.folder, "tools/a.dll")), ("old".into(), "old".into()));
    }
}
