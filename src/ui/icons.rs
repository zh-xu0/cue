//! Simple line icons, drawn on a 24 by 24 grid.
use eframe::egui::emath::GuiRounding;
use eframe::egui::{vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Menu,
    Undo,
    Redo,
    Folder,
    Keyboard,
    Sun,
    Moon,
    Heart,
    Play,
    Pause,
    Sound,
    Mute,
    Plus,
    Minus,
    Fit,
    Bin,
    Down,
    Right,
    Find,
    Close,
    Loop,
    Split,
    Merge,
    Bigger,
    Effect,
    Update,
    Edit,
    Reset,
    Cut,
    Copy,
    Paste,
}

/// The app's own icon, the same as assets/icon/icon.svg.
pub fn logo(p: &Painter, r: Rect) {
    let (k, c) = (r.width() / 240.0, r.center());
    let pink = Color32::from_rgb(0xf5, 0xbd, 0xe6);
    p.rect_filled(r, 56.0 * k, Color32::from_rgb(0x24, 0x27, 0x3a));
    let gap = 48f32.to_radians();
    let ring: Vec<_> = (0..=48).map(|i| c + Vec2::angled(gap + (TAU - 2.0 * gap) * i as f32 / 48.0) * 66.0 * k).collect();
    for end in [ring[0], ring[48]] {
        p.circle_filled(end, 16.0 * k, pink);
    }
    p.add(Shape::line(ring, Stroke::new(32.0 * k, pink)));
    p.circle_filled(c, 20.0 * k, Color32::from_rgb(0x8b, 0xd5, 0xca));
}

