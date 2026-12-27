//! Runs the program that listens to speech, and reads what it heard.
use super::{heard_letters, letters, spaceless, Model, Turn, Word};
use crate::media::VideoInfo;
use crate::tools::{self, TempDir};
use std::fmt::Display;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// What to say when listening fails. The details come after an empty line.
fn failed(why: impl Display) -> String {
    format!("CUE could not finish listening to this video. Try again, or tap along instead.\n\n{why}")
}

/// Without an example, Whisper writes Chinese in old and new characters by
/// turns. This one has 10 parts, and none of what was heard may come after it.
/// On Windows whisper-cli cannot be given such characters.
fn script(language: &str) -> &'static [&'static str] {
    match language {
        "zh" if !cfg!(windows) => &["-mc", "11", "--carry-initial-prompt", "--prompt", "以下是普通话的句子。"],
        _ => &["-mc", "0"],
    }
}

/// Runs a helper to completion, stopping early if cancelled.
fn run(c: std::process::Command, cancel: &AtomicBool, name: &str) -> Result<(), String> {
    run_into(c, cancel, name, Stdio::null())
}

fn run_into(c: std::process::Command, cancel: &AtomicBool, name: &str, output: Stdio) -> Result<(), String> {
    let (status, log) = finish(c, cancel, name, output, None)?;
    if status.success() {
        Ok(())
    } else {
        let details = format!("{name}: {status}\n{}", tools::tail(&log));
        Err(if name == "ffmpeg" { format!("CUE could not read the sound of this video.\n\n{details}") } else { failed(details) })
    }
}

/// How a helper ended, and what it wrote about errors. It is stopped if
/// somebody cancels, or if it takes too long.
fn finish(
    mut c: std::process::Command,
    cancel: &AtomicBool,
    name: &str,
    output: Stdio,
    limit: Option<Duration>,
) -> Result<(std::process::ExitStatus, String), String> {
    c.stdin(Stdio::null()).stdout(output).stderr(Stdio::piped());
    tools::bind(&mut c);
    let mut child = c.spawn().map_err(|e| tools::no_start(name, &e))?;
    tools::tie(&child);
    let mut err = child.stderr.take().unwrap();
    let log = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let start = std::time::Instant::now();
    let status = loop {
        if cancel.load(Ordering::Relaxed) || limit.is_some_and(|l| start.elapsed() > l) {
            let _ = child.kill();
        }
        match child.try_wait().map_err(failed)? {
            Some(s) => break s,
            None => std::thread::sleep(Duration::from_millis(60)),
        }
    };
    Ok((status, log.join().unwrap_or_default()))
}

/// Whether the listening program works at all on this computer.
pub fn check(program: &str, cancel: &AtomicBool) -> Result<(), String> {
    // Listing devices also loads the part made for this processor.
    let mut c = tools::command(program);
    c.arg(if program == "transcribe-cli" { "--list-devices" } else { "--help" });
    // A virus scanner may look at a new program for a while, but not for ever.
    let (status, log) = finish(c, cancel, program, Stdio::null(), Some(Duration::from_secs(60)))?;
    if status.success() {
        return Ok(());
    }
    Err(format!("Listening does not work on this computer. You can tap along instead.\n\n{program}: {status}\n{}", tools::tail(&log)))
}

/// The sound of a video, ready for the programs that listen to it. They run in
/// its folder, which is deleted with it.
pub struct Sound(TempDir);

/// Where a model is, from there.
fn beside(model: Model) -> PathBuf {
    Path::new("..").join("..").join("models").join(model.file())
}

/// One for each real core. Using the second half of every core as well makes
/// both programs two to four times slower.
fn threads() -> String {
    std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(1, 8)).to_string()
}

