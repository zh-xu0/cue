//! Downloading files that are large, over connections that are not always good.
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How far a download is.
#[derive(Clone, Debug)]
pub struct Download {
    pub got: u64,
    pub total: u64,
    /// Bytes per second over the last few seconds; none until it is known.
    pub speed: Option<f64>,
    /// When data last arrived.
    pub at: Instant,
}

impl Download {
    pub fn fraction(&self) -> f32 {
        (self.got as f64 / self.total.max(1) as f64) as f32
    }
    pub fn stalled(&self) -> bool {
        self.got < self.total && self.at.elapsed() > Duration::from_secs(4)
    }
    /// Such as "120 / 488 MB".
    pub fn amount(&self) -> String {
        format!("{} / {} MB", self.got / 1_000_000, (self.total as f64 / 1e6).round())
    }
    /// Such as "5.2 MB/s, about 2 min left".
    pub fn pace(&self) -> String {
        if self.stalled() {
            return "Waiting for the internet connection".into();
        }
        let Some(speed) = self.speed.filter(|s| *s >= 1.0) else { return "Measuring the speed".into() };
        let rate = if speed >= 999_500.0 { format!("{:.1} MB/s", speed / 1e6) } else { format!("{:.0} KB/s", speed / 1e3) };
        let secs = self.total.saturating_sub(self.got) as f64 / speed;
        let left = match secs {
            s if s < 55.0 => format!("{} sec", ((s / 5.0).ceil() * 5.0).max(5.0)),
            s if s < 3570.0 => format!("{} min", (s / 60.0).round().max(1.0)),
            s => format!("{:.1} hours", s / 3600.0),
        };
        format!("{rate}, about {left} left")
    }
}

/// Download speed over the last few seconds, so the number does not jump about.
#[derive(Default)]
struct Speed(VecDeque<(Instant, u64)>);

impl Speed {
    fn add(&mut self, now: Instant, got: u64) -> Option<f64> {
        self.0.push_back((now, got));
        while self.0.len() > 2 && now - self.0[1].0 >= Duration::from_secs(4) {
            self.0.pop_front();
        }
        let (then, before) = self.0[0];
        let secs = (now - then).as_secs_f64();
        (secs >= 0.5).then(|| (got - before) as f64 / secs)
    }
}

/// How long to wait for a connection that was lost half way.
const RETRY: Duration = Duration::from_secs(180);
/// How long the connection may be silent before it is tried again.
const PATIENCE: Duration = Duration::from_secs(20);

/// Asks for things on the internet, trusting whom the computer trusts.
fn agent(limit: Option<Duration>) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let config = ureq::Agent::config_builder().timeout_connect(Some(PATIENCE)).timeout_global(limit).tls_config(tls);
    config.build().new_agent()
}

/// Reads a small text, such as an answer from GitHub.
pub fn read(url: &str) -> Result<String, String> {
    let mut answer = agent(Some(PATIENCE)).get(url).call().map_err(|e| e.to_string())?;
    answer.body_mut().read_to_string().map_err(|e| e.to_string())
}

enum Piece {
    /// The size of the whole file, once connected, and where it goes on from.
    /// Some servers can only start from the beginning.
    Total(u64, u64),
    Bytes(Vec<u8>),
    End,
    Failed(String),
    /// Asking again would give the same answer.
    Refused(String),
}

