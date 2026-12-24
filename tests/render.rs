//! Runs real ffmpeg renders and compares them with the preview's own drawing.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use cue::export::{self, run, Card, Format, Kind, State, Video};
use cue::font::Font;
use cue::layout::place;
use cue::media::{self, probe, VideoInfo};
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
    assert_eq!(run(d, &font, info, kind, &out, &AtomicBool::new(false), |_| {}), Ok(Some(out.clone())));
    out
}

fn preview_matches(w: u32, h: u32, font: Font, tolerance: f32) {
    preview_matches_with(w, h, font, tolerance, false);
}

fn preview_matches_with(w: u32, h: u32, font: Font, tolerance: f32, outline: bool) {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "it's a, [tést] clip.mp4", w, h, 1.0, "black");
    let mut d = doc("[00:00.10 - 00:00.90] Kai: guys we haven't really made any money today, bro", &info);
    d.style.shadow = false;
    d.style.outline = outline;
    d.style.outline_color = [255; 3];
    let out = tmp.path().join("out: 日本.mp4".replace(':', ""));
    assert_eq!(run(&d, &font, &info, Kind::Burned(Default::default()), &out, &AtomicBool::new(false), |_| {}), Ok(Some(out.clone())));
    let px = frame(&out, 0.6, w, h);
    let real = bounds(w as usize, (w * h) as usize, |i| px[i * 4 + 1] > 128);

    let p = &place(&d, &font, w, h)[0];
    let mut m = raster::text(&font, &p.lines, p.fs, 20.0);
    if outline {
        m = raster::grow(&m, d.style.outline_width * p.fs);
    }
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
fn preview_matches_export_outline() {
    preview_matches_with(1920, 1080, Font::resolve(None).0, 2.0, true);
}

/// libass has to be told that a font is bold, or it draws another one.
#[test]
fn preview_matches_export_bold_font() {
    let bold = include_bytes!("../assets/NotoSans-Bold.ttf").to_vec();
    preview_matches(1280, 720, Font::from_bytes(bold, None).unwrap(), 2.0);
}

/// Odd sizes, 10-bit and HDR videos all become an MP4 that any player shows.
#[test]
fn unusual_videos_can_be_exported() {
    let tmp = TempDir::new().unwrap();
    let hdr = ["-vf", "setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc"];
    for (name, size, pix, extra) in [("odd", "321x241", "yuv444p", &[][..]), ("ten", "320x240", "yuv420p10le", &[]), ("hdr", "320x240", "yuv420p10le", &hdr)] {
        let path = tmp.path().join(format!("{name}.mkv"));
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", &format!("testsrc2=s={size}:d=0.3"), "-pix_fmt", pix, "-c:v", "libx264"])
            .args(extra)
            .arg(&path)
            .status();
        assert!(made.unwrap().success());
        let info = probe(&path).unwrap();
        assert_eq!(info.hdr.is_some(), name == "hdr");
        assert!(cue::media::grab(&info, 0.0).is_some(), "{name}: no preview");
        let d = doc("[00:00.00 - 00:00.30] Kai: hi", &info);
        let out = probe(&render(&d, &info, Kind::Burned(Default::default()), tmp.path().join(format!("{name}.mp4")))).unwrap();
        assert_eq!((out.width, out.height, out.pix_fmt.as_str(), out.hdr), (320, 240, "yuv420p", None), "{name}");
    }
}

/// A name that cannot be used, as when a player has the old file open.
#[test]
fn a_blocked_name_gets_a_number() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", 320, 240, 0.3, "gray");
    let d = doc("[00:00.00 - 00:00.30] Kai: hi", &info);
    let out = tmp.path().join("o.mp4");
    std::fs::create_dir_all(out.join("in the way")).unwrap();
    let made = run(&d, &Font::bundled(), &info, Kind::Burned(Default::default()), &out, &AtomicBool::new(false), |_| {});
    assert_eq!(made, Ok(Some(tmp.path().join("o (2).mp4"))));
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 3, "leftover files");
}

#[test]
fn burned_export_keeps_format_sound_and_colours() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", 1280, 720, 1.0, "gray");
    let mut d = doc("[00:00.00 - 00:01.00] Kai: MMMM", &info);
    d.speakers[0].color = [0, 255, 0];
    let out = probe(&render(&d, &info, Kind::Burned(Default::default()), tmp.path().join("o.mp4"))).unwrap();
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

