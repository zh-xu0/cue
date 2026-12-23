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
    /// Written straight after the previous word, as in Chinese or Thai.
    pub joined: bool,
    pub start: f64,
    pub end: f64,
}

/// Lowercase letters with stretched ones squeezed, so "ohhh" equals "Oh,".
fn normal(w: &str) -> String {
    let mut out: Vec<char> = w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    out.dedup_by(|a, b| a == b && !a.is_ascii_digit());
    let out: String = out.into_iter().collect();
    if out == "ok" { "okay".into() } else { out }
}

/// The longest run of matches with no long silence inside it. A word matched
/// far from the rest is a chance hit, not part of the phrase.
fn cluster(hits: Vec<(usize, &Word)>) -> Vec<(usize, &Word)> {
    let mut best: Vec<(usize, &Word)> = Vec::new();
    let mut cur: Vec<(usize, &Word)> = Vec::new();
    for h in hits {
        if cur.last().is_some_and(|l| h.1.start - l.1.end > 0.9 + (h.0 - l.0 - 1) as f64 * 0.4) {
            if cur.len() > best.len() {
                best = std::mem::take(&mut cur);
            }
            cur.clear();
        }
        cur.push(h);
    }
    if cur.len() >= best.len() { cur } else { best }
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
            // On a tie, skip the later sound, so a repeated phrase uses its first take.
            (cur[j], from[k]) = if left >= pair && left >= up {
                (left, 2)
            } else if pair >= up {
                (pair, 0)
            } else {
                (up, 1)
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
            cluster(mine.iter().enumerate().filter_map(|(p, m)| m.map(|m| (p, ears[m].1))).collect());
        let ok = !hits.is_empty() && hits.len() * 2 >= mine.len();
        if !ok {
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
            Model::Base => "Quick, but misses shouting (148 MB download)",
            Model::Small => "Accurate, recommended (488 MB download)",
        }
    }
    /// Whisper's name for this model's word-timing settings.
    fn preset(self) -> &'static str {
        match self {
            Model::Base => "base",
            Model::Small => "small",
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
    Heard(Vec<Word>, String),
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

pub fn listen(info: &VideoInfo, model: Model, language: &'static str, wake: impl Fn() + Send + Sync + 'static) -> Listener {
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
            transcribe(&info.path, &model.path(), model, language, info.duration, &cancel, say)
        })();
        let end = match r {
            _ if cancel.load(Ordering::Relaxed) => Status::Cancelled,
            Ok((w, l)) => Status::Heard(w, l),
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
    video: &Path, file: &Path, model: Model, language: &str, duration: f64, cancel: &AtomicBool, say: impl Fn(&str, Option<f32>),
) -> Result<(Vec<Word>, String), String> {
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
        .arg(tools::absolute(file))
        .args(["-f", "audio.wav", "-l", language, "-mc", "0", "-ojf", "-of", "words", "-t", &threads])
        // Aligned word times; Whisper's ordinary ones can be a second or more early.
        .args(["--dtw", model.preset(), "-nfa"]);
    run(c, cancel, "whisper-cli")?;
    let json = std::fs::read(tmp.path().join("words.json")).map_err(|e| format!("Whisper gave no result: {e}"))?;
    parse_words(&json)
}

/// Aligned times trail the first sound of a word slightly.
const LAG: f64 = 0.15;

/// Languages offered in the app, with Whisper's codes.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Detect language"), ("en", "English"), ("ar", "Arabic"), ("zh", "Chinese"), ("nl", "Dutch"),
    ("tl", "Filipino"), ("fr", "French"), ("de", "German"), ("hi", "Hindi"), ("id", "Indonesian"), ("it", "Italian"),
    ("ja", "Japanese"), ("ko", "Korean"), ("ms", "Malay"), ("pl", "Polish"), ("pt", "Portuguese"), ("ru", "Russian"),
    ("es", "Spanish"), ("th", "Thai"), ("tr", "Turkish"), ("uk", "Ukrainian"), ("vi", "Vietnamese"),
];

// Whisper can cut a multi-byte character in half between two tokens. Stray
// bytes are carried through as private-use characters until the halves meet.
const STRAY: u32 = 0xF700;

fn keep_strays(mut bytes: &[u8]) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(bytes) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let (good, bad) = bytes.split_at(e.valid_up_to());
                out.push_str(std::str::from_utf8(good).unwrap());
                out.push(char::from_u32(STRAY + bad[0] as u32).unwrap());
                bytes = &bad[1..];
            }
        }
    }
}