/// Reads the file from byte `from` on a thread of its own, so that a silent
/// connection can be given up on at any moment.
fn connect(url: &str, from: u64) -> std::sync::mpsc::Receiver<Piece> {
    let (tx, rx) = sync_channel(8);
    let url = url.to_string();
    std::thread::spawn(move || {
        let mut get = agent(None).get(&url);
        if from > 0 {
            get = get.header("Range", format!("bytes={from}-"));
        }
        let mut res = match get.call() {
            Ok(r) => r,
            // Too long, too many and too far may be different the next time.
            Err(ureq::Error::StatusCode(n)) if (400..500).contains(&n) && ![408, 416, 429].contains(&n) => {
                return drop(tx.send(Piece::Refused(format!("the server refused it (error {n})"))));
            }
            Err(e) => return drop(tx.send(Piece::Failed(e.to_string()))),
        };
        let start = if res.status() == 206 { from } else { 0 };
        let Some(size) = res.body().content_length() else {
            return drop(tx.send(Piece::Failed("the server gave an unexpected answer".into())));
        };
        if tx.send(Piece::Total(start + size, start)).is_err() {
            return;
        }
        let mut body = res.body_mut().as_reader();
        loop {
            let mut buf = vec![0u8; 1 << 17];
            let piece = match body.read(&mut buf) {
                Ok(0) => Piece::End,
                Ok(n) => {
                    buf.truncate(n);
                    Piece::Bytes(buf)
                }
                Err(e) => Piece::Failed(e.to_string()),
            };
            let last = !matches!(piece, Piece::Bytes(_));
            if tx.send(piece).is_err() || last {
                return;
            }
        }
    });
    rx
}

/// What an earlier try left behind, unless another CUE is still busy with it.
fn leftover(path: &Path) -> Option<PathBuf> {
    let stem = format!("{}.", path.file_stem()?.to_str()?);
    std::fs::read_dir(path.parent()?).ok()?.flatten().map(|e| e.path()).find(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let quiet = std::fs::metadata(p).ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()?.elapsed().ok());
        name.starts_with(&stem) && name.ends_with(".part") && quiet.is_some_and(|q| q > Duration::from_secs(60))
    })
}

/// Downloads a file and checks it. `what` it is goes into error messages.
pub fn download(what: &str, url: &str, path: &Path, (size, sha): (u64, &str), cancel: &AtomicBool, progress: impl Fn(Download)) -> Result<(), String> {
    fetch(url, path, (size, sha), cancel, (PATIENCE, RETRY), progress).map_err(|e| match e.as_str() {
        CANCELLED => e,
        _ => format!("{what} could not be downloaded: {e}"),
    })
}

/// The SHA-256 of a file.
pub fn sha(path: &Path) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut hash)?;
    Ok(hex(hash))
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The error when somebody stopped the download.
pub const CANCELLED: &str = "cancelled";
const FULL: &str = "the drive is full. Free some space and try again.";

