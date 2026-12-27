//! The map of the overview: 78 blocks, each stands for the same amount of files. The blocks are solid bodies with
//! rounded edges, worked out once for the size at hand, light and all, and then only put together: no picture is stored
//! in the program, and the map is sharp at any scale of Windows.

use std::collections::HashMap;
use std::sync::Arc;

/// Blocks on the map.
pub const BLOCKS: usize = COLUMNS * LINES;
const COLUMNS: usize = 13;
const LINES: usize = 6;
/// Heights a block can have, the lowest first, and the step between them (in widths of a block).
const LEVELS: usize = 19;
const STEP: f32 = 0.16;
/// Size of the whole map in widths of a block.
pub const WIDE: f32 = 14.32;
pub const TALL: f32 = 7.78;
/// The view: turned by `(C, S)`, looked at from above under `(P, Q)`.
const C: f32 = 0.915_12;
const S: f32 = 0.403_19;
const P: f32 = 0.478_55;
const Q: f32 = 0.878_06;
/// Half a block, and how round its edges are.
const HALF: f32 = 0.449;
const ROUND: f32 = 0.078;
/// A picture of one block reaches this far from the middle of its foot: to both sides, and down.
const SIDE: f32 = 0.7;
const BELOW: f32 = 0.34;

/// Pixels drawn for every pixel of the picture in a row: more than one makes the edges smooth.
fn fine(unit: f32) -> usize {
    if unit < 72.0 { 2 } else { 1 }
}

fn height(level: usize) -> f32 {
    0.25 + STEP * level as f32
}

/// One block: its place in the picture, how far away it is and how high it stands when it is full.
struct Block {
    column: usize,
    line: usize,
    x: f32,
    y: f32,
    full: f32,
    /// Blocks are filled in this order, from the left to the right along the slant.
    rank: usize,
}

/// From the farthest to the nearest, the way they are drawn.
fn blocks() -> Vec<Block> {
    let mut all: Vec<(f32, f32, Block)> = Vec::with_capacity(BLOCKS);
    for column in 0..COLUMNS {
        for line in 0..LINES {
            let (i, j) = (column as f32, line as f32);
            let (u, v) = (i - 6.0, j - 2.5);
            let far = C * v - S * u;
            let hill = |x: f32, wide: f32, y: f32, deep: f32| (-(x / wide).powi(2) - (y / deep).powi(2)).exp();
            let high = 0.41
                + 2.26 * hill(i - 9.8 + 0.65 * j, 2.77, j - 1.0, 3.7)
                + 1.115 * hill(i - 3.1 - 0.22 * j, 2.38, j - 2.5, 4.3)
                + 0.12 * (i * 0.3 - j * 0.62).sin()
                + 0.15 * (i * 1.25 + j * 1.29).cos();
            let full = ((high - 0.25) / STEP).round().clamp(2.0, (LEVELS - 1) as f32);
            let order = i + 0.67 * j + 0.15 * (i + j).sin();
            let block = Block { column, line, x: C * u + S * v + WIDE / 2.0, y: P * far + 4.7, full, rank: 0 };
            all.push((order, far, block));
        }
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.iter_mut().enumerate().for_each(|(n, b)| b.2.rank = n);
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    all.into_iter().map(|b| b.2).collect()
}

// ---- the light on one block ----

/// What one point of a block does with the light: how much of its own colour it shows, how much it shines, how much of a
/// side it is, and how much of the point is block at all. In 1/4096.
type Point = [u16; 4];

/// Every height of a block, lit, `unit` pixels wide.
pub struct Bodies {
    levels: Vec<Body>,
}

struct Body {
    w: usize,
    h: usize,
    /// Rows above the middle of the foot.
    up: usize,
    points: Vec<Point>,
}

impl Bodies {
    /// Takes a good part of a second of one core, so it is not for the thread of the window.
    pub fn new(unit: f32) -> Self {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 6);
        let mut levels: Vec<(usize, Body)> = std::thread::scope(|scope| {
            let work = || {
                let mut done = Vec::new();
                loop {
                    // The highest take the longest, so they go first
                    let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if n >= LEVELS {
                        return done;
                    }
                    let level = LEVELS - 1 - n;
                    done.push((level, body(unit, height(level))));
                }
            };
            let others: Vec<_> = (1..cores).map(|_| scope.spawn(work)).collect();
            let mut all = work();
            others.into_iter().for_each(|t| all.extend(t.join().unwrap_or_default()));
            all
        });
        levels.sort_by_key(|l| l.0);
        Self { levels: levels.into_iter().map(|l| l.1).collect() }
    }
}

