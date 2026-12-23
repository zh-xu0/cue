//! Runs Whisper and reads what it heard.
use super::{attached, spaceless, Model, Word};
use crate::tools::{self, TempDir};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Runs a helper to completion, stopping early if cancelled.
fn run(mut c: std::process::Command, cancel: &AtomicBool, name: &str) -> Result<(), String> {
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("Could not start {name}: {e}"))?;
    tools::tie(&child);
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

/// Whether whisper-cli can start at all on this computer.
pub fn check() -> Result<(), String> {
    let out = tools::command("whisper-cli").arg("--help").stdin(Stdio::null()).output();
    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "The listening program (whisper-cli) does not work on this computer ({}).\n{}",
            o.status,
            tools::tail(&String::from_utf8_lossy(&o.stderr))
        )),
        Err(e) => Err(format!("The listening program (whisper-cli) could not be started: {e}")),
    }
}

pub fn transcribe(
    video: &Path, model: Model, language: &str, duration: f64, cancel: &AtomicBool, say: impl Fn(&str),
) -> Result<(Vec<Word>, String), String> {
    // whisper-cli cannot open a path with letters foreign to this copy of
    // Windows, such as a user name. So it runs beside the models, and is
    // given a path that starts from there.
    let work = tools::data_dir().join("work");
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let tmp = TempDir::inside(&work).map_err(|e| e.to_string())?;
    let file = Path::new("..").join("..").join("models").join(model.file());
    say("Reading the sound");
    let mut c = tools::command("ffmpeg");
    c.current_dir(tmp.path())
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(tools::absolute(video))
        .args(["-map", "0:a:0", "-af", crate::media::IN_STEP, "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "audio.wav"]);
    run(c, cancel, "ffmpeg")?;
    say(&format!("Listening to {} of speech", crate::ui::clock(duration)));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8)).to_string();
    let mut c = tools::command("whisper-cli");
    c.current_dir(tmp.path())
        .arg("-m")
        .arg(file)
        .args(["-f", "audio.wav", "-l", language, "-mc", "0", "-ojf", "-of", "words", "-t", &threads])
        // Aligned word times; Whisper's ordinary ones can be a second or more early.
        .args(["--dtw", model.preset(), "-nfa"]);
    run(c, cancel, "whisper-cli")?;
    let json = std::fs::read(tmp.path().join("words.json")).map_err(|e| format!("Whisper gave no result: {e}"))?;
    parse_words(&json)
}

/// Aligned times trail the first sound of a word slightly.
const LAG: f64 = 0.15;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::phrases;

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
