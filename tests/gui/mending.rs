//! What the big check of version 1.6.0 found, so that it stays repaired.
use super::fixes::ready;
use super::looks::{pixels, tab};
use super::*;
use cue::app::Ask;
use cue::effect::{Effect, Kind};
use cue::raster;
use cue::timing::{Listener, Status};
use cue::ui;
use eframe::egui::{accesskit::Role, Rect};

const TWO: &str = "[00:01.00 - 00:02.00] Kai: we need money\n[00:02.00 - 00:02.40] Zach: no money\n";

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

// ---- the windows

#[test]
fn a_long_name_stays_inside_the_panel() {
    let long = "Zacharias Bartholomew Longname-Featherstonehaugh the Third";
    let (mut h, _d, _v) = ready(3, &format!("{TWO}[00:02.00 - 00:02.50] {long}: hi\n"));
    let id = app(&mut h).doc.captions[2].id;
    app(&mut h).doc.speakers[2].name = long.into();
    app(&mut h).select_only(Some(id));
    settle(&mut h);
    for label in ["Delete this caption", "This one", "End here"] {
        let r = h.get_by_label(label).rect();
        assert!(r.right() <= 1318.0, "{label}: {r:?}");
    }
}

/// In the smallest window the video still has to be seen while tapping.
#[test]
fn the_strip_for_tapping_leaves_room_for_the_video() {
    let (mut h, _d, _v) = ready(3, TWO);
    h.set_size(vec2(960.0, 480.0));
    app(&mut h).start_tap(true);
    settle(&mut h);
    let video = app(&mut h).stage;
    assert!(video.height() > 95.0, "{video:?}");
    let (hint, buttons) = (h.get_by_label("Press Space to start").rect(), h.get_by_label("Finish").rect());
    assert!(hint.top() > video.bottom() && hint.bottom() <= buttons.top(), "{hint:?} {buttons:?}");
}

#[test]
fn nothing_shows_through_where_a_file_is_dropped() {
    let mut h = start();
    settle(&mut h);
    let title = h.get_by_label("CUE").rect();
    h.input_mut().hovered_files.push(Default::default());
    h.step();
    let line = pixels(&mut h, title.left_center(), title.right_center());
    assert!(line.iter().all(|c| *c == line[0]), "{line:?}");
}

#[test]
fn the_window_for_colours_has_even_margins() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).dialog = Some(Dialog::Colours);
    settle(&mut h);
    let left = h.get_all_by_label_contains("Colour of Kai").next().unwrap().rect().left();
    let right = h.get_all_by_label("Remove Kai").last().unwrap().rect().right();
    assert!((left - (1360.0 - right)).abs() < 8.0, "{left} and {}", 1360.0 - right);
}

/// Only one button of a window has the main colour, and Enter presses that one.
#[test]
fn the_window_for_timing_has_one_main_button() {
    let (mut h, _d, _v) = ready(3, "Kai: one\nZach: two\n");
    app(&mut h).dialog = Some(Dialog::Timing);
    settle(&mut h);
    let mut main = |label: &str| {
        let r = h.get_by_role_and_label(Role::Button, label).rect();
        // Pink, even while it cannot be pressed. Every other button is bluish.
        pixels(&mut h, r.left_center(), r.left_center() + vec2(12.0, 0.0)).iter().any(|c| c.r() > c.g() + 20)
    };
    assert_eq!((main("Start tapping"), main("Auto-time")), (true, false));
}

#[test]
fn several_captions_can_be_made_bigger_and_reset() {
    let (mut h, _d, _v) = ready(3, TWO);
    let ids: Vec<u64> = app(&mut h).doc.captions.iter().map(|c| c.id).collect();
    app(&mut h).select_only(Some(ids[0]));
    app(&mut h).choose(ids[1], egui::Modifiers::COMMAND);
    settle(&mut h);
    assert!(h.query_by_label("Reset").is_none());
    click(&mut h, "Bigger, for shouting");
    assert!(app(&mut h).doc.captions.iter().all(|c| c.scale.is_some()));
    click(&mut h, "Reset");
    assert!(app(&mut h).doc.captions.iter().all(|c| c.scale.is_none() && c.pos.is_none()));
}

#[test]
fn credits_begin_at_their_first_page() {
    let mut h = start();
    app(&mut h).dialog = Some(Dialog::Credits);
    settle(&mut h);
    click(&mut h, "Show all licence texts");
    app(&mut h).dialog = None;
    settle(&mut h);
    app(&mut h).dialog = Some(Dialog::Credits);
    settle(&mut h);
    h.get_by_label("Show all licence texts");
}

#[test]
fn the_keyboard_can_be_seen_on_the_first_screen() {
    let mut h = start();
    app(&mut h).recent = vec!["/videos/clip.mp4".into()];
    settle(&mut h);
    let wanted = [h.get_by_label("clip.mp4").rect(), h.get_by_label_contains("Version ").rect()];
    let mut seen = 0;
    for _ in 0..8 {
        let r = tab(&mut h);
        if wanted.contains(&r) {
            seen += 1;
            assert!(pixels(&mut h, r.left_center() - vec2(6.0, 0.0), r.left_center()).contains(&ui::text()), "{r:?}");
            // It stays inside the window.
            assert!(r.right() + 5.0 < 1360.0);
        }
    }
    assert!(seen >= 2);
}

#[test]
fn a_colour_can_be_chosen_with_the_keyboard() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).tab = cue::app::Tab::People;
    h.run_steps(3);
    h.get_all_by_label_contains("Colour of ").next().unwrap().click();
    settle(&mut h);
    let code = h.get_by_label("Colour code").rect();
    let mut all = Vec::new();
    while all.last() != Some(&code) {
        all.push(tab(&mut h));
        assert!(all.len() < 40, "{all:?}");
    }
    // The square and the bar of colours are for the mouse.
    let above = |r: &&Rect| r.width() > 200.0 && r.bottom() <= code.top() && code.x_range().intersects(r.x_range());
    assert_eq!(all.iter().find(above), None);
    assert!(h.query_by_label("Not a colour").is_none());
    h.event(egui::Event::Text("zz".into()));
    settle(&mut h);
    h.get_by_label("Not a colour");
}

/// From left to right, as they stand there.
#[test]
fn the_tab_key_goes_through_a_row_in_order() {
    let (mut h, _d, _v) = ready(3, TWO);
    let mut walk = |labels: &[&str]| {
        let wanted: Vec<Rect> = labels.iter().map(|l| h.get_by_label(l).rect()).collect();
        assert!(wanted.windows(2).all(|w| w[0].right() <= w[1].left()), "{wanted:?}");
        let all: Vec<Rect> = (0..60).map(|_| tab(&mut h)).collect();
        let seen: Vec<usize> = all.iter().filter_map(|r| wanted.iter().position(|w| w == r)).collect();
        let first = seen.iter().position(|i| *i == 0).unwrap();
        assert_eq!(seen[first..first + labels.len()], (0..labels.len()).collect::<Vec<_>>());
    };
    walk(&["Keyboard shortcuts", "Export"]);
    walk(&["Zoom out", "Zoom in", "Show the whole video"]);
}