fn body(unit: f32, high: f32) -> Body {
    let half = (SIDE * unit).ceil() as usize;
    let up = ((high * Q + 0.36) * unit).ceil() as usize;
    let (w, h) = (half * 2, up + (BELOW * unit).ceil() as usize);
    let mut points = vec![Point::default(); w * h];
    for (n, p) in points.iter_mut().enumerate() {
        let (px, py) = ((n % w) as f32 - half as f32, (n / w) as f32 - up as f32);
        let (mut sum, mut hits) = ([0.0; 3], 0u16);
        for (a, b) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            if let Some(lit) = light(high, (px + a) / unit, (py + b) / unit) {
                (0..3).for_each(|k| sum[k] += lit[k]);
                hits += 1;
            }
        }
        if hits > 0 {
            let part = |v: f32| (v / f32::from(hits) * 4096.0).clamp(0.0, 65535.0) as u16;
            *p = [part(sum[0]), part(sum[1]), part(sum[2]), hits * 1024];
        }
    }
    Body { w, h, up, points }
}

/// The ray through one point of the picture against a block with round edges.
fn light(h: f32, xx: f32, yy: f32) -> Option<[f32; 3]> {
    let (dx, dy, dz) = (-S * Q, C * Q, P);
    let (mut x, mut y, mut z) = (C * xx - S * P * yy + dx * 4.0, S * xx + C * P * yy + dy * 4.0, -Q * yy + dz * 4.0);
    let half = h / 2.0;
    let (mut u, mut v, mut w);
    let mut left = 50;
    loop {
        u = x.abs() - HALF + ROUND;
        v = y.abs() - HALF + ROUND;
        w = (z - half).abs() - half + ROUND;
        let d =
            (u.max(0.0).powi(2) + v.max(0.0).powi(2) + w.max(0.0).powi(2)).sqrt() + u.max(v).max(w).min(0.0) - ROUND;
        if d < 0.000_4 {
            break;
        }
        (x, y, z) = (x - dx * d, y - dy * d, z - dz * d);
        left -= 1;
        if left == 0 || x > 0.461 || y < -0.461 || z < -0.001 {
            return None;
        }
    }
    let bump = |v: f32, middle: f32, wide: f32| (-((v - middle) / wide).powi(2)).exp();
    let unit = 1.0 / (u.max(0.0).powi(2) + v.max(0.0).powi(2) + w.max(0.0).powi(2)).sqrt().max(1e-6);
    let (nx, ny) = (x.signum() * u.max(0.0) * unit, y.signum() * v.max(0.0) * unit);
    let nz = (z - half).signum() * w.max(0.0) * unit;
    let (px, py, pz) = (x / HALF, y / HALF, z / h);
    let dot = (nx * dx + ny * dy + nz * dz).clamp(0.0, 1.0);
    let rim = (1.0 - dot).powi(4);
    let edge = ((1.0 - nx.abs().max(ny.abs()).max(nz.abs())) * 15.0).clamp(0.0, 1.0);
    // Where the ray goes after the block: into a room with a few soft lamps
    let (ax, ay, az) = (nx * dot * 2.0 - dx, ny * dot * 2.0 - dy, nz * dot * 2.0 - dz);
    let soft = bump(az, 0.564, 0.34) * bump(ax, 0.29, 0.9);
    let key = bump(ax, -0.76, 0.22) * bump(az, 0.622, 0.22)
        + bump(ay, -0.91, 0.37) * bump(az, 0.04, 0.205)
        + bump(az, 0.88, 0.14) * bump(ax, 0.33, 0.41);
    let strip = bump(az, 0.81, 0.065) * 0.93 + bump(az, -0.3, 0.018) * 0.69 + bump(ax, 0.25, 0.053) * 0.44;
    let collar = (bump(z, h - 0.054, 0.028) + bump(z, 0.055, 0.025)).min(1.0);
    let upright = bump(px, -0.955, 0.03) + bump(py, 0.943, 0.037);
    let shade = (z / 0.75 + 0.22).clamp(0.0, 1.0);
    let side = (nx * nx + ny * ny).min(1.0);
    let top = 0.98 + 0.065 * px - 0.052 * py + 0.05 * bump(px + py, -0.4, 1.1);
    let own = (0.85 * shade + 0.15)
        * ((0.245 + 0.182 * pz - 0.078 * px) * ny * ny + (0.384 + 0.14 * py + 0.16 * pz) * nx * nx)
        + top * nz.max(0.0).powi(2)
        + 0.24 * nz.min(0.0).powi(2);
    let depth = 0.21 * bump(pz, 0.84, 0.18)
        + 0.21 * bump(pz, 0.08, 0.063)
        + 0.11 * bump(py, 0.52, 0.32) * nx * nx
        + 0.098 * bump(px, -0.48, 0.55) * ny * ny;
    let shine = edge * (0.10 + soft * 0.25 + key * 0.47 + bump(az, 0.33, 0.075) * 0.44 + strip * 0.66)
        + rim * 0.45
        + side * (0.164 * collar + 0.14 * upright)
        + 0.05 * bump(px.abs().max(py.abs()), 0.815, 0.075)
        + bump(py, 0.7, 0.066) * nx * nx * 0.035
        + bump(px, -0.5, 0.06) * ny * ny * 0.04
        + bump(px * 0.53 - py, 0.5, 0.92) * 0.111 * nz * nz;
    Some([own + depth * side, shine, side * (0.88 + 0.65 * (1.0 - shade))])
}

