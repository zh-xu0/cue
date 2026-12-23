//! Runs real ffmpeg renders and compares them with the preview's own drawing.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use cue::export::{run, Kind};
use cue::font::Font;
use cue::layout::place;
use cue::media::{probe, VideoInfo};
use cue::model::{Doc, Style};
use cue::tools::TempDir;
use cue::{raster, transcript};

fn clip(dir: &Path, name: &str, w: u32, h: u32, secs: f32, color: &str) -> VideoInfo {
    let p = dir.join(name);
    let ok = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("color={color}:s={w}x{h}:r=60:d={secs}")])
        .args(["-f", "lavfi", "-i", &format!("sine=440:d={secs}"), "-c:v", "libx264", "-preset", "ultrafast"])
        .args(["-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(&p)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    probe(&p).unwrap()
}

fn doc(text: &str, info: &VideoInfo) -> Doc {
    let mut d = Doc { style: Style::for_frame(info.width, info.height), ..Default::default() };
    let p = transcript::parse(text);
    assert!(p.warnings.is_empty());
    transcript::apply(&p, &mut d);
    d
}

/// One frame as RGBA at full size.
fn frame(path: &Path, t: f64, w: u32, h: u32) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-ss", &format!("{t}"), "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-pix_fmt", "rgba", "-f", "rawvideo", "-"])
        .output()
        .unwrap()
        .stdout;
    assert_eq!(out.len(), (w * h * 4) as usize);
    out
}

/// Bounds (x0, y0, x1, y1) of pixels passing a test.
fn bounds(w: usize, n: usize, hit: impl Fn(usize) -> bool) -> (f32, f32, f32, f32) {
    let (mut a, mut b, mut c, mut d) = (usize::MAX, usize::MAX, 0, 0);
    for i in (0..n).filter(|&i| hit(i)) {
        let (x, y) = (i % w, i / w);
        (a, b, c, d) = (a.min(x), b.min(y), c.max(x), d.max(y));
    }
    assert!(a != usize::MAX, "nothing was drawn");
    (a as f32, b as f32, c as f32, d as f32)
}

fn render(d: &Doc, info: &VideoInfo, kind: Kind, out: PathBuf) -> PathBuf {
    let (font, _) = Font::resolve(d.style.font.as_deref());
    assert_eq!(run(d, &font, info, kind, &out, &AtomicBool::new(false), |_| {}), Ok(true));
    out
}

fn preview_matches(w: u32, h: u32, font: Font, tolerance: f32) {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "it's a, [tést] clip.mp4", w, h, 1.0, "black");
    let mut d = doc("[00:00.10 - 00:00.90] Kai: guys we haven't really made any money today, bro", &info);
    d.style.shadow = false;
    let out = tmp.path().join("out: 日本.mp4".replace(':', ""));
    assert_eq!(run(&d, &font, &info, Kind::Burned { nvenc: false }, &out, &AtomicBool::new(false), |_| {}), Ok(true));
    let px = frame(&out, 0.6, w, h);
    let real = bounds(w as usize, (w * h) as usize, |i| px[i * 4 + 1] > 128);

    let p = &place(&d, &font, w, h)[0];
    let m = raster::text(&font, &p.lines, p.fs, 0.0);
    let mine = bounds(m.w, m.a.len(), |i| m.a[i] > 128);
    let (ox, oy) = (p.x - m.w as f32 / 2.0, p.y - m.h as f32 / 2.0);
    let mine = (mine.0 + ox, mine.1 + oy, mine.2 + ox, mine.3 + oy);
    for (a, b) in [(real.0, mine.0), (real.1, mine.1), (real.2, mine.2), (real.3, mine.3)] {
        assert!((a - b).abs() <= tolerance, "{w}x{h} {}: export {real:?} preview {mine:?}", font.family);
    }
}

#[test]
fn preview_matches_export_landscape() {
    preview_matches(1920, 1080, Font::resolve(None).0, 2.0);
}
#[test]
fn preview_matches_export_vertical() {
    preview_matches(1080, 1920, Font::resolve(None).0, 2.0);
}
#[test]
fn preview_matches_export_bundled_font() {
    preview_matches(1920, 1080, Font::bundled(), 3.0);
}

#[test]
fn burned_export_keeps_format_sound_and_colours() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", 1280, 720, 1.0, "gray");
    let mut d = doc("[00:00.00 - 00:01.00] Kai: MMMM", &info);
    d.speakers[0].color = [0, 255, 0];
    let out = probe(&render(&d, &info, Kind::Burned { nvenc: false }, tmp.path().join("o.mp4"))).unwrap();
    assert_eq!((out.width, out.height, out.fps_text.as_str()), (1280, 720, "60/1"));
    assert!((out.duration - info.duration).abs() < 0.05);
    assert_eq!(out.audio_codec.as_deref(), Some("aac"));
    let px = frame(&out.path, 0.5, 1280, 720);
    let pure = px.chunks_exact(4).filter(|p| p[0] < 25 && p[1] > 235 && p[2] < 25).count();
    assert!(pure > 500, "only {pure} pure green pixels");
}

#[test]
fn overlay_is_transparent_with_straight_colour() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", 1080, 1920, 1.0, "gray");
    let mut d = doc("[00:00.20 - 00:00.80] Kai: MMMM", &info);
    d.speakers[0].color = [120, 230, 255];
    d.style.shadow = false;
    let out = probe(&render(&d, &info, Kind::Overlay, tmp.path().join("o.mov"))).unwrap();
    assert_eq!((out.width, out.height, out.fps_text.as_str()), (1080, 1920, "60/1"));
    assert!((out.duration - info.duration).abs() < 0.05);
    assert!(out.pix_fmt.starts_with("yuva444"));
    assert!(frame(&out.path, 0.0, 1080, 1920).chunks_exact(4).all(|p| p[3] == 0));
    let px = frame(&out.path, 0.5, 1080, 1920);
    assert_eq!(px[3], 0);
    assert!(px.chunks_exact(4).filter(|p| p[3] > 250).count() > 1000);
    // Half-covered edge pixels keep the caption colour rather than going dark.
    let edge: Vec<_> = px.chunks_exact(4).filter(|p| (110..150).contains(&p[3])).collect();
    let mean = edge.iter().map(|p| p[1] as f32).sum::<f32>() / edge.len() as f32;
    assert!(edge.len() > 20 && mean > 200.0, "{} edge pixels, mean green {mean}", edge.len());
}

#[test]
fn refuses_to_overwrite_the_source_and_cancels_cleanly() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", 320, 240, 0.5, "gray");
    let d = doc("[00:00.10 - 00:00.40] Kai: hi", &info);
    let font = Font::bundled();
    let kind = Kind::Burned { nvenc: false };
    assert!(run(&d, &font, &info, kind, &info.path, &AtomicBool::new(false), |_| {}).is_err());
    let out = tmp.path().join("o.mp4");
    assert_eq!(run(&d, &font, &info, kind, &out, &AtomicBool::new(true), |_| {}), Ok(false));
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1, "leftover files");
}
