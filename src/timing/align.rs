//! Matches heard words to the lines of the transcript.
use super::{heard_letters, Word};
use crate::model::Doc;

/// Lowercase letters with stretched ones squeezed, so "ohhh" equals "Oh,".
fn normal(w: &str) -> String {
    let mut out: Vec<char> = w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    out.dedup_by(|a, b| a == b && !a.is_ascii_digit());
    let out: String = out.into_iter().collect();
    if out == "ok" {
        "okay".into()
    } else {
        out
    }
}

/// The longest run of matches with no long silence inside it. A word matched
/// far from the rest is a chance hit, not part of the phrase. Also returns
/// whether that left out so many words that they may be part of it after all.
fn cluster(hits: Vec<(usize, &Word)>) -> (Vec<(usize, &Word)>, bool) {
    let mut parts: Vec<Vec<(usize, &Word)>> = Vec::new();
    for h in hits {
        match parts.last_mut() {
            Some(p) if p.last().is_some_and(|l| h.1.start - l.1.end <= 0.9 + (h.0 - l.0 - 1) as f64 * 0.4) => p.push(h),
            _ => parts.push(vec![h]),
        }
    }
    // Somebody takes a breath, and goes on with the very next word.
    let mut whole: Vec<Vec<(usize, &Word)>> = Vec::new();
    for p in parts {
        match whole.last_mut() {
            Some(l) if l.len() > 1 && p.len() > 1 && p[0].0 == l[l.len() - 1].0 + 1 && p[0].1.start - l[l.len() - 1].1.end <= 2.5 => l.extend(p),
            _ => whole.push(p),
        }
    }
    let best = (0..whole.len()).max_by_key(|&i| whole[i].len());
    let more = (0..whole.len()).any(|i| Some(i) != best && whole[i].len() > 2);
    (best.map_or(Vec::new(), |i| whole.swap_remove(i)), more)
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    pub timed: usize,
    /// Not matched well, and without a time.
    pub unsure: usize,
    /// Not matched well, so the time from before was kept.
    pub kept: usize,
}

/// The words of a caption. Scripts without spaces are cut into characters, and
/// so is what was heard.
fn words_of(text: &str) -> Vec<String> {
    text.split_whitespace().flat_map(super::letters).map(|w| normal(&w)).filter(|w| !w.is_empty()).collect()
}

/// Gives equal words the same number, and lists the different ones.
fn number<'a>(words: impl Iterator<Item = &'a str>) -> (Vec<usize>, Vec<&'a str>) {
    let mut known = std::collections::HashMap::new();
    let mut list = Vec::new();
    let ids = words
        .map(|w| {
            *known.entry(w).or_insert_with(|| {
                list.push(w);
                list.len() - 1
            })
        })
        .collect();
    (ids, list)
}