// ---- colour ----

/// What a block is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stuff {
    pub colour: [u8; 3],
    /// How much of the light it throws back, 0 to 1.
    pub shine: f32,
    /// How much darker its sides are than its top.
    pub depth: f32,
}

/// A block in one colour: red, green, blue, already multiplied by the share of the point it covers.
type Skin = Vec<[u8; 4]>;

fn skin(body: &Body, stuff: &Stuff) -> Skin {
    let paint = |p: &Point| {
        if p[3] == 0 {
            return [0; 4];
        }
        let [own, shine, side] = [p[0], p[1], p[2]].map(|v| f32::from(v) / 4096.0);
        let cover = f32::from(p[3]) / 4096.0;
        let polish = (shine * stuff.shine).clamp(0.0, 1.0);
        // Shadows are a little cooler than the light
        let mut out = [0, 0, 0, (cover * 255.0) as u8];
        for (k, cool) in [1.0, 0.95, 0.82].into_iter().enumerate() {
            let v = f32::from(stuff.colour[k]) * own * (1.0 - stuff.depth * cool * side).max(0.3);
            out[k] = ((v * (1.0 - polish) + 252.0 * polish).min(255.0) * cover) as u8;
        }
        out
    };
    body.points.iter().map(paint).collect()
}

const fn stuff(colour: [u8; 3], shine: f32, depth: f32) -> Stuff {
    Stuff { colour, shine, depth }
}

/// Porcelain to graphite on black, ink to porcelain on white; the same shades as `shares` in `ui/theme.slint`.
pub const PALETTES: [Palette; 2] = [
    Palette {
        shares: [
            stuff([244, 242, 238], 0.9, 0.25),
            stuff([198, 196, 192], 0.9, 0.25),
            stuff([150, 149, 146], 0.82, 0.25),
            stuff([107, 107, 111], 0.72, 0.25),
            stuff([72, 72, 77], 0.6, 0.25),
        ],
        stored: stuff([92, 92, 96], 0.4, 0.2),
        empty: stuff([46, 46, 50], 0.14, 0.2),
        back: [17, 17, 19],
    },
    Palette {
        shares: [
            stuff([35, 35, 39], 0.7, 0.15),
            stuff([85, 85, 91], 0.75, 0.18),
            stuff([134, 134, 140], 0.8, 0.2),
            stuff([176, 176, 181], 0.88, 0.2),
            stuff([208, 208, 212], 0.9, 0.2),
        ],
        stored: stuff([196, 196, 201], 0.7, 0.2),
        empty: stuff([224, 224, 228], 0.5, 0.12),
        back: [252, 252, 252],
    },
];

/// The colours of the map: five shares, the largest first; what lies in quarantine; a place where nothing is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub shares: [Stuff; 5],
    pub stored: Stuff,
    pub empty: Stuff,
    /// Blocks step back into this colour while the pointer is on another share.
    pub back: [u8; 3],
}

// ---- the map ----

/// What a block shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// 0 to 4 a share, 5 in quarantine, 6 nothing.
    pub stuff: usize,
    /// The share it belongs to, also when it shows something else; -1 for none.
    pub share: i32,
    /// Height: 0 flat, 1 as high as this block can be. `more` comes on top, in steps.
    pub up: f32,
    pub more: f32,
    pub opacity: f32,
    pub back: bool,
}

