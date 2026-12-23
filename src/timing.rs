//! Finding out when lines are spoken: tap-to-time and Whisper.
use crate::media::VideoInfo;
use crate::model::Doc;
use crate::tools::{self, TempDir};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// People press a little after they hear the first sound.
pub const REACTION: f64 = 0.12;

pub struct Tap {
    /// Caption ids still to time, in order.
    pub queue: Vec<u64>,
    pub done: usize,
    /// Media time when the key went down.
    pub pressed: Option<f64>,
}

impl Tap {
    pub fn new(doc: &Doc, all: bool) -> Tap {
        let queue = doc.captions.iter().filter(|c| all || c.span().is_none()).map(|c| c.id).collect();
        Tap { queue, done: 0, pressed: None }
    }
    pub fn current(&self) -> Option<u64> {
        self.queue.get(self.done).copied()
    }
    pub fn press(&mut self, t: f64) {
        if self.current().is_some() && self.pressed.is_none() {
            self.pressed = Some(t);
        }
    }
    pub fn release(&mut self, t: f64, speed: f64, doc: &mut Doc) {
        let (Some(id), Some(p)) = (self.current(), self.pressed.take()) else { return };
        if let Some(c) = doc.captions.iter_mut().find(|c| c.id == id) {
            let start = (p - REACTION * speed).max(0.0);
            c.start = Some(start);
            c.end = Some(t.max(start + 0.2));
            c.check = false;
        }
        self.done += 1;
    }
    /// Goes back one line and returns the time to replay from.
    pub fn back(&mut self, doc: &mut Doc) -> Option<f64> {
        self.pressed = None;
        self.done = self.done.checked_sub(1)?;
        let id = self.current()?;
        let c = doc.captions.iter_mut().find(|c| c.id == id)?;
        let t = c.start.take();
        c.end = None;
        t.map(|t| (t - 1.5).max(0.0))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

fn normal(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn similarity(a: &str, b: &str) -> f32 {
    if a == b {
        return 1.0;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let longest = a.len().max(b.len());
    if longest == 0 || a.len().abs_diff(b.len()) * 2 > longest {
        return 0.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut diag = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cost = diag + (a[i - 1] != b[j - 1]) as usize;
            diag = row[j];
            row[j] = cost.min(row[j] + 1).min(row[j - 1] + 1);
        }
    }
    1.0 - row[b.len()] as f32 / longest as f32
}

#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub timed: usize,
    pub unsure: usize,
}

/// Matches heard words to the transcript in order and times the captions.
/// Lines that do not match well are flagged and left without a time.
pub fn align(doc: &mut Doc, heard: &[Word], replace: bool) -> Outcome {
    let mut words: Vec<(usize, String)> = Vec::new();
    for (i, c) in doc.captions.iter().enumerate() {
        words.extend(c.text.split_whitespace().map(normal).filter(|w| !w.is_empty()).map(|w| (i, w)));
    }
    let ears: Vec<(String, &Word)> =
        heard.iter().map(|w| (normal(&w.text), w)).filter(|(n, _)| !n.is_empty()).collect();
    let (n, m) = (words.len(), ears.len());
    // Global alignment: keep pairs in order while maximising total similarity.
    const GAP: f32 = -0.3;
    let mut prev: Vec<f32> = (0..=m).map(|j| j as f32 * GAP).collect();
    let mut from = vec![0u8; (n + 1) * (m + 1)]; // 0 pair, 1 skip transcript, 2 skip heard
    from[1..=m].fill(2);
    let mut sims = vec![0u8; (n + 1) * (m + 1)];
    for i in 1..=n {
        let mut cur = vec![i as f32 * GAP; m + 1];
        from[i * (m + 1)] = 1;
        for j in 1..=m {
            let s = similarity(&words[i - 1].1, &ears[j - 1].0);
            let k = i * (m + 1) + j;
            sims[k] = (s * 100.0) as u8;
            let pair = prev[j - 1] + if s >= 0.6 { s * 2.0 } else { -0.8 };
            let (up, left) = (prev[j] + GAP, cur[j - 1] + GAP);
            (cur[j], from[k]) = if pair >= up && pair >= left {
                (pair, 0)
            } else if up >= left {
                (up, 1)
            } else {
                (left, 2)
            };
        }
        prev = cur;
    }
    let mut matched: Vec<Option<usize>> = vec![None; n];
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        let k = i * (m + 1) + j;
        match from[k] {
            0 => {
                if sims[k] >= 60 {
                    matched[i - 1] = Some(j - 1);
                }
                i -= 1;
                j -= 1;
            }
            1 => i -= 1,
            _ => j -= 1,
        }
    }
    let mut out = Outcome::default();
    for ci in 0..doc.captions.len() {
        let c = &mut doc.captions[ci];
        if c.span().is_some() && !replace {
            continue;
        }
        let mine: Vec<Option<usize>> =
            words.iter().zip(&matched).filter(|((k, _), _)| *k == ci).map(|(_, m)| *m).collect();
        let hits: Vec<(usize, &Word)> =
            mine.iter().enumerate().filter_map(|(p, m)| m.map(|m| (p, ears[m].1))).collect();
        let ok = !hits.is_empty() && hits.len() * 2 >= mine.len();
        let spread = hits.last().zip(hits.first()).map_or(0.0, |(b, a)| b.1.end - a.1.start);
        // Words matched far apart are chance hits, not one spoken phrase.
        if !ok || spread > 1.5 + mine.len() as f64 * 0.9 {
            c.check = true;
            if replace {
                (c.start, c.end) = (None, None);
            }
            out.unsure += 1;
            continue;
        }
        let (first, last) = (hits[0], hits[hits.len() - 1]);
        let start = (first.1.start - first.0 as f64 * 0.25).max(0.0);
        let end = last.1.end + (mine.len() - 1 - last.0) as f64 * 0.25;
        c.start = Some(start);
        c.end = Some(end.max(start + 0.3));
        c.check = false;
        out.timed += 1;
    }
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Model {
    Base,
    Small,
}

impl Model {
    pub fn file(self) -> &'static str {
        match self {
            Model::Base => "ggml-base.bin",
            Model::Small => "ggml-small.bin",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Model::Base => "Faster (148 MB download)",
            Model::Small => "More accurate (488 MB download)",
        }
    }
    pub fn path(self) -> PathBuf {
        tools::data_dir().join("models").join(self.file())
    }
    pub fn ready(self) -> bool {
        self.path().is_file()
    }
}

#[derive(Clone, Debug)]
pub enum Status {
    Working(String, Option<f32>),
    Heard(Vec<Word>),
    Cancelled,
    Failed(String),
}

pub struct Listener {
    pub status: Arc<Mutex<Status>>,
    pub cancel: Arc<AtomicBool>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub fn listen(info: &VideoInfo, model: Model, wake: impl Fn() + Send + Sync + 'static) -> Listener {
    let status = Arc::new(Mutex::new(Status::Working("Starting".into(), None)));
    let cancel = Arc::new(AtomicBool::new(false));
    let l = Listener { status: status.clone(), cancel: cancel.clone() };
    let info = info.clone();
    std::thread::spawn(move || {
        let say = |s: &str, f: Option<f32>| {
            *status.lock().unwrap() = Status::Working(s.into(), f);
            wake();
        };
        let r = (|| {
            if !model.ready() {
                download(model, &cancel, |f| say("Downloading the speech model (only needed once)", Some(f)))?;
            }
            transcribe(&info.path, &model.path(), info.duration, &cancel, say)
        })();
        let end = match r {
            _ if cancel.load(Ordering::Relaxed) => Status::Cancelled,
            Ok(w) => Status::Heard(w),
            Err(e) => Status::Failed(e),
        };
        *status.lock().unwrap() = end;
        wake();
    });
    l
}

fn download(model: Model, cancel: &AtomicBool, progress: impl Fn(f32)) -> Result<(), String> {
    let url = format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}", model.file());
    let oops = |e: &dyn std::fmt::Display| format!("The speech model could not be downloaded: {e}");
    let mut res = ureq::get(&url).call().map_err(|e| oops(&e))?;
    let total = res.body().content_length().ok_or("The speech model could not be downloaded: unknown size")?;
    let path = model.path();
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| oops(&e))?;
    let part = path.with_extension("part");
    let mut file = std::fs::File::create(&part).map_err(|e| oops(&e))?;
    let mut body = res.body_mut().as_reader();
    let (mut buf, mut got) = (vec![0u8; 1 << 17], 0u64);
    let result = loop {
        if cancel.load(Ordering::Relaxed) {
            break Err("cancelled".to_string());
        }
        match body.read(&mut buf) {
            Ok(0) if got == total => break Ok(()),
            Ok(0) => break Err(oops(&"the connection was cut off")),
            Ok(n) => {
                if let Err(e) = file.write_all(&buf[..n]) {
                    break Err(oops(&e));
                }
                got += n as u64;
                progress(got as f32 / total as f32);
            }
            Err(e) => break Err(oops(&e)),
        }
    };
    drop(file);
    match result {
        Ok(()) => std::fs::rename(&part, &path).map_err(|e| oops(&e)),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// Runs a helper to completion, stopping early if cancelled.
fn run(mut c: std::process::Command, cancel: &AtomicBool, name: &str) -> Result<(), String> {
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("Could not start {name}: {e}"))?;
    let mut err = child.stderr.take().unwrap();
    let log = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
        }
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None => std::thread::sleep(Duration::from_millis(60)),
        }
    };
    let log = log.join().unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        Err(format!("{name} stopped with an error.\n{}", tools::tail(&log)))
    }
}

