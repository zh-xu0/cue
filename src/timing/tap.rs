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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::testing::doc;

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
}