pub struct Relief {
    blocks: Vec<Block>,
    bodies: Option<Arc<Bodies>>,
    palette: Palette,
    skins: HashMap<(usize, usize), Skin>,
    /// Pixels of the picture.
    size: (usize, usize),
    fine: usize,
    canvas: Vec<[u8; 4]>,
    /// Heights as they are drawn now, on their way to where they belong.
    now: Vec<f32>,
    looks: Vec<Look>,
}

pub const NOTHING: Look = Look { stuff: 6, share: -1, up: 0.0, more: 0.0, opacity: 0.55, back: false };

impl Relief {
    pub fn new(palette: Palette) -> Self {
        Self {
            blocks: blocks(),
            bodies: None,
            palette,
            skins: HashMap::new(),
            size: (0, 0),
            fine: 1,
            canvas: Vec::new(),
            now: vec![0.0; BLOCKS],
            looks: vec![NOTHING; BLOCKS],
        }
    }

    /// The width of a block that [`Bodies::new`] has to be asked for, for a map of this size in pixels.
    pub fn unit(w: usize, h: usize) -> f32 {
        let unit = (w as f32 / WIDE).min(h as f32 / TALL);
        unit * fine(unit) as f32
    }

    /// From now on the map has this size.
    pub fn set_bodies(&mut self, size: (usize, usize), bodies: Arc<Bodies>) {
        self.size = size;
        self.fine = fine(self.frame().0);
        self.bodies = Some(bodies);
        self.skins.clear();
    }

    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    pub fn is_ready(&self) -> bool {
        self.bodies.is_some()
    }

    pub fn set_palette(&mut self, palette: Palette) {
        if self.palette != palette {
            self.palette = palette;
            self.skins.clear();
        }
    }

    /// What every block shows; asked with its rank and its place from the left (0 to 1).
    pub fn set(&mut self, look: impl Fn(usize, f32) -> Look) {
        for (l, b) in self.looks.iter_mut().zip(&self.blocks) {
            *l = look(b.rank, b.x / WIDE);
        }
    }

    fn goal(&self, n: usize) -> f32 {
        let l = &self.looks[n];
        self.blocks[n].full * l.up + l.more
    }

    /// One frame: every block goes a part of its way, `slow` is the time it takes. Returns whether all have arrived.
    pub fn step(&mut self, seconds: f32, slow: f32) -> bool {
        let part = 1.0 - (-seconds / slow.max(0.001)).exp();
        let mut still = true;
        for n in 0..BLOCKS {
            let goal = self.goal(n);
            let far = goal - self.now[n];
            if far.abs() < 0.03 {
                self.now[n] = goal;
            } else {
                self.now[n] += far * part;
                still = false;
            }
        }
        still
    }

    /// The block under a point of the picture, as its share.
    pub fn at(&self, x: f32, y: f32) -> i32 {
        let (unit, left, top) = self.frame();
        for (n, b) in self.blocks.iter().enumerate().rev() {
            let (dx, dy) = ((x - left) / unit - b.x, (y - top) / unit - b.y);
            let cap = height(self.now[n].round() as usize) * Q;
            // The point belongs to the block when it lies above its foot or on its top, seen along the slant
            let inside = |dy: f32| {
                let (u, v) = (C * dx - S * dy / P, S * dx + C * dy / P);
                u.abs() <= 0.48 && v.abs() <= 0.48
            };
            if (0..=8).any(|k| inside(dy + cap * k as f32 / 8.0)) {
                return self.looks[n].share;
            }
        }
        -1
    }