/// The box in the export has the size, colour and strength the preview draws.
#[test]
fn background_box_matches_preview() {
    let (w, h) = (1280usize, 720usize);
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", w as u32, h as u32, 1.0, "white");
    let mut d = doc("[00:00.00 - 00:01.00] Kai: guys we haven't really made any money today, bro", &info);
    d.speakers[0].color = [255, 255, 255];
    d.style.shadow = false;
    d.style.back = true;
    d.style.back_round = 0.0;
    let p = place(&d, &Font::resolve(None).0, w as u32, h as u32).remove(0);
    let (bw, bh, _) = p.back(&d.style).unwrap();
    let want = (p.x - bw / 2.0, p.y - bh / 2.0, p.x + bw / 2.0, p.y + bh / 2.0);
    let corner = (want.1 as usize + 3) * w + want.0 as usize + 3;
    let centre = (want.1 as usize + 3) * w + w / 2;
    let burned = |d: &Doc, name: &str| {
        let out = render(d, &info, Kind::Burned(Default::default()), tmp.path().join(name));
        frame(&out, 0.5, w as u32, h as u32)
    };

    let px = burned(&d, "square.mp4");
    let got = bounds(w, w * h, |i| px[i * 4] < 180);
    let got = (got.0, got.1, got.2 + 1.0, got.3 + 1.0);
    for (a, b) in [(got.0, want.0), (got.1, want.1), (got.2, want.2), (got.3, want.3)] {
        assert!((a - b).abs() <= 1.5, "export {got:?}, preview {want:?}");
    }
    // 60% black over white leaves 40% of the light.
    for i in [corner, centre] {
        assert!((px[i * 4] as i32 - 102).abs() < 6, "{:?}", &px[i * 4..i * 4 + 3]);
    }

    d.style.back_round = 1.0;
    let px = burned(&d, "round.mp4");
    assert!(px[corner * 4] > 245 && (px[centre * 4] as i32 - 102).abs() < 6);

    // In the transparent overlay the box keeps its own colour and strength.
    d.style.back_color = [200, 40, 90];
    let out = render(&d, &info, Kind::Overlay, tmp.path().join("o.mov"));
    let px = frame(&out, 0.5, w as u32, h as u32);
    for (got, want) in px[centre * 4..centre * 4 + 4].iter().zip([200, 40, 90, 153]) {
        assert!((*got as i32 - want).abs() < 8, "{:?}", &px[centre * 4..centre * 4 + 4]);
    }
    assert_eq!(px[corner * 4 + 3], 0);
}

#[test]
fn refuses_to_overwrite_the_source_and_cancels_cleanly() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", 320, 240, 0.5, "gray");
    let d = doc("[00:00.10 - 00:00.40] Kai: hi", &info);
    let font = Font::bundled();
    let kind = Kind::Burned(Default::default());
    assert!(run(&d, &font, &info, kind, &info.path, &AtomicBool::new(false), |_| {}).is_err());
    let out = tmp.path().join("o.mp4");
    assert_eq!(run(&d, &font, &info, kind, &out, &AtomicBool::new(true), |_| {}), Ok(None));
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1, "leftover files");
}

#[test]
fn the_sound_is_drawn_where_it_is() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("s.mp4");
    let sound = "sine=300:d=4,volume=8,volume=0:enable='between(t,1,3)'";
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "color=gray:s=320x240:d=4", "-f", "lavfi", "-i", sound])
        .arg(&path)
        .status();
    assert!(made.unwrap().success());
    let wave = cue::media::Wave::start(&probe(&path).unwrap(), || ()).unwrap();
    let clock = std::time::Instant::now();
    while wave.shape(3.5, 3.6, 1)[0] == 0.0 {
        assert!(clock.elapsed().as_secs() < 10);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let s = wave.shape(0.0, 4.0, 8);
    assert!(s[0] > 0.5 && s[7] > 0.5 && s[3] < 0.02 && s[4] < 0.02, "{s:?}");
    assert_eq!(wave.shape(90.0, 91.0, 2), [0.0, 0.0], "past the end is silence");
}

