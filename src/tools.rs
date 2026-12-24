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

/// Makes a helper stop when CUE does, even if CUE crashes. Elsewhere helpers
/// already stop by themselves, because nobody reads what they write.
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
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let p = folder.join(format!(
            "cue-{}-{}-{nanos}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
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