/// Matches heard words to the transcript in order and times the captions.
/// Lines that do not match well are flagged. They keep the time they had, if any.
pub fn align(doc: &mut Doc, heard: &[Word], replace: bool) -> Outcome {
    let mut words: Vec<(usize, String)> = Vec::new();
    for (i, c) in doc.captions.iter().enumerate() {
        words.extend(words_of(&c.text).into_iter().map(|w| (i, w)));
    }
    let ears: Vec<(String, Word)> = heard.iter().flat_map(heard_letters).map(|w| (normal(&w.text), w)).filter(|(n, _)| !n.is_empty()).collect();
    let (n, m) = (words.len(), ears.len());
    // People repeat themselves, so each pair of different words is compared once.
    let (mine, my_words) = number(words.iter().map(|w| w.1.as_str()));
    let (theirs, their_words) = number(ears.iter().map(|e| e.0.as_str()));
    let alike: Vec<f32> = my_words.iter().flat_map(|a| their_words.iter().map(|b| similarity(a, b))).collect();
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
            let s = alike[mine[i - 1] * their_words.len() + theirs[j - 1]];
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
        let mine: Vec<Option<usize>> = words.iter().zip(&matched).filter(|((k, _), _)| *k == ci).map(|(_, m)| *m).collect();
        let (hits, more) = cluster(mine.iter().enumerate().filter_map(|(p, m)| m.map(|m| (p, &ears[m].1))).collect());
        let ok = !hits.is_empty() && hits.len() * 2 >= mine.len();
        if !ok {
            c.check = true;
            match c.span() {
                Some(_) => out.kept += 1,
                None => out.unsure += 1,
            }
            continue;
        }
        let (first, last) = (hits[0], hits[hits.len() - 1]);
        let start = (first.1.start - first.0 as f64 * 0.25).max(0.0);
        let end = last.1.end + (mine.len() - 1 - last.0) as f64 * 0.25;
        c.start = Some(start);
        c.end = Some(end.max(start + 0.3));
        // Its other words were heard too, but far away.
        c.check = more;
        out.timed += 1;
        super::make_room(doc, ci);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::testing::{doc, heard};

    #[test]
    fn matches_in_order_despite_mishearing() {
        let mut d = doc("A: guys we haven't-\nB: no such thing\nA: we need money");
        let o = align(&mut d, &heard("Guys, we havent um no such things we need money."), false);
        assert_eq!(o, Outcome { timed: 3, ..Default::default() });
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
        assert_eq!(o, Outcome { timed: 2, unsure: 1, kept: 0 });
        assert!(d.captions[1].check && d.captions[1].start.is_none());
    }

    #[test]
    fn existing_times_are_kept_and_silence_is_safe() {
        let mut d = doc("[00:09.00 - 00:10.00] A: hello there\nA: hi");
        align(&mut d, &heard("hello there"), false);
        assert_eq!(d.captions[0].span(), Some((9.0, 10.0)));
        assert_eq!(align(&mut d, &[], false).timed, 0);
        assert_eq!(align(&mut Doc::default(), &heard("a b"), true), Outcome::default());
        // Doing them all again must not lose a good time to a bad match.
        assert_eq!(align(&mut d, &heard("zebra quantum"), true), Outcome { timed: 0, unsure: 1, kept: 1 });
        assert_eq!((d.captions[0].span(), d.captions[0].check), (Some((9.0, 10.0)), true));
    }

    #[test]
    fn captions_without_spaces_are_matched() {
        let w = |t: &str, s: f64| Word { text: t.into(), joined: true, start: s, end: s + 0.2 };
        let mut d = doc("A: 你好世界\nA: 再见");
        let ears = [w("你", 1.0), w("好", 1.2), w("世", 1.4), w("界", 1.6), w("再", 4.0), w("见", 4.2)];
        assert_eq!(align(&mut d, &ears, false), Outcome { timed: 2, ..Default::default() });
        assert_eq!(d.captions[1].start, Some(4.0));
    }

    #[test]
    fn a_breath_inside_a_line_does_not_cut_it() {
        let text = "one two three four five six seven eight nine ten";
        let after = |secs: f64, words: usize| {
            let mut w = heard(text);
            w[words..].iter_mut().for_each(|w| (w.start, w.end) = (w.start + secs, w.end + secs));
            let mut d = doc(&format!("A: {text}"));
            assert_eq!(align(&mut d, &w, false).timed, 1);
            let c = &d.captions[0];
            (c.start.unwrap(), c.end.unwrap(), c.check)
        };
        assert_eq!(after(1.0, 7), (0.0, 5.9, false));
        assert_eq!(after(1.5, 2), (0.0, 6.4, false));
        // Too long for a breath: only the longer part, and it says so.
        assert_eq!(after(20.0, 7), (0.0, 4.15, true));
        // One word far away is a chance hit.
        assert_eq!(after(20.0, 9), (0.0, 4.65, false));
    }

    /// Whisper may hear two or three letters at a time.
    #[test]
    fn pieces_of_several_letters_are_matched() {
        let w = |t: &str, s: f64| Word { text: t.into(), joined: true, start: s, end: s + 0.4 };
        let mut d = doc("A: そのことを\nA: 沒有人");
        let ears = [w("その", 1.0), w("ことを。", 1.4), w("沒有", 4.0), w("人", 4.4)];
        assert_eq!(align(&mut d, &ears, false), Outcome { timed: 2, ..Default::default() });
        assert_eq!((d.captions[0].start, d.captions[1].start), (Some(1.0), Some(4.0)));
    }

    #[test]
    fn a_caption_is_only_placed_if_enough_of_it_was_heard() {
        let mut d = doc("A: purple elephants dance tonight quietly\n");
        let o = align(&mut d, &heard("tonight we will talk about something else entirely"), false);
        assert_eq!((o.timed, o.unsure), (0, 1), "one word of five: {:?}", d.captions[0].span());
        // A little alike is not the same.
        assert_eq!(align(&mut doc("A: window\n"), &heard("winter"), false).timed, 0);
        // Stretched letters are pressed together, but 100 is not 10.
        let mut d = doc("A: 100\n");
        assert_eq!(align(&mut d, &heard("10 100"), false).timed, 1);
        assert_eq!(d.captions[0].start, Some(0.5));
    }

    #[test]
    fn an_hour_of_speech_is_matched_quickly() {
        // A build without optimisation is many times slower, so it gets less.
        let words = if cfg!(debug_assertions) { 1500 } else { 6000 };
        let all: Vec<String> = (0..words).map(|i| format!("w{}x{}", i * 7 % 900, i % 13)).collect();
        let text: Vec<String> = all.chunks(6).map(|c| format!("A: {}", c.join(" "))).collect();
        let mut d = doc(&text.join("\n"));
        let clock = std::time::Instant::now();
        assert_eq!(align(&mut d, &heard(&all.join(" ")), false).unsure, 0);
        assert!(clock.elapsed().as_secs() < 45, "took {:?}", clock.elapsed());
    }
}