/// Emoji have the same place, size and colours in the preview and the export.
#[test]
fn preview_matches_export_emoji() {
    let tmp = TempDir::new().unwrap();
    for (font, outline) in [(Font::resolve(None).0, false), (Font::bundled(), true)] {
        let (w, h) = (1280, 720);
        let info = clip(tmp.path(), "emoji.mp4", w, h, 1.0, "gray");
        let mut d = doc("[00:00.10 - 00:00.90] Kai: no 😂 way 👨‍👩‍👧 bro 🇹🇭❤️ this is so good 1️⃣👍🏽", &info);
        d.style.shadow = false;
        d.style.outline = outline;
        let p = place(&d, &font, w, h).remove(0);
        let kind = if outline { Kind::Overlay } else { Kind::Burned(Default::default()) };
        let out = tmp.path().join(format!("out.{}", kind.extension()));
        run(&d, &font, &info, kind, &out, &AtomicBool::new(false), |_| {}).unwrap();
        let px = frame(&out, 0.6, w, h);

        let text = raster::text(&font, &p.lines, p.fs, 20.0);
        let spots = font.emoji(&p.lines, p.fs);
        assert_eq!(spots.len(), 6);
        let mine = raster::emoji(&spots, text.w, text.h).unwrap();
        // Blocks of 4 by 4 pixels, so video compression and soft edges do not matter.
        let (ox, oy) = ((p.x - text.w as f32 / 2.0).round() as usize, (p.y - text.h as f32 / 2.0).round() as usize);
        let (mut seen, mut far) = (0, 0);
        for by in 0..text.h / 4 {
            for bx in 0..text.w / 4 {
                let cells = || (0..16).map(move |i| (bx * 4 + i % 4, by * 4 + i / 4));
                if !cells().all(|(x, y)| mine[y * text.w + x][3] == 255) {
                    continue;
                }
                let mean = |of: &dyn Fn(usize, usize) -> u8| cells().map(|(x, y)| of(x, y) as f32).sum::<f32>() / 16.0;
                let apart = (0..3).map(|c| {
                    let a = mean(&|x, y| mine[y * text.w + x][c]);
                    let b = mean(&|x, y| px[((y + oy) * w as usize + x + ox) * 4 + c]);
                    (a - b).abs()
                });
                seen += 1;
                far += (apart.fold(0.0, f32::max) > 40.0) as usize;
            }
        }
        assert!(seen > 300 && far * 20 < seen, "{far} of {seen} blocks differ ({})", font.family);
    }
}

/// H.265 and ProRes keep 10 bits and HDR, and captions keep their colour there.
#[test]
fn other_formats_keep_the_colours() {
    let tmp = TempDir::new().unwrap();
    for (name, size, pix, curve) in [
        ("odd", "321x241", "yuv444p", "bt709"), ("ten", "320x240", "yuv420p10le", "bt709"),
        ("pq", "320x240", "yuv420p10le", "smpte2084"), ("hlg", "320x240", "yuv420p10le", "arib-std-b67"),
    ] {
        let path = tmp.path().join(format!("{name}.mkv"));
        let (prim, space) = if curve == "bt709" { ("bt709", "bt709") } else { ("bt2020", "bt2020nc") };
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", &format!("color=black:s={size}:d=0.3"), "-f", "lavfi", "-i", "sine=d=0.3"])
            .args(["-vf", &format!("format={pix},setparams=color_primaries={prim}:color_trc={curve}:colorspace={space}:range=tv")])
            .args(["-c:v", "libx264", "-c:a", "libopus"])
            .arg(&path)
            .status();
        assert!(made.unwrap().success());
        let info = probe(&path).unwrap();
        let mut d = doc("[00:00.00 - 00:00.30] Kai: hello", &info);
        d.style.pop = false;
        d.style.back = true;
        d.style.back_opacity = 1.0;
        d.style.back_color = [250, 120, 30];
        d.style.back_pad = 1.0;
        for (format, small) in [(Format::H265, false), (Format::H265, true), (Format::ProRes, false)] {
            let kind = Kind::Burned(Video { format, small, card: None });
            let file = render(&d, &info, kind, tmp.path().join(format!("{name}.{}", kind.extension())));
            let out = probe(&file).unwrap();
            let want = match format {
                Format::ProRes => "yuv422p10le",
                _ if name == "odd" => "yuv420p",
                _ => "yuv420p10le",
            };
            assert_eq!((out.width, out.height, out.pix_fmt.as_str(), out.hdr), (320, 240, want, info.hdr), "{name} {format:?}");
            assert!((out.duration - 0.3).abs() < 0.05 && out.audio_codec.is_some());
            assert!(cue::media::grab(&out, 0.1).is_some());
            let box_colour = info.hdr.map_or(d.style.back_color, |c| cue::media::to_hdr(c, d.style.back_color));
            let px = frame(&file, 0.1, 320, 240);
            let same = px.chunks(4).filter(|p| (0..3).all(|i| p[i].abs_diff(box_colour[i]) <= 8)).count();
            assert!(same > 500, "{name} {format:?}: {same} pixels of {box_colour:?}");
        }
    }
}

#[test]
fn white_in_hdr_is_as_bright_as_text_should_be() {
    assert_eq!(cue::media::to_hdr("smpte2084", [255; 3]), [148; 3]);
    assert_eq!(cue::media::to_hdr("arib-std-b67", [255; 3]), [191; 3]);
    assert_eq!(cue::media::to_hdr("smpte2084", [0; 3]), [0; 3]);
}

