//! Writes the captions as an ASS script for libass (inside ffmpeg) to render.
use crate::effect::{Motion, Steps, PIVOT};
use crate::emoji::{self, Seg, Shape};
use crate::font::{Font, Spot};
use crate::layout::{place, Placed};
use crate::model::{Doc, Style};
use std::fmt::Write;

/// When the pictures of a video come.
#[derive(Clone, Copy)]
pub enum Beat<'a> {
    /// This many a second.
    Even(f64),
    /// At these times.
    At(&'a [f64]),
    Unknown,
}

/// Times here are hundredths of a second. Rounded down from the picture that
/// they fall on, they never miss it. Also returns how many thousandths they are
/// before it on purpose, which movements have to wait for.
fn time(t: f64, beat: Beat) -> (String, u32) {
    // The first picture that is not too early, and the one before.
    let (t, before) = match beat {
        Beat::Even(f) => {
            let n = (t * f - 0.01).ceil();
            (n / f, (n - 1.0) / f)
        }
        Beat::At(all) => {
            let n = all.partition_point(|p| *p < t - 0.001);
            (all.get(n).copied().unwrap_or(t), if n > 0 { all[n - 1] } else { -1.0 })
        }
        Beat::Unknown => (t, t),
    };
    // Libass counts thousandths, and FFmpeg may tell it one too few.
    let early = (t * 100.0 - 0.1).floor();
    let near = (t * 100.0 + 0.001).floor().max(0.0);
    let cs = if early > before * 100.0 + 0.1 && early >= 0.0 { early } else { near };
    let wait = (near - cs) as u32 * 10;
    let cs = cs as u64;
    (format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100), wait)
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            // A word joiner stops "\N" and friends being read as commands.
            '\\' => out.push_str("\\\u{2060}"),
            c if emoji::hidden(c) => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// A number without needless zeros: these are written many times.
fn short(v: f32) -> String {
    let t = format!("{v:.2}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" {
        "0".into()
    } else {
        t.into()
    }
}

/// Commands that go through these values, one after the other.
fn steps(steps: &Steps, wait: u32, tags: impl Fn(f32) -> String) -> String {
    let mut out = steps.first().map_or(String::new(), |s| tags(s.1));
    for w in steps.windows(2).filter(|w| w[0].1 != w[1].1) {
        let _ = write!(out, "\\t({},{},{})", w[0].0 + wait, w[1].0 + wait, tags(w[1].1));
    }
    out
}

/// Where a caption is, and how it moves. The shadow is `off` its place. Its
/// outline and how soft it is grow with the letters. All movements `wait` for
/// so many thousandths of a second.
fn placed(p: &Placed, m: &Motion, wait: u32, off: f32, outline: f32, blur: f32) -> String {
    let (x, y) = (p.x + off, p.y + off);
    let mut out = match m.rise {
        (0.0, _) => format!("\\pos({x:.2},{y:.2})"),
        (below, ms) => format!("\\move({x:.2},{:.2},{x:.2},{y:.2},{wait},{})", y + below, wait + ms),
    };
    if m.fade != (0, 0) {
        // Not the shorter "\fad", which goes by the end of the line.
        let (from, end) = (if m.fade.0 > 0 { 255 } else { 0 }, wait + m.ms);
        let _ = write!(out, "\\fade({from},0,255,{wait},{},{},{end})", wait + m.fade.0, end as i64 - m.fade.1 as i64);
    }
    let edge = |v: f32| {
        let part = |tag: &str, size: f32| if size > 0.0 { format!("\\{tag}{}", short(size * v)) } else { String::new() };
        part("bord", outline) + &part("blur", blur)
    };
    out += &match m.scale.is_empty() {
        true => edge(1.0),
        false => steps(&m.scale, wait, |v| format!("\\fscx{0}\\fscy{0}{1}", short(v * 100.0), edge(v))),
    };
    if !m.turn.is_empty() {
        let _ = write!(out, "\\org({x:.2},{:.2})", y + PIVOT * p.fs);
        // Libass turns the other way.
        out += &steps(&m.turn, wait, |v| format!("\\frz{}", short(-v)));
    }
    out
}

/// Gaussian sigma that libass produces for `\blur1`.
pub const BLUR_SIGMA: f32 = 0.849_32;

/// A rectangle as ASS drawing commands, in eighths of a pixel.
fn rectangle(w: f32, h: f32, r: f32) -> String {
    let n = |v: f32| (v * 8.0).round() as i32;
    let (w8, h8, r8) = (n(w), n(h), n(r));
    if r8 == 0 {
        return format!("m 0 0 l {w8} 0 {w8} {h8} 0 {h8}");
    }
    // Where the handles of a curve go to make a quarter circle.
    let c = n(r * (1.0 - 0.552_28));
    format!(
        "m {r8} 0 l {a} 0 b {b} 0 {w8} {c} {w8} {r8} l {w8} {d} b {w8} {e} {b} {h8} {a} {h8} \
         l {r8} {h8} b {c} {h8} 0 {e} 0 {d} l 0 {r8} b 0 {c} {c} 0 {r8} 0",
        a = w8 - r8,
        b = w8 - c,
        d = h8 - r8,
        e = h8 - c
    )
}

fn alpha(opacity: f32) -> u8 {
    ((1.0 - opacity.clamp(0.0, 1.0)) * 255.0).round() as u8
}

/// A line of text with a gap, exactly as wide as an emoji, for each emoji.
fn line(font: &Font, text: &str, fs: f32) -> String {
    let face = font.face();
    let space = font.width(&face, " ", fs);
    let mut out = String::new();
    for u in emoji::units(text) {
        match u.emoji {
            None => out.push_str(&escape(u.text)),
            Some(_) => {
                let _ = write!(out, "{{\\fsp{:.3}}}\u{A0}{{\\fsp0}}", font.advance(&face, &u, fs) - space);
            }
        }
    }
    out
}

/// Emoji shapes as ASS drawing commands around the caption's centre.
fn drawing<'a>(spot: &Spot, shapes: impl IntoIterator<Item = &'a Shape>) -> String {
    let n = |[x, y]: [f32; 2]| {
        let v = |v: f32, from: f32| ((from + v * spot.size) * 8.0).round() as i32;
        format!("{} {}", v(x, spot.x), v(y, spot.y))
    };
    let mut out = String::new();
    for seg in shapes.into_iter().flat_map(|s| &s.segs) {
        let _ = match *seg {
            Seg::Move(p) => write!(out, "m {} ", n(p)),
            Seg::Line(p) => write!(out, "l {} ", n(p)),
            Seg::Curve(a, b, p) => write!(out, "b {} {} {} ", n(a), n(b), n(p)),
        };
    }
    out
}

