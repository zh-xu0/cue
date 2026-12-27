//! Draws caption text to alpha masks for the preview.
use crate::emoji::{self, Seg};
use crate::font::{Font, Spot};
use ab_glyph_rasterizer::{point, Point, Rasterizer};
use ttf_parser::{GlyphId, OutlineBuilder};

/// White-on-transparent coverage. The caption's centre is the mask's centre.
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub a: Vec<u8>,
}

struct Pen<'a> {
    r: &'a mut Rasterizer,
    x: f32,
    y: f32,
    k: f32,
    at: Point,
    first: Point,
}

impl Pen<'_> {
    fn map(&self, x: f32, y: f32) -> Point {
        point(self.x + x * self.k, self.y - y * self.k)
    }
}

impl OutlineBuilder for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        // Some fonts leave shapes open, which would let the fill leak out.
        self.close();
        self.at = self.map(x, y);
        self.first = self.at;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.map(x, y);
        self.r.draw_line(self.at, p);
        self.at = p;
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let (c, p) = (self.map(a, b), self.map(x, y));
        self.r.draw_quad(self.at, c, p);
        self.at = p;
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let (c1, c2, p) = (self.map(a, b), self.map(c, d), self.map(x, y));
        self.r.draw_cubic(self.at, c1, c2, p);
        self.at = p;
    }
    fn close(&mut self) {
        self.r.draw_line(self.at, self.first);
        self.at = self.first;
    }
}

pub fn text(font: &Font, lines: &[String], fs: f32, pad: f32) -> Mask {
    let face = font.face();
    let widths: Vec<f32> = lines.iter().map(|l| font.width(&face, l, fs)).collect();
    let tw = widths.iter().copied().fold(0.0, f32::max);
    if let Some(shapes) = font.outlines(lines, fs) {
        return shaped(&shapes, (tw, fs * lines.len() as f32), pad);
    }
    // Glyphs such as italics can lean outside their advance width.
    let pad = pad + fs * 0.15;
    let w = ((tw + pad * 2.0).ceil() as usize).clamp(1, 8192);
    let h = ((fs * lines.len() as f32 + pad * 2.0).ceil() as usize).clamp(1, 8192);
    let mut r = Rasterizer::new(w, h);
    let k = font.scale(fs);
    let top = h as f32 / 2.0 - fs * lines.len() as f32 / 2.0;
    for (i, line) in lines.iter().enumerate() {
        let mut x = (w as f32 - widths[i]) / 2.0;
        let y = top + fs * i as f32 + font.ascent * k;
        for u in emoji::units(line) {
            let adv = font.advance(&face, &u, fs);
            // Emoji have their own colours: see `emoji`.
            let c = u.text.chars().next().filter(|_| u.emoji.is_none());
            // One that nobody sees would be drawn as an empty box.
            let g = c.and_then(|c| face.glyph_index(c).or((!crate::shape::seen(c)).then(GlyphId::default)));
            // The rasterizer needs outlines to stay inside its bounds.
            let fits = g.and_then(|g| face.glyph_bounding_box(g)).is_some_and(|b| {
                x + b.x_min as f32 * k >= 0.0 && x + (b.x_max as f32) * k < w as f32 && y - b.y_max as f32 * k >= 0.0 && y - (b.y_min as f32) * k < h as f32
            });
            if let (Some(g), true) = (g, fits) {
                let zero = point(0.0, 0.0);
                let mut pen = Pen { r: &mut r, x, y, k, at: zero, first: zero };
                face.outline_glyph(g, &mut pen);
                pen.close();
            }
            x += adv;
        }
    }
    let mut a = vec![0u8; w * h];
    r.for_each_pixel(|i, v| a[i] = (v.min(1.0) * 255.0 + 0.5) as u8);
    Mask { w, h, a }
}

/// Letters that are outlines already, around the centre of the caption. It has
/// this width and height, with its emoji.
fn shaped(shapes: &[Vec<Seg>], (width, height): (f32, f32), pad: f32) -> Mask {
    let points = |s: &Seg| match *s {
        Seg::Move(p) | Seg::Line(p) => [p; 3],
        Seg::Curve(a, b, p) => [a, b, p],
    };
    // Tone marks may reach above their line, and tails below it.
    let reach = |i: usize| shapes.iter().flatten().flat_map(points).map(|p| p[i].abs()).fold(0.0, f32::max);
    let side = |r: f32| ((2.0 * (r + pad)).ceil() as usize + 2).clamp(1, 8192);
    let (w, h) = (side(reach(0).max(width / 2.0)), side(reach(1).max(height / 2.0)));
    let mut r = Rasterizer::new(w, h);
    let at = |p: [f32; 2]| point((p[0] + w as f32 / 2.0).clamp(0.0, w as f32 - 0.01), (p[1] + h as f32 / 2.0).clamp(0.0, h as f32 - 0.01));
    shapes.iter().for_each(|s| draw(&mut r, s, at));
    let mut a = vec![0u8; w * h];
    r.for_each_pixel(|i, v| a[i] = (v.min(1.0) * 255.0 + 0.5) as u8);
    Mask { w, h, a }
}