/// A graphics card that fails, or is not there, never costs anyone the export.
#[test]
fn cards_work_or_the_processor_takes_over() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "a.mp4", 640, 360, 0.5, "gray");
    let d = doc("[00:00.00 - 00:00.40] Kai: hi", &info);
    for format in [Format::H264, Format::H265] {
        let found = Card::find(format);
        for card in [Card::Nvidia, Card::Amd] {
            let out = tmp.path().join(format!("{format:?} {card:?}.mp4"));
            let kind = Kind::Burned(Video { format, small: false, card: Some(card) });
            let job = export::start(&d, &Font::bundled(), &info, kind, &out, || {});
            while matches!(job.state(), State::Running(_)) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert_eq!(job.state(), State::Done(out.clone()));
            assert!(found != Some(card) || !job.without_card.load(std::sync::atomic::Ordering::Relaxed));
            assert_eq!(probe(&out).unwrap().width, 640);
        }
    }
}

/// Fonts from files with several in them, with adjustable weights, and with
/// unusual weights: libass must draw the same one as the preview.
#[test]
fn preview_matches_export_installed_fonts() {
    let all = cue::fonts::installed();
    let adjustable = |p: &Path| std::fs::read(p).is_ok_and(|d| d.windows(4).take(400).any(|w| w == b"fvar"));
    let fonts: Vec<&Path> = all.iter().flat_map(|f| f.faces.iter().map(|x| x.font.as_path())).collect();
    let mut several: Vec<&Path> = fonts.iter().copied().filter(|p| p.to_string_lossy().contains('#')).collect();
    several.sort_by_key(|p| p.file_name());
    several.dedup_by_key(|p| cue::font::split_index(p).0);
    let several = several.iter().take(3);
    let var = all.iter().map(|f| f.font()).filter(|p| adjustable(p)).take(3);
    let black = all.iter().filter_map(|f| f.faces.iter().find(|x| x.name == "Black" || x.name == "Light")).map(|x| x.font.as_path()).take(3);
    let mut wrong = Vec::new();
    for p in several.copied().chain(var).chain(black) {
        println!("{}", p.display());
        let font = Font::open(p).unwrap();
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| preview_matches(1280, 720, font, 3.0))).is_err() {
            wrong.push(p.to_path_buf());
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

fn make(path: &Path, args: &[&str]) -> VideoInfo {
    assert!(Command::new("ffmpeg").args(["-v", "error", "-y"]).args(args).arg(path).status().unwrap().success());
    probe(path).unwrap()
}

/// Editors read the colours of the overlay as HD, so they must be stored so.
#[test]
fn overlay_colours_are_right_in_an_editor() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", 1280, 720, 0.3, "gray");
    let mut d = doc("[00:00.00 - 00:00.30] Kai: MMMM", &info);
    d.style = Style { shadow: false, pop: false, size: 0.4, ..d.style };
    d.speakers[0].color = [0, 255, 0];
    let out = render(&d, &info, Kind::Overlay, tmp.path().join("o.mov"));
    let said = Command::new("ffprobe").args(["-v", "error", "-show_entries", "stream=color_space,color_range", "-of", "csv=p=0"]).arg(&out).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), "tv,bt709");
    // Read as HD whatever the tags say.
    let raw = Command::new("ffmpeg")
        .args(["-v", "error", "-i"]).arg(&out)
        .args(["-frames:v", "1", "-vf", "scale=in_color_matrix=bt709:in_range=tv,format=rgba", "-f", "rawvideo", "-"])
        .output().unwrap().stdout;
    let solid: Vec<_> = raw.chunks(4).filter(|p| p[3] == 255).collect();
    assert!(solid.len() > 1000);
    let off = solid.iter().filter(|p| p[0] > 12 || p[1] < 243 || p[2] > 12).count();
    assert!(off * 50 < solid.len(), "{off} of {} are not green, such as {:?}", solid.len(), solid[solid.len() / 2]);
}

/// A second sound track of a kind that MP4 cannot hold.
#[test]
fn every_sound_track_survives() {
    let tmp = TempDir::new().unwrap();
    let info = make(&tmp.path().join("in.mkv"), &[
        "-f", "lavfi", "-i", "testsrc2=s=320x240:d=0.5", "-f", "lavfi", "-i", "sine=300:d=0.5", "-f", "lavfi", "-i", "sine=600:d=0.5",
        "-map", "0:v", "-map", "1:a", "-map", "2:a", "-c:v", "libx264", "-c:a:0", "aac", "-c:a:1", "wmav2",
    ]);
    assert_eq!(info.tracks, ["aac", "wmav2"]);
    let d = doc("[00:00.00 - 00:00.30] Kai: hi", &info);
    let out = probe(&render(&d, &info, Kind::Burned(Default::default()), tmp.path().join("o.mp4"))).unwrap();
    assert_eq!(out.tracks, ["aac", "aac"]);
}

