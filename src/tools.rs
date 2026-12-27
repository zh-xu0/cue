//! Locating and launching the helper programs (ffmpeg, ffprobe, and the two that listen).
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn find(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Some have a folder of their own, because their libraries share names.
            let tools = dir.join("tools");
            for p in [dir.join(&file), tools.join(&file), tools.join(name).join(&file)] {
                if p.is_file() {
                    return p;
                }
            }
        }
    }
    PathBuf::from(file) // resolved through PATH
}

pub fn command(name: &str) -> Command {
    let mut c = Command::new(find(name));
    hide_window(&mut c);
    c
}

/// Stops a console window flashing up on Windows for every helper process.
pub fn hide_window(_c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _c.creation_flags(0x0800_0000);
    }
}

/// Keeps the computer from going to sleep while CUE works, and the screen from
/// going dark while a video plays. Windows only counts the mouse and the
/// keyboard. Always call this from the same thread.
pub fn stay_awake(busy: bool, watching: bool) {
    use std::sync::atomic::{AtomicU8, Ordering};
    static NOW: AtomicU8 = AtomicU8::new(0);
    let want = busy as u8 | (watching as u8) << 1;
    let _changed = NOW.swap(want, Ordering::Relaxed) != want;
    #[cfg(windows)]
    if _changed {
        use windows_sys::Win32::System::Power::*;
        let system = if busy || watching { ES_SYSTEM_REQUIRED } else { 0 };
        let screen = if watching { ES_DISPLAY_REQUIRED } else { 0 };
        // SAFETY: a plain call without pointers.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | system | screen) };
    }
}

/// How long something still takes, from how far it is, 0 to 1, and how many
/// seconds that took. None while that cannot be said yet.
pub fn time_left(done: f32, secs: f64) -> Option<String> {
    if secs < 3.0 || done < 0.01 {
        return None;
    }
    let left = secs * (1.0 - done as f64) / done as f64;
    Some(match (left / 60.0).round() as u64 {
        _ if left < 50.0 => "less than a minute left".into(),
        m @ 0..=1 => format!("about {} minute left", m.max(1)),
        m @ 2..=90 => format!("about {m} minutes left"),
        m => format!("about {} hours left", (m as f64 / 60.0).round()),
    })
}

/// Makes a helper stop when CUE does, even if CUE crashes. This is for Linux,
/// and `tie` for Windows. It also stops when the thread that started it ends,
/// so that thread has to wait for it.
pub fn bind(_c: &mut Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        extern "C" {
            fn prctl(option: std::ffi::c_int, ...) -> std::ffi::c_int;
        }
        const PR_SET_PDEATHSIG: std::ffi::c_int = 1;
        const SIGKILL: std::ffi::c_ulong = 9;
        // SAFETY: a plain system call, which may be made between fork and exec.
        unsafe {
            _c.pre_exec(|| {
                prctl(PR_SET_PDEATHSIG, SIGKILL);
                Ok(())
            });
        }
    }
}

/// Remembers a file that is not finished yet, so that it can be removed later
/// if CUE does not live to do it. Forget the note by dropping it.
pub struct Unfinished {
    note: PathBuf,
    /// On Windows nobody else can read the note as long as this is open. So
    /// another CUE knows that the file is still needed.
    open: Option<std::fs::File>,
}

impl Unfinished {
    pub fn new(file: &Path) -> Unfinished {
        Self::new_in(&data_dir().join("unfinished"), file)
    }

    fn new_in(notes: &Path, file: &Path) -> Unfinished {
        let note = notes.join(unique());
        let mut how = std::fs::OpenOptions::new();
        how.write(true).create(true).truncate(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut how, 0);
        let write = |mut f: std::fs::File| std::io::Write::write_all(&mut f, file.as_os_str().as_encoded_bytes()).map(|()| f);
        let open = std::fs::create_dir_all(notes).and_then(|()| how.open(&note)).and_then(write).ok();
        Unfinished { note, open }
    }

    /// Removes what copies of CUE that are gone have left behind.
    fn clean_up() {
        Self::clean_up_in(&data_dir().join("unfinished"));
    }