fn draw(r: &mut Rasterizer, segs: &[Seg], at: impl Fn([f32; 2]) -> Point) {
    let (mut from, mut first) = (point(0.0, 0.0), point(0.0, 0.0));
    for seg in segs {
        match *seg {
            Seg::Move(p) => {
                r.draw_line(from, first);
                first = at(p);
                from = first;
            }
            Seg::Line(p) => {
                r.draw_line(from, at(p));
                from = at(p);
            }
            Seg::Curve(a, b, p) => {
                r.draw_cubic(from, at(a), at(b), at(p));
                from = at(p);
            }
        }
    }
    r.draw_line(from, first);
}

/// The emoji of a caption in colour (premultiplied), on a canvas the size of
/// its mask, or none if it has none.
pub fn emoji(spots: &[Spot], w: usize, h: usize) -> Option<Vec<[u8; 4]>> {
    fading(spots, w, h, 1.0)
}

/// The same while they fade. In the video each of their layers fades on its
/// own, so that one shines through the other.
pub fn fading(spots: &[Spot], w: usize, h: usize, opacity: f32) -> Option<Vec<[u8; 4]>> {
    if spots.is_empty() {
        return None;
    }
    let mut out = vec![[0u8; 4]; w * h];
    for s in spots {
        // A small canvas of its own, as an emoji has many layers. A few reach
        // slightly outside their square.
        let edge = 2.0 + s.size * 0.03;
        let n = (s.size + 2.0 * edge).ceil() as usize + 1;
        let (left, top) = (w as f32 / 2.0 + s.x - edge, h as f32 / 2.0 + s.y - edge);
        let (l0, t0) = (left.floor(), top.floor());
        let at = |p: [f32; 2]| {
            let v = |v: f32, off: f32| (v * s.size + edge + off).clamp(0.0, n as f32 - 0.01);
            point(v(p[0], left - l0), v(p[1], top - t0))
        };
        for shape in emoji::shapes(s.glyph) {
            let mut r = Rasterizer::new(n, n);
            draw(&mut r, &shape.segs, at);
            let [cr, cg, cb, ca] = shape.color;
            r.for_each_pixel(|i, v| {
                let (x, y) = (l0 as isize + (i % n) as isize, t0 as isize + (i / n) as isize);
                let a = v.min(1.0) * ca as f32 / 255.0 * opacity;
                if a <= 0.0 || x < 0 || y < 0 || x >= w as isize || y >= h as isize {
                    return;
                }
                let px = &mut out[y as usize * w + x as usize];
                for (o, c) in px.iter_mut().zip([cr, cg, cb, 255]) {
                    *o = (c as f32 * a + *o as f32 * (1.0 - a) + 0.5) as u8;
                }
            });
        }
    }
    Some(out)
}