/// Pixels that are not square are stretched to the shape the video is seen in.
#[test]
fn stretched_pixels_are_shown_as_they_should_be() {
    let tmp = TempDir::new().unwrap();
    let info = make(&tmp.path().join("in.mkv"), &["-f", "lavfi", "-i", "testsrc2=s=720x576:d=0.3", "-vf", "setsar=64/45", "-c:v", "libx264"]);
    assert_eq!((info.width, info.height, info.stretch), (1024, 576, true));
    let d = doc("[00:00.00 - 00:00.30] Kai: hi", &info);
    let out = probe(&render(&d, &info, Kind::Burned(Default::default()), tmp.path().join("o.mp4"))).unwrap();
    assert_eq!((out.width, out.height, out.stretch), (1024, 576, false));
    assert!(cue::media::grab(&info, 0.0).is_some());
}

/// Every caption starts on exactly the frame that shows its time.
#[test]
fn captions_start_on_the_right_frame() {
    let tmp = TempDir::new().unwrap();
    for rate in ["24000/1001", "30", "60000/1001"] {
        let src = format!("color=black:s=320x240:r={rate}:d=1");
        let info = make(&tmp.path().join("in.mp4"), &["-f", "lavfi", "-i", &src, "-c:v", "libx264", "-pix_fmt", "yuv420p"]);
        let mut d = doc("[00:00.30 - 00:00.60] Kai: MMMM", &info);
        d.style = Style { shadow: false, pop: false, size: 0.4, ..d.style };
        for (kind, name) in [(Kind::Burned(Default::default()), "o.mp4"), (Kind::Overlay, "o.mov")] {
            for n in [7u32, 8, 13] {
                d.captions[0].start = Some(n as f64 / info.fps);
                let out = render(&d, &info, kind, tmp.path().join(name));
                let raw = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&out)
                    .args(["-vf", "format=gray", "-fps_mode", "passthrough", "-f", "rawvideo", "-"]).output().unwrap().stdout;
                let first = raw.chunks(320 * 240).position(|f| f.iter().filter(|p| **p > 150).count() > 50);
                assert_eq!(first, Some(n as usize), "{rate} {name}");
                std::fs::remove_file(out).unwrap();
            }
        }
    }
}

/// Plain words first, then what ffmpeg said.
#[test]
fn a_failed_export_is_explained() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "in.mp4", 320, 240, 0.3, "gray");
    let d = doc("[00:00.00 - 00:00.30] Kai: hi", &info);
    let e = run(&d, &Font::bundled(), &info, Kind::Burned(Default::default()), &tmp.path().join("gone/o.mp4"), &AtomicBool::new(false), |_| {}).unwrap_err();
    assert!(e.starts_with("The video, or the folder to save in") && e.contains("\n\n"), "{e}");
}

/// Which number a clip from `counted` shows: every picture has its own shade.
fn number(f: &media::Frame) -> usize {
    let i = (f.h / 2 * f.w + f.w / 2) * 4;
    ((f.rgba[i] as f32 - 20.0) / 8.0).round() as usize
}

/// A clip of 25 pictures, each a little brighter than the one before.
fn counted(path: &Path, rate: &str, more: &[&str]) -> VideoInfo {
    let shades = format!("color=black:s=320x180:r={rate},format=gbrp,geq=r='20+8*mod(N,25)':g='20+8*mod(N,25)':b='20+8*mod(N,25)'");
    let first = ["-f", "lavfi", "-i", &shades, "-frames:v", "25", "-c:v", "libx264", "-qp", "4", "-pix_fmt", "yuv420p"];
    make(path, &[&first[..], &["-bf", "2", "-colorspace", "bt709", "-vf", "scale=out_color_matrix=bt709"], more].concat())
}

#[test]
fn the_paused_picture_is_the_right_one() {
    let tmp = TempDir::new().unwrap();
    for (rate, name) in [("30", "a.mp4"), ("30000/1001", "b.mp4"), ("24000/1001", "c.mkv"), ("25", "d.mov")] {
        let info = counted(&tmp.path().join(name), rate, &[]);
        for n in 0..25 {
            // Just as the arrow keys and typed times ask for it.
            for t in [n as f64 / info.fps, (n as f64 + 0.4) / info.fps] {
                let f = media::grab(&info, t).unwrap_or_else(|| panic!("{name}: nothing at {n}"));
                assert_eq!(number(&f), n, "{name} at {t}");
            }
        }
        assert!(media::grab(&info, info.duration + 5.0).is_some(), "{name}: there is always a last picture");
    }
}