pub fn transcribe(
    video: &Path, model: &Path, duration: f64, cancel: &AtomicBool, say: impl Fn(&str, Option<f32>),
) -> Result<Vec<Word>, String> {
    let tmp = TempDir::new().map_err(|e| e.to_string())?;
    say("Reading the sound", None);
    let mut c = tools::command("ffmpeg");
    c.current_dir(tmp.path())
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(tools::absolute(video))
        .args(["-map", "0:a:0", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "audio.wav"]);
    run(c, cancel, "ffmpeg")?;
    say(&format!("Listening to {} of speech", crate::ui::clock(duration)), None);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8)).to_string();
    let mut c = tools::command("whisper-cli");
    c.current_dir(tmp.path())
        .arg("-m")
        .arg(tools::absolute(model))
        .args(["-f", "audio.wav", "-l", "auto", "-ml", "1", "-sow", "-oj", "-of", "words", "-t", &threads]);
    run(c, cancel, "whisper-cli")?;
    let json = std::fs::read(tmp.path().join("words.json")).map_err(|e| format!("Whisper gave no result: {e}"))?;
    // Whisper can cut a multi-byte character in half between words.
    parse_words(&String::from_utf8_lossy(&json))
}

fn parse_words(json: &str) -> Result<Vec<Word>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let list = v["transcription"].as_array().ok_or("Whisper gave an unexpected result")?;
    Ok(list
        .iter()
        .filter_map(|s| {
            let text = s["text"].as_str()?.trim().to_string();
            let ms = |k: &str| s["offsets"][k].as_f64().map(|v| v / 1000.0);
            Some(Word { text, start: ms("from")?, end: ms("to")? })
        })
        .filter(|w| !w.text.is_empty())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript;

    fn doc(s: &str) -> Doc {
        let mut d = Doc::default();
        transcript::apply(&transcript::parse(s), &mut d);
        d
    }
    fn heard(s: &str) -> Vec<Word> {
        s.split_whitespace()
            .enumerate()
            .map(|(i, w)| Word { text: w.into(), start: i as f64 * 0.5, end: i as f64 * 0.5 + 0.4 })
            .collect()
    }

    #[test]
    fn matches_in_order_despite_mishearing() {
        let mut d = doc("A: guys we haven't-\nB: no such thing\nA: we need money");
        let o = align(&mut d, &heard("Guys, we havent um no such things we need money."), false);
        assert_eq!(o, Outcome { timed: 3, unsure: 0 });
        assert_eq!(d.captions[0].start, Some(0.0));
        assert_eq!(d.captions[1].start, Some(2.0));
        assert_eq!(d.captions[2].span(), Some((3.5, 4.9)));
    }

    #[test]
    fn unmatched_lines_are_flagged_not_guessed() {
        let mut d = doc("A: hello there\nB: zebra quantum pickle\nA: goodbye now");
        let o = align(&mut d, &heard("hello there goodbye now"), false);
        assert_eq!(o, Outcome { timed: 2, unsure: 1 });
        assert!(d.captions[1].check && d.captions[1].start.is_none());
    }

    #[test]
    fn existing_times_are_kept_and_silence_is_safe() {
        let mut d = doc("[00:09.00 - 00:10.00] A: hello there\nA: hi");
        align(&mut d, &heard("hello there"), false);
        assert_eq!(d.captions[0].span(), Some((9.0, 10.0)));
        assert_eq!(align(&mut d, &[], false).timed, 0);
        assert_eq!(align(&mut Doc::default(), &heard("a b"), true), Outcome::default());
    }

    #[test]
    fn tap_press_release_and_back() {
        let mut d = doc("A: one\n[00:05.00] A: timed\nA: two");
        let mut t = Tap::new(&d, false);
        assert_eq!(t.queue.len(), 2);
        t.release(1.0, 1.0, &mut d); // release without a press does nothing
        assert_eq!(t.done, 0);
        t.press(2.0);
        t.release(3.0, 1.0, &mut d);
        assert_eq!(d.captions[0].span(), Some((2.0 - REACTION, 3.0)));
        assert!(t.back(&mut d).is_some());
        assert!(d.captions[0].span().is_none());
        assert_eq!(t.current(), Some(d.captions[0].id));
    }

    #[test]
    fn whisper_json() {
        let w = parse_words(r#"{"transcription":[{"offsets":{"from":0,"to":10},"text":""},{"offsets":{"from":320,"to":700},"text":" hey"}]}"#).unwrap();
        assert_eq!(w, [Word { text: "hey".into(), start: 0.32, end: 0.7 }]);
    }
}
