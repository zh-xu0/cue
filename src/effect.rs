//! How captions move: a list of effects, one on top of the other. Preview and
//! export both use the steps that are worked out here.
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Pop,
    FadeIn,
    SlideIn,
    SwingIn,
    Shake,
    Sway,
    Pulse,
    FadeOut,
    /// From a newer CUE. It is left out.
    #[serde(other)]
    Unknown,
}

/// What one slider of an effect changes, always in whole numbers.
pub struct Setting {
    pub name: &'static str,
    pub from: f32,
    pub to: f32,
    pub usual: f32,
    pub unit: &'static str,
}

const fn setting(name: &'static str, from: f32, to: f32, usual: f32, unit: &'static str) -> Setting {
    Setting { name, from, to, usual, unit }
}

const fn length(usual: f32) -> Setting {
    setting("Length", 40.0, 600.0, usual, " ms")
}

const STRENGTH: Setting = setting("Strength", 10.0, 300.0, 100.0, "%");
const SPEED: Setting = setting("Speed", 25.0, 200.0, 100.0, "%");

impl Kind {
    /// The same order as in the list to choose from, by when they are seen.
    pub const ALL: [(&'static str, &'static [Kind]); 3] = [
        ("When it appears", &[Kind::Pop, Kind::FadeIn, Kind::SlideIn, Kind::SwingIn]),
        ("While it is there", &[Kind::Shake, Kind::Sway, Kind::Pulse]),
        ("When it goes", &[Kind::FadeOut]),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Pop => "Pop",
            Kind::FadeIn => "Fade in",
            Kind::SlideIn => "Slide in",
            Kind::SwingIn => "Swing in",
            Kind::Shake => "Shake",
            Kind::Sway => "Sway",
            Kind::Pulse => "Pulse",
            Kind::FadeOut => "Fade out",
            Kind::Unknown => "Unknown",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Kind::Pop => "Grows with a small bounce",
            Kind::FadeIn => "Becomes visible bit by bit",
            Kind::SlideIn => "Rises to its place",
            Kind::SwingIn => "Swings until it is straight",
            Kind::Shake => "Shivers, for shouting",
            Kind::Sway => "Leans to one side and the other",
            Kind::Pulse => "Beats like a heart",
            Kind::FadeOut => "Disappears bit by bit",
            Kind::Unknown => "",
        }
    }

    /// What its two sliders change. Fading only has a length.
    pub fn settings(self) -> (Option<Setting>, Setting) {
        match self {
            Kind::Pop => (Some(setting("Bounce", 100.0, 160.0, 120.0, "%")), length(120.0)),
            Kind::SlideIn => (Some(setting("Distance", 10.0, 300.0, 80.0, "%")), length(200.0)),
            Kind::SwingIn => (Some(setting("Angle", 5.0, 45.0, 15.0, "°")), length(400.0)),
            Kind::Shake | Kind::Sway | Kind::Pulse => (Some(STRENGTH), SPEED),
            Kind::FadeIn | Kind::FadeOut | Kind::Unknown => (None, length(200.0)),
        }
    }

    pub fn comes_in(self) -> bool {
        Kind::ALL[0].1.contains(&self)
    }
}

/// One effect and where its sliders are.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: Kind,
    #[serde(default)]
    pub amount: f32,
    #[serde(default)]
    pub pace: f32,
}

/// More on top of each other could not be told apart.
pub const MOST: usize = 8;

impl Effect {
    pub fn new(kind: Kind) -> Effect {
        let (amount, pace) = kind.settings();
        Effect { kind, amount: amount.map_or(0.0, |s| s.usual), pace: pace.usual }
    }

    /// What captions do unless something else is chosen.
    pub fn usual() -> Vec<Effect> {
        vec![Effect::new(Kind::Pop)]
    }

    /// Leaves out what this CUE does not know, and numbers that make no sense.
    pub fn sanitize(all: &mut Vec<Effect>) {
        all.retain(|e| e.kind != Kind::Unknown);
        all.truncate(MOST);
        for e in all {
            let (amount, pace) = e.kind.settings();
            e.amount = amount.map_or(0.0, |s| e.amount.clamp(s.from, s.to));
            e.pace = e.pace.clamp(pace.from, pace.to);
        }
    }
}

/// The effects in a style. Older files only have the bounce, as numbers of its own.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Saved {
    effects: Option<Vec<Effect>>,
    pop: Option<bool>,
    overshoot: Option<f32>,
    grow_ms: Option<f32>,
    settle_ms: Option<f32>,
}

pub fn read<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Effect>, D::Error> {
    let s = Saved::deserialize(d)?;
    if let Some(all) = s.effects {
        return Ok(all);
    }
    if s.pop == Some(false) {
        return Ok(Vec::new());
    }
    let amount = (s.overshoot.unwrap_or(1.2) * 100.0).round();
    let pace = s.grow_ms.unwrap_or(70.0) + s.settle_ms.unwrap_or(50.0);
    Ok(vec![Effect { kind: Kind::Pop, amount, pace }])
}