#[test]
fn camcorder_files_show_the_right_moment() {
    let tmp = TempDir::new().unwrap();
    let from = make(&tmp.path().join("a.mp4"), &["-f", "lavfi", "-i", "testsrc2=s=320x180:r=25:d=14", "-c:v", "libx264", "-g", "50", "-qp", "8", "-pix_fmt", "yuv420p"]);
    let ts = tmp.path().join("a.ts");
    let info = make(&ts, &["-i", from.path.to_str().unwrap(), "-c", "copy"]);
    assert!(info.blind && !from.blind);
    for t in [0.0, 3.02, 11.5, 13.9] {
        let (a, b) = (media::grab(&from, t).unwrap(), media::grab(&info, t).expect("a picture"));
        let off = a.rgba.iter().zip(&b.rgba).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.rgba.len() as f64;
        assert!(off < 1.0, "{off} at {t}");
    }
}

#[test]
fn a_picture_from_close_by_comes_first_while_dragging() {
    let tmp = TempDir::new().unwrap();
    let info = make(&tmp.path().join("a.mp4"), &["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=6", "-c:v", "libx264", "-g", "60", "-pix_fmt", "yuv420p"]);
    let s = media::Scrubber::new(&info, || ());
    let wait = std::time::Duration::from_secs(10);
    s.drag(3.5);
    let (near, exact) = (s.frames.recv_timeout(wait).unwrap(), s.frames.recv_timeout(wait).unwrap());
    let same = |a: &media::Frame, t: f64| a.rgba == media::grab(&info, t).unwrap().rgba;
    assert!(same(&near, 2.0) && same(&exact, 3.5));
    s.request(1.0);
    assert!(same(&s.frames.recv_timeout(wait).unwrap(), 1.0), "a single jump goes straight there");
    assert!(s.frames.recv_timeout(std::time::Duration::from_millis(500)).is_err());
}

#[test]
fn a_sound_track_that_nobody_can_read_is_left_out() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("iphone.mp4");
    make(&path, &["-f", "lavfi", "-i", "testsrc2=s=320x180:d=1", "-f", "lavfi", "-i", "sine=300:d=1", "-map", "0", "-map", "1", "-map", "1", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"]);
    // The second track becomes one like Apple's Spatial Audio.
    let mut b = std::fs::read(&path).unwrap();
    for (old, new) in [(b"mp4a", b"apac"), (b"esds", b"dapa")] {
        let at = b.windows(4).rposition(|w| w == old).unwrap();
        b[at..at + 4].copy_from_slice(new);
    }
    std::fs::write(&path, b).unwrap();
    let info = probe(&path).unwrap();
    assert_eq!((info.tracks.len(), info.sound, info.audio_codec.as_deref()), (2, 0, Some("aac")));
    let d = doc("[00:00.10 - 00:00.90] Kai: hello", &info);
    for format in [Format::H264, Format::ProRes] {
        let kind = Kind::Burned(Video { format, ..Default::default() });
        let out = render(&d, &info, kind, tmp.path().join(format!("out.{}", kind.extension())));
        assert_eq!(probe(&out).unwrap().tracks.len(), 1);
    }
}

#[test]
fn files_without_a_length_can_be_opened() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("cut off.mkv");
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=2", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-f", "matroska", "-"])
        .output()
        .unwrap();
    std::fs::write(&path, out.stdout).unwrap();
    let info = probe(&path).unwrap();
    assert!((info.duration - 2.0).abs() < 0.05, "{}", info.duration);
    assert!(media::grab(&info, 1.9).is_some());
}

#[test]
fn colours_of_screen_recordings_are_kept() {
    let tmp = TempDir::new().unwrap();
    let args = ["-f", "lavfi", "-i", "color=0x20c040:s=320x180:d=1", "-c:v", "libx264rgb", "-qp", "0", "-pix_fmt", "rgb24"];
    let info = make(&tmp.path().join("screen.mkv"), &args);
    assert!(info.is_rgb());
    // Without these flags ffmpeg is a little off when it reads 10 bits.
    let exact = |p: &Path| {
        let all = Command::new("ffmpeg")
            .args(["-v", "error", "-ss", "0.7", "-i"])
            .arg(p)
            .args(["-frames:v", "1", "-vf", "scale=flags=accurate_rnd+full_chroma_int,format=rgb24", "-f", "rawvideo", "-"])
            .output()
            .unwrap();
        all.stdout[..3].to_vec()
    };
    let before = exact(&info.path);
    let d = doc("[00:00.10 - 00:00.20] Kai: hello", &info);
    for format in [Format::H264, Format::H265, Format::ProRes] {
        let kind = Kind::Burned(Video { format, ..Default::default() });
        let out = render(&d, &info, kind, tmp.path().join(format!("{format:?}.{}", kind.extension())));
        let seen = exact(&out);
        for (a, b) in seen.iter().zip(&before) {
            assert!(a.abs_diff(*b) <= 2, "{format:?}: {before:?} became {seen:?}");
        }
    }
}