pub fn draw(p: &Painter, centre: Pos2, size: f32, icon: Icon, col: Color32) {
    let k = size / 24.0;
    let at = |x: f32, y: f32| centre + vec2(x - 12.0, y - 12.0) * k;
    let pen = Stroke::new((1.9 * k).max(1.3), col);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), pen));
        // Round the ends.
        for &(x, y) in [pts[0], pts[pts.len() - 1]].iter() {
            p.circle_filled(at(x, y), pen.width / 2.0, col);
        }
    };
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| {
        let pts: Vec<_> = (0..=20).map(|i| from + (to - from) * i as f32 / 20.0).map(|a| (x + r * a.cos(), y + r * a.sin())).collect();
        line(&pts);
    };
    let frame = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), r * k, pen, StrokeKind::Middle);
    };
    let solid = |pts: &[(f32, f32)]| {
        p.add(Shape::convex_polygon(pts.iter().map(|&(x, y)| at(x, y)).collect(), col, Stroke::new(pen.width, col)));
    };
    match icon {
        Icon::Menu => [6.0, 12.0, 18.0].iter().for_each(|&y| line(&[(4.0, y), (20.0, y)])),
        Icon::Undo => {
            line(&[(8.0, 5.0), (4.0, 9.0), (8.0, 13.0)]);
            line(&[(4.0, 9.0), (14.5, 9.0)]);
            arc(14.5, 14.0, 5.0, -PI / 2.0, PI / 2.0);
            line(&[(14.5, 19.0), (9.0, 19.0)]);
        }
        Icon::Redo => {
            line(&[(16.0, 5.0), (20.0, 9.0), (16.0, 13.0)]);
            line(&[(20.0, 9.0), (9.5, 9.0)]);
            arc(9.5, 14.0, 5.0, -PI / 2.0, -PI * 1.5);
            line(&[(9.5, 19.0), (15.0, 19.0)]);
        }
        Icon::Folder => line(&[
            (3.0, 18.0), (3.0, 6.0), (9.0, 6.0), (11.5, 9.0), (21.0, 9.0), (21.0, 19.0), (3.0, 19.0), (3.0, 18.0),
        ]),
        Icon::Keyboard => {
            frame(2.5, 6.0, 21.5, 18.0, 2.5);
            for x in [6.5, 10.2, 13.8, 17.5] {
                p.circle_filled(at(x, 10.0), 1.2 * k, col);
            }
            line(&[(8.0, 14.3), (16.0, 14.3)]);
        }
        Icon::Sun => {
            arc(12.0, 12.0, 4.0, 0.0, TAU);
            for i in 0..8 {
                let a = TAU * i as f32 / 8.0;
                line(&[(12.0 + 7.0 * a.cos(), 12.0 + 7.0 * a.sin()), (12.0 + 9.2 * a.cos(), 12.0 + 9.2 * a.sin())]);
            }
        }
        Icon::Moon => {
            // The two arcs meet at the tips of the crescent.
            arc(12.0, 12.0, 8.5, -0.32 * PI, -1.82 * PI);
            let tip = |a: f32| (12.0 + 8.5 * a.cos(), 12.0 + 8.5 * a.sin());
            let (a, b) = (tip(-0.32 * PI), tip(-1.82 * PI));
            let mid = ((a.0 + b.0) / 2.0 - 4.6, (a.1 + b.1) / 2.0 + 1.2);
            let bend = |t: f32| {
                let (u, v) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t));
                (u * a.0 + v * (2.0 * mid.0 - (a.0 + b.0) / 2.0) + t * t * b.0, u * a.1 + v * (2.0 * mid.1 - (a.1 + b.1) / 2.0) + t * t * b.1)
            };
            line(&(0..=14).map(|i| bend(i as f32 / 14.0)).collect::<Vec<_>>());
        }
        Icon::Heart => {
            let pts: Vec<_> = (0..=40)
                .map(|i| TAU * i as f32 / 40.0)
                .map(|t| {
                    let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                    (12.0 + 16.0 * t.sin().powi(3) * 0.54, 11.4 - y * 0.54)
                })
                .collect();
            line(&pts);
        }
        Icon::Play => solid(&[(8.0, 5.5), (18.5, 12.0), (8.0, 18.5)]),
        Icon::Pause => {
            // Whole pixels on both sides of the middle, or one bar looks thicker.
            let dots = p.pixels_per_point();
            let whole = |x: f32| (x * k * dots).round().max(1.0) / dots;
            let mid = centre.round_to_pixels(dots);
            let (gap, wide, tall) = (whole(1.9), whole(3.6), whole(6.5));
            for x in [-gap - wide, gap] {
                p.rect_filled(Rect::from_min_size(mid + vec2(x, -tall), vec2(wide, 2.0 * tall)), whole(1.0), col);
            }
        }
        Icon::Mute => {
            line(&[(4.0, 9.5), (4.0, 14.5), (7.5, 14.5), (12.0, 18.5), (12.0, 5.5), (7.5, 9.5), (4.0, 9.5)]);
            line(&[(15.5, 9.3), (20.5, 14.7)]);
            line(&[(20.5, 9.3), (15.5, 14.7)]);
        }
        Icon::Sound => {
            line(&[(4.0, 9.5), (4.0, 14.5), (7.5, 14.5), (12.0, 18.5), (12.0, 5.5), (7.5, 9.5), (4.0, 9.5)]);
            arc(12.5, 12.0, 4.0, -0.9, 0.9);
            arc(12.5, 12.0, 7.8, -0.9, 0.9);
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Minus => line(&[(5.0, 12.0), (19.0, 12.0)]),
        Icon::Fit => {
            line(&[(3.0, 6.0), (3.0, 18.0)]);
            line(&[(21.0, 6.0), (21.0, 18.0)]);
            line(&[(6.5, 12.0), (17.5, 12.0)]);
            line(&[(9.5, 9.0), (6.5, 12.0), (9.5, 15.0)]);
            line(&[(14.5, 9.0), (17.5, 12.0), (14.5, 15.0)]);
        }
        Icon::Bin => {
            line(&[(4.0, 6.5), (20.0, 6.5)]);
            line(&[(9.0, 6.0), (9.0, 3.5), (15.0, 3.5), (15.0, 6.0)]);
            line(&[(6.0, 7.0), (7.0, 20.0), (17.0, 20.0), (18.0, 7.0)]);
            line(&[(10.3, 11.0), (10.3, 16.0)]);
            line(&[(13.7, 11.0), (13.7, 16.0)]);
        }
        Icon::Down => line(&[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]),
        Icon::Right => line(&[(10.0, 7.0), (15.0, 12.0), (10.0, 17.0)]),
        Icon::Find => {
            arc(10.5, 10.5, 6.0, 0.0, TAU);
            line(&[(15.0, 15.0), (20.0, 20.0)]);
        }
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Loop => {
            line(&[(4.0, 12.0), (4.0, 8.0), (19.5, 8.0)]);
            line(&[(16.5, 4.5), (20.0, 8.0), (16.5, 11.5)]);
            line(&[(20.0, 12.0), (20.0, 16.0), (4.5, 16.0)]);
            line(&[(7.5, 12.5), (4.0, 16.0), (7.5, 19.5)]);
        }
        Icon::Split => {
            line(&[(12.0, 3.5), (12.0, 20.5)]);
            line(&[(8.0, 7.0), (3.0, 7.0), (3.0, 17.0), (8.0, 17.0)]);
            line(&[(16.0, 7.0), (21.0, 7.0), (21.0, 17.0), (16.0, 17.0)]);
        }
        // Two lines that become one.
        Icon::Merge => {
            line(&[(3.5, 5.5), (8.0, 5.5), (13.0, 12.0), (20.5, 12.0)]);
            line(&[(3.5, 18.5), (8.0, 18.5), (13.0, 12.0)]);
            line(&[(17.0, 8.0), (20.8, 12.0), (17.0, 16.0)]);
        }
        Icon::Bigger => {
            line(&[(3.0, 19.0), (8.5, 6.0), (14.0, 19.0)]);
            line(&[(5.0, 14.5), (12.0, 14.5)]);
            line(&[(19.0, 14.0), (19.0, 5.0)]);
            line(&[(16.0, 8.0), (19.0, 5.0), (22.0, 8.0)]);
        }
        // A line that shakes.
        Icon::Effect => {
            line(&[(3.0, 12.0), (6.0, 6.0), (10.0, 18.0), (14.0, 6.0), (18.0, 18.0), (21.0, 12.0)]);
        }
        Icon::Edit => {
            line(&[(4.5, 19.5), (5.5, 15.0), (16.0, 4.5), (19.5, 8.0), (9.0, 18.5), (4.5, 19.5)]);
            line(&[(13.5, 7.0), (17.0, 10.5)]);
        }
        Icon::Reset => {
            arc(12.0, 12.5, 8.0, -PI * 0.75, PI);
            line(&[(6.3, 2.6), (6.3, 6.8), (10.5, 6.8)]);
        }
        Icon::Cut => {
            arc(6.5, 17.5, 3.0, 0.0, TAU);
            arc(17.5, 17.5, 3.0, 0.0, TAU);
            line(&[(8.3, 15.0), (16.5, 3.5)]);
            line(&[(15.7, 15.0), (7.5, 3.5)]);
        }
        Icon::Copy => {
            frame(8.5, 8.5, 20.0, 20.0, 2.0);
            line(&[(5.0, 15.5), (4.0, 15.5), (4.0, 4.0), (15.5, 4.0), (15.5, 5.0)]);
        }
        Icon::Paste => {
            line(&[(8.5, 5.0), (5.0, 5.0), (5.0, 20.5), (19.0, 20.5), (19.0, 5.0), (15.5, 5.0)]);
            frame(8.5, 3.0, 15.5, 7.0, 1.0);
        }
        Icon::Update => {
            arc(12.0, 12.0, 9.0, 0.0, TAU);
            line(&[(12.0, 16.5), (12.0, 7.8)]);
            line(&[(8.3, 11.3), (12.0, 7.6), (15.7, 11.3)]);
        }
    }
}