pub fn write<S: Serializer>(all: &[Effect], s: S) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Out<'a> {
        effects: &'a [Effect],
    }
    Out { effects: all }.serialize(s)
}

/// Milliseconds until a caption with these effects has come in.
pub fn entrance(all: &[Effect]) -> u32 {
    all.iter().filter(|e| e.kind.comes_in()).map(|e| e.pace as u32).max().unwrap_or(0)
}

/// How many seconds it takes to show what these effects do, and how long to
/// leave the caption hidden after that if it faded out. One that only comes or
/// goes is shown quickly, or one would wait for the next time.
pub fn showing(all: &[Effect]) -> (f64, f64) {
    let leave = all.iter().filter(|e| e.kind == Kind::FadeOut).map(|e| e.pace as u32).max().unwrap_or(0);
    let there = if all.iter().any(|e| Kind::ALL[1].1.contains(&e.kind)) { 1400 } else { 400 };
    ((entrance(all) + there + leave) as f64 / 1000.0, if leave > 0 { 0.2 } else { 0.0 })
}

/// How large a caption is when it begins to pop in. From nothing at all, its
/// first frame would be empty.
pub const POP_FROM: f32 = 0.3;

/// Milliseconds after a caption appears, each with a value that is reached then.
/// It changes evenly from one to the next.
pub type Steps = Vec<(u32, f32)>;

/// A caption turns around a point this many lines below its centre, so that it
/// also moves from side to side.
pub const PIVOT: f32 = 2.5;

/// How a caption moves from its first moment on. The preview reads its values,
/// and the export hands the same steps to libass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    /// Empty if it stays the same size.
    pub scale: Steps,
    /// Degrees, clockwise. Empty if it stays straight.
    pub turn: Steps,
    /// How long it fades in and out.
    pub fade: (u32, u32),
    /// How far below its place it begins, and how long it takes to get there.
    pub rise: (f32, u32),
    /// How long it is seen.
    pub ms: u32,
}

/// What a caption looks like at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub scale: f32,
    pub turn: f32,
    pub opacity: f32,
    /// Below its place, in video pixels.
    pub below: f32,
}

impl Look {
    pub const STILL: Look = Look { scale: 1.0, turn: 0.0, opacity: 1.0, below: 0.0 };
}

/// Shaking does not go on for ever in a caption that stays for minutes.
const LONGEST: u32 = 20_000;

/// Smaller steps than these would be lost between two pictures of the video.
const STEP: u32 = 30;

/// How a caption moves that is this wide, with lines of the height `fs`, and is
/// seen for so many seconds.
pub fn motion(all: &[Effect], width: f32, fs: f32, secs: f64) -> Motion {
    let ms = (secs * 1000.0) as u32;
    let end = ms.min(LONGEST);
    let mut m = Motion { ms, ..Default::default() };
    let (mut scales, mut turns): (Vec<Steps>, Vec<Steps>) = Default::default();
    // The ends of a long line move as far as those of a short one, or they
    // would run into the line above.
    let lean = |lines: f32, most: f32| (lines / (width / 2.0 / fs).max(1.0)).to_degrees().min(most);
    for e in all {
        let (long, strength) = ((e.pace as u32).max(1), e.amount / 100.0);
        let slower = 100.0 / e.pace.max(1.0);
        match e.kind {
            Kind::Pop => scales.push(vec![(0, POP_FROM), ((long * 7 / 12).max(1), strength), (long.max(2), 1.0)]),
            Kind::FadeIn => m.fade.0 = m.fade.0.max(long),
            Kind::FadeOut => m.fade.1 = m.fade.1.max(long),
            Kind::SlideIn => {
                m.fade.0 = m.fade.0.max(long);
                m.rise = (m.rise.0 + strength * fs, m.rise.1.max(long));
            }
            Kind::SwingIn => {
                let n = (long / STEP).clamp(1, 14);
                let at = |x: f32| -e.amount * (1.0 - x).powi(2) * (x * 1.25 * std::f32::consts::TAU).cos();
                turns.push((0..=n).map(|i| (long * i / n, at(i as f32 / n as f32))).collect());
            }
            Kind::Shake => {
                // Never the same way twice in a row, and not evenly, or a video with
                // few pictures a second would catch it at the same spot each time.
                const TO: [f32; 9] = [1.0, -0.8, 0.5, -1.0, 0.9, -0.4, 0.7, -0.9, 0.3];
                let (step, most) = (((60.0 * slower) as u32).max(STEP), strength * lean(0.11, 3.5));
                let to = (1..).map(|i| i * step).take_while(|t| *t < end).zip(TO.into_iter().cycle());
                turns.push(straight([(0, 0.0)].into_iter().chain(to.map(|(t, v)| (t, v * most))).collect()));
            }
            Kind::Sway => {
                let (round, most) = (1000.0 * slower, strength * lean(0.2, 6.0));
                let step = ((round / 20.0) as u32).max(STEP);
                let at = |t: u32| most * (t as f32 / round * std::f32::consts::TAU).sin();
                turns.push(straight((0..).map(|i| i * step).take_while(|t| *t < end).map(|t| (t, at(t))).collect()));
            }
            Kind::Pulse => {
                // It begins when the caption has come in.
                let (from, part) = (entrance(all), |ms: f32| (ms * slower) as u32);
                let mut to = vec![(0, 1.0)];
                for t in (from + part(150.0)..).step_by(part(650.0) as usize).take_while(|t| t + part(400.0) < end) {
                    to.extend([(t, 1.0), (t + part(120.0), 1.0 + 0.13 * strength), (t + part(400.0), 1.0)]);
                }
                scales.push(to);
            }
            Kind::Unknown => {}
        }
    }
    (m.scale, m.turn) = (stack(scales, |a, b| a * b), stack(turns, |a, b| a + b));
    // Both have to fit in a short caption.
    let fades = m.fade.0 + m.fade.1;
    if fades > ms {
        let part = |f: u32| (f as u64 * ms as u64 / fades as u64) as u32;
        m.fade = (part(m.fade.0), part(m.fade.1));
    }
    m
}

