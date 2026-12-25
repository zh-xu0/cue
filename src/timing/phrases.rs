//! Turns heard words into captions.
use super::{spaceless, Word};

const ASIDE: [char; 3] = ['(', '[', '♪'];
/// A silence this long (in seconds) begins a new caption.
const PAUSE: f64 = 0.55;

/// How many words a remark such as "(crowd cheering)" takes up. If its end was
/// never heard it is ordinary speech, or everything after it would be lost.
fn aside(words: &[Word]) -> usize {
    let ends = |w: &Word| w.text.trim_end_matches(['.', ',', '!', '?']).ends_with([')', ']', '♪']);
    words.iter().take(12).position(ends).map_or(0, |i| i + 1)
}

/// Turns heard words into short timed captions, broken at pauses and
/// punctuation, in the relaxed lowercase style of the transcript prompt.
/// `brief` ones have about three words instead of six.
pub fn phrases(words: &[Word], brief: bool) -> Vec<(String, f64, f64)> {
    // How many words, and how many letters. A last word may go beyond that.
    let (usual, at_end) = if brief { ((3, 16), (4, 22)) } else { ((6, 30), (7, 38)) };
    let mut out: Vec<(String, f64, f64)> = Vec::new();
    let (mut count, mut stop) = (0, true);
    // Where the last word begins in the text, when it was said, and when the
    // word before it ended.
    let mut last_word = (0, 0.0, 0.0);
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
        let cut_off = w.text.ends_with("--") || w.text.ends_with('—');
        let sentence = cut_off || ends(&['.', '!', '?', '…', '。', '！', '？']);
        let comma = ends(&[',', '，', '、']);
        // Nothing comes after this word that could keep it company.
        let last = sentence || comma || words.get(i + 1).is_none_or(|n| n.start - w.end > PAUSE || n.text.starts_with(ASIDE));
        let paused = out.last().is_some_and(|p| w.start - p.2 > PAUSE);
        let full = out.last().is_some_and(|(t, ..)| {
            let wide = t.chars().map(|c| if spaceless(c) { 2 } else { 1 }).sum::<usize>();
            // Rather a slightly long line than one stranded last word.
            let (most, widest) = if last { at_end } else { usual };
            (!w.joined && count >= most) || wide + clean.chars().count() > widest
        });
        if !stop && !paused && full && last && count > 2 {
            // Too long even so: the word before comes along.
            let Some(before) = out.last_mut() else { continue };
            let (at, start, end) = last_word;
            let mut text = before.0.split_off(at);
            before.0.truncate(before.0.trim_end().len());
            before.2 = end;
            if !w.joined {
                text.push(' ');
            }
            last_word = (text.len(), w.start, words[i - 1].end);
            text.push_str(clean);
            out.push((text, start, w.end));
            count = 2;
        } else if stop || full || paused {
            // Only the first word of a sentence has a capital that means nothing.
            let first = if stop { relax(clean) } else { clean.to_string() };
            out.push((first, w.start, w.end));
            last_word = (0, w.start, w.start);
            count = 1;
        } else if let Some((t, _, end)) = out.last_mut() {
            if !w.joined {
                t.push(' ');
            }
            last_word = (t.len(), w.start, *end);
            t.push_str(clean);
            *end = w.end;
            count += 1;
        }
        stop = sentence || (count >= 3 && comma);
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
        let p = phrases(&heard("Guys, we haven't really made money. I'm doing red! (laughing) OH my God, this is one two three four five six seven"), false);
        let t: Vec<&str> = p.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(t[..4], ["guys we haven't really made money", "I'm doing red!", "OH my God", "this is one two three four"]);
        assert!(p.windows(2).all(|w| w[0].2 <= w[1].1 + 1e-9 && w[0].1 < w[0].2));
        let p = phrases(&heard("son of a-- You're next"), false);
        assert_eq!((p[0].0.as_str(), p[1].0.as_str()), ("son of a", "you're next"));
        let mut late = heard("wait what");
        late[1].start += 2.0;
        late[1].end += 2.0;
        assert_eq!(phrases(&late, false).len(), 2);
        assert!(phrases(&[], false).is_empty());
    }

    #[test]
    fn no_last_word_stands_alone() {
        let texts = |w: &[Word]| phrases(w, false).into_iter().map(|p| p.0).collect::<Vec<_>>();
        // The speaker stops, but the model wrote no full stop.
        let mut w = heard("Ask What Your Country Can Do For You ask what you can do");
        for w in &mut w[8..] {
            w.start += 1.0;
            w.end += 1.0;
        }
        assert_eq!(texts(&w[1..]), ["what Your Country Can Do For You", "ask what you can do"]);
        assert_eq!(texts(&heard("we never thought it would be this, but now")), ["we never thought it would be this", "but now"]);
        // Too long for one line: two words go down, at the time of the first.
        let p = phrases(&heard("some people never understood responsibilities anyway."), false);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].0.as_str(), p[1].0.as_str()), ("some people never understood", "responsibilities anyway"));
        assert_eq!((p[0].2, p[1].1), (1.9, 2.0));
        // A single word after a real pause stays what it is.
        let mut w = heard("we need more money. What");
        w[4].start += 1.0;
        w[4].end += 1.0;
        assert_eq!(texts(&w), ["we need more money", "what"]);
    }

    #[test]
    fn brief_captions_have_about_three_words() {
        let p = phrases(&heard("guys we haven't really made any money at all, no way. extraordinary circumstances happened"), true);
        let t: Vec<&str> = p.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(t, ["guys we haven't", "really made any", "money at all", "no way", "extraordinary", "circumstances happened"]);
    }

    #[test]
    fn an_aside_that_never_ends_keeps_the_speech() {
        let texts = |s: &str| phrases(&heard(s), false).into_iter().map(|p| p.0).collect::<Vec<_>>();
        assert_eq!(texts("♪la la. We need money. No way!"), ["la la", "we need money", "no way!"]);
        assert_eq!(texts("(crowd cheering) We need money."), ["we need money"]);
    }
}