    /// Pixels in a width of a block, and where the map begins in the picture.
    fn frame(&self) -> (f32, f32, f32) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let unit = (w / WIDE).min(h / TALL);
        (unit, (w - WIDE * unit) / 2.0, (h - TALL * unit) / 2.0)
    }

    /// Puts the blocks together. `out` has room for the whole picture; colours are multiplied by their opacity.
    pub fn draw(&mut self, out: &mut [[u8; 4]]) {
        out.fill([0; 4]);
        let Some(bodies) = self.bodies.clone() else { return };
        let (w, h) = (self.size.0 * self.fine, self.size.1 * self.fine);
        let (unit, left, top) = self.frame();
        let unit = unit * self.fine as f32;
        let (left, top) = (left * self.fine as f32, top * self.fine as f32);
        for n in 0..BLOCKS {
            let key = (self.looks[n].stuff, self.level(n));
            self.skins.entry(key).or_insert_with(|| {
                let p = &self.palette;
                let stuff = p.shares.get(key.0).unwrap_or(if key.0 == 5 { &p.stored } else { &p.empty });
                skin(&bodies.levels[key.1], stuff)
            });
        }
        let mut canvas = std::mem::take(&mut self.canvas);
        canvas.clear();
        canvas.resize(w * h, [0; 4]);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4);
        let band = h.div_ceil(cores).div_ceil(self.fine).max(1) * self.fine;
        let fine = self.fine;
        let this = &*self;
        std::thread::scope(|scope| {
            let parts = canvas.chunks_mut(band * w).zip(out.chunks_mut(band / fine * this.size.0));
            for (n, (canvas, out)) in parts.enumerate() {
                let bodies = &bodies;
                scope.spawn(move || {
                    let from = n * band;
                    let rows = canvas.len() / w;
                    for (i, b) in this.blocks.iter().enumerate() {
                        let l = &this.looks[i];
                        let level = this.level(i);
                        let body = &bodies.levels[level];
                        let lift = ((this.now[i] - level as f32) * STEP * Q).clamp(-0.08, 0.18);
                        let x = (left + b.x * unit).round() as isize - body.w as isize / 2;
                        let y = (top + (b.y - lift) * unit).round() as isize - body.up as isize;
                        let share = (l.opacity * 256.0) as u32;
                        if share > 0 {
                            let back = l.back.then_some(this.palette.back);
                            let skin = &this.skins[&(l.stuff, level)];
                            put(canvas, (w, from, rows), skin, (body.w, body.h), (x, y), share, back);
                        }
                    }
                    shrink(canvas, w, out, fine);
                });
            }
        });
        self.canvas = canvas;
    }

    fn level(&self, n: usize) -> usize {
        (self.now[n].round().max(0.0) as usize).min(LEVELS - 1)
    }

    /// The same blocks seen from above: a plain grid. Colours come from the palette as they are.
    pub fn draw_flat(&self, out: &mut [[u8; 4]]) {
        out.fill([0; 4]);
        let (w, h) = self.size;
        let cell = (w as f32 / (COLUMNS as f32 + 0.1)).min(h as f32 / (LINES as f32 + 0.1));
        let (left, top) = self.flat_corner(cell);
        for (n, b) in self.blocks.iter().enumerate() {
            let l = &self.looks[n];
            let p = &self.palette;
            let colour = p.shares.get(l.stuff).unwrap_or(if l.stuff == 5 { &p.stored } else { &p.empty }).colour;
            let opacity = l.opacity * if l.back { 0.3 } else { 1.0 };
            let (x0, y0) = (left + b.column as f32 * cell + cell * 0.05, top + b.line as f32 * cell + cell * 0.05);
            let (half, round) = (cell * 0.45, cell * 0.1);
            for y in (y0 as usize)..((y0 + cell) as usize).min(h) {
                for x in (x0 as usize)..((x0 + cell) as usize).min(w) {
                    let q = |at: usize, from: f32| ((at as f32 + 0.5 - from - half).abs() - half + round).max(0.0);
                    let far = q(x, x0).hypot(q(y, y0)) - round;
                    let a = (0.5 - far).clamp(0.0, 1.0) * opacity;
                    if a > 0.0 {
                        let c = colour.map(|v| (f32::from(v) * a) as u8);
                        out[y * w + x] = [c[0], c[1], c[2], (a * 255.0) as u8];
                    }
                }
            }
        }
    }

    fn flat_corner(&self, cell: f32) -> (f32, f32) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        ((w - cell * COLUMNS as f32) / 2.0, (h - cell * LINES as f32) / 2.0)
    }

    pub fn at_flat(&self, x: f32, y: f32) -> i32 {
        let cell = (self.size.0 as f32 / (COLUMNS as f32 + 0.1)).min(self.size.1 as f32 / (LINES as f32 + 0.1));
        let (left, top) = self.flat_corner(cell);
        let (i, j) = ((x - left) / cell, (y - top) / cell);
        let here = |b: &Block| i >= 0.0 && j >= 0.0 && (b.column, b.line) == (i as usize, j as usize);
        self.blocks.iter().position(here).map_or(-1, |n| self.looks[n].share)
    }
}

