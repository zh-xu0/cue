//! Turns heard words into captions.
use super::{spaceless, Word};

const ASIDE: [char; 3] = ['(', '[', '♪'];

/// How many words a remark such as "(crowd cheering)" takes up. If its end was
/// never heard it is ordinary speech, or everything after it would be lost.
fn aside(words: &[Word]) -> usize {
    let ends = |w: &Word| w.text.trim_end_matches(['.', ',', '!', '?']).ends_with([')', ']', '♪']);
    words.iter().take(12).position(ends).map_or(0, |i| i + 1)
}

/// Turns heard words into short timed captions, broken at pauses and
/// punctuation, in the relaxed lowercase style of the transcript prompt.
pub fn phrases(words: &[Word]) -> Vec<(String, f64, f64)> {
    let mut out: Vec<(String, f64, f64)> = Vec::new();
    let (mut count, mut stop) = (0, true);
    let mut skip = 0; // words left of a (laughing) or [music]
    for (i, w) in words.iter().enumerate() {
        if skip == 0 && w.text.starts_with(ASIDE) {
            skip = aside(&words[i..]);
        }
        if skip > 0 {
            skip -= 1;
            stop = true;
            continue;
        }
        let ends = |marks: &[char]| w.text.trim_end_matches(['"', '”', '」']).ends_with(marks);
        let clean = w.text.trim_matches(['"', '“', '”', '「', '」', '(', ')', '[', ']', '♪']).trim_end_matches([',', '.', '、', '。', '，', '-', '—']);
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
    use crate::timing::testing::heard;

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
    fn an_aside_that_never_ends_keeps_the_speech() {
        let texts = |s: &str| phrases(&heard(s)).into_iter().map(|p| p.0).collect::<Vec<_>>();
        assert_eq!(texts("♪la la. We need money. No way!"), ["la la", "we need money", "no way!"]);
        assert_eq!(texts("(crowd cheering) We need money."), ["we need money"]);
    }
}
