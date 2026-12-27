//! The eraser that goes over the field of cells while files are being moved.

/// The two halves of the mark, and the crumbs it leaves, on a 32 x 32 field.
const BODY: &str = "M8.8 11.6 L18.1 2.3 Q20.7 -.3 23.3 2.3 L29.7 8.7 Q32.3 11.3 29.7 13.9 L20.4 23.2 Z \
    M6.5 13.9 L18.1 25.5 L14.5 29.1 Q13.6 30 12.4 30 L9.4 30 Q8 30 7 29 L1.7 23.7 Q-.7 21.3 1.7 18.7 Z";
const CRUMBS: &str = "M21.65 25 L24.35 25 Q25.5 25 25.5 26.15 L25.5 28.85 Q25.5 30 24.35 30 L21.65 30 Q20.5 30 20.5 28.85 \
    L20.5 26.15 Q20.5 25 21.65 25 Z M28.35 20 L30.45 20 Q31.3 20 31.3 20.85 L31.3 22.95 Q31.3 23.8 30.45 23.8 L28.35 23.8 \
    Q27.5 23.8 27.5 22.95 L27.5 20.85 Q27.5 20 28.35 20 Z";

/// Fastest way across the field, in seconds: a cleaning that takes a blink is still seen.
const FASTEST: f32 = 1.5;
/// The eraser starts and ends just outside the field.
const OUTSIDE: f32 = 0.06;

/// Where the eraser is on its way from left (0) to right (1).
pub struct Wipe {
    at: f32,
    goal: f32,
    clock: f32,
}

/// How to draw it now.
pub struct Look {
    pub x: f32,
    pub y: f32,
    pub body: String,
    pub crumbs: String,
}

impl Default for Wipe {
    fn default() -> Self {
        Self { at: 0.0, goal: 0.02, clock: 0.0 }
    }
}

impl Wipe {
    /// The work has come this far, 0 to 1. The eraser follows, it never runs ahead.
    pub fn follow(&mut self, share: f32) {
        self.goal = self.goal.max(share.clamp(0.0, 1.0));
    }

    /// One frame. Returns whether the eraser has crossed the whole field.
    pub fn step(&mut self, seconds: f32) -> bool {
        self.clock += seconds.min(0.1);
        let far = (self.goal - self.at) * (seconds * 9.0).min(1.0);
        self.at = (self.at + far.clamp(0.0, seconds / FASTEST) + 0.0002).min(self.goal);
        self.at >= 0.995
    }

    pub fn stand(&mut self, share: f32) {
        (self.at, self.goal, self.clock) = (share, share, 0.12);
    }

    /// Share of the field that is already wiped at this height (0 top, 1 bottom): the edge follows the slant.
    pub fn passed(&self, x: f32, y: f32) -> bool {
        self.at > 0.0 && x < self.x() - (y - 0.5) * 0.045
    }

    /// Share of its way, 0 to 1.
    pub fn way(&self) -> f32 {
        self.at
    }

    /// How flat a block of the raised map is at this place (0 left, 1 right): 0 untouched, 1 wiped.
    pub fn over(&self, x: f32) -> f32 {
        let t = ((self.at * 16.1 - x * crate::relief::WIDE + 0.6) / 2.0).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn x(&self) -> f32 {
        self.at * (1.0 + 2.0 * OUTSIDE) - OUTSIDE
    }

    pub fn look(&self) -> Look {
        let sway = (self.clock * 7.4).sin();
        let turn = (sway * 7.0).to_radians();
        Look { x: self.x(), y: sway * 16.0, body: turned(BODY, turn), crumbs: turned(CRUMBS, turn) }
    }
}

/// The outline turned around its middle and drawn a little smaller, so its corners stay inside the field.
fn turned(outline: &str, angle: f32) -> String {
    let (sin, cos) = angle.sin_cos();
    let mut out = String::with_capacity(outline.len() + 64);
    let mut x = None;
    for word in outline.split_whitespace() {
        let digits = word.trim_start_matches(|c: char| c.is_ascii_uppercase());
        out.push_str(&word[..word.len() - digits.len()]);
        let Ok(v) = digits.parse::<f32>() else { continue };
        match x.take() {
            None => x = Some(v),
            Some(x) => {
                let (dx, dy) = ((x - 16.0) * 0.88, (v - 16.0) * 0.88);
                out.push_str(&format!("{:.2} {:.2} ", 16.0 + dx * cos - dy * sin, 16.0 + dx * sin + dy * cos));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_follows_the_work_and_takes_its_time() {
        let mut w = Wipe::default();
        assert!(!w.passed(0.0, 0.5));
        w.follow(1.0);
        let mut frames = 0;
        while !w.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 400);
        }
        assert!(frames > 80, "{frames}");
        assert!(w.passed(1.0, 1.0) && w.passed(0.0, 0.0));
        let mut w = Wipe::default();
        w.follow(0.5);
        (0..600).for_each(|_| assert!(!w.step(1.0 / 60.0)));
        assert!(w.passed(0.4, 0.5) && !w.passed(0.6, 0.5), "it waits for the files");
    }

    #[test]
    fn the_outline_stays_one() {
        let straight = turned(BODY, 0.0);
        assert!(straight.starts_with("M9.66 12.13 L"), "{straight}");
        assert_eq!(straight.matches('Q').count(), BODY.matches('Q').count());
        assert_eq!(turned(CRUMBS, 0.1).matches('Z').count(), 2);
    }
}
