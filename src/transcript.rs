//! Reads the transcript format, plus SRT/VTT. Nothing is dropped silently.
use crate::model::{Caption, Doc};
use serde::{Deserialize, Serialize};

pub const LLM_PROMPT: &str = include_str!("../assets/llm_prompt.md");
pub const UNKNOWN: &str = "Unknown";

/// Kinds of transcript that CUE writes. It can read them all, too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Form {
    #[default]
    Srt,
    Vtt,
    /// CUE's own format, which also keeps lines without a time.
    Text,
}

impl Form {
    pub fn extension(self) -> &'static str {
        match self {
            Form::Srt => "srt",
            Form::Vtt => "vtt",
            Form::Text => "txt",
        }
    }
}

pub fn write(doc: &Doc, form: Form, names: bool) -> String {
    // Hours, minutes, seconds and thousandths.
    let clock = |t: f64| {
        let ms = (t.max(0.0) * 1000.0).round() as u64;
        (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    let time = |t: f64| {
        let (h, m, s, ms) = clock(t);
        match form {
            Form::Srt => format!("{h:02}:{m:02}:{s:02},{ms:03}"),
            Form::Vtt => format!("{h:02}:{m:02}:{s:02}.{ms:03}"),
            Form::Text if h > 0 => format!("{h}:{m:02}:{s:02}.{ms:03}"),
            Form::Text => format!("{m:02}:{s:02}.{ms:03}"),
        }
    };
    let mut captions: Vec<&Caption> = doc.captions.iter().filter(|c| form == Form::Text || c.span().is_some()).collect();
    if form != Form::Text {
        captions.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
    }
    let mut out = String::from(if form == Form::Vtt { "WEBVTT\n\n" } else { "" });
    let mut n = 0;
    for c in captions {
        // An empty line would end the caption early, and an arrow looks like a time.
        let lines: Vec<&str> = c.text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let text = lines.join(if form == Form::Text { " " } else { "\n" }).replace("-->", "->");
        let who = &doc.speakers[c.speaker].name;
        n += 1;
        match (form, c.span()) {
            (Form::Text, span) => {
                if let Some((a, b)) = span {
                    out += &format!("[{} - {}] ", time(a), time(b));
                }
                out += &if names { format!("{who}: {text}\n") } else { format!("{text}\n") };
            }
            (Form::Srt, Some((a, b))) => {
                let who = if names { format!("{who}: ") } else { String::new() };
                out += &format!("{n}\n{} --> {}\n{who}{text}\n\n", time(a), time(b));
            }
            (Form::Vtt, Some((a, b))) => {
                let plain = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                let who = if names { format!("<v {}>", plain(who)) } else { String::new() };
                out += &format!("{} --> {}\n{who}{}\n\n", time(a), time(b), plain(&text));
            }
            _ => {}
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub speaker: String,
    pub text: String,
    pub start: Option<f64>,
    pub end: Option<f64>,
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub lines: Vec<Line>,
    /// Problems, each starting with its line number.
    pub warnings: Vec<String>,
}

/// `1:02:03.5`, `02:03,500`, `13.5` (seconds need a decimal point or an `s`).
pub fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim();
    let (s, secs_suffix) = match s.strip_suffix('s') {
        Some(x) => (x, true),
        None => (s, false),
    };
    let s = s.replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 || (parts.len() == 1 && !secs_suffix && !s.contains('.')) {
        return None;
    }
    let mut total = 0.0;
    for (i, p) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit() || (last && c == '.')) {
            return None;
        }
        total = total * 60.0 + p.parse::<f64>().ok()?;
    }
    Some(total)
}

fn parse_range(s: &str) -> Option<(f64, Option<f64>)> {
    for sep in ["-->", "->", "–", "—", "-", " to "] {
        if let Some((a, b)) = s.split_once(sep) {
            if let (Some(a), Some(b)) = (parse_time(a), parse_time(b)) {
                return Some((a, Some(b)));
            }
        }
    }
    parse_time(s).map(|a| (a, None))
}

/// Takes a leading timestamp off a line: `[..]`, `(..)`, or bare `00:12 - 00:13`.
fn take_time(s: &str) -> (Option<(f64, Option<f64>)>, &str) {
    let t = s.trim_start();
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(rest) = t.strip_prefix(open) {
            if let Some((inside, after)) = rest.split_once(close) {
                if let Some(r) = parse_range(inside) {
                    return (Some(r), after.trim_start());
                }
            }
            return (None, t);
        }
    }
    // Bare: the longest run of time-ish characters that parses.
    let end = t
        .find(|c: char| !(c.is_ascii_digit() || ":.,->–— ".contains(c)))
        .unwrap_or(t.len());
    let mut head = &t[..end];
    while !head.is_empty() {
        if head.contains(':') {
            if let Some(r) = parse_range(head) {
                return (Some(r), t[head.len()..].trim_start());
            }
        }
        head = &head[..head.char_indices().last().unwrap().0];
    }
    (None, t)
}

