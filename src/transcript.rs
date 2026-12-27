//! Reads the transcript format, plus SRT/VTT, and what chat programs make of
//! them. Nothing is dropped silently.
use crate::model::{Caption, Doc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
    /// Nobody said when it ends, so the end is a guess.
    pub guessed: bool,
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub lines: Vec<Line>,
    /// Problems, each starting with its line number.
    pub warnings: Vec<String>,
}

/// `1:02:03.5`, `02:03,500`, `13.5` (seconds need a decimal point or an `s`),
/// or `01:02:03:12`, which ends in a frame number.
pub fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim();
    let (s, secs_suffix) = match s.strip_suffix('s') {
        Some(x) => (x, true),
        None => (s, false),
    };
    let s = s.replace(',', ".");
    let mut parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 4 || (parts.len() == 1 && !secs_suffix && !s.contains('.')) {
        return None;
    }
    let mut frames = 0.0;
    if parts.len() == 4 {
        // The frame rate is not known here, so this is a close guess.
        frames = parts.pop()?.parse::<u8>().ok()? as f64 / 30.0;
    }
    let mut total = 0.0;
    for (i, p) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit() || (last && c == '.')) {
            return None;
        }
        total = total * 60.0 + p.parse::<f64>().ok()?;
    }
    Some(total + frames.min(0.97))
}

type Time = (f64, Option<f64>);

fn parse_range(s: &str) -> Option<Time> {
    for sep in ["-->", "->", "--", "–", "—", "−", "~", "-", " to "] {
        if let Some((a, b)) = s.split_once(sep) {
            if let (Some(a), Some(b)) = (parse_time(a), parse_time(b)) {
                return Some((a, Some(b)));
            }
        }
    }
    parse_time(s).map(|a| (a, None))
}

/// Takes a leading timestamp off a line: `[..]`, `(..)`, or bare `00:12 - 00:13`.
fn take_time(s: &str) -> (Option<Time>, &str) {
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
    let end = t.find(|c: char| !(c.is_ascii_digit() || ":.,->–—−~ ".contains(c))).unwrap_or(t.len());
    // No time is longer than this, so a long line of digits is not tried for ever.
    let end = t.char_indices().map(|c| c.0).chain([t.len()]).rfind(|&i| i <= end.min(48)).unwrap_or(0);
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

/// Removes what chat programs put in front of a line: bullets, numbers, quote
/// marks and stars.
fn bare(line: &str) -> &str {
    let mut s = line.trim().trim_matches('`').trim();
    loop {
        let before = s;
        s = s.trim_start_matches('>').trim_start();
        for mark in ["- ", "* ", "+ ", "• ", "– ", "— ", "· ", "| "] {
            s = s.strip_prefix(mark).map_or(s, str::trim_start);
        }
        // "12. " or "12) ", but not the time 12.5.
        let digits = s.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=4).contains(&digits) {
            if let Some(rest) = [". ", ") "].iter().find_map(|m| s[digits..].strip_prefix(m)) {
                s = rest.trim_start();
            }
        }
        // Stars around a time belong to nothing that is shown.
        if let Some(rest) = s.strip_prefix("**").or(s.strip_prefix("__")) {
            if take_time(rest).0.is_some() {
                s = rest;
            }
        }
        if s == before {
            return s;
        }
    }
}

/// The time at the start of a line, and the rest without the marks between.
fn time_and_rest(line: &str) -> (Option<Time>, &str) {
    let (mut time, mut rest) = take_time(line);
    if time.is_none() {
        return (None, rest);
    }
    let skip = |s: &str| -> usize {
        let t = s.trim_start_matches(|c: char| c.is_whitespace() || "-–—−|".contains(c));
        s.len() - t.len()
    };
    if let Some(r) = rest.strip_prefix("**").or(rest.strip_prefix("__")) {
        rest = r.trim_start();
    }
    let after = &rest[skip(rest)..];
    if let (Some((a, None)), true, true) = (time, after.len() < rest.len(), after.starts_with(['[', '('])) {
        // "[00:13.50] - [00:14.40] Kai: ..."
        if let (Some((b, None)), more) = take_time(after) {
            time = Some((a, Some(b)));
            return (time, &more[skip(more)..]);
        }
    }
    (time, after)
}

/// The second one is what Chinese and Japanese keyboards write.
const COLONS: [char; 2] = [':', '\u{ff1a}'];

/// Splits "Kai: hello". Whether that really is a name is decided later.
fn split_speaker(s: &str) -> Option<(&str, &str)> {
    // The colon of a time such as 10:30, or of a link, does not follow a name.
    let other = |(i, colon): (usize, &str)| {
        let (before, after) = (s[..i].bytes().last(), &s.as_bytes()[i + colon.len()..]);
        after.starts_with(b"//")
            || before.is_some_and(|b| b.is_ascii_digit())
                && after.len() >= 2
                && after[..2].iter().all(u8::is_ascii_digit)
                && !after.get(2).is_some_and(u8::is_ascii_alphanumeric)
    };
    let (at, colon) = s.match_indices(COLONS).find(|&m| !other(m))?;
    let (name, mut text) = (&s[..at], s[at + colon.len()..].trim());
    let name = name.trim().trim_matches(['*', '_']).trim();
    // "[phone: rings]" is one thing.
    let open = name.starts_with(['[', '(']) && !name.contains([']', ')']);
    let ok = !name.is_empty() && !open && name.chars().count() <= 32 && name.split_whitespace().count() <= 4;
    // Half a pair of stars is left over from "**Kai:** hello".
    if text.matches("**").count() % 2 == 1 {
        text = text.strip_prefix("**").or(text.strip_suffix("**")).unwrap_or(text).trim();
    }
    ok.then_some((name, text))
}

/// "Kai: hello" for somebody who is in the project already. Their name counts
/// however odd it is, and the words stay exactly as they are.
fn split_known<'a>(s: &'a str, people: &[&str]) -> Option<(&'a str, &'a str)> {
    let after = |n: &&str| Some((s.get(..n.len()).filter(|p| p == n)?, s[n.len()..].strip_prefix(COLONS)?.trim()));
    people.iter().filter(|n| !n.trim().is_empty()).filter_map(after).max_by_key(|m| m.0.len())
}

/// The times of an SRT or VTT caption: a line with nothing else on it, except
/// for settings such as "align:start". Or of one from YouTube (.sbv), which
/// writes "0:00:01.000,0:00:02.500".
fn cue_time(l: &str) -> Option<(f64, f64)> {
    if let Some((a, b)) = l.split_once(',').filter(|(a, b)| a.contains(':') && b.contains(':')) {
        if let (Some(a), Some(b)) = (parse_time(a), parse_time(b)) {
            return Some((a, b));
        }
    }
    let (a, b) = l.split_once("-->").or_else(|| l.split_once("->"))?;
    let mut rest = b.split_whitespace();
    let times = (parse_time(a)?, parse_time(rest.next()?)?);
    let setting = |w: &str| {
        w.split_once(':')
            .is_some_and(|(k, v)| !v.is_empty() && ["align", "line", "position", "size", "region", "vertical", "X1", "X2", "Y1", "Y2"].contains(&k))
    };
    rest.all(setting).then_some(times)
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit())
}

/// A caption as it was found, before it is known which names are real.
struct Raw {
    line: usize,
    who: Option<String>,
    body: String,
    time: Option<Time>,
}

type Warnings = Vec<(usize, String)>;

/// Without the marks that nobody sees, which come along from web pages.
fn visible(s: &str) -> String {
    s.replace(['\u{200b}', '\u{200e}', '\u{200f}', '\u{feff}'], "")
}

/// "so I was thinking: no" is not somebody called "so I was thinking".
fn sentence(name: &str) -> bool {
    let words = name.split_whitespace().count();
    words >= 4 || words == 3 && name.starts_with(char::is_lowercase)
}

