//! What is drawn, and going through the windows with the Tab key.
use super::fixes::ready;
use super::losses::{click_at, press};
use super::*;
use cue::app::Tab;
use cue::ui;
use eframe::egui::{accesskit::Role, Color32, Modifiers, Rect};

const TWO: &str = "[00:01.00 - 00:02.00] Kai: we need money\n[00:03.00 - 00:04.00] Zach: no money\n";

/// The colours of the pixels along a line.
pub fn pixels(h: &mut H, from: Pos2, to: Pos2) -> Vec<Color32> {
    let (picture, dots) = (h.render().unwrap(), h.ctx.pixels_per_point());
    let (first, way) = ((from * dots).floor() + vec2(0.5, 0.5), (to - from).normalized());
    (0..((to - from).length() * dots) as usize)
        .map(|i| first + way * i as f32)
        .map(|p| picture.get_pixel(p.x as u32, p.y as u32).0)
        .map(|[r, g, b, _]| Color32::from_rgb(r, g, b))
        .collect()
}
pub fn tab(h: &mut H) -> Rect {
    press(h, Modifiers::NONE, Key::Tab);
    // The list glides to it.
    for _ in 0..12 {
        h.step();
    }
    let on = h.ctx.memory(|m| m.focused()).expect("something has the keyboard");
    let r = h.ctx.read_response(on).unwrap();
    assert!(r.interact_rect.height() >= r.rect.height().min(40.0) - 1.0, "{:?} is not in view: {:?}", r.rect, r.interact_rect);
    r.rect
}

#[test]
fn the_words_beside_a_switch_can_be_pressed() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).dialog = Some(Dialog::Timing);
    settle(&mut h);
    for on in [true, false] {
        let switch = h.get_by_role_and_label(Role::CheckBox, "Redo the ones that have a time too").rect();
        click_at(&mut h, pos2(switch.left() + 150.0, switch.center().y));
        assert_eq!(app(&mut h).retime_all, on);
    }
}

#[test]
fn the_tab_key_shows_where_it_is() {
    let (mut h, _d, _v) = ready(3, TWO);
    let row = app(&mut h).rows[0].1;
    let on = (0..40).map(|_| tab(&mut h)).find(|r| *r == row);
    assert!(on.is_some(), "it comes to the captions");
    let line = pixels(&mut h, row.left_center(), row.left_center() + vec2(8.0, 0.0));
    assert!(line.contains(&ui::text()), "{line:?}");
}

#[test]
fn the_tab_key_scrolls_to_what_it_reaches() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).dialog = Some(Dialog::Credits);
    settle(&mut h);
    let lowest = (0..45).map(|_| tab(&mut h).top()).fold(0.0, f32::max);
    assert!(lowest > 300.0);
    app(&mut h).dialog = None;
    for i in 0..14 {
        app(&mut h).doc.speaker_index(&format!("Friend {i}"));
    }
    app(&mut h).tab = Tab::People;
    settle(&mut h);
    let last = (0..90).any(|_| {
        tab(&mut h);
        h.ctx.memory(|m| m.focused()) == Some(ui::panels::name_box(15, false))
    });
    assert!(last, "it comes to the last person");
}

#[test]
fn every_person_has_names_of_their_own_for_screen_readers() {
    let (mut h, _d, _v) = ready(3, TWO);
    app(&mut h).dialog = Some(Dialog::Colours);
    settle(&mut h);
    for name in ["Colour of Kai", "Colour of Zach", "Colour of Zach: Green", "Name of person 1", "Name of person 2", "Remove Kai"] {
        assert_eq!(h.get_all_by_label(name).count(), 1, "{name}");
    }
}

#[test]
fn icons_that_cannot_be_used_have_no_bright_dots() {
    let (mut h, _d, _v) = ready(3, TWO);
    for light in [false, true] {
        app(&mut h).set_light(light);
        h.run_steps(8);
        let r = h.get_by_label("Redo").rect();
        let far = |c: &Color32| ui::contrast(*c, ui::panel());
        let most = far(&ui::panel().lerp_to_gamma(ui::text(), 0.45));
        for i in 4..28 {
            let y = r.top() + i as f32;
            let line = pixels(&mut h, pos2(r.left(), y), pos2(r.right(), y));
            assert!(line.iter().all(|c| far(c) <= most * 1.03), "row {i}: {line:?}");
        }
    }
}