fn split_speaker(s: &str) -> Option<(&str, &str)> {
    // The colon of a time such as 10:30 does not follow a name.
    let clock = |i: usize| {
        let (before, after) = (s[..i].bytes().last(), s[i + 1..].as_bytes());
        before.is_some_and(|b| b.is_ascii_digit())
            && after.len() >= 2
            && after[..2].iter().all(u8::is_ascii_digit)
            && !after.get(2).is_some_and(u8::is_ascii_alphanumeric)
    };
    let at = s.match_indices(':').map(|m| m.0).find(|&i| !clock(i))?;
    let (name, text) = (&s[..at], &s[at + 1..]);
    let name = name.trim().trim_matches('*').trim();
    let ok = !name.is_empty() && name.chars().count() <= 32 && name.split_whitespace().count() <= 4;
    ok.then(|| (name, text.trim().trim_start_matches("**").trim()))
}

pub fn parse(input: &str) -> Parsed {
    let input = input.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let is_srt = input.lines().any(|l| {
        l.split_once("-->").is_some_and(|(a, b)| {
            // After the times there may be settings such as "align:start", but no words.
            let mut rest = b.split_whitespace();
            parse_time(a).is_some()
                && rest.next().is_some_and(|b| parse_time(b).is_some())
                && rest.all(|w| w.split_once(':').is_some_and(|(k, v)| !k.is_empty() && !v.is_empty()))
        })
    });
    let mut out = if is_srt { parse_srt(&input) } else { parse_plain(&input) };
    if input.starts_with("WEBVTT") {
        for l in &mut out.lines {
            for s in [&mut l.speaker, &mut l.text] {
                *s = s.replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").replace("&amp;", "&");
            }
        }
    }
    fill_ends(&mut out.lines);
    out
}

fn check_range(n: usize, r: Option<(f64, Option<f64>)>, w: &mut Vec<String>) -> (Option<f64>, Option<f64>) {
    match r {
        Some((a, Some(b))) if b <= a => {
            w.push(format!("Line {n}: the end time is not after the start time, so only the start was kept"));
            (Some(a), None)
        }
        Some((a, b)) => (Some(a), b),
        None => (None, None),
    }
}