/// Thickens the letters by `r` pixels on every side, with round corners.
pub fn grow(m: &Mask, r: f32) -> Mask {
    // The squared distance from every pixel to the nearest letter, first down
    // each column and then along each row (Felzenszwalb and Huttenlocher).
    const FAR: f32 = 1e12;
    let (w, h) = (m.w, m.h);
    // In a column the first letter above or below is always the nearest.
    // A pixel that a letter covers in part is that much further away, at the
    // place where the outline ends. So one that is covered well can be better.
    let dist = |n: f32, miss: f32| n * n + miss * (2.0 * r + 1.0 - miss);
    // How many rows away it is, and as a fraction how much of it is missing.
    let mut rows = vec![0f32; w * h];
    let mut d = vec![FAR; w * h];
    for up in [false, true] {
        // The last one of each column, and the best one, which may be further away.
        let (mut last, mut best) = (vec![[1e5f32, 0.0]; w], vec![[1e5f32, 0.0]; w]);
        for y in 0..h {
            let y = if up { h - 1 - y } else { y };
            let row = d[y * w..(y + 1) * w].iter_mut().zip(&mut rows[y * w..(y + 1) * w]).zip(&m.a[y * w..(y + 1) * w]);
            for ((((o, t), a), l), b) in row.zip(&mut last).zip(&mut best) {
                let here = *a >= 8;
                *l = [if here { 0.0 } else { l[0] + 1.0 }, if here { 1.0 - *a as f32 / 255.0 } else { l[1] }];
                let (near, other) = (dist(l[0], l[1]), dist(b[0] + 1.0, b[1]));
                *b = [if near <= other { l[0] } else { b[0] + 1.0 }, if near <= other { l[1] } else { b[1] }];
                let least = near.min(other);
                *t = if least < *o { b[0] + b[1] } else { *t };
                *o = o.min(least);
            }
        }
    }
    // What is further away than this makes no difference.
    let far = (r + 1.0) * (r + 1.0);
    let mut a = vec![0u8; w * h];
    let (mut line, mut spots, mut ends) = (vec![0f32; w], vec![0usize; w], vec![0f32; w + 1]);
    for ((row, rows), out) in d.chunks(w).zip(rows.chunks(w)).zip(a.chunks_mut(w)) {
        line.copy_from_slice(row);
        let f = &line;
        let cross = |q: usize, p: usize| (f[q] - f[p]) / (2 * (q - p)) as f32 + (q + p) as f32 / 2.0;
        let mut n = 0;
        for q in 0..w {
            // Nor do pixels in the middle of a letter, which others surround.
            if f[q] > far || f[q] == 0.0 && q > 0 && f[q - 1] == 0.0 && q + 1 < w && f[q + 1] == 0.0 {
                continue;
            }
            let mut s = -FAR;
            while n > 0 {
                s = cross(q, spots[n - 1]);
                if s > ends[n - 1] {
                    break;
                }
                n -= 1;
                s = -FAR;
            }
            (spots[n], ends[n]) = (q, s);
            n += 1;
        }
        // Each letter pixel reaches only as far as the outline is wide.
        for k in 0..n {
            let p = spots[k];
            let end = if k + 1 < n { ends[k + 1] } else { w as f32 };
            let from = (ends[k].max(p as f32 - r - 1.0).max(0.0)).ceil() as usize;
            let to = ((end.min(p as f32 + r + 1.0)).max(0.0) as usize + 1).min(w);
            let (y, reach) = (rows[p].trunc(), r + 1.0 - rows[p].fract());
            #[allow(clippy::needless_range_loop)] // the place itself is needed as well
            for q in from..to.max(from) {
                let x = q as f32 - p as f32;
                let v = ((reach - (x * x + y * y).sqrt()).clamp(0.0, 1.0) * 255.0) as u8;
                out[q] = out[q].max(v);
            }
        }
    }
    // And every pixel of a letter is the nearest one to itself.
    let own = (r * 255.0) as u8;
    a.iter_mut().zip(&m.a).filter(|(_, a)| **a >= 8).for_each(|(o, a)| *o = (*o).max(a.saturating_add(own)));
    Mask { w, h, a }
}

/// Takes the letters out of what is behind them, as libass does. Otherwise it
/// would show through them while they fade.
pub fn behind(edge: &Mask, letters: &Mask) -> Mask {
    let a = edge.a.iter().zip(&letters.a).map(|(e, l)| if e > l { e - l / 2 } else { 0 }).collect();
    Mask { w: edge.w, h: edge.h, a }
}

pub fn blur(m: &Mask, sigma: f32) -> Mask {
    if sigma < 0.2 {
        return Mask { w: m.w, h: m.h, a: m.a.clone() };
    }
    let n = (sigma * 3.0).ceil() as usize;
    let mut kern: Vec<f32> = (0..=n).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = kern[0] + 2.0 * kern[1..].iter().sum::<f32>();
    kern.iter_mut().for_each(|k| *k /= sum);
    // Whole rows at a time, so that the compiler can work on many pixels at once.
    let add = |out: &mut [f32], from: &[f32], k: f32| out.iter_mut().zip(from).for_each(|(o, v)| *o += k * v);
    let mut x = vec![0f32; m.w * m.h];
    let mut row = vec![0f32; m.w + 2 * n];
    for (out, src) in x.chunks_mut(m.w).zip(m.a.chunks(m.w)) {
        row[n..n + m.w].iter_mut().zip(src).for_each(|(r, v)| *r = *v as f32);
        for (j, &k) in kern.iter().enumerate() {
            add(out, &row[n - j..n - j + m.w], k);
            if j > 0 {
                add(out, &row[n + j..n + j + m.w], k);
            }
        }
    }
    let mut a = vec![0u8; m.w * m.h];
    let mut sum = vec![0f32; m.w];
    let line = |y: usize| &x[y * m.w..(y + 1) * m.w];
    for (y, out) in a.chunks_mut(m.w).enumerate() {
        sum.fill(0.0);
        for (j, &k) in kern.iter().enumerate() {
            if y >= j {
                add(&mut sum, line(y - j), k);
            }
            if j > 0 && y + j < m.h {
                add(&mut sum, line(y + j), k);
            }
        }
        out.iter_mut().zip(&sum).for_each(|(o, v)| *o = (v + 0.5) as u8);
    }
    Mask { w: m.w, h: m.h, a }
}