    fn clean_up_in(notes: &Path) {
        for e in std::fs::read_dir(notes).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // On Windows the note cannot be read then.
            if name.split('-').next().is_some_and(|pid| cfg!(target_os = "linux") && Path::new("/proc").join(pid).exists()) {
                continue;
            }
            let Some(file) = std::fs::read(e.path()).ok().and_then(|b| String::from_utf8(b).ok()).map(PathBuf::from) else { continue };
            // Only what an export calls its unfinished files.
            let ours = file.file_name().is_some_and(|n| n.to_string_lossy().contains(".part."));
            if !ours || std::fs::remove_file(&file).is_ok() || !file.exists() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        self.open = None;
        let _ = std::fs::remove_file(&self.note);
    }
}

/// Part of a file name that no other export uses, also not in another window.
pub fn unique() -> String {
    format!("{}-{}", std::process::id(), number())
}

/// A different number every time.
fn number() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

/// Makes a helper stop when CUE does, even if CUE crashes. This is for Windows,
/// and `bind` for Linux.
pub fn tie(_c: &std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        // SAFETY: plain calls with valid pointers; the job stays open until CUE ends.
        unsafe {
            let job = *JOB.get_or_init(|| {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = std::mem::size_of_val(&info) as u32;
                SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size);
                job as usize
            });
            AssignProcessToJobObject(job as _, _c.as_raw_handle() as _);
        }
    }
}

pub fn available(name: &str) -> bool {
    let p = find(name);
    p.components().count() > 1 || std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(&p).is_file()))
}

/// The size of a file in round numbers: "0.8 GB" or "330 MB".
pub fn size(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mb if mb >= 950.0 => format!("{:.1} GB", mb / 1000.0),
        mb if mb >= 100.0 => format!("{:.0} MB", (mb / 10.0).round() * 10.0),
        mb => format!("{:.0} MB", mb.ceil().max(1.0)),
    }
}

/// What to do when one of CUE's helpers is not there.
pub fn missing(name: &str) -> String {
    if cfg!(windows) {
        "A part of CUE is missing. Unpack the whole zip again, or download CUE again.".into()
    } else {
        format!("CUE needs the program {name}, which is not here. Install it, or open CUE with ./open once more.")
    }
}

/// Why a helper did not start, in plain words, with the details after an empty line.
pub fn no_start(name: &str, e: &std::io::Error) -> String {
    why_no_start(name, &find(name), e, cfg!(windows))
}

fn why_no_start(name: &str, at: &Path, e: &std::io::Error, windows: bool) -> String {
    // Windows starts no program whose whole path has 260 letters or more.
    let deep = windows && at.to_string_lossy().encode_utf16().count() >= 260;
    let why = match e.kind() {
        _ if deep => "CUE is in a folder that lies too deep for Windows. Close CUE, move its folder to a place with a shorter path, such as Documents, and open it there.".into(),
        std::io::ErrorKind::NotFound => missing(name),
        _ => "A part of CUE did not start. A virus scanner may have stopped it. Try again, or restart the computer.".into(),
    };
    format!("{why}\n\n{name}: {e}")
}

pub fn no_temp(e: &std::io::Error) -> String {
    format!("CUE could not make a folder for its work in progress. Is the drive of your system full?\n\n{e}")
}

/// Per-user folder for the speech models and everything CUE remembers.
pub fn data_dir() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) { var("LOCALAPPDATA") } else { var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share"))) };
    base.unwrap_or_else(std::env::temp_dir).join("CUE")
}

