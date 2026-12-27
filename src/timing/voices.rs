//! Who says a caption, from the stretches in which each voice was heard.

/// One voice talks from here to there. The voices are counted from 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    pub voice: usize,
}

/// What became of telling the voices apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Voices {
    /// Nobody asked for it.
    #[default]
    Off,
    Heard(Vec<Turn>),
    Skipped,
    /// Why it did not work. The details come after an empty line.
    Failed(String),
}

/// Below this, CUE says that it is not sure. It is how much longer the first
/// voice was heard than the second, as a part of the caption.
const SURE: f64 = 0.3;

/// Whose voice is heard longest from `start` to `end`, and whether that is
/// sure. Where nobody was heard it is the voice nearest to it.
pub fn voice(start: f64, end: f64, turns: &[Turn]) -> Option<(usize, bool)> {
    let mut long = vec![0.0; turns.iter().map(|t| t.voice + 1).max()?];
    for t in turns {
        long[t.voice] += (t.end.min(end) - t.start.max(start)).max(0.0);
    }
    // Of two that are the same, the one with the lower number.
    let first = (0..long.len()).rev().max_by(|a, b| long[*a].total_cmp(&long[*b]))?;
    if long[first] <= 0.0 {
        let far = |t: &Turn| (t.start - end).max(start - t.end);
        return turns.iter().min_by(|a, b| far(a).total_cmp(&far(b))).map(|t| (t.voice, false));
    }
    let second = long.iter().enumerate().filter(|l| l.0 != first).map(|l| *l.1).fold(0.0, f64::max);
    Some((first, (long[first] - second) / (end - start).max(0.001) >= SURE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caption_has_the_voice_that_is_heard_longest_in_it() {
        let t = |start, end, voice| Turn { start, end, voice };
        // In no order, as the program gives them.
        let turns = [t(0.0, 1.0, 0), t(4.0, 6.0, 0), t(1.0, 3.0, 1), t(5.0, 7.0, 2)];
        assert_eq!(voice(0.0, 1.0, &turns), Some((0, true)));
        assert_eq!(voice(0.8, 2.8, &turns), Some((1, true)), "the first one only finished a word");
        assert_eq!(voice(4.9, 6.0, &turns), Some((0, false)), "two at once");
        // Two short stretches of one voice count together.
        assert_eq!(voice(0.0, 3.0, &[t(0.0, 0.8, 0), t(0.8, 1.8, 1), t(1.8, 2.6, 0)]), Some((0, false)));
        // Mostly silence: whoever is heard for a moment is only a guess.
        assert_eq!(voice(6.9, 8.9, &turns), Some((2, false)));
    }

    #[test]
    fn where_nobody_is_heard_it_is_the_nearest_voice() {
        let t = |start, end, voice| Turn { start, end, voice };
        let turns = [t(0.0, 1.0, 0), t(4.0, 5.0, 1)];
        assert_eq!(voice(1.2, 2.0, &turns), Some((0, false)));
        assert_eq!(voice(3.0, 3.6, &turns), Some((1, false)));
        assert_eq!(voice(9.0, 9.0, &turns), Some((1, false)));
        assert_eq!(voice(0.0, 1.0, &[]), None);
    }
}