/// A table with columns for times, people and words, as a chat program or a
/// spreadsheet makes it. Every row becomes an ordinary line, at the same place.
fn table(lines: &[&str]) -> Option<Vec<String>> {
    let cells = |l: &str| -> Option<Vec<String>> {
        let row = l.trim();
        let row: Vec<&str> = match row.strip_prefix('|') {
            Some(r) => r.strip_suffix('|').unwrap_or(r).split('|').collect(),
            None => l.split('\t').collect(),
        };
        (row.len() > 1).then(|| row.iter().map(|c| c.trim().to_string()).collect())
    };
    let rows: Vec<Option<Vec<String>>> = lines.iter().map(|l| cells(l)).collect();
    let all: Vec<&Vec<String>> = rows.iter().flatten().collect();
    let width = all.first()?.len();
    let written = lines.iter().filter(|l| !l.trim().is_empty()).count();
    if all.len() < 2 || all.len() * 2 < written || all.iter().any(|r| r.len() != width) {
        return None;
    }
    let ruler = |r: &[String]| r.iter().all(|c| !c.is_empty() && c.chars().all(|c| "-: ".contains(c)));
    let inside = |c: &str| c.trim_matches(['[', ']', '(', ')']).to_string();
    let time = |c: &str| parse_range(&inside(c)).is_some();
    let has = |c: &str, words: &[&str]| words.contains(&c.to_lowercase().trim_end_matches('.'));
    let people = |c: &str| has(c, &["speaker", "name", "who", "person", "character"]);
    let title = |c: &str| {
        people(c)
            || has(
                c,
                &[
                    "time", "start", "end", "in", "out", "timestamp", "timecode", "text", "words", "line", "caption", "subtitle", "transcript", "dialogue",
                    "dialog", "#", "no", "nr",
                ],
            )
    };
    // One such word alone may be what somebody said. But words above nothing but
    // times are a title in any language.
    let written = |c: &str| !c.is_empty() && c.chars().all(|c| c.is_alphabetic() || c == ' ');
    let header =
        ruler(all[1]) || all[0].iter().filter(|c| title(c)).count() > 1 || (0..width).any(|k| written(&all[0][k]) && all[1..].iter().all(|r| time(&r[k])));
    let body: Vec<&&Vec<String>> = all.iter().skip(header as usize).filter(|r| !ruler(r)).collect();
    let every = |k: usize, ok: &dyn Fn(&str) -> bool| {
        let mut full = body.iter().map(|r| r[k].as_str()).filter(|c| !c.is_empty()).peekable();
        full.peek().is_some() && full.all(ok)
    };
    let (times, rest): (Vec<usize>, Vec<usize>) = (0..width).partition(|&k| every(k, &time));
    // The first column may only count the rows.
    let rest: Vec<usize> = rest.into_iter().filter(|&k| k > 0 || !every(k, &is_number)).collect();
    let short = |k: usize| every(k, &|c| c.chars().count() <= 32 && !sentence(c));
    // "Kai: so" has its words already, and the tab after them is only a space.
    let full = |k: usize| body.iter().any(|r| split_speaker(&r[k]).is_some_and(|s| !s.1.is_empty()));
    let (who, words) = match rest[..] {
        [k] if !times.is_empty() => (None, k),
        [a, b] if header && people(&all[0][b]) && short(b) => (Some(b), a),
        [a, b] if short(a) && (header || !full(a)) => (Some(a), b),
        _ => return None,
    };
    if times.len() > 2 {
        return None;
    }
    let mut first = header;
    Some(
        lines
            .iter()
            .zip(&rows)
            .map(|(l, row)| {
                let Some(r) = row else { return l.to_string() };
                if std::mem::take(&mut first) || ruler(r) {
                    return String::new();
                }
                let time: Vec<String> = times.iter().map(|&k| inside(&r[k])).filter(|c| !c.is_empty()).collect();
                let time = if time.is_empty() { String::new() } else { format!("[{}] ", time.join(" - ")) };
                let who = who.map(|k| r[k].trim_end_matches(COLONS)).filter(|w| !w.is_empty()).map_or(String::new(), |w| format!("{w}: "));
                format!("{time}{who}{}", r[words])
            })
            .collect(),
    )
}

/// Premiere and Teams write a time, a person and the words on a line each. Then
/// every person gets a colon, as in other transcripts. The first line of an
/// ordinary caption may look like a name too, so it must be so in all of them,
/// and the names must come again.
fn people_below(lines: &[&str], people: &[&str]) -> Option<Vec<String>> {
    let time = |l: &str| cue_time(l).is_some() || matches!(take_time(l), (Some(_), ""));
    let times: Vec<usize> = (0..lines.len()).filter(|&i| time(lines[i])).collect();
    let mut names: HashMap<&str, usize> = HashMap::new();
    for (k, &i) in times.iter().enumerate() {
        let name = *lines.get(i + 1)?;
        let short = name.chars().count() <= 32 && name.split_whitespace().count() <= 4 && name.starts_with(char::is_uppercase);
        let plain = !name.contains(COLONS) && !name.ends_with(['.', ',', '!', '?', '…']);
        // A number may stand above the next time.
        let next = times.get(k + 1).copied().unwrap_or(lines.len());
        let words = lines[(i + 2).min(next)..next].iter().any(|l| !l.is_empty() && !is_number(l));
        if !words || !people.contains(&name) && !(short && plain) {
            return None;
        }
        *names.entry(name).or_default() += 1;
    }
    let new = names.iter().filter(|(n, _)| !people.contains(n) && !crate::settings::made_up(n));
    let (new, said) = new.fold((0, 0), |s, n| (s.0 + 1, s.1 + n.1));
    if times.len() < 2 || new * 2 > said {
        return None;
    }
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    times.iter().for_each(|&i| out[i + 1].push(':'));
    Some(out)
}

pub fn parse(input: &str) -> Parsed {
    parse_with(input, &[], &|_| false)
}

/// `people` are in the project already, and `friend` tells whether a name is
/// known from an earlier video.
pub fn parse_with(input: &str, people: &[&str], friend: &dyn Fn(&str) -> bool) -> Parsed {
    let input = visible(input).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = input.lines().collect();
    let rows = table(&lines);
    let lines: Vec<&str> = rows.as_ref().map_or(lines, |r| r.iter().map(String::as_str).collect()).into_iter().map(str::trim).collect();
    let below = people_below(&lines, people);
    let lines: Vec<&str> = below.as_ref().map_or(lines, |r| r.iter().map(String::as_str).collect());
    // Captions have one line of times for every few lines of words. A time
    // on a line of its own in an ordinary transcript is not that.
    let times = lines.iter().filter(|l| cue_time(l).is_some()).count();
    let others = lines.iter().filter(|l| !l.is_empty() && !is_number(l) && !l.starts_with("```")).count();
    let captions = times > 0 && (input.starts_with("WEBVTT") || times * 5 >= others);
    let mut warnings = Vec::new();
    let raw = if captions { read_captions(&lines, people, &mut warnings) } else { read_plain(&lines, people, &mut warnings) };
    let mut out = settle(raw, captions, people, friend, warnings);
    fill_ends(&mut out.lines);
    out
}