/// A soft shadow, on a smaller canvas when it is so soft that nobody can tell.
/// Also gives how many pixels of `m` one of its pixels covers.
pub fn shadow(m: &Mask, sigma: f32) -> (Mask, usize) {
    let f = ((sigma / 2.0) as usize).clamp(1, 8);
    if f == 1 {
        return (blur(m, sigma), 1);
    }
    let (w, h) = (m.w.div_ceil(f), m.h.div_ceil(f));
    let mut a = vec![0u8; w * h];
    let mut sum = vec![0u32; w];
    for (out, rows) in a.chunks_mut(w).zip(m.a.chunks(m.w * f)) {
        sum.fill(0);
        for row in rows.chunks(m.w) {
            for (s, part) in sum.iter_mut().zip(row.chunks(f)) {
                *s += part.iter().map(|v| *v as u32).sum::<u32>();
            }
        }
        out.iter_mut().zip(&sum).for_each(|(o, s)| *o = ((s + (f * f / 2) as u32) / (f * f) as u32) as u8);
    }
    // Making it small and drawing it large again softens it a little too.
    let extra = ((f * f - 1) as f32 / 12.0) + (f * f) as f32 / 6.0;
    (blur(&Mask { w, h, a }, (sigma * sigma - extra).max(0.0).sqrt() / f as f32), f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadows_are_soft_and_even() {
        let mut m = Mask { w: 41, h: 31, a: vec![0; 41 * 31] };
        for y in 10..21 {
            m.a[y * 41 + 15..y * 41 + 26].fill(255);
        }
        let sigma = 3.0f32;
        let b = blur(&m, sigma);
        // The same worked out plainly for each pixel.
        let n = (sigma * 3.0).ceil() as i32;
        let k = |d: i32| (-((d * d) as f32) / (2.0 * sigma * sigma)).exp();
        let all: f32 = (-n..=n).map(k).sum();
        for y in 0..31 {
            for x in 0..41 {
                let along = |at: i32, a: i32, b: i32| (a..b).filter(|p| (p - at).abs() <= n).map(|p| k(p - at)).sum::<f32>() / all;
                let want = 255.0 * along(x, 15, 26) * along(y, 10, 21);
                assert!((b.a[(y * 41 + x) as usize] as f32 - want).abs() <= 1.0, "{x},{y}");
            }
        }
    }

    #[test]
    fn small_shadows_look_the_same() {
        let sigma = 6.0;
        let m = text(&Font::bundled(), &["soft".into(), "shadows".into()], 150.0, sigma * 3.0 + 2.0);
        let (large, (small, f)) = (blur(&m, sigma), shadow(&m, sigma));
        assert_eq!(f, 3);
        // Drawn large again the way a graphics card does it.
        let get = |x: isize, y: isize| small.a[y.clamp(0, small.h as isize - 1) as usize * small.w + x.clamp(0, small.w as isize - 1) as usize] as f32;
        for (i, want) in large.a.iter().enumerate() {
            let (u, v) = (((i % m.w) as f32 + 0.5) / f as f32 - 0.5, ((i / m.w) as f32 + 0.5) / f as f32 - 0.5);
            let (x, y, p, q) = (u.floor() as isize, v.floor() as isize, u - u.floor(), v - v.floor());
            let up = get(x, y) * (1.0 - p) + get(x + 1, y) * p;
            let down = get(x, y + 1) * (1.0 - p) + get(x + 1, y + 1) * p;
            let is = up * (1.0 - q) + down * q;
            assert!((is - *want as f32).abs() < 6.0, "{is} instead of {want}");
        }
    }

    /// Letters that are drawn as shapes leave room for the emoji beside them.
    #[test]
    fn emoji_at_both_ends_are_seen() {
        let font = Font::bundled();
        for text in ["😂 สวัสดี 😂", "🙏 नमस्ते 🙏", "🔥 fire 🔥", "😂 no 😂"] {
            let lines = [text.to_string()];
            let m = super::text(&font, &lines, 100.0, 4.0);
            let seen = emoji(&font.emoji(&lines, 100.0), m.w, m.h).unwrap();
            let part = |from: usize, to: usize| (0..m.h).flat_map(|y| (from..to).map(move |x| (x, y))).filter(|(x, y)| seen[y * m.w + x][3] > 200).count();
            let (left, right) = (part(0, m.w / 2), part(m.w / 2, m.w));
            assert!(left > 1500 && right > 1500, "{text}: {left} and {right}");
        }
    }

    /// Every layer of an emoji fades on its own in the video, so two of them
    /// cover more than one.
    #[test]
    fn the_layers_of_an_emoji_shine_through_each_other() {
        let spots = Font::bundled().emoji(&["🍉".to_string()], 100.0);
        let most = |opacity| fading(&spots, 120, 120, opacity).unwrap().iter().map(|c| c[3]).max().unwrap();
        assert_eq!(most(1.0), 255);
        assert!((190..250).contains(&most(0.5)), "{}", most(0.5));
    }

    /// An upright edge of a letter, wherever it is, gets an outline of the wanted width.
    #[test]
    fn outlines_are_as_thick_as_they_should_be() {
        for (part, r) in [(0u8, 0.6f32), (60, 0.6), (128, 3.1), (200, 9.3), (0, 9.3)] {
            let mut m = Mask { w: 41, h: 31, a: vec![0; 41 * 31] };
            for y in 0..31 {
                m.a[y * 41 + 20] = part;
                m.a[y * 41 + 21..(y + 1) * 41].fill(255);
            }
            let g = grow(&m, r);
            let thick: f32 = (0..21).map(|x| (g.a[15 * 41 + x] - m.a[15 * 41 + x]) as f32 / 255.0).sum();
            assert!((thick - r).abs() < 0.05, "{thick} instead of {r}");
        }
    }

    #[test]
    fn outlines_are_exact() {
        let m = text(&Font::bundled(), &["thin and wide enough to be far from the left".into()], 60.0, 20.0);
        for r in [0.3f32, 1.0, 4.0, 12.0] {
            let (g, n) = (grow(&m, r), r.ceil() as isize + 1);
            let (mut off, mut worst, mut all) = (0u64, 0u8, 0u64);
            for i in 0..m.a.len() {
                let (x, y) = ((i % m.w) as isize, (i / m.w) as isize);
                let mut want = 0f32;
                for v in (y - n).max(0)..(y + n + 1).min(m.h as isize) {
                    for u in (x - n).max(0)..(x + n + 1).min(m.w as isize) {
                        let c = m.a[v as usize * m.w + u as usize];
                        if c >= 8 {
                            want = want.max(r + c as f32 / 255.0 - (((u - x).pow(2) + (v - y).pow(2)) as f32).sqrt());
                        }
                    }
                }
                let want = m.a[i].max((want.min(1.0) * 255.0) as u8);
                let apart = want.abs_diff(g.a[i]);
                (off, all, worst) = (off + apart as u64, all + (want > 0) as u64, worst.max(apart));
            }
            println!("outline {r}: {:.2} off on average, {worst} at most", off as f64 / all as f64);
            // The nearest letter is found a little less exactly where edges are soft.
            assert!(off * 4 < all && worst < 100, "outline {r}: {off} in {all}, {worst} at most");
        }
    }

    #[test]
    fn outlines_are_round_and_quick() {
        let mut m = Mask { w: 41, h: 31, a: vec![0; 41 * 31] };
        m.a[15 * 41 + 20] = 255;
        let g = grow(&m, 8.0);
        for y in 0..31 {
            for x in 0..41 {
                let d = ((x as f32 - 20.0).powi(2) + (y as f32 - 15.0).powi(2)).sqrt();
                let want = (9.0 - d).clamp(0.0, 1.0) * 255.0;
                assert!((g.a[y * 41 + x] as f32 - want).abs() <= 2.0, "{x},{y}: {} not {want}", g.a[y * 41 + x]);
            }
        }
        assert!(grow(&Mask { w: 9, h: 9, a: vec![0; 81] }, 3.0).a.iter().all(|a| *a == 0));
        let big = text(&Font::bundled(), &["thick and large".into(), "two lines".into()], 300.0, 60.0);
        let clock = std::time::Instant::now();
        grow(&big, 45.0);
        println!("{}x{}: {:?}", big.w, big.h, clock.elapsed());
        // A build without optimisation is many times slower.
        let limit = if cfg!(debug_assertions) { 10 } else { 1 } * 700;
        assert!(clock.elapsed().as_millis() < limit);
    }
}
