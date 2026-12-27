//! The glass of the window. Windows is not asked for any transparency: the program takes the picture of the desktop,
//! blurs and darkens it once, and then draws the piece behind the window, bent along the edges like thick glass.
//! Only the processor works, and only while the window moves or changes its size.

use image::RgbImage;
use image::imageops::{self, FilterType};
use slint::{Rgb8Pixel, SharedPixelBuffer};

/// Where the panel with the page lies: left, top, right and bottom margins in logical pixels, as in `ui/main.slint`.
const PANEL: [f32; 4] = [228.0, 46.0, 8.0, 8.0];
/// The glass is worked out for every second pixel and filled in between: it is blurred anyway.
const STEP: usize = 2;
/// Width of the two prepared pictures of the desktop: the lightly and the heavily blurred one.
const SHARP: u32 = 960;
const SOFT: u32 = 240;

/// How Windows puts the picture on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
// Only Windows tells which one it is
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Fit {
    #[default]
    Fill,
    Inside,
    Stretch,
    Center,
    Tile,
}

/// A picture ready to be looked through: already blurred, darkened, 256 steps for every shade.
struct Layer {
    w: usize,
    h: usize,
    px: Vec<[u16; 3]>,
}

/// The desktop of one screen, prepared for the glass.
pub struct Wall {
    sharp: Layer,
    soft: Layer,
    /// Size of the screen in its own pixels.
    screen: (f32, f32),
}

impl Wall {
    /// `picture` as Windows shows it on a screen of this size; what it does not cover has the colour `behind`.
    pub fn new(picture: Option<&RgbImage>, screen: (u32, u32), fit: Fit, behind: [u8; 3], light: bool) -> Self {
        let (sw, sh) = (screen.0.max(1), screen.1.max(1));
        let desk = desktop(picture, (sw, sh), fit, behind);
        let small = imageops::resize(&desk, SOFT, (SOFT * desk.height() / desk.width()).max(1), FilterType::Triangle);
        Self { sharp: layer(&desk, 1.5, light), soft: layer(&small, 2.7, light), screen: (sw as f32, sh as f32) }
    }

    /// Before the picture of the desktop is known.
    pub fn plain(colour: [u8; 3], light: bool) -> Self {
        Self::new(None, (1920, 1080), Fit::Fill, colour, light)
    }
}

/// The desktop at `SHARP` pixels of width.
fn desktop(picture: Option<&RgbImage>, (sw, sh): (u32, u32), fit: Fit, behind: [u8; 3]) -> RgbImage {
    let (w, h) = (SHARP, (SHARP * sh / sw).clamp(1, SHARP * 4));
    let mut desk = RgbImage::from_pixel(w, h, image::Rgb(behind));
    let Some(p) = picture.filter(|p| p.width() > 0 && p.height() > 0) else { return desk };
    let (pw, ph, k) = (p.width() as f32, p.height() as f32, w as f32 / sw as f32);
    let (fw, fh) = (w as f32, h as f32);
    let cover = (fw / pw).max(fh / ph);
    let inside = (fw / pw).min(fh / ph);
    let (tw, th) = match fit {
        Fit::Fill => (pw * cover, ph * cover),
        Fit::Inside => (pw * inside, ph * inside),
        Fit::Stretch => (fw, fh),
        Fit::Center | Fit::Tile => (pw * k, ph * k),
    };
    let size = (tw.round().clamp(1.0, 8192.0) as u32, th.round().clamp(1.0, 8192.0) as u32);
    let scaled = imageops::resize(p, size.0, size.1, FilterType::Triangle);
    if fit == Fit::Tile {
        imageops::tile(&mut desk, &scaled);
    } else {
        let at = |room: u32, size: u32| (i64::from(room) - i64::from(size)) / 2;
        imageops::replace(&mut desk, &scaled, at(w, size.0), at(h, size.1));
    }
    desk
}

