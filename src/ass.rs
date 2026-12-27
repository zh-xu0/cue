//! Writes the captions as an ASS script for libass (inside ffmpeg) to render.
use crate::effect::{Motion, Steps, PIVOT};
use crate::emoji::{self, Seg, Shape};
use crate::font::{Font, Spot};
use crate::layout::{place, Placed};
use crate::model::{Doc, Style};
use std::fmt::Write;

/// Times here are hundredths of a second. Rounded down from the frame that
/// they fall on, they never miss it. `fps` is none if frames come unevenly.
fn time(t: f64, fps: Option<f64>) -> String {
    let t = fps.map_or(t, |f| (t * f - 0.01).ceil() / f);
    let cs = (t.max(0.0) * 100.0 + 0.001).floor() as u64;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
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
fn steps(steps: &Steps, tags: impl Fn(f32) -> String) -> String {
    let mut out = steps.first().map_or(String::new(), |s| tags(s.1));
    for w in steps.windows(2).filter(|w| w[0].1 != w[1].1) {
        let _ = write!(out, "\\t({},{},{})", w[0].0, w[1].0, tags(w[1].1));
    }
    out
}

/// Where a caption is, and how it moves. The shadow is `off` its place.
fn placed(p: &Placed, m: &Motion, off: f32) -> String {
    let (x, y) = (p.x + off, p.y + off);
    let mut out = match m.rise {
        (0.0, _) => format!("\\pos({x:.2},{y:.2})"),
        (below, ms) => format!("\\move({x:.2},{:.2},{x:.2},{y:.2},0,{ms})", y + below),
    };
    if m.fade != (0, 0) {
        let _ = write!(out, "\\fad({},{})", m.fade.0, m.fade.1);
    }
    if !m.scale.is_empty() {
        out += &steps(&m.scale, |v| format!("\\fscx{0}\\fscy{0}", short(v * 100.0)));
    }
    if !m.turn.is_empty() {
        let _ = write!(out, "\\org({x:.2},{:.2})", y + PIVOT * p.fs);
        // Libass turns the other way.
        out += &steps(&m.turn, |v| format!("\\frz{}", short(-v)));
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

fn event(out: &mut String, p: &Placed, font: &Font, st: &Style, tone: &dyn Fn([u8; 3]) -> [u8; 3], fps: Option<f64>) {
    let (a, b) = (time(p.start, fps), time(p.end, fps));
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
    let (here, behind) = (placed(p, &m, 0.0), placed(p, &m, st.shadow_offset * p.fs));
    if let Some((w, h, r)) = p.back(st) {
        let [r8, g, b8] = tone(st.back_color);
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
            format!("\\bord{:.2}\\3c&H{b:02X}{g:02X}{r:02X}&", st.outline_width * p.fs)
        }
        false => String::new(),
    };
    if st.shadow {
        let blur = st.shadow_blur * p.fs / BLUR_SIGMA;
        let alpha = alpha(st.shadow_opacity);
        let _ = writeln!(
            out,
            "Dialogue: 1,{a},{b},D,,0,0,0,,{{{corner}{behind}\\fs{:.2}\\blur{blur:.2}{}\\1c&H000000&\\alpha&H{alpha:02X}&}}{text}",
            p.fs,
            border([0; 3])
        );
        for (spot, shapes) in &emoji {
            let _ = writeln!(
                out,
                "Dialogue: 1,{a},{b},D,,0,0,0,,{{\\an7{behind}\\blur{blur:.2}{}\\1c&H000000&\\alpha&H{alpha:02X}&\\p4}}{}",
                border([0; 3]),
                drawing(spot, shapes)
            );
        }
    }
    let [r, g, bl] = tone(p.color);
    let _ = writeln!(out, "Dialogue: 2,{a},{b},D,,0,0,0,,{{{corner}{here}\\fs{:.2}{}\\1c&H{bl:02X}{g:02X}{r:02X}&}}{text}", p.fs, border(st.outline_color));
    for (spot, shapes) in &emoji {
        let at = format!("Dialogue: 2,{a},{b},D,,0,0,0,,{{\\an7{here}");
        if st.outline {
            let [r, g, b] = tone(st.outline_color);
            let _ = writeln!(out, "{at}{}\\1c&H{b:02X}{g:02X}{r:02X}&\\p4}}{}", border(st.outline_color), drawing(spot, shapes));
        }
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
pub fn script(doc: &Doc, font: &Font, w: u32, h: u32, hdr: Option<&str>, fps: Option<f64>) -> String {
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
        event(&mut out, &p, font, &doc.style, &tone, fps);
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
        assert_eq!(time(3661.239, None), "1:01:01.23");
        assert_eq!(time(59.9999, Some(30.0)), "0:01:00.00");
        // Every frame is reached exactly, neither early nor late.
        for fps in [24000.0 / 1001.0, 25.0, 30000.0 / 1001.0, 50.0, 60000.0 / 1001.0, 60.0] {
            for n in 1..2000 {
                let text = time(n as f64 / fps, Some(fps));
                let (rest, s) = text.rsplit_once(':').unwrap();
                let m: f64 = rest.rsplit_once(':').unwrap().1.parse().unwrap();
                let t = m * 60.0 + s.parse::<f64>().unwrap();
                assert!(t <= n as f64 / fps + 1e-6 && t > (n - 1) as f64 / fps, "frame {n} at {fps}: {text}");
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
            effects: Vec::new(),
        });
        let a = script(&d, &Font::bundled(), 1920, 1080, None, None);
        assert_eq!(a.matches("Dialogue:").count(), 2);
        assert!(a.contains("\\1c&H332211&"));
        // The shadow is as strong and as soft as the style says.
        let shadow = |d: &Doc| script(d, &Font::bundled(), 1920, 1080, None, None).lines().find(|l| l.starts_with("Dialogue: 1")).unwrap().to_string();
        let blur = |d: &Doc| shadow(d).split_once("\\blur").unwrap().1.split('\\').next().unwrap().parse::<f32>().unwrap();
        d.style.shadow_opacity = 0.2;
        assert!(shadow(&d).contains("\\alpha&HCC&"), "{}", shadow(&d));
        d.style.shadow_blur = 0.05;
        let once = blur(&d);
        d.style.shadow_blur = 0.1;
        assert!(once > 0.0 && (blur(&d) - 2.0 * once).abs() < 0.03);
        d.style.shadow = false;
        assert_eq!(script(&d, &Font::bundled(), 1920, 1080, None, None).matches("Dialogue:").count(), 1);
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
            effects: Vec::new(),
        });
        let text = |d: &Doc| script(d, &Font::bundled(), 1920, 1080, None, None).lines().find(|l| l.starts_with("Dialogue: 2")).unwrap().to_string();
        assert!(text(&d).contains("\\fscx30\\fscy30\\t(0,70,\\fscx120\\fscy120)\\t(70,120,\\fscx100\\fscy100)"), "{}", text(&d));
        assert!(!text(&d).contains("\\frz") && !text(&d).contains("\\fad"));
        d.captions[0].effects = vec![Effect::new(Kind::Shake)];
        assert!(text(&d).contains("\\org(960.00,") && text(&d).matches("\\frz").count() > 10, "{}", text(&d));
        d.style.effects = vec![Effect::new(Kind::SlideIn), Effect::new(Kind::FadeOut)];
        assert!(text(&d).contains("\\move(960.00,") && text(&d).contains("\\fad(200,200)") && !text(&d).contains("\\pos"));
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
            effects: Vec::new(),
        });
        let all = |d: &Doc| script(d, &Font::bundled(), 1920, 1080, None, None);
        assert_eq!(all(&d).matches("oh shit").count(), 2);
        d.censor.level = crate::censor::Level::Medium;
        assert_eq!((all(&d).matches("oh s**t").count(), all(&d).matches("shit").count()), (2, 0));
    }
}