fn event(out: &mut String, p: &Placed, font: &Font, st: &Style, tone: &dyn Fn([u8; 3]) -> [u8; 3], beat: Beat) {
    let ((a, wait), (b, _)) = (time(p.start, beat), time(p.end, beat));
    if a == b {
        return;
    }
    let text = p.lines.iter().map(|l| line(font, l, p.fs)).collect::<Vec<_>>().join("\\N");
    // The font's own weight, or libass makes it bolder. In a style, every
    // number but zero would mean bold.
    let text = format!("{{\\b{}}}{text}", font.weight);
    // Letters that join or come from another font are drawn as shapes, exactly
    // as in the preview.
    let (corner, text) = match font.outlines(&p.lines, p.fs) {
        Some(o) => {
            let whole = Shape { color: [0, 0, 0, 255], segs: o.concat() };
            ("\\an7", format!("{{\\p4}}{}", drawing(&Spot { glyph: Default::default(), x: 0.0, y: 0.0, size: 1.0 }, [&whole])))
        }
        None => ("", text),
    };
    let emoji: Vec<(Spot, Vec<Shape>)> = font
        .emoji(&p.lines, p.fs)
        .into_iter()
        .map(|s| {
            let shapes = emoji::shapes(s.glyph);
            (s, shapes)
        })
        .collect();
    let m = p.motion(p.end - p.start);
    let outline = if st.outline { st.outline_width * p.fs } else { 0.0 };
    let here = placed(p, &m, wait, 0.0, outline, 0.0);
    let behind = placed(p, &m, wait, st.shadow_offset * p.fs, outline, st.shadow_blur * p.fs / BLUR_SIGMA);
    if let Some((w, h, r)) = p.back(st) {
        let [r8, g, b8] = tone(st.back_color);
        let here = placed(p, &m, wait, 0.0, 0.0, 0.0);
        let _ = writeln!(
            out,
            "Dialogue: 0,{a},{b},D,,0,0,0,,{{{here}\\1c&H{b8:02X}{g:02X}{r8:02X}&\\1a&H{:02X}&\\p4}}{}",
            alpha(st.back_opacity),
            rectangle(w, h, r)
        );
    }
    let border = |c: [u8; 3]| match st.outline {
        true => {
            let [r, g, b] = tone(c);
            format!("\\3c&H{b:02X}{g:02X}{r:02X}&")
        }
        false => String::new(),
    };
    if st.shadow {
        let alpha = alpha(st.shadow_opacity);
        let _ = writeln!(out, "Dialogue: 1,{a},{b},D,,0,0,0,,{{{corner}{behind}\\fs{:.2}{}\\1c&H000000&\\alpha&H{alpha:02X}&}}{text}", p.fs, border([0; 3]));
        for (spot, shapes) in &emoji {
            let _ = writeln!(
                out,
                "Dialogue: 1,{a},{b},D,,0,0,0,,{{\\an7{behind}{}\\1c&H000000&\\alpha&H{alpha:02X}&\\p4}}{}",
                border([0; 3]),
                drawing(spot, shapes)
            );
        }
    }
    let [r, g, bl] = tone(p.color);
    let _ = writeln!(out, "Dialogue: 2,{a},{b},D,,0,0,0,,{{{corner}{here}\\fs{:.2}{}\\1c&H{bl:02X}{g:02X}{r:02X}&}}{text}", p.fs, border(st.outline_color));
    for (spot, shapes) in &emoji {
        let at = |here: &str| format!("Dialogue: 2,{a},{b},D,,0,0,0,,{{\\an7{here}");
        if st.outline {
            let [r, g, b] = tone(st.outline_color);
            let _ = writeln!(out, "{}{}\\1c&H{b:02X}{g:02X}{r:02X}&\\p4}}{}", at(&here), border(st.outline_color), drawing(spot, shapes));
        }
        let at = at(&placed(p, &m, wait, 0.0, 0.0, 0.0));
        for shape in shapes {
            let [r, g, b, a] = shape.color;
            let [r, g, b] = tone([r, g, b]);
            let _ = writeln!(out, "{at}\\1c&H{b:02X}{g:02X}{r:02X}&\\1a&H{:02X}&\\p4}}{}", 255 - a, drawing(spot, [shape]));
        }
    }
}