/// One block onto the rows `from..from + rows` of the canvas.
fn put(
    canvas: &mut [[u8; 4]],
    (w, from, rows): (usize, usize, usize),
    skin: &Skin,
    (sw, sh): (usize, usize),
    (x, y): (isize, isize),
    share: u32,
    back: Option<[u8; 3]>,
) {
    let first = (from as isize - y).max(0) as usize;
    let last = ((from + rows) as isize - y).clamp(0, sh as isize) as usize;
    let cut = (-x).max(0) as usize;
    let end = (w as isize - x).clamp(0, sw as isize) as usize;
    if cut >= end {
        return;
    }
    for row in first..last {
        let at = (y + row as isize) as usize - from;
        let to = &mut canvas[at * w + (x + cut as isize) as usize..][..end - cut];
        let s = &skin[row * sw + cut..row * sw + end];
        for (d, s) in to.iter_mut().zip(s) {
            if s[3] == 0 {
                continue;
            }
            if s[3] == 255 && share == 256 && back.is_none() {
                *d = *s;
                continue;
            }
            let mut c = s.map(u32::from);
            if let Some(b) = back {
                (0..3).for_each(|k| c[k] = (c[k] * 92 + u32::from(b[k]) * c[3] * 164 / 255) >> 8);
            }
            let keep = 256 - ((c[3] * share) >> 8) * 257 / 256;
            (0..4).for_each(|k| d[k] = (((c[k] * share) >> 8) + ((u32::from(d[k]) * keep) >> 8)).min(255) as u8);
        }
    }
}

/// `fine` by `fine` pixels become one.
fn shrink(canvas: &[[u8; 4]], w: usize, out: &mut [[u8; 4]], fine: usize) {
    if fine == 1 {
        out.copy_from_slice(&canvas[..out.len()]);
        return;
    }
    for (y, row) in out.chunks_exact_mut(w / 2).enumerate() {
        let (a, b) = canvas[y * 2 * w..][..2 * w].split_at(w);
        for ((o, a), b) in row.iter_mut().zip(a.as_chunks::<2>().0).zip(b.as_chunks::<2>().0) {
            *o = std::array::from_fn(|k| {
                ((u16::from(a[0][k]) + u16::from(a[1][k]) + u16::from(b[0][k]) + u16::from(b[1][k]) + 2) / 4) as u8
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(w: usize, h: usize) -> Relief {
        let mut m = Relief::new(PALETTES[0]);
        m.set_bodies((w, h), Arc::new(Bodies::new(Relief::unit(w, h))));
        m
    }

    #[test]
    fn every_block_has_its_place_and_can_be_pointed_at() {
        let mut m = map(286, 156);
        let mut ranks: Vec<usize> = m.blocks.iter().map(|b| b.rank).collect();
        ranks.sort_unstable();
        assert_eq!(ranks, (0..BLOCKS).collect::<Vec<_>>());
        m.set(|rank, x| {
            assert!((0.0..=1.0).contains(&x));
            Look { stuff: 0, share: rank as i32, up: 1.0, more: 0.0, opacity: 1.0, back: false }
        });
        while !m.step(0.02, 0.05) {}
        let mut seen = std::collections::HashSet::new();
        for y in 0..156 {
            for x in 0..286 {
                seen.insert(m.at(x as f32, y as f32));
            }
        }
        // A low block can hide behind a high one, most are in sight
        assert!(seen.contains(&-1) && seen.len() > 70, "{}", seen.len());
        assert_eq!(
            m.at_flat(3.0, 80.0),
            m.looks[m.blocks.iter().position(|b| (b.column, b.line) == (0, 3)).unwrap()].share
        );
    }

    #[test]
    fn it_is_drawn_inside_the_picture_and_solid() {
        for (w, h) in [(300, 160), (60, 40), (900, 300)] {
            let mut m = map(w, h);
            m.set(|rank, _| Look { stuff: rank % 7, share: 0, up: 1.0, more: 1.75, opacity: 1.0, back: rank % 2 == 0 });
            m.step(100.0, 0.01);
            let mut out = vec![[9u8; 4]; w * h];
            m.draw(&mut out);
            assert!(out.iter().all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "colours above their opacity");
            let solid = out.iter().filter(|p| p[3] > 250).count();
            assert!(solid > w * h / 8, "{solid} of {}", w * h);
            assert_eq!(out[0], [0; 4]);
            m.draw_flat(&mut out);
            assert!(out.iter().all(|p| p[0] <= p[3]));
        }
    }
}