/// Gets the sound of a video ready for this model.
pub fn read_sound(info: &VideoInfo, model: Model, cancel: &AtomicBool) -> Result<Sound, String> {
    // These programs cannot open a path with letters foreign to this copy of
    // Windows, such as a user name. So it runs beside the models, and is
    // given a path that starts from there.
    let work = tools::data_dir().join("work");
    std::fs::create_dir_all(&work).map_err(failed)?;
    let tmp = TempDir::inside(&work).map_err(failed)?;
    let mut c = tools::command("ffmpeg");
    c.current_dir(tmp.path()).args(["-v", "error", "-nostdin", "-i"]).arg(tools::absolute(&info.path));
    c.args(which_sound(info, model)).args(["-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "audio.wav"]);
    run(c, cancel, "ffmpeg")?;
    Ok(Sound(tmp))
}

/// The sound track that was chosen, and what is done to it, for ffmpeg.
fn which_sound(info: &VideoInfo, model: Model) -> [String; 4] {
    let filters = format!("{}{}", info.silence(0.0), sound_filter(model));
    ["-map".into(), format!("0:a:{}", info.sound), "-af".into(), filters]
}

/// Hears who is speaking when. The list is empty if nobody is.
pub fn turns(Sound(tmp): &Sound, cancel: &AtomicBool) -> Result<Vec<Turn>, String> {
    let mut c = tools::command(Model::Voices.program());
    c.current_dir(tmp.path()).arg("-m").arg(beside(Model::Voices)).args(["--backend", "cpu", "--threads", &threads()]);
    // In pieces, which gives the same result with a third of the memory.
    c.args(["--diar-preset", "very_high_latency", "--stream-chunk-ms", "30000", "-o", "voices.txt", "audio.wav"]);
    run(c, cancel, Model::Voices.program())?;
    std::fs::read_to_string(tmp.path().join("voices.txt")).map(|s| parse_turns(&s)).map_err(failed)
}

/// Reads lines such as "[   0.28 ->    1.17] S1", which come voice by voice.
fn parse_turns(out: &str) -> Vec<Turn> {
    let turn = |l: &str| {
        let (times, name) = l.trim().strip_prefix('[')?.split_once(']')?;
        let (start, end) = times.split_once("->")?;
        let (start, end) = (start.trim().parse::<f64>().ok()?, end.trim().parse::<f64>().ok()?);
        let voice = name.trim().strip_prefix('S')?.parse::<usize>().ok()?.checked_sub(1)?;
        // The model knows eight. Anything far beyond that is damage.
        (voice < 100 && end > start).then_some(Turn { start, end, voice })
    };
    out.lines().filter_map(turn).collect()
}

/// Hears the words. `Sound` has to be the one for this model.
pub fn transcribe(Sound(tmp): &Sound, model: Model, language: &str, cancel: &AtomicBool, say: impl Fn(&str)) -> Result<(Vec<Word>, String), String> {
    let (file, threads) = (beside(model), threads());
    let listener = || {
        let mut c = tools::command(model.program());
        c.current_dir(tmp.path()).arg("-m").arg(&file).args(["-l", language]);
        c
    };
    let Some(preset) = model.preset() else {
        let hear = |sound: &str| {
            let mut c = listener();
            c.args(["--timestamps", "word", "--backend", "cpu", "--threads", &threads, sound]);
            let heard = std::fs::File::create(tmp.path().join("words.txt")).map_err(failed)?;
            let ended = run_into(c, cancel, model.program(), heard.into());
            let words = parse_list(&std::fs::read(tmp.path().join("words.txt")).unwrap_or_default());
            // Speech that was only partly understood is still worth having.
            if words.is_empty() {
                ended.map(|()| words)
            } else {
                Ok(words)
            }
        };
        let mut words = hear("audio.wav")?;
        hear_again(&mut words, |from| {
            say("Listening to one part once more");
            let mut c = tools::command("ffmpeg");
            let (from, long) = (from.to_string(), AGAIN.to_string());
            c.current_dir(tmp.path()).args(["-v", "error", "-nostdin", "-y", "-ss", &from, "-t", &long, "-i", "audio.wav", "again.wav"]);
            run(c, cancel, "ffmpeg")?;
            hear("again.wav")
        });
        return Ok((words, language.into()));
    };
    let mut c = listener();
    c.args(["-f", "audio.wav", "-ojf", "-of", "words", "-t", &threads])
        // Aligned word times; Whisper's ordinary ones can be a second or more early.
        .args(["--dtw", preset, "-nfa"])
        .args(script(language));
    run(c, cancel, model.program())?;
    let json = std::fs::read(tmp.path().join("words.json"))
        .map_err(|e| format!("CUE could not hear any words in this video. Try again, or tap along instead.\n\nWhisper gave no result: {e}"))?;
    parse_words(&json)
}

/// How much sound is heard again, in seconds. No circle lasts longer: the
/// Cohere model hears in pieces of this length.
const AGAIN: f64 = 35.0;

/// Where a group of up to four words is first said twenty times or more in a
/// row. Nobody talks like that: the model went round in circles.
fn circle(words: &[Word]) -> Option<usize> {
    let bare = |w: &Word| w.text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let said: Vec<String> = words.iter().map(bare).collect();
    (0..said.len()).find(|&i| (1..=4).any(|n| said.get(i..i + 20 * n).is_some_and(|s| s[n..] == s[..s.len() - n])))
}

/// Hears a stretch with a circle once more. Starting there gives the model the
/// sound in other pieces, which sets it right.
fn hear_again(words: &mut Vec<Word>, hear: impl Fn(f64) -> Result<Vec<Word>, String>) {
    // A long video could go round in circles more than once.
    for _ in 0..10 {
        let Some(first) = circle(words) else { return };
        let from = (words[first].start - 0.5).max(0.0);
        let Ok(mut again) = hear(from) else { return };
        if circle(&again).is_some() {
            return;
        }
        again.iter_mut().for_each(|w| (w.start, w.end) = (w.start + from, w.end + from));
        words.retain(|w| w.start < from || w.start >= from + AGAIN);
        let at = words.iter().take_while(|w| w.start < from).count();
        words.splice(at..at, again);
    }
}

/// What is done to the sound before a model hears it.
fn sound_filter(model: Model) -> String {
    // Cohere's model loses words of a quiet recording, and can say one phrase
    // over and over. Whisper does better without this in some languages.
    let loud = if model == Model::Nano { "speechnorm=e=6:r=0.0001:l=1," } else { "" };
    // The hiss comes last, so that it stays faint.
    format!("{},{loud}{HISS}", crate::media::IN_STEP)
}

/// A hiss far too faint to hear. In perfect silence, Cohere's model makes up
/// sentences and repeats them.
const HISS: &str = "aeval=val(0)+(random(0)-0.5)*0.001:c=same";

/// Reads lines such as "  [   0.69 ->    0.87] We" under the heading "words: 142".
fn parse_list(out: &[u8]) -> Vec<Word> {
    let out = String::from_utf8_lossy(out);
    let list = out.lines().skip_while(|l| !l.starts_with("words: ")).skip(1);
    let word = |l: &str| {
        let (times, text) = l.trim_start().strip_prefix('[')?.split_once(']')?;
        let (start, end) = times.split_once("->")?;
        let (start, end) = (start.trim().parse::<f64>().ok()?, end.trim().parse::<f64>().ok()?);
        Some(Word { text: text.trim().into(), joined: false, start, end: end.max(start + 0.05) })
    };
    let mut words: Vec<Word> = list.map_while(word).filter(|w| w.text.chars().any(char::is_alphanumeric)).collect();
    let text = out.lines().find_map(|l| l.strip_prefix("text: ")).unwrap_or("");
    if text.chars().any(spaceless) {
        restore(&mut words, text);
    }
    // With another language chosen, Chinese and Japanese come as whole passages.
    let long = |w: &Word| w.text.chars().filter(|c| spaceless(*c)).count() > 8;
    let mut all: Vec<Word> = Vec::new();
    for mut w in words {
        w.joined |= text.is_empty() && w.text.starts_with(spaceless) && all.last().is_some_and(|l| l.text.contains(spaceless));
        all.extend(if long(&w) { heard_letters(&w) } else { vec![w] });
    }
    all
}

/// In Chinese and Japanese the list of words lacks some characters, and all the
/// punctuation, that the whole text has. This puts them back from the text, and
/// notes where no space is written between two words.
fn restore(words: &mut [Word], text: &str) {
    // Marks that end what is before them.
    const CLOSING: &str = "。、，．！？：；…」』）】》,.!?:;)";
    let mut at = 0;
    for i in 0..words.len() {
        let Some(found) = text[at..].find(&words[i].text).map(|k| at + k) else { continue };
        // Of what is missing here, everything up to the last closing mark
        // belongs to the word before, and the rest to this one.
        let gap = &text[at..found];
        let cut = gap.char_indices().rfind(|c| i > 0 && CLOSING.contains(c.1)).map_or(0, |(k, c)| k + c.len_utf8());
        if i > 0 {
            words[i - 1].text.push_str(gap[..cut].trim());
        }
        let head = gap[cut..].rsplit(char::is_whitespace).next().unwrap_or("");
        at = found + words[i].text.len();
        words[i].joined = i > 0 && !text[..found - head.len()].ends_with(char::is_whitespace);
        words[i].text.insert_str(0, head);
    }
    if let Some(w) = words.last_mut() {
        w.text.push_str(text[at..].trim_end());
    }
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

/// The credits under some of the subtitles that Whisper learnt from. It writes
/// them where nobody speaks.
const CREDITS: [&str; 5] = ["Amara.org", "DimaTorzok", "Sous-titrage ST'", "Untertitel im Auftrag des ZDF", "Untertitelung des ZDF"];

/// Noise can come out as one sign, or two, over and over.
fn row_of_signs(word: &str) -> bool {
    let c: Vec<char> = word.chars().collect();
    let mut run = 0;
    c.windows(3).any(|w| {
        run = if w[0] == w[2] { run + 1 } else { 0 };
        run >= 40
    })
}

fn parse_words(json: &[u8]) -> Result<(Vec<Word>, String), String> {
    let v: serde_json::Value = serde_json::from_str(&keep_strays(json)).map_err(failed)?;
    let list = v["transcription"].as_array().ok_or_else(|| failed("Whisper gave an unexpected result"))?;
    let mut words: Vec<Word> = Vec::new();
    let new_word = |w: &Word, text: &str| {
        let whole = !w.text.chars().last().is_some_and(is_stray);
        whole && text.starts_with(spaceless) && letters(&format!("{}{}", w.text, text.chars().next().unwrap_or(' '))).len() > letters(&w.text).len()
    };
    let said = |s: &&serde_json::Value| !CREDITS.iter().any(|c| s["text"].as_str().is_some_and(|t| t.contains(c)));
    for tok in list.iter().filter(said).filter_map(|s| s["tokens"].as_array()).flatten() {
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
    words.retain(|w| w.text.chars().any(char::is_alphanumeric) && !row_of_signs(&w.text));
    // Such a row can also come as one sign to a word.
    let spoken = words.chunk_by(|a, b| a.text == b.text).filter(|run| run.len() < 30 || run[0].text.chars().count() > 1);
    Ok((spoken.flatten().cloned().collect(), v["result"]["language"].as_str().unwrap_or("").to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::phrases;

    #[cfg(unix)]
    #[test]
    fn a_helper_that_hangs_can_be_stopped() {
        for (cancelled, limit) in [(true, None), (false, Some(Duration::from_millis(100)))] {
            let mut c = std::process::Command::new("sleep");
            c.arg("20");
            let clock = std::time::Instant::now();
            let (status, _) = finish(c, &AtomicBool::new(cancelled), "sleep", Stdio::null(), limit).unwrap();
            assert!(!status.success() && clock.elapsed() < Duration::from_secs(10));
        }
    }

    /// The voice may be on another one than the game.
    #[test]
    fn cue_listens_to_the_track_that_was_chosen() {
        let dir = TempDir::new().unwrap();
        let mut info = crate::media::tests::made(dir.path(), "v.mp4", "testsrc2=s=160x120:r=10:d=1", &[]);
        for n in [0, 2] {
            info.sound = n;
            assert_eq!(which_sound(&info, Model::Nano)[..2], ["-map".to_string(), format!("0:a:{n}")]);
        }
    }

    #[test]
    fn the_list_of_voices_is_read() {
        let t = |start, end, voice| Turn { start, end, voice };
        let list = "[   0.28 ->    1.17] S1\n[  22.25 ->   23.04] S1\r\n[ 1000.50 -> 1001.00] S3\n[   3.19 ->    3.53] S2\n";
        assert_eq!(parse_turns(list), [t(0.28, 1.17, 0), t(22.25, 23.04, 0), t(1000.5, 1001.0, 2), t(3.19, 3.53, 1)]);
        // Silence gives an empty line, and a broken line does not harm the others.
        assert_eq!(parse_turns("\n"), []);
        assert_eq!(parse_turns("[ 1.0 -> 2.0] S0\n[ x -> 2.0] S1\n[ 3.0 -> 2.0] S1\n[ 1.0 -> 2.0] S99999999\nS2\n[ 1.0 -> 2.0] S2"), [t(1.0, 2.0, 1)]);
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
        assert_eq!(phrases(&w, false)[0].0, "你好");
    }

    #[test]
    fn made_up_credits_and_rows_of_signs_are_left_out() {
        let part = |t: &str| format!(r#"{{"text":" {t}","tokens":[{{"text":" {t}","offsets":{{"from":0}}}}]}}"#);
        let row = "ᶠ".repeat(60);
        let parts = ["Bonjour", "Sous-titres par la communauté d'Amara.org", &row, "Nooooooooooo"].map(part).join(",");
        let (w, _) = parse_words(format!(r#"{{"transcription":[{parts}]}}"#).as_bytes()).unwrap();
        let t: Vec<&str> = w.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(t, ["Bonjour", "Nooooooooooo"]);
        assert!(row_of_signs(&"න්".repeat(30)) && !row_of_signs(&"ha".repeat(15)));
        let lone = |n: usize| {
            let parts = vec![part("ლ"); n].join(",");
            parse_words(format!(r#"{{"transcription":[{parts}]}}"#).as_bytes()).unwrap().0.len()
        };
        assert_eq!((lone(29), lone(30)), (29, 0));
    }

    /// Listens to a real video in English. Needs both helper programs and models:
    /// `VIDEO=some.mp4 cargo test --lib real_listening -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a video and the speech models"]
    fn real_listening() {
        let video = std::env::var_os("VIDEO").expect("set VIDEO");
        for (model, language) in [(Model::Nano, "en"), (Model::Small, "auto")] {
            check(model.program(), &AtomicBool::new(false)).unwrap();
            let clock = std::time::Instant::now();
            let sound = read_sound(&crate::media::probe(Path::new(&video)).unwrap(), model, &AtomicBool::new(false)).unwrap();
            let (words, found) = transcribe(&sound, model, language, &AtomicBool::new(false), |_| ()).unwrap();
            println!("{model:?}: {} words in {:?}", words.len(), clock.elapsed());
            phrases(&words, false).iter().for_each(|(t, a, b)| println!("{a:.2} {b:.2} {t}"));
            assert!(!words.is_empty() && found == "en");
        }
    }

    #[test]
    fn quiet_speech_is_raised_for_cohere_and_silence_stays_silent() {
        assert!(!sound_filter(Model::Small).contains("speechnorm"));
        let loudest = |sound: &str, model| {
            let mut c = tools::command("ffmpeg");
            c.args(["-v", "error", "-f", "lavfi", "-i", sound, "-t", "1", "-af", &sound_filter(model), "-ac", "1", "-ar", "16000"]);
            let out = c.args(["-f", "s16le", "-"]).output().unwrap().stdout;
            out.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b).unsigned_abs()).max().unwrap()
        };
        // A quiet tone gets much louder. Silence has the faint hiss and no more.
        let tone = "sine=frequency=200,volume=-30dB";
        assert!(loudest(tone, Model::Nano) > 4 * loudest(tone, Model::Small));
        assert!(loudest("anullsrc", Model::Nano) < 40);
    }

    #[test]
    fn a_circle_of_words_is_heard_again() {
        let words = |text: &str, from: f64| {
            let one = |(i, w): (usize, &str)| Word { text: w.into(), joined: false, start: from + i as f64, end: from + i as f64 + 0.5 };
            text.split_whitespace().enumerate().map(one).collect::<Vec<_>>()
        };
        // People say "no no no" and more, but not twenty times.
        let real = format!("we need money {}go", "no ".repeat(19));
        assert_eq!(circle(&words(&real, 0.0)), None);
        assert_eq!(circle(&words(&format!("we need {}", "Hold on. ".repeat(20)), 0.0)), Some(2));
        let mut heard = words(&format!("we need {}", "boom! ".repeat(30)), 0.0);
        heard.extend(words("the end", 50.0));
        hear_again(&mut heard, |from| {
            assert_eq!(from, 1.5);
            Ok(words("money now", 0.5))
        });
        let t: Vec<(&str, f64)> = heard.iter().map(|w| (w.text.as_str(), w.start)).collect();
        assert_eq!(t, [("we", 0.0), ("need", 1.0), ("money", 2.0), ("now", 3.0), ("the", 50.0), ("end", 51.0)]);
        // If it goes round again, the first try stays.
        let round = words(&"oh ".repeat(25), 0.0);
        let mut heard = round.clone();
        hear_again(&mut heard, |_| Ok(round.clone()));
        assert_eq!(heard, round);
    }

    #[test]
    fn a_list_of_words() {
        let w = parse_list(
            b"run: ok\ntext: We haven't... 5\nsegments: 1\n  [   0.00 ->   32.70] We haven't... 5\nwords: 4\n  [   0.69 ->    0.87] We\n  [   0.88 ->    1.31] haven't\n  [   1.31 ->    1.31] ...\n  [ 3600.10 -> 3600.10] 5\n  realtime:   3x\n",
        );
        let t: Vec<_> = w.iter().map(|w| (w.text.as_str(), w.start)).collect();
        assert_eq!(t, [("We", 0.69), ("haven't", 0.88), ("5", 3600.1)]);
        assert!(w.iter().all(|w| w.end > w.start));
        assert!(parse_list(b"run: ok\ntext: (empty)\nwords: 0\n").is_empty() && parse_list(b"").is_empty());
    }

    /// Chinese with "English" chosen: the words are right, but there are no spaces.
    #[test]
    fn long_passages_become_captions() {
        let text = "我们今天去那个新开的餐厅吃饭然后回家看电影，你要不要一起来？";
        let w = parse_list(format!("words: 2\n  [   2.00 ->   14.00] {text}\n  [  14.50 ->   15.00] 好的\n").as_bytes());
        assert!(w.len() > 20 && w[0].start == 2.0 && !w[0].joined && w[1].joined);
        let p = phrases(&w, false);
        assert!(p.len() > 2 && p.iter().all(|p| p.0.chars().count() < 25 && p.2 - p.1 < 8.0), "{p:?}");
        assert_eq!(p.last().unwrap().0, "好的");
    }

    #[test]
    fn mistakes_are_told_in_plain_words() {
        for e in [parse_words(b"junk").unwrap_err(), parse_words(b"{}").unwrap_err()] {
            let (what, details) = e.split_once("\n\n").unwrap();
            assert!(what.contains("tap along instead.") && !details.is_empty(), "{e}");
        }
    }

    /// Cohere's list of Chinese or Japanese words lacks some characters.
    #[test]
    fn lost_characters_and_marks_are_put_back() {
        let list = |text: &str, words: &str| {
            let at = |(i, w): (usize, &str)| format!("  [ {i}.00 -> {i}.50] {w}\n");
            let lines: String = words.split(' ').enumerate().map(at).collect();
            parse_list(format!("text: {text}\nwords: 9\n{lines}").as_bytes())
        };
        // 「, 阻, 哺乳 and every mark are missing from these lists.
        let w = list("没有人能阻止战争。陆地,哺乳动物。", "没有 人 能 止 战 争 陆 地 动 物");
        let t: Vec<&str> = w.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(t, ["没有", "人", "能", "阻止", "战", "争。", "陆", "地,", "哺乳动", "物。"]);
        assert!(!w[0].joined && w[1..].iter().all(|w| w.joined));
        let w = list("「私は」とNSA の Carter", "私 は と NSA の Carter");
        let t: Vec<(&str, bool)> = w.iter().map(|w| (w.text.as_str(), w.joined)).collect();
        assert_eq!(t, [("「私", false), ("は」", true), ("と", true), ("NSA", true), ("の", false), ("Carter", false)]);
        // Languages with spaces stay as the list has them.
        let w = list("We haven't ... 5 ?", "We haven't 5");
        let t: Vec<(&str, bool)> = w.iter().map(|w| (w.text.as_str(), w.joined)).collect();
        assert_eq!(t, [("We", false), ("haven't", false), ("5", false)]);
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