/// The font is called this in the script, whatever its own name is. So libass
/// cannot mistake another font of the same family for it.
pub const FONT: &str = "CUE Caption Font";

/// `hdr` is the brightness curve of the video that is written, if it is HDR.
pub fn script(doc: &Doc, font: &Font, w: u32, h: u32, hdr: Option<&str>, beat: Beat) -> String {
    let tone = |c| hdr.map_or(c, |curve| crate::media::to_hdr(curve, c));
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nLayoutResX: {w}\nLayoutResY: {h}\n\
         WrapStyle: 2\nScaledBorderAndShadow: yes\nYCbCr Matrix: None\nKerning: no\n\n\
         [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, \
         Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, \
         Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: D,{FONT},100,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,5,0,0,0,1\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );
    for p in place(doc, font, w, h) {
        event(&mut out, &p, font, &doc.style, &tone, beat);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::{Effect, Kind};
    use crate::model::Caption;

    #[test]
    fn times_and_escaping() {
        assert_eq!(time(3661.239, Beat::Unknown).0, "1:01:01.23");
        assert_eq!(time(59.9999, Beat::Even(30.0)), ("0:00:59.99".into(), 10));
        assert_eq!(time(0.0, Beat::Even(30.0)), ("0:00:00.00".into(), 0));
        // Every frame is reached exactly, neither early nor late.
        for fps in [24000.0 / 1001.0, 25.0, 30000.0 / 1001.0, 50.0, 60000.0 / 1001.0, 60.0] {
            let all: Vec<f64> = (0..2000).map(|n| n as f64 / fps).collect();
            for n in 1..2000 {
                let text = time(n as f64 / fps, Beat::Even(fps)).0;
                assert_eq!(text, time((n as f64 - 0.4) / fps, Beat::At(&all)).0);
                let (rest, s) = text.rsplit_once(':').unwrap();
                let m: f64 = rest.rsplit_once(':').unwrap().1.parse().unwrap();
                let t = m * 60.0 + s.parse::<f64>().unwrap();
                assert!(t > (n - 1) as f64 / fps, "frame {n} at {fps}: {text}");
                // The way FFmpeg tells libass the time, in files that count like this.
                for unit in [15360.0, 24000.0, 90000.0] {
                    let told = ((n as f64 / fps * unit).round() * (1.0 / unit) * 1000.0) as i64;
                    assert!((t * 1000.0).round() as i64 <= told, "frame {n} at {fps}: {text}, {told}");
                }
            }
        }
        assert_eq!(escape("a{b}\\N"), "a\\{b\\}\\\u{2060}N");
    }

    #[test]
    fn colour_order_and_two_events() {
        let mut d = Doc::default();
        let s = d.speaker_index("K");
        d.speakers[s].color = [0x11, 0x22, 0x33];
        d.captions.push(Caption {
            id: 1,
            speaker: s,
            text: "hi".into(),
            start: Some(0.0),
            end: Some(1.0),
            pos: None,
            scale: None,
            check: false,
            unsure: false,
            effects: Vec::new(),
        });
        let a = script(&d, &Font::bundled(), 1920, 1080, None, Beat::Unknown);
        assert_eq!(a.matches("Dialogue:").count(), 2);
        assert!(a.contains("\\1c&H332211&"));
        // The shadow is as strong and as soft as the style says.
        let shadow = |d: &Doc| script(d, &Font::bundled(), 1920, 1080, None, Beat::Unknown).lines().find(|l| l.starts_with("Dialogue: 1")).unwrap().to_string();
        let blur = |d: &Doc| shadow(d).split_once("\\blur").unwrap().1.split('\\').next().unwrap().parse::<f32>().unwrap();
        d.style.shadow_opacity = 0.2;
        assert!(shadow(&d).contains("\\alpha&HCC&"), "{}", shadow(&d));
        d.style.shadow_blur = 0.05;
        let once = blur(&d);
        d.style.shadow_blur = 0.1;
        assert!(once > 0.0 && (blur(&d) - 2.0 * once).abs() < 0.03);
        d.style.shadow = false;
        assert_eq!(script(&d, &Font::bundled(), 1920, 1080, None, Beat::Unknown).matches("Dialogue:").count(), 1);
    }

    #[test]
    fn movements_are_the_same_steps_as_in_the_preview() {
        let mut d = Doc::default();
        let s = d.speaker_index("K");
        d.captions.push(Caption {
            id: 1,
            speaker: s,
            text: "hi".into(),
            start: Some(0.0),
            end: Some(1.0),
            pos: None,
            scale: None,
            check: false,
            unsure: false,
            effects: Vec::new(),
        });
        let text = |d: &Doc| script(d, &Font::bundled(), 1920, 1080, None, Beat::Unknown).lines().find(|l| l.starts_with("Dialogue: 2")).unwrap().to_string();
        assert!(text(&d).contains("\\fscx30\\fscy30\\t(0,70,\\fscx120\\fscy120)\\t(70,120,\\fscx100\\fscy100)"), "{}", text(&d));
        assert!(!text(&d).contains("\\frz") && !text(&d).contains("\\fad"));
        d.captions[0].effects = vec![Effect::new(Kind::Shake)];
        assert!(text(&d).contains("\\org(960.00,") && text(&d).matches("\\frz").count() > 10, "{}", text(&d));
        d.style.effects = vec![Effect::new(Kind::SlideIn), Effect::new(Kind::FadeOut)];
        assert!(text(&d).contains("\\move(960.00,") && text(&d).contains("\\fade(255,0,255,0,200,800,1000)") && !text(&d).contains("\\pos"));
        // The outline and the shadow grow with the letters.
        (d.style.effects, d.style.outline) = (Style::default().effects, true);
        d.captions[0].effects.clear();
        let bord = d.style.outline_width * place(&d, &Font::bundled(), 1920, 1080)[0].fs;
        let all = script(&d, &Font::bundled(), 1920, 1080, None, Beat::Unknown);
        for line in all.lines().filter(|l| l.starts_with("Dialogue")) {
            assert!(
                line.contains(&format!("\\fscy30\\bord{}", short(bord * 0.3))) && line.contains(&format!("\\fscy120\\bord{}", short(bord * 1.2))),
                "{line}"
            );
            assert_eq!(line.matches("\\blur").count(), if line.starts_with("Dialogue: 1") { 3 } else { 0 }, "{line}");
        }
        d.style.outline = false;
        // A line that begins a little before its picture does not run ahead of it.
        (d.captions[0].start, d.captions[0].end) = (Some(2.0), Some(3.0));
        let even = script(&d, &Font::bundled(), 1920, 1080, None, Beat::Even(25.0));
        assert!(even.contains("0:00:01.99,") && even.contains("\\fscx30\\fscy30\\t(10,80,\\fscx120\\fscy120)"), "{even}");
        d.style.effects = vec![Effect::new(Kind::SlideIn), Effect::new(Kind::FadeOut)];
        let even = script(&d, &Font::bundled(), 1920, 1080, None, Beat::Even(25.0));
        assert!(even.contains(",10,210)\\fade(255,0,255,10,210,810,1010)"), "{even}");
        (d.style.effects, d.captions[0].effects) = Default::default();
        assert!(!text(&d).contains("\\t(") && !text(&d).contains("\\fscx") && text(&d).contains("\\pos(960.00,"));
    }

    #[test]
    fn swear_words_have_stars_in_the_video() {
        let mut d = Doc::default();
        let s = d.speaker_index("K");
        d.captions.push(Caption {
            id: 1,
            speaker: s,
            text: "oh shit".into(),
            start: Some(0.0),
            end: Some(1.0),
            pos: None,
            scale: None,
            check: false,
            unsure: false,
            effects: Vec::new(),
        });
        let all = |d: &Doc| script(d, &Font::bundled(), 1920, 1080, None, Beat::Unknown);
        assert_eq!(all(&d).matches("oh shit").count(), 2);
        d.censor.level = crate::censor::Level::Medium;
        assert_eq!((all(&d).matches("oh s**t").count(), all(&d).matches("shit").count()), (2, 0));
    }
}