#[test]
fn a_timeline_that_shows_everything_has_no_scroll_bar() {
    let (mut h, _d, _v) = ready(3, TWO);
    for i in 0..12 {
        let mut info = app(&mut h).info.clone().unwrap();
        info.duration = 11.57 + i as f64 * 0.83;
        app(&mut h).info = Some(info);
        h.run_steps(3);
        let lane = app(&mut h).timeline.handle();
        let line = pixels(&mut h, lane.center() - vec2(5.0, 0.0), lane.center() + vec2(5.0, 0.0));
        assert!(line.iter().all(|c| *c == ui::ink()), "{line:?}");
    }
}

/// Somebody clicks on the timeline and plays from there at once. The picture of
/// the click is only ready when the video plays already.
#[test]
fn an_old_picture_does_not_come_back_when_the_video_stops() {
    let dir = TempDir::new().unwrap();
    let video = dir.path().join("v.mp4");
    // Brighter every two seconds.
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "color=black:s=640x360:r=30:d=6,format=gray,geq=lum='40+60*floor(T/2)'"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
        .arg(&video)
        .status();
    assert!(made.unwrap().success());
    let mut h = start();
    app(&mut h).open_video(&video);
    wait(&mut h, "first picture", |a| a.picture.is_some());
    app(&mut h).dialog = None;
    let shade = |h: &mut H| {
        let at = app(h).stage.center();
        pixels(h, at, at + vec2(2.0, 0.0))[0].r()
    };
    app(&mut h).seek(0.5);
    app(&mut h).play();
    wait(&mut h, "some seconds", |a| a.t > 2.3);
    let now = shade(&mut h);
    app(&mut h).stop();
    for n in 0..30 {
        h.step();
        let then = shade(&mut h);
        assert!(then.abs_diff(now) < 10, "{then} instead of {now} after {n} steps");
    }
}

#[test]
fn the_sound_is_drawn_in_even_stripes() {
    // The sound of this video is equally loud all the time.
    let (mut h, _d, _v) = ready(8, "[00:07.00 - 00:07.50] Kai: we need money\n");
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        h.set_pixels_per_point(scale);
        settle(&mut h);
        shot(&mut h, &format!("70-stripes-{scale}"));
        let (top, bottom) = (app(&mut h).timeline.block_top(), app(&mut h).timeline.handle().top() - 4.0);
        // Between two lines of the ruler.
        let at = pos2(app(&mut h).timeline.block(1).unwrap().left() - 5.0, (top + bottom) / 2.0);
        let line = pixels(&mut h, at - vec2(50.0, 0.0), at);
        let starts: Vec<usize> =
            (1..line.len()).filter(|i| line[*i] != line[0] && line[i - 1] == line[0] || line[*i] == line[0] && line[i - 1] != line[0]).collect();
        let widths: Vec<usize> = starts.windows(3).map(|w| w[2] - w[0]).collect();
        assert!(widths.len() > 10 && widths.iter().all(|w| *w == widths[0]), "at {scale}: {widths:?}");
    }
}

#[test]
fn every_message_can_be_read_to_its_end() {
    // The texts themselves are taken from the code, so new ones are looked at too.
    let mut folders = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
    let mut code = String::new();
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()) {
            if file.is_dir() {
                folders.push(file);
            } else {
                code += &std::fs::read_to_string(file).unwrap();
            }
        }
    }
    let all: Vec<String> = code
        .split("say(")
        .skip(1)
        .filter_map(|s| s.trim_start_matches("format!(").strip_prefix('"'))
        .map(|s| s.replace("\\\"", "\u{1}"))
        .map(|s| s[..s.find('"').unwrap()].replace('\u{1}', "\""))
        .collect();
    assert!(all.len() > 20, "{all:?}");
    let (mut h, _d, _v) = ready(3, TWO);
    // The button of the censor is as wide as it gets.
    app(&mut h).doc.censor.level = cue::censor::Level::Medium;
    for wide in [1360.0, 1120.0] {
        h.set_size(vec2(wide, 860.0));
        for text in &all {
            app(&mut h).say(text.clone());
            h.run_steps(2);
            let has = h.get_by_label(text).rect();
            assert!(has.left() > h.get_by_label("Censor: Medium").rect().right() && has.top() > 0.0 && has.bottom() < 56.0, "{text:?} is at {has:?}");
            // In the room that it takes, two lines are enough for all of it.
            let font = egui::TextStyle::Body.resolve(&h.ctx.global_style());
            let mut job = egui::text::LayoutJob::simple(text.clone(), font, Color32::WHITE, has.width() + 0.5);
            job.wrap.max_rows = 2;
            let all = h.ctx.fonts_mut(|f| f.layout_job(job));
            assert!(!all.elided && all.size().y < has.height() + 1.0, "{text:?} is cut off in a window of {wide}");
        }
    }
}