/// A private temporary folder, removed when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> std::io::Result<Self> {
        Self::inside(&std::env::temp_dir())
    }
    pub fn inside(folder: &Path) -> std::io::Result<Self> {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let p = folder.join(format!("cue-{}-{}-{nanos}", std::process::id(), number()));
        std::fs::create_dir(&p)?;
        Ok(TempDir(p))
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Removes temporary folders and half downloads that a crash left behind.
pub fn clean_up() {
    Unfinished::clean_up();
    let data = data_dir();
    sweep(&std::env::temp_dir(), false);
    for dir in ["work", "models", "updates"] {
        sweep(&data.join(dir), true);
    }
}

/// Removes what is old in this folder. Other programs use some of them too.
fn sweep(dir: &Path, own: bool) {
    let ours = |name: &str| {
        let parts: Vec<&str> = name.split('-').collect();
        parts.len() == 4 && parts[0] == "cue" && parts[1..].iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (name, Ok(kind)) = (e.file_name(), e.file_type()) else { continue };
        // Another copy of CUE may be using a newer one.
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if old.is_none_or(|age| age.as_secs() < 2 * 86_400) {
            continue;
        }
        let name = name.to_string_lossy();
        if kind.is_dir() && ours(&name) {
            let _ = std::fs::remove_dir_all(e.path());
        } else if own && kind.is_file() && (name.ends_with(".part") || name.ends_with(".zip")) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Helpers run in a different working folder, so paths given to them must be absolute.
pub fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The last few lines of a tool's output, for error messages.
pub fn tail(s: &str) -> String {
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(4)..].join("\n")
}

/// "1 caption", "2 captions".
pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Makes a file or a folder look as if it was last changed days ago.
#[cfg(test)]
pub fn age(p: &Path, days: u64) {
    let mut how = std::fs::OpenOptions::new();
    #[cfg(unix)]
    how.read(true);
    // Windows only opens a folder if it is told that it may be one.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(how.write(true), 0x0200_0000);
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    how.open(p).unwrap().set_modified(then).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_that_is_left_is_told_in_words() {
        assert_eq!(time_left(0.5, 1.0), None);
        for (done, secs, text) in [
            (0.9, 60.0, "less than a minute left"),
            (0.5, 60.0, "about 1 minute left"),
            (0.25, 60.0, "about 3 minutes left"),
            (0.01, 120.0, "about 3 hours left"),
        ] {
            assert_eq!(time_left(done, secs).as_deref(), Some(text));
        }
    }

    #[test]
    fn a_folder_that_lies_too_deep_is_named_as_the_reason() {
        let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
        // Letters count, not bytes.
        let at = |letters: usize| PathBuf::from("ü".repeat(letters));
        let why = |letters: usize, windows: bool| why_no_start("ffprobe", &at(letters), &gone, windows);
        assert!(why(260, true).contains("too deep") && why(260, true).contains("\n\nffprobe: "));
        for usual in [why(259, true), why(260, false)] {
            assert!(usual.starts_with(&missing("ffprobe")), "{usual}");
        }
    }

    #[test]
    fn only_our_own_old_files_are_removed() {
        for own in [false, true] {
            let dir = TempDir::new().unwrap();
            let names = ["somebody-else.part", "cue-1-2-3", "cue-letters", "new.part", "CUE-1.6.0.zip"];
            for n in names {
                let p = dir.path().join(n);
                if n.contains('.') {
                    std::fs::write(&p, "x").unwrap()
                } else {
                    std::fs::create_dir(&p).unwrap()
                }
                if n != "new.part" {
                    age(&p, 5);
                }
            }
            sweep(dir.path(), own);
            let left: Vec<bool> = names.iter().map(|n| dir.path().join(n).exists()).collect();
            assert_eq!(left, [!own, false, true, true, !own], "in a folder of CUE: {own}");
        }
    }

    /// What an export left behind after a crash is removed, by the notes that it made.
    #[test]
    fn only_unfinished_exports_are_removed_by_their_notes() {
        let dir = TempDir::new().unwrap();
        let notes = dir.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        let file = |name: &str| {
            let p = dir.path().join(name);
            std::fs::write(&p, "x").unwrap();
            p
        };
        let (half, precious, running) = (file("out.mp4.part.mp4"), file("precious.mp4"), file("now.mp4.part.mp4"));
        for (note, about) in [("999999999-0", &half), ("999999999-1", &precious)] {
            std::fs::write(notes.join(note), about.to_str().unwrap()).unwrap();
        }
        // Another window is still at work, but this file is not open just now.
        let at_work = Unfinished::new_in(&notes, &running);
        Unfinished::clean_up_in(&notes);
        assert_eq!([half.exists(), precious.exists(), running.exists()], [false, true, true]);
        assert_eq!(std::fs::read_dir(&notes).unwrap().count(), 1);
        drop(at_work);
        assert_eq!(std::fs::read_dir(&notes).unwrap().count(), 0);
    }

    #[test]
    fn sizes_are_round() {
        assert_eq!([size(3_200_000), size(326_000_000), size(780_000_000), size(12_340_000_000)], ["4 MB", "330 MB", "780 MB", "12.3 GB"]);
    }
}