fn parse_plain(input: &str) -> Parsed {
    let mut out = Parsed::default();
    for (i, raw) in input.lines().enumerate() {
        let n = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with("```") || line.starts_with('#') {
            continue;
        }
        let (mut time, rest) = take_time(line);
        if time.is_none() && (line.starts_with('[') || line.starts_with('(')) {
            let inside: String = line[1..].chars().take_while(|c| !"])".contains(*c)).collect();
            if inside.starts_with(|c: char| c.is_ascii_digit()) {
                out.warnings.push(format!("Line {n}: could not read the time \"{inside}\""));
            }
        }
        // An unreadable [12:xx] must not be mistaken for the speaker's name.
        let body = match rest.strip_prefix(['[', '(']) {
            Some(r) if time.is_none() && r.starts_with(|c: char| c.is_ascii_digit()) => {
                r.split_once([']', ')']).map_or(rest, |x| x.1.trim_start())
            }
            _ => rest,
        };
        // Also accept "Kai [00:12]: text".
        let mut owned = None;
        if time.is_none() {
            if let Some(p) = body.find(['[', '(']) {
                let (t, after) = take_time(&body[p..]);
                if t.is_some() && p > 0 && p <= 32 && after.starts_with(':') {
                    time = t;
                    owned = Some(format!("{}{}", body[..p].trim(), after));
                }
            }
        }
        let body = owned.as_deref().unwrap_or(body);
        let (speaker, text) = match split_speaker(body) {
            Some(x) => x,
            None => {
                out.warnings.push(format!("Line {n}: no speaker name, so it was given to \"{UNKNOWN}\""));
                (UNKNOWN, body)
            }
        };
        if text.is_empty() {
            out.warnings.push(format!("Line {n}: there is no text to show, so it was skipped"));
            continue;
        }
        let (start, end) = check_range(n, time, &mut out.warnings);
        out.lines.push(Line { speaker: speaker.into(), text: text.into(), start, end });
    }
    out
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(p) = rest.find('<') {
        let tag_len = rest[p..].find('>');
        let looks_like_tag = rest[p + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match tag_len {
            Some(e) if looks_like_tag => {
                out.push_str(&rest[..p]);
                rest = &rest[p + e + 1..];
            }
            _ => {
                out.push_str(&rest[..=p]);
                rest = &rest[p + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn parse_srt(input: &str) -> Parsed {
    let mut out = Parsed::default();
    let lines: Vec<&str> = input.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let Some((a, b)) = lines[i].split_once("-->") else {
            i += 1;
            continue;
        };
        let n = i + 1;
        let time = match (parse_time(a), b.split_whitespace().next().and_then(parse_time)) {
            (Some(a), b) => Some((a, b)),
            _ => {
                out.warnings.push(format!("Line {n}: could not read the time \"{}\"", lines[i].trim()));
                None
            }
        };
        i += 1;
        let mut text = Vec::new();
        while i < lines.len() && !lines[i].trim().is_empty() {
            text.push(lines[i].trim());
            i += 1;
        }
        let joined = text.join(" ");
        // WebVTT voice tag: <v Kai>text
        let voice = joined.strip_prefix("<v ").and_then(|r| r.split_once('>'));
        let voice = voice.map(|(n, t)| (n.to_string(), strip_tags(t)));
        let clean = strip_tags(&joined);
        let (speaker, text) = match &voice {
            Some((n, t)) => (n.as_str(), t.as_str()),
            None => split_speaker(&clean).unwrap_or_else(|| {
                out.warnings.push(format!("Line {n}: no speaker name, so it was given to \"{UNKNOWN}\""));
                (UNKNOWN, clean.as_str())
            }),
        };
        if text.trim().is_empty() {
            out.warnings.push(format!("Line {n}: there is no text to show, so it was skipped"));
            continue;
        }
        let (start, end) = check_range(n, time, &mut out.warnings);
        out.lines.push(Line { speaker: speaker.into(), text: text.trim().into(), start, end });
    }
    out
}

/// How long a phrase plausibly stays up when nothing says otherwise.
pub fn guess_duration(text: &str) -> f64 {
    (0.45 + 0.055 * text.chars().count() as f64).clamp(0.6, 4.0)
}

fn fill_ends(lines: &mut [Line]) {
    for i in 0..lines.len() {
        if let (Some(a), None) = (lines[i].start, lines[i].end) {
            let guess = a + guess_duration(&lines[i].text);
            let next = lines[i + 1..].iter().find_map(|l| l.start).filter(|n| *n > a + 0.25);
            lines[i].end = Some(next.map_or(guess, |n| n.min(guess)));
        }
    }
}

/// Replaces the captions, keeping the style and any speakers already set up.
pub fn apply(parsed: &Parsed, doc: &mut Doc) {
    doc.captions.clear();
    for (i, l) in parsed.lines.iter().enumerate() {
        let speaker = doc.speaker_index(&l.speaker);
        doc.captions.push(Caption {
            id: i as u64 + 1,
            speaker,
            text: l.text.clone(),
            start: l.start,
            end: l.end,
            pos: None,
            scale: None,
            check: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(s: &str) -> Line {
        let p = parse(s);
        assert!(p.warnings.is_empty(), "{s}: {:?}", p.warnings);
        assert_eq!(p.lines.len(), 1);
        p.lines[0].clone()
    }

    #[test]
    fn written_transcripts_can_be_read_again() {
        let mut d = Doc::default();
        apply(&parse("[00:01.25 - 00:02.50] Kai: <b & c> we need 10:30 \u{1F602}\n[1:00:02.125 - 1:00:03] Zach: two\nZach: no time"), &mut d);
        d.captions[1].text = "two\n\nlines --> here".into();
        for form in [Form::Srt, Form::Vtt, Form::Text] {
            let text = write(&d, form, true);
            let p = parse(&text);
            assert!(p.warnings.is_empty(), "{:?}\n{text}", p.warnings);
            let timed = p.lines.iter().filter(|l| l.start.is_some()).count();
            assert_eq!((timed, p.lines.len()), (2, if form == Form::Text { 3 } else { 2 }), "{text}");
            for (l, c) in p.lines.iter().zip(&d.captions) {
                assert_eq!((l.start, &l.speaker), (c.start, &d.speakers[c.speaker].name), "{text}");
            }
            assert_eq!(p.lines[1].text, "two lines -> here");
            assert!(!write(&d, form, false).contains("Kai"));
        }
        assert!(write(&d, Form::Srt, true).starts_with("1\n00:00:01,250 --> 00:00:02,500\nKai: <b & c>"));
        assert!(write(&d, Form::Vtt, true).starts_with("WEBVTT\n\n00:00:01.250 --> 00:00:02.500\n<v Kai>&lt;b &amp; c&gt;"));
    }

    #[test]
    fn timed() {
        for s in [
            "[00:13.50 - 00:14.40] Kai: hi: you",
            "[0:00:13,500 --> 0:00:14,400] Kai: hi: you",
            "(00:13.5 – 00:14.4) **Kai:** hi: you",
            "00:13.5 - 00:14.4 Kai: hi: you",
            "Kai [00:13.5 - 00:14.4]: hi: you",
            "00:13.5 --> 00:14.4 Kai: hi: you",
            "[13.5 - 14.4] Kai: hi: you",
        ] {
            let l = one(s);
            assert_eq!((l.speaker.as_str(), l.text.as_str()), ("Kai", "hi: you"), "{s}");
            assert!((l.start.unwrap() - 13.5).abs() < 1e-9 && (l.end.unwrap() - 14.4).abs() < 1e-9, "{s}");
        }
    }

    #[test]
    fn untimed_and_text_that_looks_like_time() {
        assert_eq!(one("Zach: we haven't").start, None);
        let l = one("Zach: 30K!!! at 12:30");
        assert_eq!((l.text.as_str(), l.start), ("30K!!! at 12:30", None));
        assert_eq!(one("2Pac: hey").speaker, "2Pac");
        assert_eq!(one("Player 1: hey").speaker, "Player 1");
        assert_eq!(one("Player 1:30K!").text, "30K!");
        let p = parse("meet me at 10:30 ok");
        assert_eq!((p.lines[0].speaker.as_str(), p.lines[0].text.as_str()), (UNKNOWN, "meet me at 10:30 ok"));
        assert_eq!(one("Kai: [laughs] ok").text, "[laughs] ok");
    }

    #[test]
    fn start_only_ends_at_next_line() {
        let p = parse("[00:01] A: one two three four\n[00:01.5] B: x\n");
        assert_eq!(p.lines[0].end, Some(1.5));
        assert!(p.lines[1].end.unwrap() > 1.5);
    }

    #[test]
    fn srt_and_vtt() {
        let p = parse("1\r\n00:00:01,000 --> 00:00:02,500\r\nKai: <i>hello</i>\r\nthere\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nno name\r\n");
        assert_eq!(p.lines[0], Line { speaker: "Kai".into(), text: "hello there".into(), start: Some(1.0), end: Some(2.5) });
        assert_eq!(p.lines[1].speaker, UNKNOWN);
        assert_eq!(p.warnings.len(), 1);
        let v = parse("WEBVTT\n\n00:01.000 --> 00:02.000 align:start\n<v Kai>yo <3</v>\n");
        assert_eq!((v.lines[0].speaker.as_str(), v.lines[0].text.as_str()), ("Kai", "yo <3"));
    }

    #[test]
    fn problems_are_reported_by_line() {
        let p = parse("Kai: ok\n\njust words\n[12:xx] Kai: bad time\n[00:05 - 00:04] Kai: backwards\nKai:\n");
        assert_eq!(p.lines.len(), 4);
        assert_eq!(p.lines[2].speaker, "Kai");
        let starts: Vec<_> = p.warnings.iter().map(|w| w.split(':').next().unwrap()).collect();
        assert_eq!(starts, ["Line 3", "Line 4", "Line 5", "Line 6"]);
    }

    #[test]
    fn code_fences_and_empty_input() {
        assert_eq!(parse("```text\nKai: hi\n```").lines.len(), 1);
        assert!(parse("").lines.is_empty());
    }

    #[test]
    fn prompt_example_parses_cleanly() {
        let example = LLM_PROMPT.split("```").nth(1).unwrap();
        let p = parse(example);
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        assert!(p.lines.len() >= 3);
    }
}