fn is_stray(c: char) -> bool {
    (STRAY..STRAY + 256).contains(&(c as u32))
}

fn mend(s: &str) -> String {
    let mut bytes = Vec::new();
    for c in s.chars() {
        if is_stray(c) {
            bytes.push((c as u32 - STRAY) as u8);
        } else {
            bytes.extend(c.encode_utf8(&mut [0; 4]).bytes());
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Letters from scripts that do not put spaces between words.
fn spaceless(c: char) -> bool {
    matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0x20000..=0x3FFFF)
}
/// Vowel signs and tone marks that belong to the letter before them.
fn attached(c: char) -> bool {
    matches!(c as u32, 0x0E31 | 0x0E33..=0x0E3A | 0x0E47..=0x0E4E)
}

fn parse_words(json: &[u8]) -> Result<(Vec<Word>, String), String> {
    let v: serde_json::Value = serde_json::from_str(&keep_strays(json)).map_err(|e| e.to_string())?;
    let list = v["transcription"].as_array().ok_or("Whisper gave an unexpected result")?;
    let mut words: Vec<Word> = Vec::new();
    let new_word = |w: &Word, text: &str| {
        let whole = !w.text.chars().last().is_some_and(is_stray);
        whole && text.chars().next().is_some_and(|c| spaceless(c) && !attached(c))
    };
    for tok in list.iter().filter_map(|s| s["tokens"].as_array()).flatten() {
        let text = tok["text"].as_str().unwrap_or("");
        if text.starts_with("[_") {
            continue; // control token
        }
        let aligned = tok["t_dtw"].as_f64().filter(|t| *t >= 0.0).map(|t| t / 100.0 - LAG);
        let Some(t) = aligned.or(tok["offsets"]["from"].as_f64().map(|t| t / 1000.0)) else { continue };
        let t = t.max(0.0);
        // Each token, punctuation included, marks where the previous one ended.
        if let Some(w) = words.last_mut() {
            w.end = t.clamp(w.start + 0.1, w.start + 0.8);
        }
        match words.last_mut() {
            Some(w) if !text.starts_with(' ') && !new_word(w, text) => w.text.push_str(text),
            last => {
                let joined = last.is_some() && !text.starts_with(' ');
                words.push(Word { text: text.trim().into(), joined, start: t, end: t + 0.4 });
            }
        }
    }
    words.iter_mut().for_each(|w| w.text = mend(&w.text));
    words.retain(|w| w.text.chars().any(char::is_alphanumeric));
    Ok((words, v["result"]["language"].as_str().unwrap_or("").to_string()))
}

/// Turns heard words into short timed captions, broken at pauses and
/// punctuation, in the relaxed lowercase style of the transcript prompt.
pub fn phrases(words: &[Word]) -> Vec<(String, f64, f64)> {
    let mut out: Vec<(String, f64, f64)> = Vec::new();
    let (mut count, mut stop) = (0, true);
    let mut aside = false; // inside (laughing) or [music]
    for w in words {
        let opens = w.text.starts_with(['(', '[', '♪']);
        if opens || aside {
            aside = !w.text.trim_end_matches(['.', ',', '!', '?']).ends_with([')', ']', '♪']);
            stop = true;
            continue;
        }
        let ends = |marks: &[char]| w.text.trim_end_matches(['"', '”', '」']).ends_with(marks);
        let clean = w.text.trim_matches(['"', '“', '”', '「', '」']).trim_end_matches([',', '.', '、', '。', '，', '-', '—']);
        let full = out.last().is_some_and(|(t, _, end)| {
            let wide = t.chars().map(|c| if spaceless(c) { 2 } else { 1 }).sum::<usize>();
            // Rather a slightly long line than one stranded last word.
            let last = ends(&['.', '!', '?', '…', '。', '！', '？']);
            let (most, widest) = if last { (7, 38) } else { (6, 30) };
            (!w.joined && count >= most) || wide + clean.chars().count() > widest || w.start - end > 0.55
        });
        if stop || full {
            // Only the first word of a sentence has a capital that means nothing.
            let first = if stop { relax(clean) } else { clean.to_string() };
            out.push((first, w.start, w.end));
            count = 1;
        } else if let Some((t, _, end)) = out.last_mut() {
            if !w.joined {
                t.push(' ');
            }
            t.push_str(clean);
            *end = w.end;
            count += 1;
        }
        let cut_off = w.text.ends_with("--") || w.text.ends_with('—');
        stop = cut_off
            || ends(&['.', '!', '?', '…', '。', '！', '？']) || (count >= 3 && ends(&[',', '，', '、']));
    }
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(f64::MAX, |n| n.1);
        let (_, start, end) = &mut out[i];
        // Stay up long enough to read, but make way for the next line.
        *end = end.max(*start + 0.6).min(next.max(*start + 0.2));
    }
    out.retain(|p| !p.0.is_empty());
    out
}

fn relax(w: &str) -> String {
    let shout = w.chars().filter(|c| c.is_alphabetic()).count() > 1 && !w.chars().any(char::is_lowercase);
    if shout || w == "I" || w.starts_with("I'") || w.starts_with("I’") {
        return w.to_string();
    }
    let mut c = w.chars();
    c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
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
            .map(|(i, w)| Word { text: w.into(), joined: false, start: i as f64 * 0.5, end: i as f64 * 0.5 + 0.4 })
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
    fn stretched_words_match_and_stray_hits_are_ignored() {
        let w = |t: &str, s: f64| Word { text: t.into(), joined: false, start: s, end: s + 0.3 };
        let mut d = doc("A: yo go sell that\nB: ohhh okay");
        let ears = [w("Yo!", 1.0), w("gonna", 5.0), w("sell", 5.3), w("that.", 5.6), w("Oh,", 8.0), w("OK.", 8.3)];
        assert_eq!(align(&mut d, &ears, false).timed, 2);
        assert!((d.captions[0].start.unwrap() - 4.8).abs() < 1e-9);
        assert_eq!(d.captions[1].start, Some(8.0));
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
    fn split_characters_are_mended() {
        // "你好" with the second character cut between two tokens.
        let mut j = br#"{"transcription":[{"tokens":[{"text":""#.to_vec();
        j.extend("你".bytes());
        j.extend(br#"","offsets":{"from":0}},{"text":""#);
        j.extend(&"好".as_bytes()[..2]);
        j.extend(br#"","offsets":{"from":300}},{"text":""#);
        j.extend(&"好".as_bytes()[2..]);
        j.extend(br#"","offsets":{"from":400}}]}]}"#);
        let (w, _) = parse_words(&j).unwrap();
        let all: String = w.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(all, "你好");
        assert_eq!(phrases(&w)[0].0, "你好");
    }

    #[test]
    fn phrases_break_at_pauses_and_punctuation() {
        let p = phrases(&heard("Guys, we haven't really made money. I'm doing red! (laughing) OH my God, this is one two three four five six seven"));
        let t: Vec<&str> = p.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(t[..4], ["guys we haven't really made money", "I'm doing red!", "OH my God", "this is one two three four"]);
        assert!(p.windows(2).all(|w| w[0].2 <= w[1].1 + 1e-9 && w[0].1 < w[0].2));
        let p = phrases(&heard("son of a-- You're next"));
        assert_eq!((p[0].0.as_str(), p[1].0.as_str()), ("son of a", "you're next"));
        let mut late = heard("wait what");
        late[1].start += 2.0;
        late[1].end += 2.0;
        assert_eq!(phrases(&late).len(), 2);
        assert!(phrases(&[]).is_empty());
    }

    #[test]
    fn whisper_json() {
        let (w, lang) = parse_words(
            br#"{"result":{"language":"en"},"transcription":[{"tokens":[
                {"text":"[_BEG_]","offsets":{"from":0},"t_dtw":-1},
                {"text":" have","offsets":{"from":0},"t_dtw":100},
                {"text":"n't","offsets":{"from":0},"t_dtw":120},
                {"text":",","offsets":{"from":0},"t_dtw":140},
                {"text":" yo","offsets":{"from":2000},"t_dtw":-1}]}]}"#,
        )
        .unwrap();
        assert_eq!((w.len(), lang.as_str()), (2, "en"));
        assert_eq!(w[0].text, "haven't,");
        assert!((w[0].start - 0.85).abs() < 1e-9 && (w[0].end - 1.65).abs() < 1e-9);
        assert_eq!((w[1].text.as_str(), w[1].start), ("yo", 2.0));
    }
}