/// Straight again where an effect stops.
fn straight(mut to: Steps) -> Steps {
    to.extend(to.last().map(|l| (l.0 + 60, 0.0)));
    to
}

/// Puts movements on top of each other, with a step wherever one has a step.
fn stack(mut all: Vec<Steps>, both: impl Fn(f32, f32) -> f32) -> Steps {
    if all.len() < 2 {
        return all.pop().unwrap_or_default();
    }
    let mut times: Vec<u32> = all.iter().flatten().map(|s| s.0).collect();
    times.sort_unstable();
    times.dedup();
    let at = |t: u32| all.iter().filter_map(|s| value(s, t as f32)).reduce(&both).unwrap_or_default();
    times.into_iter().map(|t| (t, at(t))).collect()
}

/// The value of these steps at one moment.
fn value(steps: &Steps, ms: f32) -> Option<f32> {
    let next = steps.partition_point(|s| s.0 as f32 <= ms);
    match (next.checked_sub(1).map(|i| steps[i]), steps.get(next)) {
        (Some((a, v)), Some(&(b, w))) => Some(v + (w - v) * (ms - a as f32) / (b - a) as f32),
        (Some((_, v)), None) | (None, Some(&(_, v))) => Some(v),
        (None, None) => None,
    }
}

impl Motion {
    /// `t` seconds after the caption appears.
    pub fn at(&self, t: f64) -> Look {
        let ms = (t * 1000.0).max(0.0) as f32;
        let part = |ms: f32, of: u32| if of > 0 { (ms / of as f32).clamp(0.0, 1.0) } else { 1.0 };
        Look {
            scale: value(&self.scale, ms).unwrap_or(1.0),
            turn: value(&self.turn, ms).unwrap_or(0.0),
            opacity: part(ms, self.fade.0).min(part(self.ms as f32 - ms, self.fade.1)),
            below: self.rise.0 * (1.0 - part(ms, self.rise.1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 100.0;

    fn moves(kinds: &[Kind], width: f32) -> Motion {
        motion(&kinds.iter().map(|k| Effect::new(*k)).collect::<Vec<_>>(), width, FS, 2.0)
    }

    fn all() -> impl Iterator<Item = Kind> {
        Kind::ALL.iter().flat_map(|g| g.1).copied()
    }

    #[test]
    fn captions_pop_fade_slide_or_swing_in() {
        let m = moves(&[Kind::Pop], 500.0);
        assert_eq!((m.at(0.0).scale, m.at(0.07).scale, m.at(0.12)), (POP_FROM, 1.2, Look::STILL));
        let m = moves(&[Kind::FadeIn], 500.0);
        assert_eq!((m.at(0.0).opacity, m.at(0.1).opacity, m.at(0.2)), (0.0, 0.5, Look::STILL));
        let m = moves(&[Kind::SlideIn], 500.0);
        assert_eq!((m.at(0.0).below, m.at(0.1).below, m.at(0.2)), (80.0, 40.0, Look::STILL));
        let m = moves(&[Kind::SwingIn], 500.0);
        assert!(m.at(0.0).turn == -15.0 && m.at(0.16).turn > 3.0 && m.at(0.4) == Look::STILL, "{m:?}");
        let m = moves(&[Kind::FadeOut], 500.0);
        assert_eq!((m.at(0.0), m.at(1.8), m.at(2.0).opacity), (Look::STILL, Look::STILL, 0.0));
        assert!((m.at(1.9).opacity - 0.5).abs() < 0.01);
        assert_eq!(moves(&[], 500.0).at(0.0), Look::STILL);
    }

    #[test]
    fn effects_move_a_little_and_end() {
        for (kind, width) in all().flat_map(|k| [(k, 200.0), (k, 1500.0)]) {
            let m = moves(&[kind], width);
            let looks: Vec<Look> = (45..175).map(|i| m.at(i as f64 / 100.0)).collect();
            let most = |f: &dyn Fn(&Look) -> f32| looks.iter().map(f).fold(0.0, f32::max);
            let (left, right, big) = (most(&|l| -l.turn), most(&|l| l.turn), most(&|l| l.scale));
            assert_eq!(left > 0.5 && right > 0.5, matches!(kind, Kind::Shake | Kind::Sway), "{kind:?} {left} {right}");
            assert_eq!(big > 1.1, kind == Kind::Pulse, "{kind:?} {big}");
            // Its ends stay clear of the line above.
            assert!(left.max(right).to_radians().sin() * width / 2.0 < 0.21 * FS, "{kind:?}");
            assert!(kind == Kind::FadeOut || m.at(60.0) == Look::STILL, "{kind:?}");
        }
        // A caption that stays for an hour does not make an endless list.
        assert!(motion(&[Effect::new(Kind::Shake)], 500.0, FS, 3600.0).turn.len() < 500);
    }

    #[test]
    fn effects_go_on_top_of_each_other() {
        let (sway, shake, pop, pulse) = (moves(&[Kind::Sway], 500.0), moves(&[Kind::Shake], 500.0), moves(&[Kind::Pop], 500.0), moves(&[Kind::Pulse], 500.0));
        let m = moves(&[Kind::Sway, Kind::Shake, Kind::Pop, Kind::FadeOut, Kind::FadeIn], 500.0);
        for t in [0.0, 0.07, 0.33, 0.9, 1.7] {
            let is = m.at(t);
            assert!((is.turn - sway.at(t).turn - shake.at(t).turn).abs() < 0.01 && is.scale == pop.at(t).scale, "{t}: {is:?}");
        }
        assert!(m.at(0.1).opacity < 0.6 && m.at(1.9).opacity < 0.6);
        // The heart begins to beat when all have come in.
        let late = moves(&[Kind::Pulse, Kind::SwingIn], 500.0);
        assert!(pulse.at(0.27).scale > 1.12 && late.at(0.27).scale == 1.0 && late.at(0.67).scale > 1.12);
        // The same one twice moves twice as far.
        let twice = moves(&[Kind::SlideIn, Kind::SlideIn, Kind::Shake, Kind::Shake], 500.0);
        assert_eq!((twice.at(0.0).below, twice.at(0.06).turn), (160.0, 2.0 * shake.at(0.06).turn));
    }

    #[test]
    fn a_short_effect_is_shown_quickly() {
        let long = |kinds: &[Kind]| showing(&kinds.iter().map(|k| Effect::new(*k)).collect::<Vec<_>>());
        for kind in all() {
            let (secs, hidden) = long(&[kind]);
            assert!((secs + hidden < 1.0) != Kind::ALL[1].1.contains(&kind), "{kind:?} {secs}");
            assert_eq!(hidden > 0.0, kind == Kind::FadeOut);
        }
        // Together there is time for each of them.
        assert_eq!(long(&[Kind::FadeIn, Kind::Shake, Kind::FadeOut]), (1.8, 0.2));
    }

    #[test]
    fn steps_go_forwards_wherever_the_sliders_are() {
        for kind in all() {
            let (amount, pace) = kind.settings();
            let amounts = amount.map_or([0.0; 2], |s| [s.from, s.to]);
            for (amount, pace, secs) in
                amounts.into_iter().flat_map(|a| [pace.from, pace.to].map(|p| (a, p))).flat_map(|(a, p)| [0.01, 0.1, 3.0].map(|s| (a, p, s)))
            {
                let mut one = vec![Effect { kind, amount, pace }];
                let m = motion(&[one[0], Effect::new(Kind::Pop), Effect::new(Kind::Sway), Effect::new(Kind::FadeIn)], 700.0, FS, secs);
                assert!([&m.scale, &m.turn].iter().all(|s| s.windows(2).all(|w| w[0].0 < w[1].0)), "{m:?}");
                assert!(m.fade.0 + m.fade.1 <= m.ms, "{m:?}");
                // Where its sliders end is a place it may have in a file.
                let before = one.clone();
                Effect::sanitize(&mut one);
                assert_eq!(one, before);
            }
        }
    }
}