/// Blur, then make dark or light glass of it. The curves are the designer's: they press everything together so far that
/// text stays readable on a white desktop under dark glass and on a black one under light glass.
fn layer(img: &RgbImage, sigma: f32, light: bool) -> Layer {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut px: Vec<[f32; 3]> = img.pixels().map(|p| p.0.map(f32::from)).collect();
    blur(&mut px, w, h, sigma);
    let glass = |c: [f32; 3]| {
        let lum = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
        let (base, gain) = if light {
            (197.0 - 0.26 * lum, 0.43)
        } else {
            let gain = 1.77 / (1.0 + 0.03 * lum);
            (3.0 - 0.12 * lum * gain, 1.12 * gain)
        };
        c.map(|v| ((base + gain * v).clamp(0.0, 255.0) * 256.0) as u16)
    };
    Layer { w, h, px: px.into_iter().map(glass).collect() }
}

/// Three box blurs in a row are as good as a Gaussian one and do not get slower with its width.
fn blur(px: &mut Vec<[f32; 3]>, w: usize, h: usize, sigma: f32) {
    let radius = ((sigma * sigma * 4.0 + 1.0).sqrt() - 1.0) / 2.0;
    let mut other = vec![[0.0; 3]; px.len()];
    for _ in 0..3 {
        for y in 0..h {
            box_line(px, &mut other, y * w, 1, w, radius);
        }
        std::mem::swap(px, &mut other);
        for x in 0..w {
            box_line(px, &mut other, x, w, h, radius);
        }
        std::mem::swap(px, &mut other);
    }
}

/// One line of a box blur with a radius that need not be whole: the two outermost pixels count in part.
fn box_line(from: &[[f32; 3]], to: &mut [[f32; 3]], start: usize, stride: usize, n: usize, radius: f32) {
    let whole = radius.floor() as isize;
    let part = radius - radius.floor();
    let at = |i: isize| from[start + stride * i.clamp(0, n as isize - 1) as usize];
    let scale = 1.0 / (2.0 * radius + 1.0);
    let mut sum = [0.0f32; 3];
    for i in -whole..=whole {
        let p = at(i);
        (0..3).for_each(|c| sum[c] += p[c]);
    }
    for i in 0..n as isize {
        let (a, b) = (at(i - whole - 1), at(i + whole + 1));
        to[start + stride * i as usize] = std::array::from_fn(|c| (sum[c] + part * (a[c] + b[c])) * scale);
        let out = at(i - whole);
        (0..3).for_each(|c| sum[c] += b[c] - out[c]);
    }
}

/// How one point of the window looks through the glass. It depends on the size of the window only.
#[derive(Clone, Copy)]
struct Lens {
    /// How far the look is bent, in eighths of a pixel.
    dx: i16,
    dy: i16,
    /// Share of the heavily blurred picture, 256 is all of it.
    soft: u16,
}

/// The glass of a window of one size.
pub struct Glass {
    w: usize,
    h: usize,
    nodes: usize,
    lenses: Vec<Lens>,
}

impl Glass {
    /// `w` and `h` in pixels of the screen, `scale` is that of Windows (1.5 for 150 %).
    pub fn new(w: usize, h: usize, scale: f32) -> Self {
        let (nodes, rows) = (w / STEP + 2, h / STEP + 2);
        let (lw, lh) = (w as f32 / scale, h as f32 / scale);
        let window = Shape::new([0.0, 0.0, lw, lh], 9.0, 40.0);
        let panel = Shape::new([PANEL[0], PANEL[1], lw - PANEL[2], lh - PANEL[3]], 7.0, 34.0);
        let mut lenses = Vec::with_capacity(nodes * rows);
        for j in 0..rows {
            for i in 0..nodes {
                let p = ((i * STEP) as f32 / scale, (j * STEP) as f32 / scale);
                let depth = window.depth(p);
                let mut bend = window.bend(p, depth, 54.0, 2.6, 92.0);
                let inside = panel.depth(p);
                if inside > 0.0 {
                    let more = panel.bend(p, inside, 40.0, 2.8, 60.0);
                    bend = (bend.0 + more.0, bend.1 + more.1);
                }
                let t = (depth / 146.0).clamp(0.0, 1.0);
                let soft = 0.36 + 0.44 * t * t * (3.0 - 2.0 * t);
                lenses.push(Lens {
                    dx: (-bend.0 * scale * 8.0) as i16,
                    dy: (-bend.1 * scale * 8.0) as i16,
                    soft: (soft * 256.0) as u16,
                });
            }
        }
        Self { w, h, nodes, lenses }
    }

    pub fn fits(&self, w: usize, h: usize) -> bool {
        (self.w, self.h) == (w, h)
    }

