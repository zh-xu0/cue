//! Keeps players ready for the places where the video may have to play next.
//! Starting one takes ffmpeg up to a second, and nobody likes to wait for that.
use crate::media::{Player, VideoInfo};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Where a player begins, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub t: f64,
    pub speed: f64,
    /// The graphics card may help.
    pub card: bool,
}

/// How much a player can leave out without anybody noticing, in seconds.
pub const LEAP: f64 = 0.5;

impl Start {
    /// Whether a player that waits here is also good for that place.
    fn serves(&self, to: &Start) -> bool {
        (self.speed, self.card) == (to.speed, to.card) && (0.0..LEAP).contains(&(to.t - self.t))
    }
}

#[derive(Default)]
struct Shelf {
    /// The places, each with how long all of them have to stay the same before
    /// it is worth the effort.
    wanted: Vec<(Start, Duration)>,
    since: Option<Instant>,
    ready: Vec<(Start, Player)>,
    /// The one that is being made right now.
    making: Option<Start>,
    over: bool,
}

type Shared = Arc<(Mutex<Shelf>, Condvar)>;

pub struct Standby(Shared);

impl Standby {
    pub fn new(info: &VideoInfo) -> Standby {
        let shelf = Shared::default();
        let (s, info) = (shelf.clone(), info.clone());
        // Always the same thread, as ffmpeg ends with the one that started it.
        std::thread::spawn(move || tend(&s, &info));
        Standby(shelf)
    }

    /// Says where the video may have to play next. All other players go.
    pub fn want(&self, places: Vec<(Start, Duration)>) {
        let mut g = self.0 .0.lock().unwrap();
        if g.wanted != places {
            (g.wanted, g.since) = (places, Some(Instant::now()));
            self.0 .1.notify_all();
        }
    }

    /// Puts back one that stands still now, for when it goes on.
    pub fn keep(&self, at: Start, p: Player) {
        if p.fit() {
            let mut g = self.0 .0.lock().unwrap();
            g.wanted = vec![(at, Duration::ZERO)];
            g.ready.push((at, p));
        }
    }

    /// The player for this place, if there is one. It may still need a moment
    /// for its first picture, but less than a new one.
    pub fn take(&self, at: &Start) -> Option<Player> {
        let mut g = self.0 .0.lock().unwrap();
        if g.making.is_some_and(|m| m.serves(at)) {
            g = self.0 .1.wait_timeout_while(g, Duration::from_secs(1), |g| g.making.is_some()).unwrap().0;
        }
        let good = g.ready.iter().enumerate().filter(|(_, r)| r.0.serves(at) && r.1.fit());
        let i = good.max_by(|a, b| a.1 .0.t.total_cmp(&b.1 .0.t))?.0;
        // Another one is made only when this place is wanted once more.
        g.wanted.clear();
        Some(g.ready.swap_remove(i).1)
    }

    /// Whether one is ready for this place.
    pub fn waits(&self, at: &Start) -> bool {
        self.0 .0.lock().unwrap().ready.iter().any(|r| r.0.serves(at))
    }

    /// Where players are ready now.
    pub fn places(&self) -> Vec<f64> {
        self.0 .0.lock().unwrap().ready.iter().map(|r| r.0.t).collect()
    }
}

impl Drop for Standby {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap().over = true;
        self.0 .1.notify_all();
    }
}

fn tend((shelf, bell): &(Mutex<Shelf>, Condvar), info: &VideoInfo) {
    let mut g = shelf.lock().unwrap();
    while !g.over {
        let Shelf { wanted, ready, .. } = &mut *g;
        let gone: Vec<_> = ready.extract_if(.., |r| !r.1.fit() || !wanted.iter().any(|w| r.0.serves(&w.0))).collect();
        if !gone.is_empty() {
            drop(g);
            drop(gone);
            g = shelf.lock().unwrap();
            continue;
        }
        let rest = g.since.map_or(Duration::ZERO, |s| s.elapsed());
        let missing = g.wanted.iter().filter(|w| !g.ready.iter().any(|r| r.0.serves(&w.0)));
        g = match missing.min_by_key(|w| w.1).copied() {
            None => bell.wait(g).unwrap(),
            Some((_, after)) if rest < after => bell.wait_timeout(g, after - rest).unwrap().0,
            Some((to, _)) => {
                // Perhaps one can do for two places.
                let from = g.wanted.iter().map(|w| w.0).filter(|w| w.serves(&to)).min_by(|a, b| a.t.total_cmp(&b.t)).unwrap_or(to);
                g.making = Some(from);
                drop(g);
                let made = Player::waiting(info, from.t, from.speed, from.card);
                g = shelf.lock().unwrap();
                g.making = None;
                bell.notify_all();
                match made {
                    Ok(p) => g.ready.push((from, p)),
                    // Trying the same again would not help.
                    Err(_) if !g.over => g = bell.wait(g).unwrap(),
                    Err(_) => {}
                }
                g
            }
        };
    }
    // Windows wants the sound of a player gone before the thread that made it.
    let left = std::mem::take(&mut g.ready);
    drop(g);
    drop(left);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::tests::{made, next};
    use crate::tools::TempDir;

    /// Waits until players are ready for exactly these places.
    fn until(s: &Standby, places: &[f64]) {
        let begun = Instant::now();
        while s.places() != places {
            assert!(begun.elapsed().as_secs() < 20, "{:?} instead of {places:?}", s.places());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_player_waits_where_the_video_may_go_on() {
        let dir = TempDir::new().unwrap();
        let info = made(dir.path(), "v.mp4", "testsrc2=s=1280x720:r=30:d=12", &["-g", "300"]);
        let s = Standby::new(&info);
        let at = |t: f64| Start { t, speed: 1.0, card: true };
        let (soon, later) = (Duration::from_millis(50), Duration::from_millis(400));
        // Not while the playhead moves.
        for n in 0..20 {
            s.want(vec![(at(n as f64 / 10.0), soon)]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(s.places().is_empty(), "{:?}", s.places());
        s.want(vec![(at(9.0), soon)]);
        until(&s, &[9.0]);
        assert!(s.take(&at(8.9)).is_none() && s.take(&at(9.6)).is_none());
        assert!(s.take(&Start { speed: 2.0, ..at(9.0) }).is_none());
        std::thread::sleep(Duration::from_millis(1500));
        let mut p = s.take(&at(9.0)).unwrap();
        p.go(9.0, 0.0);
        let (t, took) = next(&mut p);
        assert!(t == 9.0 && took.as_millis() < 150, "{t} after {took:?}");
        // One that has stopped waits as well, and another at the start of the caption.
        p.rest();
        s.keep(at(9.0), p);
        s.want(vec![(at(9.0), soon), (at(5.0), later)]);
        until(&s, &[9.0, 5.0]);
        s.want(Vec::new());
        until(&s, &[]);
        // One is enough for both if they are close together.
        s.want(vec![(at(6.2), soon), (at(6.0), later)]);
        until(&s, &[6.0]);
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(s.places(), [6.0]);
        let mut p = s.take(&at(6.2)).unwrap();
        p.go(6.2, 0.0);
        assert!((next(&mut p).0 - 6.2).abs() < 0.07);
    }
}