/// A connection that drops or goes silent is picked up again where it stopped.
fn fetch(
    url: &str,
    path: &Path,
    (size, sha): (u64, &str),
    cancel: &AtomicBool,
    (patience, retry): (Duration, Duration),
    progress: impl Fn(Download),
) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    // Named after this process, so two copies of CUE do not write to one file.
    let part = path.with_extension(format!("{}.part", std::process::id()));
    let (mut hash, mut got, mut total) = (Sha256::new(), 0u64, size);
    // Go on where the last try stopped, even if that was on another day.
    if part.is_file() || leftover(path).is_some_and(|old| std::fs::rename(old, &part).is_ok()) {
        let mut file = std::fs::File::open(&part).map_err(|e| e.to_string())?;
        got = std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
        if got > 0 && hex(hash.clone()) == sha {
            // CUE was closed when all of it was there.
            return std::fs::rename(&part, path).map_err(|e| e.to_string());
        }
    }
    // Not opened to append: Windows would then not let it be emptied.
    let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&part).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(got)).map_err(|e| e.to_string())?;
    let (mut meter, mut shown) = (Speed::default(), Instant::now());
    // Without the internet it may take minutes until there is more to tell.
    progress(Download { got, total, speed: None, at: shown });
    let mut attempt = || {
        let mut failures = 0;
        let mut alive = Instant::now();
        loop {
            let pieces = connect(url, got);
            let (mut heard, before) = (Instant::now(), got);
            let problem = loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(CANCELLED.to_string());
                }
                match pieces.recv_timeout(Duration::from_millis(100)) {
                    Ok(Piece::Total(n, from)) => {
                        if from != got && n < got {
                            break "the server gave an unexpected answer".into();
                        }
                        total = n;
                        if from != got {
                            got = 0;
                            hash = Sha256::new();
                            file.set_len(0).and_then(|_| file.rewind()).map_err(|e| e.to_string())?;
                        }
                        let at = Instant::now();
                        progress(Download { got, total, speed: meter.add(at, got), at });
                    }
                    Ok(Piece::Bytes(b)) => {
                        file.write_all(&b).map_err(|e| match e.kind() {
                            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => FULL.to_string(),
                            _ => e.to_string(),
                        })?;
                        hash.update(&b);
                        got += b.len() as u64;
                        let at = Instant::now();
                        if at - shown >= Duration::from_millis(250) || got == total {
                            shown = at;
                            progress(Download { got, total, speed: meter.add(at, got), at });
                        }
                    }
                    Ok(Piece::End) if got == total => return Ok(()),
                    Ok(Piece::End) | Err(RecvTimeoutError::Disconnected) => break "the connection was cut off".to_string(),
                    Ok(Piece::Failed(e)) => break e,
                    Ok(Piece::Refused(e)) => return Err(e),
                    Err(RecvTimeoutError::Timeout) if heard.elapsed() > patience => break "the connection went silent".into(),
                    Err(RecvTimeoutError::Timeout) => continue,
                }
                heard = Instant::now();
            };
            // Only tries that got nowhere count against it. Once it has begun,
            // a connection that is lost for a while is waited for.
            failures = if got > before { 1 } else { failures + 1 };
            if got > before {
                alive = Instant::now();
            }
            if failures > 2 && (got == 0 || alive.elapsed() > retry) {
                let kept = if got > 0 { " What has arrived so far is kept." } else { "" };
                return Err(format!("{problem}. Check the internet connection and try again.{kept}"));
            }
            if problem.contains("416") && got > 0 {
                // What was kept is longer than the file itself.
                got = 0;
                hash = Sha256::new();
                file.set_len(0).and_then(|_| file.rewind()).map_err(|e| e.to_string())?;
            }
            for _ in 0..if failures > 2 { 20 } else { 5 } {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    let result = attempt();
    drop(file);
    // Unfinished is not damaged: the rest can still come, also when somebody
    // stopped it or closed CUE. But on a full drive nothing else could be saved.
    if result.as_ref().is_err_and(|e| e != FULL) && got > 0 {
        return result;
    }
    let good = hex(hash) == sha;
    let result = result.and_then(|()| match good {
        true => std::fs::rename(&part, path).map_err(|e| e.to_string()),
        false => Err("it arrived damaged. Please try again.".into()),
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::TempDir;

    #[test]
    fn download_progress_reads_well() {
        let mut d = Download { got: 20_400_000, total: 487_601_967, speed: None, at: Instant::now() };
        assert_eq!((d.amount().as_str(), d.pace().as_str()), ("20 / 488 MB", "Measuring the speed"));
        d.speed = Some(5_240_000.0);
        assert_eq!(d.pace(), "5.2 MB/s, about 1 min left");
        d.speed = Some(300_000.0);
        assert_eq!(d.pace(), "300 KB/s, about 26 min left");
        d.speed = Some(20_000_000.0);
        assert_eq!(d.pace(), "20.0 MB/s, about 25 sec left");
        d.at -= Duration::from_secs(5);
        assert_eq!(d.pace(), "Waiting for the internet connection");
    }

    #[test]
    fn speed_follows_the_last_few_seconds() {
        let (mut s, t) = (Speed::default(), Instant::now());
        assert_eq!(s.add(t, 0), None);
        let mut last = None;
        // 10 seconds at 1000 a second, then 10 at 100.
        for i in 1..=20u64 {
            last = s.add(t + Duration::from_secs(i), i.min(10) * 1000 + i.saturating_sub(10) * 100);
            if i == 10 {
                assert_eq!(last, Some(1000.0));
            }
        }
        assert_eq!(last, Some(100.0));
    }

    fn sha(data: &[u8]) -> String {
        Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Serves `data` slowly. Each connection ends, or goes silent, after `most` bytes.
    fn serve(data: Vec<u8>, most: usize, silent: bool) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.bin", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for c in l.incoming() {
                let mut c = c.unwrap();
                let mut ask = [0; 4096];
                let n = c.read(&mut ask).unwrap();
                let ask = String::from_utf8_lossy(&ask[..n]).to_lowercase();
                let from = ask.split_once("bytes=").map_or(0, |(_, r)| r.split_once('-').unwrap().0.parse::<usize>().unwrap());
                let code = if from > 0 { "206 Partial Content" } else { "200 OK" };
                let _ = write!(c, "HTTP/1.1 {code}\r\nContent-Length: {}\r\n\r\n", data.len() - from);
                let send = &data[from..data.len().min(from + most)];
                for part in send.chunks((send.len() / 8).max(1)) {
                    let _ = c.write_all(part);
                    std::thread::sleep(Duration::from_millis(80));
                }
                if silent {
                    open.push(c);
                }
            }
        });
        url
    }

    #[test]
    fn download_reports_progress_and_checks_the_file() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("models/m.bin");
        let data: Vec<u8> = (0..2_000_000u32).map(|i| ((i * 31) >> 3) as u8).collect();
        let go = |url: &str, path: &Path, sha: &str, seen: &std::cell::RefCell<Vec<Download>>| {
            fetch(url, path, (0, sha), &AtomicBool::new(false), (Duration::from_millis(700), Duration::from_secs(2)), |d| seen.borrow_mut().push(d))
        };
        let seen = Default::default();
        go(&serve(data.clone(), usize::MAX, false), &path, &sha(&data), &seen).unwrap();
        let seen = seen.into_inner();
        assert!(std::fs::read(&path).unwrap() == data);
        assert_eq!((seen[0].got, seen.last().unwrap().got), (0, 2_000_000));
        assert!(seen.len() > 2 && seen.windows(2).all(|w| w[0].got <= w[1].got), "{seen:?}");
        assert!(seen.last().unwrap().speed.is_some_and(|s| s > 100_000.0));

        // Cut off, or gone silent, part of the way: it carries on from there.
        for silent in [false, true] {
            std::fs::remove_file(&path).unwrap();
            go(&serve(data.clone(), 900_000, silent), &path, &sha(&data), &Default::default()).unwrap();
            assert!(std::fs::read(&path).unwrap() == data);
        }
        // Damaged, or never arriving: an error, and nothing left behind.
        let bad = tmp.path().join("bad");
        std::fs::create_dir(&bad).unwrap();
        for most in [usize::MAX, 0] {
            assert!(go(&serve(data.clone(), most, true), &bad.join("m.bin"), &sha(b"other"), &Default::default()).is_err());
            assert_eq!(std::fs::read_dir(&bad).unwrap().count(), 0);
        }
    }

    #[test]
    fn what_has_arrived_is_kept_for_the_next_try() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("m.bin");
        let data: Vec<u8> = (0..500_000u32).map(|i| ((i * 31) >> 3) as u8).collect();
        let go = |url: &str| fetch(url, &path, (0, &sha(&data)), &AtomicBool::new(false), (Duration::from_millis(300), Duration::ZERO), |_| ());
        // Half of it arrives, and then nobody answers any more.
        let part = path.with_extension(format!("{}.part", std::process::id()));
        std::fs::write(&part, &data[..200_000]).unwrap();
        assert!(go("http://127.0.0.1:9/m.bin").unwrap_err().contains("is kept"));
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 200_000);
        // One from yesterday, by another process, is used as well.
        let old = tmp.path().join("m.1.part");
        std::fs::rename(&part, &old).unwrap();
        let day = std::time::SystemTime::now() - Duration::from_secs(86_400);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(day).unwrap();
        go(&serve(data.clone(), 300_000, false)).unwrap();
        assert!(std::fs::read(&path).unwrap() == data);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    /// Gives every connection the same answer, whatever it asks for.
    fn answer(code: &'static str, body: Vec<u8>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.bin", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let mut c = c.unwrap();
                let _ = c.read(&mut [0; 4096]);
                let _ = write!(c, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = c.write_all(&body);
            }
        });
        url
    }

    #[test]
    fn a_kept_part_never_stands_in_the_way() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("m.bin");
        let part = path.with_extension(format!("{}.part", std::process::id()));
        let data: Vec<u8> = (0..500_000u32).map(|i| ((i * 31) >> 3) as u8).collect();
        let go = |url: &str| fetch(url, &path, (0, &sha(&data)), &AtomicBool::new(false), (Duration::from_millis(300), Duration::ZERO), |_| ());
        // A server that can only start from the beginning.
        std::fs::write(&part, &data[..200_000]).unwrap();
        go(&answer("200 OK", data.clone())).unwrap();
        assert!(std::fs::read(&path).unwrap() == data);
        // All of it was there: nobody has to be asked.
        std::fs::rename(&path, &part).unwrap();
        go("http://127.0.0.1:9/m.bin").unwrap();
        assert!(std::fs::read(&path).unwrap() == data && !part.exists());
        // A page to log in on, or none, is not the file. What was kept stays.
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&part, &data[..200_000]).unwrap();
        assert!(go(&answer("200 OK", b"<html>log in</html>".to_vec())).is_err());
        let clock = Instant::now();
        assert!(go(&answer("404 Not Found", b"no".to_vec())).unwrap_err().contains("404"));
        assert!(clock.elapsed() < Duration::from_secs(2));
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 200_000);
    }

    #[test]
    fn a_silent_download_can_be_cancelled_at_once() {
        let tmp = TempDir::new().unwrap();
        let (url, cancel) = (serve(vec![1; 1000], 500, true), AtomicBool::new(false));
        std::thread::scope(|s| {
            let r = s.spawn(|| fetch(&url, &tmp.path().join("m.bin"), (0, ""), &cancel, (PATIENCE, RETRY), |_| ()));
            std::thread::sleep(Duration::from_millis(900));
            cancel.store(true, Ordering::Relaxed);
            let clock = Instant::now();
            assert_eq!(r.join().unwrap(), Err("cancelled".into()));
            assert!(clock.elapsed() < Duration::from_secs(1));
        });
        // The next try goes on from there.
        let part = tmp.path().join(format!("m.{}.part", std::process::id()));
        assert_eq!(std::fs::metadata(part).unwrap().len(), 500);
    }

    #[test]
    fn what_is_there_already_is_told_before_anybody_answers() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("m.bin");
        std::fs::write(path.with_extension(format!("{}.part", std::process::id())), [1; 2000]).unwrap();
        let seen = std::cell::RefCell::new(Vec::new());
        let limits = (Duration::from_millis(300), Duration::ZERO);
        let r = fetch("http://127.0.0.1:9/m.bin", &path, (9000, ""), &AtomicBool::new(false), limits, |d| seen.borrow_mut().push((d.got, d.total)));
        assert!(r.is_err());
        assert_eq!(seen.into_inner(), [(2000, 9000)]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_drive_is_not_kept_full() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("m.bin");
        // Everything that is written there fails, as on a full drive.
        let part = path.with_extension(format!("{}.part", std::process::id()));
        std::os::unix::fs::symlink("/dev/full", &part).unwrap();
        let url = serve(vec![1; 1000], usize::MAX, false);
        let r = download("The speech model", &url, &path, (1000, ""), &AtomicBool::new(false), |_| ());
        assert_eq!(r, Err("The speech model could not be downloaded: the drive is full. Free some space and try again.".into()));
        assert!(!part.is_symlink());
    }
}