    /// The picture for a window whose corner is at `at`, counted from the corner of the screen.
    pub fn draw(&self, wall: &Wall, at: (i32, i32)) -> SharedPixelBuffer<Rgb8Pixel> {
        let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(self.w as u32, self.h as u32);
        let out = buffer.make_mut_slice();
        let mut above = vec![[0u32; 3]; self.nodes];
        let mut below = vec![[0u32; 3]; self.nodes];
        let mut line = vec![[0u32; 3]; self.nodes];
        self.look(wall, at, 0, &mut below);
        for (y, row) in out.chunks_exact_mut(self.w).enumerate() {
            let part = (y % STEP) as u32;
            if part == 0 {
                std::mem::swap(&mut above, &mut below);
                self.look(wall, at, y / STEP + 1, &mut below);
            }
            for (l, (a, b)) in line.iter_mut().zip(above.iter().zip(&below)) {
                *l = std::array::from_fn(|c| (a[c] * (STEP as u32 - part) + b[c] * part) / STEP as u32);
            }
            let noise = &NOISE[(y % 16) * 16..][..16];
            for (x, px) in row.iter_mut().enumerate() {
                let (i, part) = (x / STEP, (x % STEP) as u32);
                let (a, b, grain) = (line[i], line[i + 1], u32::from(noise[x % 16]));
                // The grain hides the steps between neighbouring dark shades
                let v = |c: usize| (((a[c] * (STEP as u32 - part) + b[c] * part) / STEP as u32 + grain) >> 8) as u8;
                *px = Rgb8Pixel { r: v(0), g: v(1), b: v(2) };
            }
        }
        buffer
    }

    /// One row of nodes: 8 bits of colour and 8 more below them.
    fn look(&self, wall: &Wall, at: (i32, i32), row: usize, out: &mut [[u32; 3]]) {
        let y = (at.1 + (row * STEP) as i32) * 8;
        let sharp = Sampler::new(&wall.sharp, wall.screen);
        let soft = Sampler::new(&wall.soft, wall.screen);
        for (i, (lens, o)) in self.lenses[row * self.nodes..][..self.nodes].iter().zip(out).enumerate() {
            let p = ((at.0 + (i * STEP) as i32) * 8 + i32::from(lens.dx), y + i32::from(lens.dy));
            let (a, b, k) = (sharp.at(p), soft.at(p), u32::from(lens.soft));
            *o = std::array::from_fn(|c| (a[c] * (256 - k) + b[c] * k) >> 8);
        }
    }
}

/// Reads a prepared picture between its pixels.
struct Sampler<'a> {
    layer: &'a Layer,
    /// Pixels of the picture for an eighth of a pixel of the screen, 24 bits after the point.
    kx: i64,
    ky: i64,
}

impl<'a> Sampler<'a> {
    fn new(layer: &'a Layer, screen: (f32, f32)) -> Self {
        let k = |size: usize, screen: f32| (size as f64 / f64::from(screen) / 8.0 * f64::from(1 << 24)) as i64;
        Self { layer, kx: k(layer.w, screen.0), ky: k(layer.h, screen.1) }
    }

    #[inline]
    fn at(&self, p: (i32, i32)) -> [u32; 3] {
        let cut = |v: i64, n: usize| {
            let v = ((v >> 16) - 128).clamp(0, (n as i64 - 1) << 8);
            let i = (v >> 8) as usize;
            (i, (i + 1).min(n - 1), (v & 255) as u32)
        };
        let (x0, x1, fx) = cut(i64::from(p.0) * self.kx, self.layer.w);
        let (y0, y1, fy) = cut(i64::from(p.1) * self.ky, self.layer.h);
        let px = |x: usize, y: usize| self.layer.px[y * self.layer.w + x];
        let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
        std::array::from_fn(|i| {
            let top = u32::from(a[i]) * (256 - fx) + u32::from(b[i]) * fx;
            let low = u32::from(c[i]) * (256 - fx) + u32::from(d[i]) * fx;
            ((top >> 8) * (256 - fy) + (low >> 8) * fy) >> 8
        })
    }
}

/// A rectangle with round corners. The bend follows rounder corners than the outline, so it turns smoothly.
struct Shape {
    middle: (f32, f32),
    half: (f32, f32),
    corner: f32,
    turn: f32,
}

