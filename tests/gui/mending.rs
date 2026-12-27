//! What the big check of version 1.6.0 found, so that it stays repaired.
use super::fixes::ready;
use super::*;
use cue::app::Ask;
use cue::effect::{Effect, Kind};
use cue::raster;
use cue::timing::{Listener, Status};

// ---- the preview

/// The pixels of the first caption on the screen, beside how much of each its
/// letters cover. The picture of the video is of one colour.
fn letters(h: &mut H, picture: u8, t: f64) -> Vec<(u8, u8)> {
    app(h).select_only(None);
    app(h).t = t;
    h.hover_at(pos2(5.0, 5.0));
    let plain = egui::ColorImage::filled([4, 4], egui::Color32::from_gray(picture));
    let plain = h.ctx.load_texture("plain", plain, egui::TextureOptions::LINEAR);
    // The real picture may still be on its way.
    while app(h).picture.as_ref().is_none_or(|p| p.id() != plain.id()) {
        app(h).picture = Some(plain.clone());
        h.step();
    }
    let seen = h.render().unwrap();
    let a = app(h);
    let (p, k, st) = (a.layout()[0].clone(), a.stage.width() / a.info.as_ref().unwrap().width as f32, &a.doc.style);
    let fs = p.fs * k;
    let border = if st.outline { st.outline_width * fs } else { 0.0 };
    let m = raster::text(&a.font, &p.lines, fs, st.shadow_blur * fs * 3.0 + border + 2.0);
    let at = (a.stage.min + vec2(p.x, p.y) * k - vec2(m.w as f32, m.h as f32) / 2.0).round();
    let all = (0..m.a.len()).map(|i| (at.x as u32 + (i % m.w) as u32, at.y as u32 + (i / m.w) as u32));
    all.zip(&m.a).map(|((x, y), a)| (seen.get_pixel(x, y).0[1], *a)).collect()
}

#[test]
fn letters_are_sharp_and_nothing_shines_through_them() {
    let (mut h, _d, _v) = ready(6, "[00:01.00 - 00:04.00] Kai: guys we need money\n");
    settle(&mut h);
    let a = app(&mut h);
    a.doc.speakers[0].color = [255; 3];
    (a.doc.style.shadow, a.doc.style.effects) = (false, vec![]);
    h.run_steps(2);
    // White letters on black are exactly as bright as they are covered.
    let off = letters(&mut h, 0, 2.0).iter().filter(|(seen, a)| seen.abs_diff(*a) > 6).count();
    assert_eq!(off, 0, "soft letters");
    // Half visible, with a black outline and in front of white: still white.
    let a = app(&mut h);
    (a.doc.style.outline, a.doc.style.outline_color, a.doc.style.effects) = (true, [0; 3], vec![Effect::new(Kind::FadeIn)]);
    h.run_steps(2);
    let all = letters(&mut h, 255, 1.1);
    assert!(all.iter().any(|(seen, a)| *a == 0 && (90..200).contains(seen)), "the outline is half visible");
    let dark = all.iter().filter(|(seen, a)| *a == 255 && *seen < 245).count();
    assert_eq!(dark, 0, "the outline shines through");
}

// ---- listening

#[test]
fn the_question_about_listening_goes_when_that_is_done() {
    let (mut h, _d, _v) = ready(3, "[00:01.00 - 00:02.00] Kai: hi\n");
    app(&mut h).listener =
        Some(Listener { status: std::sync::Arc::new(std::sync::Mutex::new(Status::Working("Listening".into()))), cancel: Default::default() });
    app(&mut h).ask = Some(Ask::Busy);
    h.run_steps(2);
    assert!(h.query_by_label("CUE is still listening").is_some());
    *app(&mut h).listener.as_ref().unwrap().status.lock().unwrap() = Status::Cancelled;
    h.run_steps(3);
    assert!(app(&mut h).ask.is_none());
}

#[test]
fn the_language_is_remembered() {
    let (mut h, _d, _v) = ready(3, "[00:01.00 - 00:02.00] Kai: hi\n");
    app(&mut h).dialog = Some(Dialog::Timing);
    settle(&mut h);
    click(&mut h, "Language");
    settle(&mut h);
    click(&mut h, "Chinese");
    settle(&mut h);
    assert_eq!(app(&mut h).language, "zh");
    app(&mut h).shut_down();
    let again = App::with_settings(&egui::Context::default(), app(&mut h).settings_file.clone());
    assert_eq!(again.language, "zh");
    assert_eq!(cue::timing::language(Some("nonsense")), "en");
}

/// A damaged file may say that it is hundreds of years long.
#[test]
fn an_endless_video_does_not_stop_the_window() {
    let (mut h, _d, _v) = ready(3, "[00:01.00 - 00:02.00] Kai: hi\n");
    app(&mut h).info.as_mut().unwrap().duration = 9e12;
    let begun = Instant::now();
    h.run_steps(5);
    assert!(begun.elapsed().as_secs() < 5, "{:?}", begun.elapsed());
}