#[test]
fn captions_only_say_which_colours_they_use() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "a.mp4", 320, 180, 1.0, "black");
    let out = render(&doc("[00:00.10 - 00:00.90] Kai: hello", &info), &info, Kind::Overlay, tmp.path().join("o.mov"));
    let seen = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=color_space,color_transfer,color_primaries,pix_fmt", "-of", "csv=p=0"])
        .arg(&out)
        .output()
        .unwrap();
    let seen = String::from_utf8(seen.stdout).unwrap();
    assert!(seen.matches("bt709").count() == 3 && seen.contains("yuva444p"), "{seen}");
}

#[test]
fn old_video_in_half_pictures_has_no_combs() {
    let tmp = TempDir::new().unwrap();
    let args = ["-f", "lavfi", "-i", "testsrc2=s=720x576:r=50:d=1,interlace", "-c:v", "libx264", "-flags", "+ilme+ildct", "-x264opts", "tff=1", "-pix_fmt", "yuv420p"];
    let info = make(&tmp.path().join("dv.mkv"), &args);
    assert!(info.woven, "ffprobe says it is woven");
    let f = media::grab(&info, 0.5).unwrap();
    // In a comb every other line differs from the two around it.
    let grey = |x: usize, y: usize| f.rgba[(y * f.w + x) * 4..][..3].iter().map(|v| *v as i32).sum::<i32>() / 3;
    let comb = |y: usize| (0..f.w).filter(|&x| (grey(x, y) - grey(x, y - 1)) * (grey(x, y) - grey(x, y + 1)) > 900).count();
    let worst = (2..f.h - 2).map(comb).sum::<usize>() as f64 / (f.w * f.h) as f64;
    let raw = media::grab(&VideoInfo { woven: false, ..info.clone() }, 0.5).unwrap();
    assert!(raw.rgba != f.rgba, "it was changed");
    assert!(worst < 0.01, "{worst}");
}

#[test]
fn nearly_steady_video_gets_a_usual_rate() {
    let tmp = TempDir::new().unwrap();
    // One frame a second is left out.
    let a = make(&tmp.path().join("a.mp4"), &["-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=4", "-vf", "select='mod(n,30)'", "-fps_mode", "vfr", "-c:v", "libx264", "-pix_fmt", "yuv420p"]);
    assert_eq!((a.steady.as_str(), a.fps < 29.9), ("30/1", true));
}

#[test]
fn sound_waits_for_the_picture() {
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "a.mp4", 640, 360, 3.0, "blue");
    let mut p = media::Player::start(&info, 1.0, 1.0, 0.0, false).unwrap();
    let begun = std::time::Instant::now();
    let mut first = None;
    while first.is_none() && begun.elapsed().as_secs() < 5 {
        let t = p.time();
        first = p.frame(t).map(|f| (f.t, t));
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (f, t) = first.expect("a picture");
    assert!((f - t).abs() < 0.12, "the picture of {f} was shown at {t}");
}