impl Shape {
    fn new([left, top, right, bottom]: [f32; 4], corner: f32, turn: f32) -> Self {
        let half = (((right - left) / 2.0).max(1.0), ((bottom - top) / 2.0).max(1.0));
        Self { middle: ((left + right) / 2.0, (top + bottom) / 2.0), half, corner, turn }
    }

    fn outside(&self, p: (f32, f32), r: f32) -> f32 {
        let q = ((p.0 - self.middle.0).abs() - self.half.0 + r, (p.1 - self.middle.1).abs() - self.half.1 + r);
        q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - r
    }

    /// Distance to the outline, positive inside.
    fn depth(&self, p: (f32, f32)) -> f32 {
        -self.outside(p, self.corner)
    }

    /// Up to `strength` pixels outwards within `band` pixels of the outline.
    fn bend(&self, p: (f32, f32), depth: f32, band: f32, power: f32, strength: f32) -> (f32, f32) {
        let t = (1.0 - depth / band).clamp(0.0, 1.0);
        if t == 0.0 {
            return (0.0, 0.0);
        }
        let side = |a: (f32, f32), b: (f32, f32)| self.outside(a, self.turn) - self.outside(b, self.turn);
        let (gx, gy) = (side((p.0 + 1.0, p.1), (p.0 - 1.0, p.1)), side((p.0, p.1 + 1.0), (p.0, p.1 - 1.0)));
        let k = t.powf(power) * strength / gx.hypot(gy).max(1e-5);
        (gx * k, gy * k)
    }
}

/// An ordered pattern (a 16 x 16 Bayer matrix).
const NOISE: [u8; 256] = {
    let mut m = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let (x, y) = (i % 16, i / 16);
        let (mut v, mut bit) = (0, 0);
        while bit < 4 {
            let (a, b) = ((x >> bit) & 1, (y >> bit) & 1);
            v |= ((a ^ b) << 1 | b) << (2 * (3 - bit));
            bit += 1;
        }
        m[i] = v as u8;
        i += 1;
    }
    m
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_stays_readable_on_any_desktop() {
        let all = |b: &SharedPixelBuffer<Rgb8Pixel>, ok: fn(u8) -> bool| {
            b.as_slice().iter().all(|p| ok(p.r) && ok(p.g) && ok(p.b))
        };
        for shade in [0, 90, 255] {
            let desk = RgbImage::from_pixel(64, 64, image::Rgb([shade; 3]));
            let draw = |light| {
                let wall = Wall::new(Some(&desk), (1920, 1080), Fit::Fill, [0; 3], light);
                Glass::new(1160, 760, 1.0).draw(&wall, (300, 100))
            };
            assert!(all(&draw(false), |v| v < 60), "dark glass on {shade}");
            assert!(all(&draw(true), |v| v > 190), "light glass on {shade}");
        }
    }

    #[test]
    fn outside_the_screen_and_tiny_sizes_are_fine() {
        let wall = Wall::plain([20, 30, 40], false);
        for (w, h, scale, at) in [(900, 600, 1.0, (-5000, 9000)), (1, 1, 1.0, (0, 0)), (333, 77, 2.25, (1900, -40))] {
            let got = Glass::new(w, h, scale).draw(&wall, at);
            assert_eq!((got.width(), got.height()), (w as u32, h as u32));
        }
        let long = RgbImage::from_pixel(3000, 1, image::Rgb([9; 3]));
        for fit in [Fit::Fill, Fit::Inside, Fit::Stretch, Fit::Center, Fit::Tile] {
            Wall::new(Some(&long), (1080, 1920), fit, [0; 3], false);
        }
    }

    #[test]
    fn the_window_shows_what_is_behind_it() {
        // left half red, right half blue
        let p = RgbImage::from_fn(400, 200, |x, _| image::Rgb(if x < 200 { [200, 0, 0] } else { [0, 0, 200] }));
        let wall = Wall::new(Some(&p), (2000, 1000), Fit::Fill, [0; 3], false);
        let glass = Glass::new(300, 200, 1.0);
        let middle = |at| glass.draw(&wall, at).as_slice()[100 * 300 + 150];
        let (left, right) = (middle((200, 300)), middle((1500, 300)));
        assert!(left.r > left.b && right.b > right.r, "{left:?} {right:?}");
    }
}
