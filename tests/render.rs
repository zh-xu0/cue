//! Runs real ffmpeg renders and compares them with the preview's own drawing.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use cue::export::{self, run, Card, Format, Kind, State, Video};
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
        if std::panic::catch_unwind(|| preview_matches(1280, 720, font, 3.0)).is_err() {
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