/// Decides which names are people, and writes the final lines.
fn settle(mut raw: Vec<Raw>, captions: bool, people: &[&str], friend: &dyn Fn(&str) -> bool, mut warnings: Warnings) -> Parsed {
    for r in raw.iter_mut().filter(|r| r.who.is_none()) {
        if let Some((who, body)) = split_known(&r.body, people).map(|(w, b)| (w.to_string(), b.to_string())) {
            (r.who, r.body) = (Some(who), body);
        }
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    // Around a transcript with times, a chat program may say something itself.
    let timed = raw.iter().any(|r| r.time.is_some());
    let (mut named, mut lines) = (0, 0);
    for r in &raw {
        let counts = (!timed || r.time.is_some()) as usize;
        lines += counts;
        if let Some(n) = r.who.as_deref().or(split_speaker(&r.body).map(|s| s.0)) {
            *seen.entry(n.to_lowercase()).or_default() += 1;
            named += counts;
        }
    }
    let most = named * 2 >= lines;
    let person = |n: &str| friend(n) || !sentence(n) && (most || seen[&n.to_lowercase()] > 1) || sentence(n) && seen[&n.to_lowercase()] > 2;
    let mut out = Parsed::default();
    let mut nameless = Vec::new();
    for r in &raw {
        let (speaker, text) = match (&r.who, split_speaker(&r.body)) {
            (Some(w), _) => (w.as_str(), r.body.trim()),
            (None, Some((n, t))) if person(n) || (t.is_empty() && !captions) => (n, t),
            _ => {
                nameless.push(r.line);
                (UNKNOWN, r.body.trim())
            }
        };
        if text.is_empty() {
            nameless.retain(|n| *n != r.line);
            warnings.push((r.line, format!("Line {}: there is no text to show, so it was skipped", r.line)));
            continue;
        }
        let (start, end) = match r.time {
            Some((a, Some(b))) if b <= a => {
                let what = "the end time is not after the start time, so only the start was kept";
                warnings.push((r.line, format!("Line {}: {what}", r.line)));
                (Some(a), None)
            }
            Some((a, b)) => (Some(a), b),
            None => (None, None),
        };
        out.lines.push(Line { speaker: speaker.into(), text: text.into(), start, end, guessed: false });
    }
    if nameless.len() > 3 {
        warnings.push((0, format!("{} captions have no name, so they were given to \"{UNKNOWN}\"", nameless.len())));
    } else {
        warnings.extend(nameless.iter().map(|n| (*n, format!("Line {n}: no name, so it was given to \"{UNKNOWN}\""))));
    }
    warnings.sort_by_key(|w| w.0);
    out.warnings = warnings.into_iter().map(|w| w.1).collect();
    out
}

/// "3 seconds" or "1 minute, 3 seconds", which YouTube puts after a time.
fn spoken_time(s: &str) -> bool {
    let words: Vec<&str> = s.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    words.len() >= 2
        && words.len().is_multiple_of(2)
        && words.chunks(2).all(|w| is_number(w[0]) && ["second", "minute", "hour"].contains(&w[1].trim_end_matches('s')))
}

type Heading = (String, Option<Time>);

/// Whether this looks like a name and not like "so I said", below a line with
/// somebody else's name.
fn named(n: &str) -> bool {
    !sentence(n) && !n.starts_with(char::is_lowercase)
}

/// Lines with only a person, and maybe a time, above the words that belong to
/// them: "Kai:", "Kai (0:12):", "Kai  0:12" and "[0:12] Kai".
fn headings(lines: &[&str], people: &[&str]) -> Vec<Option<Heading>> {
    let known = |n: &str| people.contains(&n);
    let person = |s: &str| -> Option<String> {
        let name = s.trim().trim_matches(['*', '_']).trim();
        let fits = name.chars().count() <= 32 && name.split_whitespace().count() <= 3 && !name.contains(COLONS) && !name.ends_with(['.', ',', '!', '?', '…']);
        (!name.is_empty() && (known(name) || fits && name.starts_with(char::is_uppercase))).then(|| name.to_string())
    };
    // Words without a time or a person of their own.
    let words = |l: &str| time_and_rest(l).0.is_none() && split_speaker(l).is_none_or(|(n, _)| !named(n) && !known(n));
    let words_follow = |i: usize| lines[i + 1..].iter().map(|l| bare(l)).find(|l| !l.is_empty()).is_some_and(words);
    // "Here's the transcript:" is not somebody.
    let title = |n: &str| n.split_whitespace().any(|w| ["transcript", "transcription", "captions", "subtitles"].contains(&w.to_lowercase().as_str()));
    let colon = |l: &str| -> Option<String> {
        let (name, _) = split_known(l, people).or(split_speaker(l)).filter(|s| s.1.is_empty())?;
        (!sentence(name) && !title(name) || known(name)).then(|| name.to_string())
    };
    let mut often: HashMap<String, usize> = HashMap::new();
    for n in lines.iter().filter_map(|l| colon(bare(l))) {
        *often.entry(n.to_ascii_lowercase()).or_default() += 1;
    }
    let before = |l: &str| -> Option<Heading> {
        let (time, rest) = time_and_rest(l);
        let name = person(rest.trim_end_matches(COLONS))?;
        // "Oh my" is how something began that somebody said.
        let whole = known(&name) || !name.split_whitespace().any(|w| w.starts_with(char::is_lowercase));
        Some((name, Some(time.filter(|_| whole)?)))
    };
    // "[0:12] Kai" could also be a caption of one word. It is a person if all
    // lines with a time look like that.
    let timed = |l: &str| time_and_rest(l).0.is_some() && !time_and_rest(l).1.is_empty();
    let timed: Vec<usize> = (0..lines.len()).filter(|&i| timed(bare(lines[i]))).collect();
    let first = timed.len() > 1 && timed.iter().all(|&i| before(bare(lines[i])).is_some() && words_follow(i));
    (0..lines.len())
        .map(|i| {
            let l = bare(lines[i]);
            if l.is_empty() || !words_follow(i) {
                return None;
            }
            if let Some(h) = before(l).filter(|_| first) {
                return Some(h);
            }
            let name = l.trim_end_matches(|c: char| c.is_ascii_digit() || ":.()[]*-– ".contains(c));
            // The number of "Speaker 1 0:12" belongs to the name.
            let end = &l[name.len()..];
            let (digits, time) = end.split_at(end.find(':').and_then(|c| end[..c].rfind([' ', '(', '['])).unwrap_or(0));
            let time = time.trim_matches(['(', ')', '[', ']', ' ', '*', ':']);
            if let Some(time) = parse_range(time).filter(|_| time.contains(':')) {
                return Some((person(&[name, digits].concat())?, Some(time)));
            }
            colon(l).filter(|n| known(n) || n.starts_with(char::is_uppercase) || often[&n.to_ascii_lowercase()] > 1).map(|n| (n, None))
        })
        .collect()
}

fn read_plain(lines: &[&str], people: &[&str], warnings: &mut Warnings) -> Vec<Raw> {
    let mut out: Vec<Raw> = Vec::new();
    // A time, and maybe a name, on a line above the words they belong to.
    type Above = Option<(usize, Option<String>, Option<Time>)>;
    let mut above: Above = None;
    // Who was named above, for all the lines below that.
    let mut speaks: Option<String> = None;
    let headings = headings(lines, people);
    let lost = |a: &Above, w: &mut Warnings| {
        if let Some((n, ..)) = a {
            w.push((*n, format!("Line {n}: there is no text to show, so it was skipped")));
        }
    };
    for (i, raw) in lines.iter().enumerate() {
        let n = i + 1;
        if let Some((who, time)) = &headings[i] {
            // The time may be on a line of its own above that.
            let alone = above.take_if(|a| a.1.is_none() && time.is_none()).and_then(|a| a.2);
            lost(&above, warnings);
            above = Some((n, Some(who.clone()), time.or(alone)));
            speaks = Some(who.clone());
            continue;
        }
        let (time, rest) = take_time(raw);
        if let Some((who, body)) = split_known(rest, people) {
            speaks = None;
            let (inner, words) = if time.is_none() && body.starts_with(['[', '(']) { take_time(body) } else { (None, body) };
            let (time, body) = (time.or(inner), if inner.is_some() { words } else { body });
            let time = match time {
                Some(t) => {
                    lost(&above, warnings);
                    above = None;
                    Some(t)
                }
                None => above.take().and_then(|a| a.2),
            };
            out.push(Raw { line: n, who: Some(who.into()), body: body.into(), time });
            continue;
        }
        let mut line = bare(raw);
        if line.is_empty() || raw.starts_with("```") || line.chars().all(|c| "-=_*|: ".contains(c)) {
            continue;
        }
        // The number of an SRT caption among ordinary lines.
        if is_number(line) && lines.get(n).is_some_and(|l| cue_time(l).is_some()) {
            continue;
        }
        let heading = line.trim_start_matches('#');
        if heading.len() < line.len() && heading.starts_with(' ') {
            if split_speaker(heading).is_none_or(|s| s.1.is_empty()) {
                warnings.push((n, format!("Line {n}: it looks like a heading, so it was skipped")));
                continue;
            }
            line = heading.trim();
        }
        let (mut time, rest) = time_and_rest(line);
        if time.is_some() && rest.is_empty() {
            lost(&above, warnings);
            above = Some((n, None, time));
            continue;
        }
        if above.is_some() && spoken_time(line) {
            continue;
        }
        // Also "[xx:yy]", where somebody still has to write the time.
        let like_time = |s: &str| {
            let parts = |p: &str| p.contains(':') && p.split([':', '.', ',']).all(|x| x.chars().count() <= 3);
            s.starts_with(|c: char| c.is_ascii_digit()) || s.contains(':') && s.split([' ', '-', '–', '>']).filter(|p| !p.is_empty()).all(parts)
        };
        if time.is_none() && (line.starts_with('[') || line.starts_with('(')) {
            let inside: String = line[1..].chars().take_while(|c| !"])".contains(*c)).collect();
            if like_time(&inside) {
                warnings.push((n, format!("Line {n}: could not read the time \"{inside}\"")));
            }
        }
        // An unreadable [12:xx] must not be mistaken for the speaker's name.
        let body = match rest.strip_prefix(['[', '(']) {
            Some(r) if time.is_none() && like_time(r.split([']', ')']).next().unwrap_or("")) => r.split_once([']', ')']).map_or(rest, |x| x.1.trim_start()),
            _ => rest,
        };
        let mut owned = None;
        if time.is_none() {
            // Also "Kai [00:12]: text".
            if let Some(p) = body.find(['[', '(']) {
                let (t, after) = take_time(&body[p..]);
                if t.is_some() && p > 0 && p <= 32 && after.starts_with(':') {
                    time = t;
                    owned = Some(format!("{}{}", body[..p].trim(), after));
                }
            }
            // And "Kai: [00:12] text".
            if let Some((name, text)) = split_speaker(body).filter(|(n, t)| owned.is_none() && !sentence(n) && t.starts_with(['[', '('])) {
                if let (Some(t), after) = take_time(text) {
                    time = Some(t);
                    owned = Some(format!("{name}: {after}"));
                }
            }
        }
        let (mut who, mut line) = (None, n);
        if time.is_none() {
            if let Some((_, w, t)) = above.take() {
                (who, time, line) = (w, t, n);
            }
            // The next lines are still said by the person above them.
            if who.is_none() && speaks.is_some() && split_speaker(body).is_none_or(|s| !named(s.0)) {
                who = speaks.clone();
            }
        } else {
            lost(&above, warnings);
            (above, speaks) = (None, None);
        }
        if who.is_none() {
            speaks = None;
        }
        out.push(Raw { line, who, body: owned.unwrap_or_else(|| body.to_string()), time });
    }
    lost(&above, warnings);
    out
}

/// Removes the marks that subtitle files use for looks: <i>, <c.red>,
/// <00:00:01.000> and {\an8}. Anything else in brackets is words.
fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(p) = rest.find(['<', '{']) {
        let close = if rest[p..].starts_with('<') { '>' } else { '}' };
        let inside = rest[p + 1..].split_once(close).map(|x| x.0);
        let tag = inside.is_some_and(|t| {
            if close == '}' {
                return t.starts_with('\\');
            }
            let name = t.trim_start_matches('/').split([' ', '.']).next().unwrap_or("").to_lowercase();
            // "<I swear>" is not a tag, but <i>, <font color="red"> and <lang en> are.
            let whole = !t.contains(' ') || t.contains('=') || name == "lang" || name == "v";
            whole && ["b", "i", "u", "s", "c", "v", "font", "lang", "ruby", "rt"].contains(&name.as_str()) || parse_time(t).is_some()
        });
        match inside {
            Some(t) if tag => {
                out.push_str(&rest[..p]);
                rest = &rest[p + t.len() + 2..];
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

/// "<v Kai>hello <v.loud Zach>yo" as each voice and its words.
fn voices(s: &str) -> Vec<(Option<String>, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    let start = |s: &str| s.match_indices("<v").map(|m| m.0).find(|&i| s[i + 2..].starts_with([' ', '.']));
    while let Some(p) = start(rest) {
        let Some((tag, after)) = rest[p + 2..].split_once('>') else { break };
        if !rest[..p].trim().is_empty() {
            out.push((None, rest[..p].to_string()));
        }
        let name = tag.split_once(' ').map_or("", |x| x.1).trim();
        let end = start(after).unwrap_or(after.len());
        out.push((Some(name.to_string()).filter(|n| !n.is_empty()), after[..end].to_string()));
        rest = &after[end..];
    }
    if out.is_empty() || !rest.trim().is_empty() {
        out.push((None, rest.to_string()));
    }
    out
}

/// The lines of one caption, for each person who speaks in it: "- Kai: hi" and
/// "- Zach: yo". `names` are the people that begin a caption somewhere.
fn by_person(words: &[&str], names: &[String]) -> Vec<String> {
    let dash = |l: &str| ["- ", "\u{2013} ", "\u{2014} "].iter().find_map(|d| l.strip_prefix(d)).map(|l| l.trim_start().to_string());
    let named = |l: &str| split_speaker(l).is_some_and(|(n, t)| !sentence(n) && !t.is_empty());
    let dashes = words.len() > 1 && words.iter().all(|l| dash(l).is_some_and(|l| named(&l)));
    let mut out: Vec<String> = Vec::new();
    for l in words {
        let known = split_speaker(l).is_some_and(|s| names.contains(&s.0.to_lowercase()));
        match out.last_mut() {
            Some(last) if !dashes && !known => *last += &format!(" {l}"),
            _ => out.push(dash(l).filter(|d| dashes || named(d)).unwrap_or(l.to_string())),
        }
    }
    out
}

fn read_captions(lines: &[&str], people: &[&str], warnings: &mut Warnings) -> Vec<Raw> {
    let mut out = Vec::new();
    let web = lines.first().is_some_and(|l| l.starts_with("WEBVTT"));
    // A line with an arrow starts a caption even if its times cannot be read.
    let starts: Vec<usize> =
        (0..lines.len()).filter(|&i| cue_time(lines[i]).is_some() || lines[i].contains("-->") && lines[i].starts_with(|c: char| c.is_ascii_digit())).collect();
    let numbered = starts.first().is_some_and(|&i| i > 0 && is_number(lines[i - 1]));
    // The number or name of a caption, just above its times.
    let label = |i: usize| {
        let above = i.checked_sub(1).map(|k| lines[k]).unwrap_or("");
        let apart = i < 2 || lines[i - 2].is_empty();
        !above.is_empty() && !starts.contains(&(i - 1)) && (is_number(above) && (apart || numbered) || web && apart)
    };
    // YouTube's automatic captions show every line twice, as it scrolls up.
    let rolling = lines.iter().any(|l| l.contains("<c>") && strip_tags(l).len() + 12 < l.len());
    let mut before: Vec<String> = Vec::new();
    // Everybody who is named right after a time.
    let first = |&i: &usize| split_speaker(lines.get(i + 1)?).filter(|s| !s.1.is_empty() && !sentence(s.0)).map(|s| s.0.to_lowercase());
    let mut names: Vec<String> = starts.iter().filter_map(first).collect();
    names.extend(people.iter().map(|p| p.to_lowercase()));

    let junk = &lines[..starts.first().map_or(0, |&i| if label(i) { i - 1 } else { i })];
    for (i, l) in junk.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
        let n = i + 1;
        if !web && !l.starts_with("```") {
            warnings.push((n, format!("Line {n}: it is not part of a caption, so it was skipped")));
        }
    }
    for (k, &i) in starts.iter().enumerate() {
        let n = i + 1;
        let time = cue_time(lines[i]).map(|(a, b)| (a, Some(b)));
        if time.is_none() {
            warnings.push((n, format!("Line {n}: could not read the time \"{}\"", lines[i])));
        }
        let end = starts.get(k + 1).map_or(lines.len(), |&j| if label(j) { j - 1 } else { j });
        let mut words: Vec<&str> = Vec::new();
        let mut comment = false;
        for (at, l) in lines[(i + 1).min(end)..end].iter().enumerate() {
            let fresh = at > 0 && lines[i + at].is_empty();
            comment = !l.is_empty() && (comment || web && fresh && ["NOTE", "STYLE", "REGION"].iter().any(|w| l.starts_with(w)));
            if !l.is_empty() && !comment && !l.starts_with("```") {
                words.push(l);
            }
        }
        if rolling {
            let clean: Vec<String> = words.iter().map(|l| strip_tags(l).trim().to_string()).collect();
            words = words.into_iter().zip(&clean).filter(|(_, c)| before.last() != Some(c)).map(|w| w.0).collect();
            let short = time.is_some_and(|(a, b)| b.unwrap_or(a) - a < 0.05);
            before = clean;
            if short || words.is_empty() {
                continue;
            }
        }
        // A name of the project may begin with a dash itself.
        let by_name = words.first().is_some_and(|l| split_known(l, people).is_some());
        let whole = if by_name && words[1..].iter().all(|l| split_known(l, people).is_none()) { vec![words.join(" ")] } else { by_person(&words, &names) };
        for (who, text) in whole.iter().flat_map(|w| voices(w)) {
            let plain = |s: &str| {
                let s = strip_tags(s);
                match web {
                    true => [("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
                        .iter()
                        .fold(s, |s, (a, b)| s.replace(a, b)),
                    false => s,
                }
            };
            out.push(Raw { line: n, who: who.map(|w| plain(&w)), body: plain(&text), time });
        }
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
            lines[i].guessed = true;
        }
    }
}

/// The new words with the line breaks of the old ones, if there are as many.
fn broken_like(old: &str, new: &str) -> String {
    let words: Vec<&str> = new.split_whitespace().collect();
    if !old.contains('\n') || old.split_whitespace().count() != words.len() {
        return new.into();
    }
    let mut left = &words[..];
    let mut lines = Vec::new();
    for l in old.lines() {
        let (now, rest) = left.split_at(l.split_whitespace().count());
        lines.push(now.join(" "));
        left = rest;
    }
    lines.join("\n")
}

/// Puts back what a transcript does not have, for the lines that were in the
/// project before: exact times, places, sizes and line breaks. Returns whether
/// this is still mostly the same transcript.
pub fn keep_old(old: Vec<Caption>, lines: &[Line], new: &mut Vec<Caption>) -> bool {
    let plain = |s: &str| visible(s).replace("-->", "->").split_whitespace().collect::<Vec<_>>().join(" ");
    let ms = |t: Option<f64>| t.map(|t| (t * 1000.0).round() as i64);
    type Key = (usize, String, Option<i64>, Option<i64>);
    let key = |c: &Caption| -> Key { (c.speaker, plain(&c.text), ms(c.start), ms(c.end)) };
    let (was, is): (Vec<Key>, Vec<Key>) = (old.iter().map(key).collect(), new.iter().map(key).collect());
    let worded: Vec<usize> = (0..old.len()).filter(|&i| !was[i].1.is_empty()).collect();
    // For every new line, the old one it comes from.
    let mut from: Vec<Option<usize>> = vec![None; new.len()];
    let mut used = vec![false; old.len()];
    // What stayed the same before and after a change comes first, or a line
    // said more than once could be taken for another.
    let head = worded.iter().zip(&is).take_while(|(o, n)| was[**o] == **n).count();
    let left = worded.len().min(is.len()) - head;
    let tail = worded.iter().rev().zip(is.iter().rev()).take(left).take_while(|(o, n)| was[**o] == **n).count();
    let ends = (0..head).map(|i| (worded[i], i)).chain((1..=tail).map(|i| (worded[worded.len() - i], is.len() - i)));
    for (o, n) in ends {
        (from[n], used[o]) = (Some(o), true);
    }
    // Then the rest: all the same, then the same but for the end, then only the
    // words.
    for parts in [3, 2, 1] {
        let short = |k: &Key| (k.0, k.1.clone(), k.2.filter(|_| parts > 1), k.3.filter(|_| parts > 2), parts == 1 || k.2.is_some());
        let mut spare: std::collections::HashMap<_, std::collections::VecDeque<usize>> = Default::default();
        for &o in worded.iter().filter(|&&o| !used[o]) {
            spare.entry(short(&was[o])).or_default().push_back(o);
        }
        for n in (0..is.len()).filter(|&n| from[n].is_none()).collect::<Vec<_>>() {
            if let Some(o) = spare.get_mut(&short(&is[n])).and_then(|s| s.pop_front()) {
                (from[n], used[o]) = (Some(o), true);
            }
        }
    }
    // Then the lines whose words or person were repaired: they begin when an old
    // one did, or are the only change between two that stayed.
    let mut repaired = vec![false; new.len()];
    for n in 0..is.len() {
        if from[n].is_some() {
            continue;
        }
        let same = |o: &usize| !used[*o] && is[n].2.is_some() && was[*o].2 == is[n].2;
        let mut found = worded.iter().copied().find(same);
        let (before, after) = (n.checked_sub(1).map(|p| from[p]), is.get(n + 1).map(|_| from[n + 1]));
        if found.is_none() && before != Some(None) && after != Some(None) {
            let place = |o: Option<usize>| o.and_then(|o| worded.iter().position(|&w| w == o));
            let a = place(before.flatten()).map_or(0, |p| p + 1);
            let b = place(after.flatten()).unwrap_or(worded.len());
            found = (b == a + 1).then(|| worded[a]).filter(|&o| !used[o]);
        }
        if let Some(o) = found {
            (from[n], used[o], repaired[n]) = (Some(o), true, true);
        }
    }
    for (n, c) in new.iter_mut().enumerate() {
        let Some(o) = from[n] else { continue };
        let before = &old[o];
        let said = repaired[n].then(|| (c.speaker, broken_like(&before.text, &c.text)));
        let exact = is[n].2 == was[o].2 && (is[n].3 == was[o].3 || lines.get(n).is_some_and(|l| l.guessed) && before.end > before.start);
        let (start, end) = (c.start, c.end);
        *c = Caption { id: c.id, ..before.clone() };
        if !exact {
            (c.start, c.end, c.check) = (if is[n].2 == was[o].2 { before.start } else { start }, end, false);
        }
        if let Some((speaker, text)) = said {
            (c.speaker, c.text, c.unsure) = (speaker, text, false);
        }
    }
    let kin = from.iter().flatten().count() * 2 >= worded.len().max(1);
    if kin {
        // Captions without words cannot be in a transcript. They stay behind
        // the caption they followed.
        let to: std::collections::HashMap<usize, usize> = from.iter().enumerate().filter_map(|(n, o)| Some(((*o)?, n + 1))).collect();
        let mut after: Vec<Vec<Caption>> = vec![Vec::new(); new.len() + 1];
        let mut place = 0;
        for (o, c) in old.iter().enumerate() {
            if let Some(n) = to.get(&o) {
                place = *n;
            } else if was[o].1.is_empty() {
                after[place].push(c.clone());
            }
        }
        let mut id = new.len() as u64;
        let mut empty = after.into_iter();
        let mut out: Vec<Caption> = Vec::new();
        let mut put = |out: &mut Vec<Caption>, list: Option<Vec<Caption>>| {
            for c in list.into_iter().flatten() {
                id += 1;
                out.push(Caption { id, ..c });
            }
        };
        put(&mut out, empty.next());
        for c in new.drain(..) {
            out.push(c);
            put(&mut out, empty.next());
        }
        *new = out;
    }
    kin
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
            unsure: false,
            effects: Vec::new(),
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
    fn words_of_the_chat_program_do_not_hide_a_name() {
        let p = parse("Here is the transcript:\n\n[00:01.00] Kai: hi\n\nLet me know if you want changes!");
        assert!(p.lines.iter().any(|l| l.speaker == "Kai" && l.text == "hi"), "{p:?}");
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
            "[00:13.50 - 00:14.40] Kai: hi: you", "[0:00:13,500 --> 0:00:14,400] Kai: hi: you", "(00:13.5 – 00:14.4) **Kai:** hi: you",
            "00:13.5 - 00:14.4 Kai: hi: you", "Kai [00:13.5 - 00:14.4]: hi: you", "00:13.5 --> 00:14.4 Kai: hi: you", "[13.5 - 14.4] Kai: hi: you",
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

    /// As Premiere and Teams write it.
    #[test]
    fn a_time_a_person_and_the_words_on_a_line_each() {
        let said = |text: &str| parse(text).lines.into_iter().map(|l| (l.speaker, l.text, l.start.unwrap(), l.end.unwrap())).collect::<Vec<_>>();
        let two = said("00:00:01:12 - 00:00:03:02\nSpeaker 1\nHello everyone.\n\n00:00:04:00 - 00:00:05:15\nSpeaker 2\nHi.\n");
        assert_eq!(two, [("Speaker 1".into(), "Hello everyone.".into(), 1.4, 3.0 + 2.0 / 30.0), ("Speaker 2".into(), "Hi.".into(), 4.0, 5.5)]);
        let one = |n: u32, name: &str, text: &str| format!("{n}\n0:0:{n}.230 --> 0:0:{n}.960\n{name}\n{text}\n\n");
        let lee = said(&[one(1, "Lee, Kai", "Hello everyone"), one(2, "Lee, Kai", "so")].concat());
        assert_eq!(lee.iter().map(|l| (l.0.as_str(), l.1.as_str())).collect::<Vec<_>>(), [("Lee, Kai", "Hello everyone"), ("Lee, Kai", "so")]);
        // Ordinary captions of two lines, where nothing or not everything comes again.
        for text in [
            [one(1, "Oh My", "God"), one(2, "What Is", "that")].concat(),
            [one(1, "Oh My", "God"), one(2, "Oh My", "God"), one(3, "stop", "it")].concat(),
            [one(1, "Oh My", "God"), one(2, "Oh My", "God"), "3\n0:0:3.230 --> 0:0:3.960\nKai\n".into()].concat(),
        ] {
            assert!(parse(&text).lines.iter().all(|l| l.speaker == UNKNOWN), "{text}");
        }
    }

    /// The window reads all of it again at every letter that is typed.
    #[test]
    fn many_names_in_small_letters_are_read_quickly() {
        let text = "kai:\nso I went over there and looked\n".repeat(3000);
        let begun = std::time::Instant::now();
        let p = parse(&text);
        assert!(begun.elapsed().as_secs_f64() < 2.0, "{:?}", begun.elapsed());
        assert_eq!((p.lines.len(), p.lines[0].speaker.as_str()), (3000, "kai"));
    }

    #[test]
    fn srt_and_vtt() {
        let p = parse("1\r\n00:00:01,000 --> 00:00:02,500\r\nKai: <i>hello</i>\r\nthere\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nno name\r\n");
        assert_eq!(p.lines[0], Line { speaker: "Kai".into(), text: "hello there".into(), start: Some(1.0), end: Some(2.5), guessed: false });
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

    /// Who says what, and when it starts.
    fn read(s: &str) -> Vec<(String, String, Option<f64>)> {
        parse(s).lines.into_iter().map(|l| (l.speaker, l.text, l.start)).collect()
    }
    fn is(a: &[(String, String, Option<f64>)], b: &[(&str, &str, Option<f64>)]) {
        let a: Vec<_> = a.iter().map(|(x, y, z)| (x.as_str(), y.as_str(), *z)).collect();
        assert_eq!(a, b);
    }

    #[test]
    fn marks_that_chat_programs_add_are_ignored() {
        let t = Some(1.0);
        for (line, start) in [
            ("1. Kai: hi", None),
            ("12) Kai: hi", None),
            ("- Kai: hi", None),
            ("\u{2022} Kai: hi", None),
            ("* **Kai:** hi", None),
            ("- **Kai**: hi", None),
            ("> Kai: hi", None),
            (">> Kai: hi", None),
            ("`Kai: hi`", None),
            ("### Kai: hi", None),
            ("**[00:01.00 - 00:02.00] Kai:** hi", t),
            ("**[00:01.00]** **Kai**: hi", t),
            ("[00:01] - Kai: hi", t),
            ("[00:01] Kai: hi", t),
            ("[00:01.00] - [00:02.00] Kai: hi", t),
            ("1. [00:01.00 - 00:02.00] Kai: hi", t),
            ("- [00:01.00 \u{2212} 00:02.00] Kai: hi", t),
            ("[00:01.00 ~ 00:02.00] Kai: hi", t),
            ("00:00:01:00 - 00:00:02:00 Kai: hi", t),
        ] {
            is(&read(line), &[("Kai", "hi", start)]);
            assert!(parse(line).warnings.is_empty(), "{line}");
        }
        assert_eq!(parse("[00:01.00] - [00:02.00] Kai: hi").lines[0].end, Some(2.0));
        is(
            &read("Kai: **loud** bit\n#1 victory royale\n#Kai: hey"),
            &[("Kai", "**loud** bit", None), (UNKNOWN, "#1 victory royale", None), ("#Kai", "hey", None)],
        );
        assert_eq!(parse("# Transcript\nKai: hi").warnings.len(), 1);
    }

    #[test]
    fn only_real_names_become_people() {
        is(
            &read("Kai: hi\nso here's the thing: we lost\nZach: see https://youtu.be/abc now"),
            &[("Kai", "hi", None), (UNKNOWN, "so here's the thing: we lost", None), ("Zach", "see https://youtu.be/abc now", None)],
        );
        let srt =
            |lines: &[&str]| -> String { lines.iter().enumerate().map(|(i, l)| format!("{}\n00:00:0{i},000 --> 00:00:0{i},900\n{l}\n\n", i + 1)).collect() };
        let p = parse(&srt(&["guys", "wait: no", "we need money", "so I was thinking: no", "ok"]));
        assert!(p.lines.iter().all(|l| l.speaker == UNKNOWN), "{:?}", p.lines);
        assert_eq!((p.lines[1].text.as_str(), p.warnings.len()), ("wait: no", 1));
        // A friend, or a name that comes back, is a person.
        let text = srt(&["guys", "Kai: no", "we need money", "ok", "hm"]);
        assert_eq!(parse(&text).lines[1].speaker, UNKNOWN);
        assert_eq!(parse_with(&text, &[], &|n| n == "Kai").lines[1].speaker, "Kai");
        assert_eq!(parse(&srt(&["guys", "Kai: no", "we", "ok", "hm", "Kai: yes"])).lines[1].speaker, "Kai");
    }

    #[test]
    fn untidy_subtitle_files_keep_every_word() {
        let t = |a: f64| Some(a);
        // An empty line inside a caption.
        is(
            &read("1\n00:00:01,000 --> 00:00:02,000\nKai: we need\n\nmore money\n\n2\n00:00:03,000 --> 00:00:04,000\nZach: yo\n"),
            &[("Kai", "we need more money", t(1.0)), ("Zach", "yo", t(3.0))],
        );
        // No empty lines at all, and one short arrow.
        is(
            &read("1\n00:00:01,000 --> 00:00:02,000\nKai: hi\n2\n00:00:03,000 -> 00:00:04,000\nZach: 30\n30\n3\n00:00:05,000 --> 00:00:06,000\nKai: ok"),
            &[("Kai", "hi", t(1.0)), ("Zach", "30 30", t(3.0)), ("Kai", "ok", t(5.0))],
        );
        // One time of that kind in an ordinary transcript.
        is(
            &read("Kai: a\nKai: b\nZach: c\n00:01.0 --> 00:02.0\nKai: d\nZach: e\nKai: f"),
            &[("Kai", "a", None), ("Kai", "b", None), ("Zach", "c", None), ("Kai", "d", t(1.0)), ("Zach", "e", None), ("Kai", "f", None)],
        );
        is(&read("00:01.0 --> 00:02.0 Kai:hello\n00:03.0 --> 00:04.0 Zach:yo"), &[("Kai", "hello", t(1.0)), ("Zach", "yo", t(3.0))]);
        let p = parse("Here you go\n1\n00:00:01,000 --> 00:00:02,000\nKai: {\\an8}hi I <love> <b>it</b>\n");
        assert_eq!((p.lines[0].text.as_str(), p.warnings.len()), ("hi I <love> it", 1));
        is(&read("WEBVTT\n\nNOTE made by hand\n\nintro\n00:01.000 --> 00:02.000\n<v.loud Kai>a &quot;b&quot; <v Zach>it&#39;s\n\nNOTE bye\nnow\n\n00:03.000 --> 00:04.000\n<v Kai>c"), &[
            ("Kai", "a \"b\"", t(1.0)), ("Zach", "it's", t(1.0)), ("Kai", "c", t(3.0)),
        ]);
    }

    #[test]
    fn people_in_the_project_keep_their_names() {
        let names = ["_Kai_", "Dr. No: the second", "the one with the very long name indeed", "- Zoë", "12. Max", "**Bo**", "Kai"];
        let mut d = Doc::default();
        for (i, n) in names.iter().enumerate() {
            let speaker = d.speaker_index(n);
            let start = (i % 2 == 0).then_some(i as f64);
            d.captions.push(Caption {
                id: i as u64 + 1,
                speaker,
                text: format!("**oh** no: {i}"),
                start,
                end: start.map(|s| s + 0.5),
                pos: None,
                scale: None,
                check: false,
                unsure: false,
                effects: Vec::new(),
            });
        }
        for form in [Form::Text, Form::Srt] {
            let p = parse_with(&write(&d, form, true), &names, &|_| false);
            let want: Vec<_> = names.iter().enumerate().filter(|(i, _)| form == Form::Text || i % 2 == 0).collect();
            assert_eq!(p.lines.iter().map(|l| l.speaker.as_str()).collect::<Vec<_>>(), want.iter().map(|w| *w.1).collect::<Vec<_>>());
            assert!(p.warnings.is_empty(), "{:?}", p.warnings);
            assert!(p.lines.iter().zip(&want).all(|(l, (i, _))| l.text == format!("**oh** no: {i}")), "{:?}", p.lines);
        }
        // Everything else is still read as before.
        let p = parse_with("[00:01.00 - 00:02.00] Zach: hi\n00:05\nKai: yo", &names, &|_| false);
        assert_eq!((p.lines[0].speaker.as_str(), p.lines[1].speaker.as_str(), p.lines[1].start), ("Zach", "Kai", Some(5.0)));
    }

    #[test]
    fn youtube_transcripts() {
        let vtt = "WEBVTT\nKind: captions\nLanguage: en\n\n00:00:01.000 --> 00:00:02.990 align:start position:0%\n \nguys<00:00:01.300><c> we</c><00:00:01.500><c> have</c>\n\n\
                   00:00:02.990 --> 00:00:03.000 align:start position:0%\nguys we have\n \n\n00:00:03.000 --> 00:00:04.990 align:start position:0%\nguys we have\nno<00:00:03.300><c> money</c>\n\n\
                   00:00:04.990 --> 00:00:05.000 align:start position:0%\nno money\n \n\n00:00:05.000 --> 00:00:06.000 align:start position:0%\nno money\nyeah\n";
        is(&read(vtt), &[(UNKNOWN, "guys we have", Some(1.0)), (UNKNOWN, "no money", Some(3.0)), (UNKNOWN, "yeah", Some(5.0))]);
        is(
            &read("0:03\n3 seconds\nguys we have\n1:05\n1 minute, 5 seconds\nno money"),
            &[(UNKNOWN, "guys we have", Some(3.0)), (UNKNOWN, "no money", Some(65.0))],
        );
        is(&read("Kai  0:12\nguys we have\n\nZach  0:14\nno money"), &[("Kai", "guys we have", Some(12.0)), ("Zach", "no money", Some(14.0))]);
        assert_eq!(parse("Kai: hi\n0:12").warnings.len(), 1);
    }

    #[test]
    fn names_and_times_above_the_words() {
        let t = |a: f64| Some(a);
        for text in [
            "Kai (00:12):\nguys we need money\n\nZach (00:14):\nno such thing", "Kai (00:00:12)\nguys we need money\n\nZach (00:00:14)\nno such thing",
            "00:12 Kai\nguys we need money\n00:14 Zach\nno such thing", "[00:12] Kai\nguys we need money\n[00:14] Zach:\nno such thing",
            "**Kai** 00:12\nguys we need money\n**Zach** 00:14\nno such thing", "00:12\nKai:\nguys we need money\n\n00:14\nZach:\nno such thing",
        ] {
            is(&read(text), &[("Kai", "guys we need money", t(12.0)), ("Zach", "no such thing", t(14.0))]);
            assert!(parse(text).warnings.is_empty(), "{text}: {:?}", parse(text).warnings);
        }
        for text in ["Speaker 1  00:12\nhi\nSpeaker 2  00:14\nyo", "Speaker 1 (0:12)\nhi\n\nSpeaker 2 (0:14)\nyo", "[0:12] Speaker 1\nhi\n[0:14] Speaker 2\nyo"]
        {
            is(&read(text), &[("Speaker 1", "hi", t(12.0)), ("Speaker 2", "yo", t(14.0))]);
        }
        // Without times, and with more than one line for a person.
        for text in ["Kai:\nguys\n\nwe need: money\n\nZach:\nno\n\nKai:\nok", "**Kai:**\nguys\nwe need: money\n**Zach:**\nno\n**Kai:**\nok"] {
            let r = read(text);
            assert_eq!(r.iter().map(|l| l.0.as_str()).filter(|n| *n == "Kai").count() + 1, r.len(), "{r:?}");
        }
        is(&read("Kai:\nguys\nthen so I said: no\nZach:\nyo"), &[("Kai", "guys", None), ("Kai", "then so I said: no", None), ("Zach", "yo", None)]);
        is(&read("Kai:\nhi\n\nZach: yo\nok"), &[("Kai", "hi", None), ("Zach", "yo", None), (UNKNOWN, "ok", None)]);
        // Captions of one word, and a sentence, are not people.
        is(&read("[00:12] Money\n[00:14] No"), &[(UNKNOWN, "Money", t(12.0)), (UNKNOWN, "No", t(14.0))]);
        is(
            &read("[00:12] Money\nplease\n[00:14] we have no money"),
            &[(UNKNOWN, "Money", t(12.0)), (UNKNOWN, "please", None), (UNKNOWN, "we have no money", t(14.0))],
        );
        assert_eq!(parse("Here is what they say:\nhi\nyo").lines[0].speaker, UNKNOWN);
        is(
            &read("[00:12] Oh my\nGOD\n[00:14] No way\ndude"),
            &[(UNKNOWN, "Oh my", t(12.0)), (UNKNOWN, "GOD", None), (UNKNOWN, "No way", t(14.0)), (UNKNOWN, "dude", None)],
        );
        for title in ["Transcript:", "Here's the transcript:", "**Captions:**"] {
            is(&read(&format!("{title}\n\nguys we need money\nno such thing")), &[(UNKNOWN, "guys we need money", None), (UNKNOWN, "no such thing", None)]);
            is(&read(&format!("{title}\n\nKai:\nguys\nZach:\nno")), &[("Kai", "guys", None), ("Zach", "no", None)]);
        }
    }

    #[test]
    fn a_time_after_the_name_and_wide_colons() {
        let t = Some(12.0);
        for text in ["Kai: [00:12] hi", "**Kai:** (00:12) hi", "Kai: [00:12 - 00:13] hi", "Kai\u{ff1a}[00:12] hi"] {
            is(&read(text), &[("Kai", "hi", t)]);
            is(
                &parse_with(text, &["Kai"], &|_| false).lines.iter().map(|l| (l.speaker.clone(), l.text.clone(), l.start)).collect::<Vec<_>>(),
                &[("Kai", "hi", t)],
            );
        }
        is(&read("Kai: 10:30 is late\nKai: [laughs] ok"), &[("Kai", "10:30 is late", None), ("Kai", "[laughs] ok", None)]);
        is(&read("Kai\u{ff1a} \u{4f60}\u{597d}\u{ff1a}\u{3002}"), &[("Kai", "\u{4f60}\u{597d}\u{ff1a}\u{3002}", None)]);
    }

    #[test]
    fn times_that_somebody_forgot_are_told() {
        for text in ["[xx:yy] Kai: hello", "[mm:ss - mm:ss] Kai: hello", "(--:--) Kai: hello"] {
            let p = parse(text);
            assert_eq!((p.lines[0].speaker.as_str(), p.lines[0].text.as_str()), ("Kai", "hello"), "{text}");
            assert!(p.warnings.iter().any(|w| w.contains("could not read the time")), "{text}: {:?}", p.warnings);
        }
        assert_eq!(parse("Kai: hi\n[phone: rings] yo").lines[1].text, "[phone: rings] yo");
    }

    #[test]
    fn tables() {
        let t = |a: f64| Some(a);
        let want = [("Kai", "we need: money", t(12.0)), ("Zach", "no", t(14.0))];
        for text in [
            "Here it is:\n\n| Time | Speaker | Text |\n|---|:---:|---|\n| 00:12 | Kai | we need: money |\n| 00:14 | Zach | no |",
            "| # | Start | End | Text | Who |\n|--|--|--|--|--|\n| 1 | 00:12.0 | 00:13.0 | we need: money | **Kai** |\n| 2 | 00:14.0 | 00:15.0 | no | Zach |",
            "[00:12 - 00:13]\tKai\twe need: money\n[00:14 - 00:15]\tZach\tno",
            "00:12\tKai: we need: money\n00:14\tZach: no",
        ] {
            is(&read(text), &want);
        }
        is(&read("| Kai | hi |\n| Zach | yo |\n| Kai | ok |"), &[("Kai", "hi", None), ("Zach", "yo", None), ("Kai", "ok", None)]);
        // One word such as "who" does not make a first row of titles.
        is(&read("Kai\twho\nZach\tyou"), &[("Kai", "who", None), ("Zach", "you", None)]);
        is(&read("0:12\tKai\tend\n0:14\tZach\tline"), &[("Kai", "end", t(12.0)), ("Zach", "line", t(14.0))]);
        is(&read("Zeit\tSprecher\tGesagtes\n0:12\tKai\thi\n0:14\tZach\tyo"), &[("Kai", "hi", t(12.0)), ("Zach", "yo", t(14.0))]);
        // The words may have a tab between them, which is only a space.
        is(&read("Kai: we need\tmoney\nZach: oh\tno"), &[("Kai", "we need\tmoney", None), ("Zach", "oh\tno", None)]);
        is(&read("0:12\tKai: we need\tmoney\n0:14\tZach: oh\tno"), &[("Kai", "we need\tmoney", t(12.0)), ("Zach", "oh\tno", t(14.0))]);
        for unknown in ["", "?", "-", "xx:yy"] {
            let all = read(&format!("{unknown}\tKai\thi there\n0:12\tKai\tso\n0:14\tZach\tyo"));
            assert!(all.len() == 3 && all[0].1.contains("hi there"), "{unknown}: {all:?}");
        }
        // The line numbers are still right.
        assert_eq!(parse("| Speaker | Text |\n|---|---|\n| Kai | hi |\n| Zach | |\n").warnings, ["Line 4: there is no text to show, so it was skipped"]);
        assert_eq!(parse("Kai: a | b\nZach: c").lines[0].text, "a | b");
    }

    #[test]
    fn youtube_subtitles_and_two_people_in_one_caption() {
        let t = |a: f64| Some(a);
        let p = parse("0:00:12.000,0:00:13.500\nKai: we need\nmoney\n\n0:00:14.000,0:00:15.000\nZach: no\n");
        assert_eq!((p.lines[0].end, p.lines[0].text.as_str(), p.lines[1].start, p.warnings.len()), (t(13.5), "we need money", t(14.0), 0));
        let srt = |a: &str| format!("1\n00:00:01,000 --> 00:00:02,000\n{a}\n\n2\n00:00:03,000 --> 00:00:04,000\nZach: ok\n");
        is(&read(&srt("- Kai: hi\n- Zach: yo")), &[("Kai", "hi", t(1.0)), ("Zach", "yo", t(1.0)), ("Zach", "ok", t(3.0))]);
        is(&read(&srt("Kai: hi\nthere\nZach: yo")), &[("Kai", "hi there", t(1.0)), ("Zach", "yo", t(1.0)), ("Zach", "ok", t(3.0))]);
        is(&read(&srt("- Kai: hi")), &[("Kai", "hi", t(1.0)), ("Zach", "ok", t(3.0))]);
        is(&read(&srt("Kai: hi\none thing: yo")), &[("Kai", "hi one thing: yo", t(1.0)), ("Zach", "ok", t(3.0))]);
        // Words in angle brackets are not all tags.
        let tags = "Kai: x <I swear> <i>it</i> <font color=\"red\">moved</font> <s so> <b class=\"x\">no</b>";
        assert_eq!(parse(&srt(tags)).lines[0].text, "x <I swear> it moved <s so> no");
    }

    #[test]
    fn scrolling_captions_come_once() {
        let words = |s: &str| parse(s).lines.into_iter().map(|l| l.text).collect::<Vec<_>>();
        // YouTube writes every line twice: once while it is said, once above the next.
        let at = |a: &str, b: &str, text: &str| format!("00:00:0{a} --> 00:00:0{b} align:start position:0%\n{text}\n\n");
        let youtube = [
            "WEBVTT\nKind: captions\nLanguage: en\n\n".to_string(),
            at("0.000", "2.000", " \nhello<00:00:00.500><c> there</c><00:00:01.000><c> friend</c>"),
            at("2.000", "2.010", "hello there friend\n "),
            at("2.010", "4.000", "hello there friend\nhow<00:00:02.500><c> are</c><00:00:03.000><c> you</c>"),
            at("4.000", "4.010", "how are you\n "),
        ];
        assert_eq!(words(&youtube.concat()), ["hello there friend", "how are you"]);
        // In others, somebody may really say a thing three times.
        assert_eq!(words("WEBVTT\n\n00:00.000 --> 00:01.000\n<c>No</c>\n\n00:01.000 --> 00:02.000\nNo\n\n00:02.000 --> 00:03.000\nNo\n").len(), 3);
        // "NOTE" is only a comment where a caption could begin.
        let notes = "WEBVTT\n\n00:00.000 --> 00:01.000\nNOTE that this matters\n\n00:01.000 --> 00:02.000\nfirst\nNOTE second\n\nNOTE a real comment\n\n00:02.000 --> 00:03.000\nlast\n";
        assert_eq!(words(notes), ["NOTE that this matters", "first NOTE second", "last"]);
    }

    #[test]
    fn a_repaired_line_keeps_its_place_and_breaks() {
        let mut d = Doc::default();
        apply(&parse("[00:01.00 - 00:02.00] Kai: we need monney\nZach: no\nKai: sure\nZach: bye"), &mut d);
        d.captions[0].text = "we need\nmonn\u{200b}ey".into();
        for (i, c) in d.captions.iter_mut().enumerate() {
            (c.pos, c.scale) = (Some([0.1 * i as f32, 0.5]), Some(1.5));
        }
        let old = d.captions.clone();
        let mut change = |text: &str| {
            d.captions = old.clone();
            let p = parse(text);
            apply(&p, &mut d);
            let mut new = std::mem::take(&mut d.captions);
            assert!(keep_old(old.clone(), &p.lines, &mut new));
            new
        };
        // Nothing but an invisible mark is different.
        let new = change("[00:01.00 - 00:02.00] Kai: we need monney\nZach: no\nKai: sure\nZach: bye");
        assert_eq!(new, old);
        // The words, the person, and a line without a time between two others.
        let new = change("[00:01.00 - 00:02.00] Zach: we need money\nZach: no\nKai: sure thing\nZach: bye");
        assert_eq!((new[0].text.as_str(), new[0].speaker, new[0].pos, new[0].scale), ("we need\nmoney", 1, old[0].pos, old[0].scale));
        assert_eq!((new[2].text.as_str(), new[2].pos), ("sure thing", old[2].pos));
        // A line that was put in is a new one.
        let new = change("[00:01.00 - 00:02.00] Kai: we need monney\nZach: no\nKai: really\nKai: sure\nZach: bye");
        assert_eq!(new.iter().map(|c| c.pos.is_some()).collect::<Vec<_>>(), [true, true, false, true, true]);
    }

    #[test]
    fn odd_input_never_crashes() {
        let bits = [
            "[", "]", "(", ":", "\u{ff1a}", "|", "\t", ",", "0:01.5", "-->", "->", "00:01", "1.5", "Kai", "\n", "\n\n", " ", "**", "<v ", ">", "{\\", "}", "é",
            "\u{1F602}", "WEBVTT", "1", "#", "- ", "&amp;", "<c>",
        ];
        let mut x = 12345u64;
        for _ in 0..20_000 {
            let mut s = String::new();
            for _ in 0..12 {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                s += bits[(x >> 33) as usize % bits.len()];
            }
            parse(&s);
        }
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
