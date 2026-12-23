//! Draws caption text to alpha masks for the preview.
use crate::emoji::{self, Seg};
use crate::font::{Font, Spot};
use ab_glyph_rasterizer::{point, Point, Rasterizer};
use ttf_parser::OutlineBuilder;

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
            let g = c.map(|c| face.glyph_index(c).unwrap_or_default());
            // The rasterizer needs outlines to stay inside its bounds.
            let fits = g.and_then(|g| face.glyph_bounding_box(g)).is_some_and(|b| {
                x + b.x_min as f32 * k >= 0.0
                    && x + (b.x_max as f32) * k < w as f32
                    && y - b.y_max as f32 * k >= 0.0
                    && y - (b.y_min as f32) * k < h as f32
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

/// The emoji of a caption in colour (premultiplied), on a canvas the size of
/// its mask, or none if it has none.
pub fn emoji(spots: &[Spot], w: usize, h: usize) -> Option<Vec<[u8; 4]>> {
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
            let (mut from, mut first) = (point(0.0, 0.0), point(0.0, 0.0));
            for seg in &shape.segs {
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
            let [cr, cg, cb, ca] = shape.color;
            r.for_each_pixel(|i, v| {
                let (x, y) = (l0 as isize + (i % n) as isize, t0 as isize + (i / n) as isize);
                let a = v.min(1.0) * ca as f32 / 255.0;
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
    let n = r.ceil() as isize;
    let mut a = m.a.clone();
    for dy in -n..=n {
        for dx in -n..=n {
            // Pixels at the rim of the circle count in part.
            let part = (r + 0.5 - ((dx * dx + dy * dy) as f32).sqrt()).clamp(0.0, 1.0);
            if part == 0.0 {
                continue;
            }
            let part = (part * 256.0) as u32;
            for y in 0..m.h as isize {
                let from = y - dy;
                if from < 0 || from >= m.h as isize {
                    continue;
                }
                let (x0, x1) = (dx.max(0) as usize, (m.w as isize + dx.min(0)).max(0) as usize);
                let row = &mut a[y as usize * m.w..][..m.w];
                let src = &m.a[from as usize * m.w..][..m.w];
                for x in x0..x1 {
                    row[x] = row[x].max((src[(x as isize - dx) as usize] as u32 * part >> 8) as u8);
                }
            }
        }
    }
    Mask { w: m.w, h: m.h, a }
}

pub fn blur(m: &Mask, sigma: f32) -> Mask {
    if sigma < 0.2 {
        return Mask { w: m.w, h: m.h, a: m.a.clone() };
    }
    let n = (sigma * 3.0).ceil() as isize;
    let mut kern: Vec<f32> = (-n..=n).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = kern.iter().sum();
    kern.iter_mut().for_each(|k| *k /= sum);
    let pass = |src: &[f32], len: usize, count: usize, step: usize, stride: usize| {
        let mut out = vec![0f32; src.len()];
        for line in 0..count {
            for i in 0..len {
                let mut v = 0.0;
                for (j, k) in kern.iter().enumerate() {
                    let p = i as isize + j as isize - n;
                    if p >= 0 && (p as usize) < len {
                        v += k * src[line * stride + p as usize * step];
                    }
                }
                out[line * stride + i * step] = v;
            }
        }
        out
    };
    let src: Vec<f32> = m.a.iter().map(|&v| v as f32).collect();
    let x = pass(&src, m.w, m.h, 1, m.w);
    let y = pass(&x, m.h, m.w, m.w, 1);
    Mask { w: m.w, h: m.h, a: y.iter().map(|v| (v + 0.5) as u8).collect() }
}