/// Give it a heavy video in CUE_HEAVY and few processors, with `taskset`.
#[test]
#[ignore = "needs a video that this computer is too slow for"]
fn a_slow_computer_keeps_up_with_the_sound() {
    let info = probe(Path::new(&std::env::var("CUE_HEAVY").unwrap())).unwrap();
    let mut p = media::Player::start(&info, 0.0, 1.0, 0.0, std::env::var_os("CUE_CARD").is_some()).unwrap();
    let begun = std::time::Instant::now();
    let (mut shown, mut worst, mut n) = (0.0, 0.0f64, 0);
    while begun.elapsed().as_secs() < 14 {
        let t = p.time();
        if let Some(f) = p.frame(t) {
            (shown, n) = (f.t, n + 1);
        }
        let late = t - shown;
        if begun.elapsed().as_secs() > 6 {
            worst = worst.max(late);
        }
        if n % 20 == 0 {
            println!("{t:.2}: {late:.2} late");
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    println!("{n} pictures, {worst:.2} s late at worst");
    assert!(worst < 3.0, "{worst}");
}

/// Letters that join, stack, run from right to left or are borrowed from
/// another font: every pixel of the export is as the preview draws it.
#[test]
fn other_languages_look_the_same_in_the_export() {
    let texts = [
        ("thai", "\u{E27}\u{E31}\u{E19}\u{E19}\u{E35}\u{E49}\u{E40}\u{E23}\u{E32}\u{E44}\u{E1B}\u{E17}\u{E30}\u{E40}\u{E25}\u{E17}\u{E35}\u{E48}\u{E20}\u{E39}\u{E40}\u{E01}\u{E47}\u{E15} ok bro"),
        ("arabic", "\u{645}\u{631}\u{62D}\u{628}\u{627} \u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645} 2026 CUE"),
        ("hebrew", "\u{5E9}\u{5DC}\u{5D5}\u{5DD}, 100% \u{1F602}"),
        ("hindi", "\u{928}\u{92E}\u{938}\u{94D}\u{924}\u{947} \u{926}\u{94B}\u{938}\u{94D}\u{924}\u{94B}\u{902} \u{915}\u{93F}"),
        ("japanese", "\u{4ECA}\u{65E5}\u{306F}\u{697D}\u{3057}\u{3044}\u{3067}\u{3059}"),
        ("marks", "cafe\u{301} no\u{308}el"),
    ];
    let (w, h) = (1280, 720);
    let tmp = TempDir::new().unwrap();
    let info = clip(tmp.path(), "a.mp4", w, h, texts.len() as f32, "black");
    let mut d = Doc { style: Style::for_frame(w, h), ..Default::default() };
    let who = d.speaker_index("Kai");
    d.speakers[who].color = [255; 3];
    (d.style.shadow, d.style.pop) = (false, false);
    for (i, (_, text)) in texts.iter().enumerate() {
        let (a, b) = (i as f64, i as f64 + 1.0);
        d.captions.push(cue::model::Caption { id: i as u64, speaker: who, text: text.to_string(), start: Some(a), end: Some(b), pos: None, scale: None, check: false });
    }
    for (kind, font) in [("borrowed", Font::bundled()), ("thick", Font::open(Path::new("cue:Noto Sans Bold")).unwrap())] {
        let out = tmp.path().join(format!("{kind}.mov"));
        assert_eq!(run(&d, &font, &info, Kind::Burned(Default::default()), &out, &AtomicBool::new(false), |_| {}), Ok(Some(out.clone())));
        for (i, p) in place(&d, &font, w, h).iter().enumerate() {
            let real = frame(&out, i as f64 + 0.5, w, h);
            let mut m = raster::text(&font, &p.lines, p.fs, 8.0);
            if let Some(c) = raster::emoji(&font.emoji(&p.lines, p.fs), m.w, m.h) {
                m.a.iter_mut().zip(&c).for_each(|(a, c)| *a = (*a).max(c[1]));
            }
            // The preview's letters as a whole picture.
            let mut mine = vec![0u8; (w * h) as usize];
            let (left, top) = ((p.x - m.w as f32 / 2.0).round() as i32, (p.y - m.h as f32 / 2.0).round() as i32);
            for (k, a) in m.a.iter().enumerate() {
                let (x, y) = (left + (k % m.w) as i32, top + (k / m.w) as i32);
                if (0..w as i32).contains(&x) && (0..h as i32).contains(&y) {
                    mine[(y * w as i32 + x) as usize] = *a;
                }
            }
            if let Ok(dir) = std::env::var("CUE_SHOTS") {
                let grey = |px: Vec<u8>, name: String| {
                    let raw = tmp.path().join("grey");
                    std::fs::write(&raw, px).unwrap();
                    let args = ["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray", "-s", "1280x720", "-i"];
                    Command::new("ffmpeg").args(args).arg(&raw).args(["-vf", "crop=1280:200:0:520"]).arg(Path::new(&dir).join(name)).status().unwrap();
                };
                grey(mine.clone(), format!("lang-{kind}-{}-preview.png", texts[i].0));
                grey(real.chunks(4).map(|c| c[1]).collect(), format!("lang-{kind}-{}-export.png", texts[i].0));
            }
            let ink = mine.iter().filter(|a| **a > 128).count();
            // Different only along the edges, where rounding moves half a pixel.
            let far = |a: usize| {
                let (x, y) = ((a % w as usize) as i32, (a / w as usize) as i32);
                let near = |v: &dyn Fn(usize) -> u8| {
                    let all = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)));
                    let all: Vec<u8> = all.filter(|q| (0..w as i32).contains(&q.0) && (0..h as i32).contains(&q.1)).map(|q| v((q.1 * w as i32 + q.0) as usize)).collect();
                    (*all.iter().min().unwrap(), *all.iter().max().unwrap())
                };
                let (lo, hi) = near(&|i| mine[i]);
                let r = real[a * 4 + 1];
                r > hi.saturating_add(60) || r < lo.saturating_sub(60)
            };
            let wrong = (0..mine.len()).filter(|&a| far(a)).count();
            println!("{kind} {}: {ink} pixels of letters, {wrong} wrong", texts[i].0);
            assert!(ink > 1500, "{kind} {}: hardly anything is drawn", texts[i].0);
            assert!(wrong * 500 < ink, "{kind} {}: {wrong} of {ink} pixels differ", texts[i].0);
        }
    }
}
