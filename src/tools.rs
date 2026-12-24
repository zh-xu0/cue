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
pub struct Unfinished(PathBuf);

impl Unfinished {
    pub fn new(file: &Path) -> Unfinished {
        let folder = data_dir().join("unfinished");
        let note = folder.join(format!("{}-{}", std::process::id(), number()));
        let _ = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&note, file.as_os_str().as_encoded_bytes()));
        Unfinished(note)
    }

    /// Removes what copies of CUE that are gone have left behind.
    fn clean_up() {
        for e in std::fs::read_dir(data_dir().join("unfinished")).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // Windows does not let a file go that is still being written.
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
        let _ = std::fs::remove_file(&self.0);
    }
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
    p.components().count() > 1
        || std::env::var_os("PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(&p).is_file()))
}

/// Per-user folder for the speech models and everything CUE remembers.
pub fn data_dir() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("CUE")
}

/// A private temporary folder, removed when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> std::io::Result<Self> {
        Self::inside(&std::env::temp_dir())
    }
    pub fn inside(folder: &Path) -> std::io::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let p = folder.join(format!(
            "cue-{}-{}-{nanos}",
            std::process::id(),
            number()
        ));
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
    let ours = |name: &str| {
        let parts: Vec<&str> = name.split('-').collect();
        parts.len() == 4 && parts[0] == "cue" && parts[1..].iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    let data = data_dir();
    for dir in [std::env::temp_dir(), data.join("work"), data.join("models"), data.join("updates")] {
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
            } else if kind.is_file() && name.ends_with(".part") {
                let _ = std::fs::remove_file(e.path());
            }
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
