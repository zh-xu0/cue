//! Tapping along: Space is held while each line is spoken.
use crate::model::Doc;

/// People press a little after they hear the first sound.
pub const REACTION: f64 = 0.12;

pub struct Tap {
    /// Caption ids still to time, in order.
    pub queue: Vec<u64>,
    pub done: usize,
    /// Media time when the key went down.
    pub pressed: Option<f64>,
    before: Vec<Before>,
}

/// What a line was like before it was tapped or skipped.
struct Before {
    start: Option<f64>,
    end: Option<f64>,
    check: bool,
    /// Whether it was timed now.
    timed: bool,
    /// An earlier caption that was made shorter, and the end it had.
    cut: Option<(u64, f64)>,
}

impl Tap {
    /// Every line, or only those without a time; of everyone, or of one
    /// person; from the first, or from a certain one.
    pub fn new(doc: &Doc, all: bool, who: Option<usize>, from: Option<u64>) -> Tap {
        let start = doc.captions.iter().position(|c| Some(c.id) == from).unwrap_or(0);
        let mine = doc.captions[start..].iter().filter(|c| who.is_none_or(|w| w == c.speaker));
        let queue = mine.filter(|c| all || c.span().is_none()).map(|c| c.id).collect();
        Tap { queue, done: 0, pressed: None, before: Vec::new() }
    }
    /// How many lines were timed, without those that were skipped.
    pub fn timed(&self) -> usize {
        self.before.iter().filter(|b| b.timed).count()
    }
    pub fn skip(&mut self, doc: &Doc) {
        let Some(c) = self.current().and_then(|id| doc.captions.iter().find(|c| c.id == id)) else { return };
        self.pressed = None;
        self.before.push(Before { start: c.start, end: c.end, check: c.check, timed: false, cut: None });
        self.done += 1;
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
        if let Some(i) = doc.captions.iter().position(|c| c.id == id) {
            let c = &mut doc.captions[i];
            let mut before = Before { start: c.start, end: c.end, check: c.check, timed: true, cut: None };
            let start = (p - REACTION * speed).max(0.0);
            c.start = Some(start);
            c.end = Some(t.max(start + 0.2));
            c.check = false;
            before.cut = super::make_room(doc, i);
            self.before.push(before);
        }
        self.done += 1;
    }
    /// Goes back one line and returns the time to replay from.
    pub fn back(&mut self, doc: &mut Doc) -> Option<f64> {
        self.pressed = None;
        self.done = self.done.checked_sub(1)?;
        let id = self.current()?;
        let c = doc.captions.iter_mut().find(|c| c.id == id)?;
        let before = self.before.pop()?;
        let start = c.start;
        (c.start, c.end, c.check) = (before.start, before.end, before.check);
        if let Some((id, end)) = before.cut {
            // Unless it was moved since.
            if let Some(c) = doc.captions.iter_mut().find(|c| c.id == id && c.end == start) {
                c.end = Some(end);
            }
        }
        let t = start.filter(|_| before.timed);
        t.map(|t| (t - 1.5).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::testing::doc;

    #[test]
    fn tap_press_release_and_back() {
        let mut d = doc("A: one\n[00:05.00] A: timed\nA: two");
        let mut t = Tap::new(&d, false, None, None);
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
    fn quick_taps_do_not_overlap() {
        let mut d = doc("A: one\nA: two\nB: three");
        let mut t = Tap::new(&d, false, None, None);
        for (a, b) in [(1.0, 2.0), (2.05, 3.0), (3.02, 4.0)] {
            t.press(a);
            t.release(b, 1.0, &mut d);
        }
        let start = 2.05 - REACTION;
        assert_eq!((d.captions[0].end, d.captions[1].start), (Some(start), Some(start)));
        assert_eq!(d.captions[1].end, Some(3.0), "somebody else may talk at the same time");
        t.back(&mut d);
        t.back(&mut d);
        assert_eq!(d.captions[0].end, Some(2.0), "the old end is back");
    }

    #[test]
    fn going_back_leaves_alone_what_was_moved_since() {
        let mut d = doc("A: one\nA: two");
        let mut t = Tap::new(&d, false, None, None);
        for (a, b) in [(1.0, 2.0), (2.05, 3.0)] {
            t.press(a);
            t.release(b, 1.0, &mut d);
        }
        // Somebody drags it to another place in between.
        (d.captions[0].start, d.captions[0].end) = (Some(5.0), Some(6.0));
        t.back(&mut d);
        assert_eq!((d.captions[0].span(), d.captions[1].span()), (Some((5.0, 6.0)), None));
    }

    #[test]
    fn one_person_from_a_line_with_a_skip() {
        let mut d = doc("[00:01.00 - 00:02.00] A: one\nB: b\nA: two\n[00:05.00 - 00:06.00] A: three\nA: four");
        let mut t = Tap::new(&d, true, Some(0), Some(d.captions[2].id));
        assert_eq!(t.queue, [3, 4, 5]);
        t.skip(&d);
        t.press(7.0);
        t.release(8.0, 1.0, &mut d);
        assert_eq!((t.timed(), t.done, d.captions[3].end), (1, 2, Some(8.0)));
        assert!(t.back(&mut d).is_some());
        assert_eq!(d.captions[3].span(), Some((5.0, 6.0)), "the old time is back");
        assert!(t.back(&mut d).is_none() && t.current() == Some(3));
    }
}
