//! Draws the picture beside the entry "Mods" in the main menu, a road case backstage with notes and
//! a patch cable coming out of it, and the icon of the entry. Nothing in them is from the game.
//!
//! `mods-pictures [folder] [width] [samples per pixel]`
//!
//! The picture is made by a small path tracer over distance functions, in 10 minutes. For a try, a
//! width of 605 and 9 samples are enough. With 0 samples it only makes the icon.

mod finish;
mod icon;

use std::f32::consts::PI;
use std::ops::{Add, AddAssign, Mul, Neg, Sub};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct V(f32, f32, f32);

impl Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}
impl Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
}
impl Mul<f32> for V {
    type Output = V;
    fn mul(self, k: f32) -> V {
        V(self.0 * k, self.1 * k, self.2 * k)
    }
}
impl Mul<V> for V {
    type Output = V;
    fn mul(self, o: V) -> V {
        V(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }
}
impl Neg for V {
    type Output = V;
    fn neg(self) -> V {
        self * -1.0
    }
}
impl AddAssign for V {
    fn add_assign(&mut self, o: V) {
        *self = *self + o;
    }
}

impl V {
    fn dot(self, o: V) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    fn cross(self, o: V) -> V {
        V(
            self.1 * o.2 - self.2 * o.1,
            self.2 * o.0 - self.0 * o.2,
            self.0 * o.1 - self.1 * o.0,
        )
    }
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    fn unit(self) -> V {
        self * (1.0 / self.len().max(1e-9))
    }
    fn abs(self) -> V {
        V(self.0.abs(), self.1.abs(), self.2.abs())
    }
    fn max(self, k: f32) -> V {
        V(self.0.max(k), self.1.max(k), self.2.max(k))
    }
    fn lum(self) -> f32 {
        0.2126 * self.0 + 0.7152 * self.1 + 0.0722 * self.2
    }
    fn mix(self, o: V, k: f32) -> V {
        self * (1.0 - k) + o * k
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---- Chance ----

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let x = (((self.0 >> 18) ^ self.0) >> 27) as u32;
        (x.rotate_right((self.0 >> 59) as u32) >> 8) as f32 / 16777216.0
    }
}

fn hash(x: f32, y: f32) -> f32 {
    let n = (x * 127.1 + y * 311.7).sin() * 43758.547;
    n - n.floor()
}

fn noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (smooth(0.0, 1.0, x - ix), smooth(0.0, 1.0, y - iy));
    let a = hash(ix, iy) * (1.0 - fx) + hash(ix + 1.0, iy) * fx;
    let b = hash(ix, iy + 1.0) * (1.0 - fx) + hash(ix + 1.0, iy + 1.0) * fx;
    a * (1.0 - fy) + b * fy
}

// ---- Shapes ----

fn cuboid(p: V, half: V, r: f32) -> f32 {
    let q = p.abs() - half + V(r, r, r);
    q.max(0.0).len() + q.0.max(q.1).max(q.2).min(0.0) - r
}

fn frame(p: V, half: V, e: f32) -> f32 {
    let p = p.abs() - half;
    let q = (p + V(e, e, e)).abs() - V(e, e, e);
    let one = |a: f32, b: f32, c: f32| V(a, b, c).max(0.0).len() + a.max(b).max(c).min(0.0);
    one(p.0, q.1, q.2)
        .min(one(q.0, p.1, q.2))
        .min(one(q.0, q.1, p.2))
}

/// Around the y axis.
fn disc(p: V, r: f32, half: f32, round: f32) -> f32 {
    let a = (p.0 * p.0 + p.2 * p.2).sqrt() - r + round;
    let b = p.1.abs() - half + round;
    (a.max(0.0).powi(2) + b.max(0.0).powi(2)).sqrt() + a.max(b).min(0.0) - round
}

fn rod(p: V, a: V, b: V, r: f32) -> f32 {
    let (pa, ba) = (p - a, b - a);
    (pa - ba * (pa.dot(ba) / ba.dot(ba)).clamp(0.0, 1.0)).len() - r
}

fn turn_y(p: V, angle: (f32, f32)) -> V {
    V(
        p.0 * angle.1 - p.2 * angle.0,
        p.1,
        p.0 * angle.0 + p.2 * angle.1,
    )
}

fn line2(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py, bx, by) = (x - a.0, y - a.1, b.0 - a.0, b.1 - a.1);
    let h = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    // Square ends, as from a stencil.
    let (dx, dy) = ((px - bx * h).abs(), (py - by * h).abs());
    if bx == 0.0 || by == 0.0 {
        dx.max(dy)
    } else {
        (dx * dx + dy * dy).sqrt()
    }
}

fn ring2(x: f32, y: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let (qx, qy) = (x.abs() - hx + r, y.abs() - hy + r);
    ((qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r).abs()
}

/// The word on the case, negative where the paint is. One unit is the height of a letter.
fn word(x: f32, y: f32) -> f32 {
    const T: f32 = 0.085;
    let (w, h) = (0.2, 0.5 - T);
    let mut d = f32::MAX;
    // M
    let q = x + 1.02;
    let m = 0.265;
    d = d
        .min(line2(q, y, (-m, -h), (-m, h)) - T)
        .min(line2(q, y, (m, -h), (m, h)) - T);
    d = d.min((line2(q.abs(), y, (m - 0.02, h - 0.02), (0.0, -0.16)) - T).max(y - 0.5));
    // O
    let q = x + 0.3;
    d = d.min((ring2(q, y, w, h, 0.13) - T).max(0.028 - q.abs()));
    // D: the ring with a straight left side.
    let q = x - 0.33;
    let left = line2(q, y, (-w, -h), (-w, h)) - T;
    let bow = (ring2(q + 0.1, y, w + 0.1, h, 0.15) - T).max(-w - q);
    d = d.min(left.min(bow).max(0.028 - (q - 0.03).abs()));
    // S
    let q = x - 0.95;
    for (a, b) in [
        ((w, h), (-w, h)),
        ((-w, h), (-w, 0.0)),
        ((-w, 0.0), (w, 0.0)),
        ((w, 0.0), (w, -h)),
        ((w, -h), (-w, -h)),
    ] {
        d = d.min(line2(q, y, a, b) - T);
    }
    // Its two open ends point down and up a little.
    d = d
        .min(line2(q, y, (w, h), (w, h - 0.14)) - T)
        .min(line2(q, y, (-w, -h), (-w, -h + 0.14)) - T);
    d
}

// ---- The scene ----

const FLOOR: u32 = 0;
const CURTAIN: u32 = 1;
const PANEL: u32 = 2;
const METAL: u32 = 3;
const FOAM: u32 = 4;
const RUBBER: u32 = 5;
const CHROME: u32 = 6;
const CAP: u32 = 7;
const CABLE: u32 = 8;
const CABLE2: u32 = 9;
const GRILL: u32 = 10;
const TOLEX: u32 = 11;
const TRUSS: u32 = 12;
const LENS_A: u32 = 13;
const LENS_B: u32 = 14;
const PANEL2: u32 = 15;
const DARK: u32 = 16;
const BAND: u32 = 20;

const COLORS: [V; 5] = [
    V(0.05, 0.85, 0.16),
    V(1.0, 0.03, 0.05),
    V(1.0, 0.72, 0.02),
    V(0.03, 0.32, 1.0),
    V(1.0, 0.27, 0.02),
];

const CASE: V = V(0.0, 0.49, 0.0);
const BODY: V = V(0.8, 0.36, 0.43);
const LID: f32 = 0.13;

struct Gem {
    at: V,
    color: usize,
    size: f32,
    x: V,
    y: V,
    z: V,
}

struct Cable {
    parts: Vec<([V; 9], V, f32)>,
    r: f32,
    mat: u32,
}

struct Light {
    at: V,
    r: f32,
    color: V,
    dir: V,
    inner: f32,
    outer: f32,
    haze: f32,
}

struct Scene {
    case: (f32, f32),
    amp: (f32, f32),
    second: (f32, f32),
    lid: (f32, f32),
    gems: Vec<Gem>,
    cables: Vec<Cable>,
    jack: (V, V),
    lights: Vec<Light>,
    dust: Vec<(V, f32, V)>,
}

fn curve(points: &[V], r: f32, mat: u32) -> Cable {
    // Through all points (Catmull-Rom).
    let mut line = Vec::new();
    for i in 0..points.len() - 1 {
        let at = |k: isize| points[(i as isize + k).clamp(0, points.len() as isize - 1) as usize];
        let (a, b, c, d) = (at(-1), at(0), at(1), at(2));
        for k in 0..8 {
            let t = k as f32 / 8.0;
            line.push(
                (b * 2.0
                    + (c - a) * t
                    + (a * 2.0 - b * 5.0 + c * 4.0 - d) * (t * t)
                    + (b * 3.0 - a - c * 3.0 + d) * (t * t * t))
                    * 0.5,
            );
        }
    }
    line.push(*points.last().unwrap());
    let parts = line.windows(9).step_by(8).map(|w| {
        let part: [V; 9] = w.try_into().unwrap();
        let middle = part.iter().fold(V::default(), |a, b| a + *b) * (1.0 / 9.0);
        (
            part,
            middle,
            part.iter().map(|p| (*p - middle).len()).fold(0.0, f32::max) + r,
        )
    });
    Cable {
        parts: parts.collect(),
        r,
        mat,
    }
}

impl Scene {
    fn new() -> Self {
        let case: (f32, f32) = (0.36f32.sin(), 0.36f32.cos());
        // From the case to the world.
        let world = |p: V| {
            V(
                p.0 * case.1 + p.2 * case.0,
                p.1,
                -p.0 * case.0 + p.2 * case.1,
            ) + CASE
        };
        let mut gems = Vec::new();
        let mut gem =
            |x: f32, y: f32, z: f32, color: usize, size: f32, tilt: f32, roll: f32, yaw: f32| {
                let up = V(roll.sin(), tilt.cos() * roll.cos(), tilt.sin()).unit();
                let side = V(yaw.cos(), 0.0, yaw.sin());
                let side = (side - up * side.dot(up)).unit();
                gems.push(Gem {
                    at: world(V(x, y, z)),
                    color,
                    size,
                    x: side,
                    y: up,
                    z: side.cross(up),
                });
            };
        // In the case, up to the rim.
        gem(-0.55, 0.30, 0.10, 3, 1.15, 0.5, -0.35, 0.3);
        gem(-0.24, 0.33, 0.20, 0, 1.15, 0.55, 0.25, -0.2);
        gem(0.12, 0.31, 0.12, 2, 1.15, 0.7, -0.15, 0.1);
        gem(0.50, 0.32, 0.16, 1, 1.15, 0.45, 0.4, 0.5);
        gem(-0.02, 0.36, -0.18, 4, 1.15, 0.9, 0.3, 0.8);
        gem(0.33, 0.35, -0.16, 0, 1.1, 0.8, -0.3, 0.2);
        gem(-0.40, 0.36, -0.16, 1, 1.1, 0.7, 0.1, 0.2);
        // On the way out.
        gem(-0.30, 0.66, 0.02, 2, 1.1, 0.75, 0.35, -0.3);
        gem(0.14, 0.72, 0.08, 3, 1.15, 0.85, -0.3, 0.25);
        gem(0.52, 0.80, 0.0, 4, 1.05, 0.6, -0.5, 0.6);
        gem(-0.10, 1.00, 0.05, 1, 1.05, 0.95, 0.25, 0.0);
        gem(0.36, 1.10, 0.02, 0, 1.0, 0.75, -0.45, 0.4);
        gem(0.80, 1.02, 0.10, 2, 0.95, 0.9, -0.6, 0.7);

        let out = |x: f32, y: f32, z: f32| world(V(x, y, z));
        let orange = [
            out(0.30, 0.05, 0.1),
            out(0.45, 0.34, 0.28),
            out(0.56, 0.425, 0.44),
            out(0.62, 0.25, 0.53),
            out(0.68, -0.1, 0.52),
            out(0.78, -0.40, 0.56),
            V(1.25, 0.026, 0.62),
            V(1.62, 0.026, 0.36),
            V(1.95, 0.026, 0.52),
            V(1.92, 0.026, 0.86),
            V(1.55, 0.03, 0.92),
            V(1.36, 0.05, 0.68),
            V(1.60, 0.035, 0.44),
            V(2.08, 0.026, 0.40),
            V(2.42, 0.026, 0.62),
            V(2.58, 0.028, 0.95),
        ];
        let blue = [
            out(-0.45, 0.1, 0.1),
            out(-0.55, 0.36, 0.3),
            out(-0.60, 0.42, 0.45),
            out(-0.63, 0.2, 0.52),
            out(-0.60, -0.2, 0.53),
            out(-0.70, -0.44, 0.60),
            V(-0.62, 0.022, 1.15),
            V(-1.1, 0.022, 1.2),
            V(-1.7, 0.022, 0.9),
            V(-2.4, 0.022, 1.1),
        ];
        let cables = vec![curve(&orange, 0.021, CABLE), curve(&blue, 0.018, CABLE2)];
        let jack = (V(2.58, 0.030, 0.95), V(0.38, 0.0, 0.92).unit());

        let aim = |from: V, to: V| (to - from).unit();
        let spot = |at: V, to: V, r: f32, color: V, inner: f32, outer: f32, haze: f32| Light {
            at,
            r,
            color,
            dir: aim(at, to),
            inner: inner.to_radians().cos(),
            outer: outer.to_radians().cos(),
            haze,
        };
        let bulb = |at: V, r: f32, color: V, haze: f32| Light {
            at,
            r,
            color,
            dir: V(0.0, 1.0, 0.0),
            inner: -2.0,
            outer: -3.0,
            haze,
        };
        let mut lights = vec![
            // Behind it: blue from the right, magenta from the left.
            spot(
                V(2.55, 2.22, -2.1),
                V(0.15, 0.55, 0.1),
                0.09,
                V(0.22, 0.50, 1.0) * 170.0,
                11.0,
                18.0,
                0.10,
            ),
            spot(
                V(-1.75, 2.35, -2.2),
                V(0.25, 0.4, 0.3),
                0.09,
                V(0.95, 0.18, 0.80) * 120.0,
                10.0,
                17.0,
                0.10,
            ),
            // From the front, large and weak, so that the case can be read.
            spot(
                V(3.3, 2.7, 2.7),
                V(0.1, 0.45, 0.0),
                0.45,
                V(0.72, 0.82, 1.0) * 25.0,
                12.0,
                38.0,
                0.0,
            ),
            // On the curtain.
            spot(
                V(3.1, 0.1, -2.2),
                V(2.3, 1.7, -3.3),
                0.08,
                V(0.06, 0.20, 1.0) * 20.0,
                30.0,
                75.0,
                0.0,
            ),
            // On the amplifiers.
            spot(
                V(-3.4, 1.9, 0.6),
                V(-1.9, 0.9, -1.7),
                0.2,
                V(0.75, 0.20, 1.0) * 14.0,
                20.0,
                40.0,
                0.0,
            ),
            // The glow of what is in the case.
            bulb(
                world(V(0.05, 0.12, -0.05)),
                0.12,
                V(1.0, 0.46, 0.12) * 5.2,
                0.13,
            ),
        ];
        for g in gems.iter().skip(7) {
            lights.push(bulb(g.at, 0.1, COLORS[g.color] * 0.10, 0.05));
        }
        let mut rng = Rng(77);
        let dust = (0..70)
            .map(|i| {
                let h = rng.next().powf(1.3) * 1.55;
                let spread = 0.45 + h * 0.45;
                let at = world(V(
                    (rng.next() - 0.5) * 2.0 * spread + h * 0.25,
                    0.42 + h,
                    (rng.next() - 0.5) * spread,
                ));
                let color = if i % 4 == 0 {
                    COLORS[i / 4 % 5]
                } else {
                    V(1.0, 0.55, 0.18)
                };
                (
                    at,
                    0.0035 + 0.005 * rng.next().powi(3),
                    color * (14.0 + 30.0 * rng.next()),
                )
            })
            .collect();
        let lean = 1.88f32;
        Self {
            case,
            amp: ((-0.42f32).sin(), (-0.42f32).cos()),
            second: (0.5f32.sin(), 0.5f32.cos()),
            lid: (lean.sin(), lean.cos()),
            gems,
            cables,
            jack,
            lights,
            dust,
        }
    }

    fn case_at(&self, p: V, best: &mut (f32, u32)) {
        let q = turn_y(p - CASE, self.case);
        let far = cuboid(q - V(0.0, 0.33, -0.14), V(0.9, 0.95, 0.78), 0.0);
        if far > 0.12 {
            if far < best.0 {
                *best = (far, PANEL);
            }
            return;
        }
        let mut add = |d: f32, m: u32| {
            if d < best.0 {
                *best = (d, m)
            }
        };
        // The body, open at the top.
        let hole = cuboid(q - V(0.0, 0.10, 0.0), BODY - V(0.045, 0.02, 0.045), 0.005);
        add(
            cuboid(q, BODY - V(0.012, 0.012, 0.012), 0.004).max(-hole),
            PANEL,
        );
        let lining =
            cuboid(q - V(0.0, 0.10, 0.0), BODY - V(0.052, 0.035, 0.052), 0.005).abs() - 0.004;
        add(lining.max(q.1 - BODY.1 + 0.02), FOAM);
        add(frame(q, BODY, 0.017) - 0.003, METAL);
        // The groove of the lid runs along the rim.
        let corner = q.abs() - BODY + V(0.012, 0.012, 0.012);
        add(
            (corner.len() - 0.052)
                .max(-(q.abs() - BODY + V(0.03, 0.03, 0.03)).max(0.0).len() - 1.0),
            CHROME,
        );
        // Two latches in dishes.
        let l = V(q.0.abs() - 0.50, q.1 - 0.215, q.2 - BODY.2);
        let plate = cuboid(l, V(0.078, 0.072, 0.007), 0.006).max(-cuboid(
            l - V(0.0, 0.0, 0.01),
            V(0.058, 0.052, 0.013),
            0.012,
        ));
        add(plate, METAL);
        let turned = V(l.0 * 0.8 - l.1 * 0.6, l.0 * 0.6 + l.1 * 0.8, l.2 - 0.006);
        add(cuboid(turned, V(0.045, 0.011, 0.005), 0.005), CHROME);
        add(disc(V(l.0, l.2 - 0.004, l.1), 0.02, 0.008, 0.003), CHROME);
        // Rivets beside the edges.
        let rx = (q.0 / 0.2 - 0.5).round() * 0.2 + 0.1;
        let rivet = V(q.0 - rx.clamp(-0.7, 0.7), q.1.abs() - 0.348, q.2 - BODY.2);
        add(rivet.len() - 0.008, CHROME);
        // Wheels.
        let w = V(q.0.abs() - 0.62, q.1 + 0.43, q.2.abs() - 0.29);
        add(disc(V(w.1, w.0, w.2), 0.058, 0.02, 0.008), RUBBER);
        add(
            cuboid(w - V(0.0, 0.045, 0.0), V(0.034, 0.03, 0.03), 0.004),
            METAL,
        );
        // The lid: `u` runs from the hinge to its front edge, `w` away from the case.
        let h = V(q.0, q.1 - BODY.1 - 0.01, q.2 + BODY.2);
        let (s, c) = self.lid;
        let (u, w) = (h.2 * c + h.1 * s, h.1 * c - h.2 * s);
        let k = V(h.0, w - LID, u - BODY.2);
        let half = V(BODY.0, LID, BODY.2);
        let hole = cuboid(k + V(0.0, 0.05, 0.0), half - V(0.045, 0.02, 0.045), 0.005);
        add(
            cuboid(k, half - V(0.012, 0.012, 0.012), 0.004).max(-hole),
            PANEL,
        );
        // Foam like in a studio.
        let bumps = 0.011 * ((k.0 * 52.0).sin() * (k.2 * 52.0).sin());
        add(
            (cuboid(k - V(0.0, 0.085, 0.0), half - V(0.05, 0.105, 0.05), 0.004) - bumps) * 0.75,
            FOAM,
        );
        add(frame(k, half, 0.017) - 0.003, METAL);
        add(
            (k.abs() - half + V(0.012, 0.012, 0.012)).len() - 0.05,
            CHROME,
        );
    }

    fn gem_at(&self, g: &Gem, p: V, best: &mut (f32, u32)) {
        let d = p - g.at;
        let far = d.len() - 0.17 * g.size;
        if far > 0.05 {
            if far < best.0 {
                *best = (far, CAP);
            }
            return;
        }
        let k = g.size;
        let mut q = V(d.dot(g.x), d.dot(g.y), d.dot(g.z)) * (1.0 / k);
        q.0 -= q.0.clamp(-0.04, 0.04);
        let mut add = |d: f32, m: u32| {
            if d * k < best.0 {
                *best = (d * k, m)
            }
        };
        add(disc(q + V(0.0, 0.034, 0.0), 0.108, 0.018, 0.009), CHROME);
        // The band gets narrower towards the top.
        let slim = 0.094 - (q.1 + 0.02) * 0.42;
        add(
            disc(q - V(0.0, 0.004, 0.0), slim, 0.024, 0.006) * 0.9,
            BAND + g.color as u32,
        );
        add(disc(q - V(0.0, 0.028, 0.0), 0.066, 0.007, 0.003), DARK);
        add(disc(q - V(0.0, 0.043, 0.0), 0.040, 0.018, 0.008), CAP);
    }

    fn map(&self, p: V) -> (f32, u32) {
        let mut best = (p.1, FLOOR);
        let folds = 0.07 * (p.0 * 8.5 + 0.8 * (p.0 * 2.3).sin()).sin() + 0.025 * (p.0 * 21.0).sin();
        let curtain = (p.2 + 3.3 - folds) * 0.72;
        if curtain < best.0 {
            best = (curtain, CURTAIN);
        }
        self.case_at(p, &mut best);
        for g in &self.gems {
            self.gem_at(g, p, &mut best);
        }
        for cable in &self.cables {
            for (part, middle, size) in &cable.parts {
                let far = (p - *middle).len() - size;
                if far > 0.06 {
                    if far < best.0 {
                        best = (far, cable.mat);
                    }
                    continue;
                }
                for two in part.windows(2) {
                    let d = rod(p, two[0], two[1], cable.r);
                    if d < best.0 {
                        best = (d, cable.mat);
                    }
                }
            }
        }
        // The plug at the end of the cable.
        let (at, dir) = self.jack;
        let far = (p - at - dir * 0.12).len() - 0.18;
        if far > 0.05 {
            if far < best.0 {
                best = (far, CHROME);
            }
        } else {
            for (from, to, r, mat) in [
                (0.0, 0.03, 0.026, RUBBER),
                (0.03, 0.12, 0.030, CHROME),
                (0.12, 0.135, 0.020, CHROME),
                (0.135, 0.205, 0.0135, METAL),
                (0.217, 0.226, 0.0125, METAL),
            ] {
                let d = rod(p, at + dir * from, at + dir * to, r);
                if d < best.0 {
                    best = (d, mat);
                }
            }
        }
        // Amplifiers at the left.
        let q = turn_y(p - V(-1.95, 0.0, -1.75), self.amp);
        let far = cuboid(q - V(0.0, 1.0, 0.0), V(0.45, 1.05, 0.25), 0.0);
        if far > 0.1 {
            if far < best.0 {
                best = (far, TOLEX);
            }
        } else {
            for (y, h) in [(0.42, 0.37), (1.18, 0.37), (1.71, 0.13)] {
                let k = q - V(0.0, y, 0.0);
                let d = cuboid(k, V(0.40, h, 0.2), 0.02).max(-cuboid(
                    k - V(0.0, 0.0, 0.2),
                    V(0.355, h - 0.045, 0.02),
                    0.004,
                ));
                if d < best.0 {
                    best = (d, TOLEX);
                }
                let d = cuboid(k - V(0.0, 0.0, 0.178), V(0.355, h - 0.045, 0.006), 0.002);
                if d < best.0 {
                    best = (d, if h < 0.2 { METAL } else { GRILL });
                }
                let d = (k.abs() - V(0.392, h - 0.008, 0.192)).len() - 0.03;
                if d < best.0 {
                    best = (d, CHROME);
                }
                if h < 0.2 {
                    let x = (k.0 / 0.08).round().clamp(-3.0, 3.0) * 0.08;
                    let d = disc(V(k.0 - x, k.2 - 0.195, k.1), 0.018, 0.014, 0.004);
                    if d < best.0 {
                        best = (d, DARK);
                    }
                }
            }
        }
        // Another case, closed, at the right.
        let q = turn_y(p - V(1.98, 0.40, -1.35), self.second);
        let far = cuboid(q, V(0.55, 0.42, 0.4), 0.0);
        if far > 0.1 {
            if far < best.0 {
                best = (far, PANEL2);
            }
        } else {
            let half = V(0.5, 0.29, 0.34);
            let mut add = |d: f32, m: u32| {
                if d < best.0 {
                    best = (d, m)
                }
            };
            add(cuboid(q, half - V(0.012, 0.012, 0.012), 0.004), PANEL2);
            add(frame(q, half, 0.017) - 0.003, METAL);
            add(
                (q.abs() - half + V(0.012, 0.012, 0.012)).len() - 0.045,
                CHROME,
            );
            add(
                cuboid(q - V(0.0, 0.09, 0.0), V(0.503, 0.017, 0.343), 0.003),
                METAL,
            );
            let w = V(q.0.abs() - 0.36, q.1 + 0.35, q.2.abs() - 0.22);
            add(disc(V(w.1, w.0, w.2), 0.05, 0.018, 0.006), RUBBER);
            let l = V(q.0.abs() - 0.28, q.1 - 0.09, q.2 - half.2);
            add(cuboid(l, V(0.06, 0.055, 0.008), 0.006), METAL);
            add(cuboid(l, V(0.035, 0.012, 0.018), 0.005), CHROME);
        }
        // The truss with the lamps.
        for (x, z) in [(3.05, -2.55), (-2.95, -2.7)] {
            let q = p - V(x, 0.0, z);
            let far = (q.0.abs().max(q.2.abs())) - 0.2;
            if far > 0.1 {
                if far < best.0 {
                    best = (far, TRUSS);
                }
                continue;
            }
            let (a, b) = (q.0.abs() - 0.15, q.2.abs() - 0.15);
            let mut d = (a * a + b * b).sqrt() - 0.024;
            let cell = (q.1 / 0.36).floor();
            let y = q.1 - cell * 0.36;
            let flip = if (cell as i32).rem_euclid(2) == 0 {
                1.0
            } else {
                -1.0
            };
            for side in [-0.15, 0.15] {
                d = d.min(rod(
                    V(q.0, y, q.2),
                    V(-0.15 * flip, 0.0, side),
                    V(0.15 * flip, 0.36, side),
                    0.011,
                ));
                d = d.min(rod(
                    V(q.0, y, q.2),
                    V(side, 0.0, -0.15 * flip),
                    V(side, 0.36, 0.15 * flip),
                    0.011,
                ));
            }
            if d < best.0 {
                best = (d * 0.9, TRUSS);
            }
        }
        for (index, light) in self.lights.iter().take(2).enumerate() {
            let q = p - light.at;
            let far = q.len() - 0.36;
            if far > 0.05 {
                if far < best.0 {
                    best = (far, DARK);
                }
                continue;
            }
            let along = q.dot(light.dir);
            let away = (q - light.dir * along).len();
            // Behind the light, so that it does not stand in its own way.
            let can = V(away, along + 0.17, 0.0);
            let d = ((can.0 - 0.115).abs() - 0.006).max(can.1.abs() - 0.15);
            if d < best.0 {
                best = (d, DARK);
            }
            let back = (away - 0.115).max((along + 0.31).abs() - 0.01);
            if back < best.0 {
                best = (back, DARK);
            }
            let lens = (away - 0.108).max((along + 0.06).abs() - 0.006);
            if lens < best.0 {
                best = (lens, if index == 0 { LENS_A } else { LENS_B });
            }
        }
        best
    }

    fn march(&self, from: V, dir: V, max: f32) -> Option<(f32, u32)> {
        let mut t = 0.0;
        for _ in 0..220 {
            let (d, m) = self.map(from + dir * t);
            if d < 0.0004 + 0.00025 * t {
                return Some((t, m));
            }
            t += d;
            if t > max {
                return None;
            }
        }
        // Along an edge. Close enough.
        (t < max).then(|| (t, self.map(from + dir * t).1))
    }

    fn is_free(&self, from: V, dir: V, max: f32) -> bool {
        let mut t = 0.002;
        for _ in 0..110 {
            if t >= max {
                return true;
            }
            let d = self.map(from + dir * t).0;
            if d < 0.0004 {
                return false;
            }
            t += d;
        }
        true
    }

    fn normal(&self, p: V, t: f32) -> V {
        let e = 0.0004 + 0.0002 * t;
        let f = |x: f32, y: f32, z: f32| V(x, y, z) * self.map(p + V(x, y, z) * e).0;
        (f(1.0, -1.0, -1.0) + f(-1.0, -1.0, 1.0) + f(-1.0, 1.0, -1.0) + f(1.0, 1.0, 1.0)).unit()
    }

    fn look(&self, p: V, n: V, m: u32) -> Mat {
        let mat = |color: V, metal: f32, rough: f32| Mat {
            color,
            metal,
            rough,
            glow: V::default(),
        };
        match m {
            FLOOR => {
                // Black boards with scratches, and tape.
                let board = (p.2 / 0.62).floor();
                let gap = (p.2 / 0.62 - board - 0.5).abs() > 0.493
                    || ((p.0 + hash(board, 3.0) * 2.0) / 2.4).fract().abs() < 0.004;
                let grain =
                    noise(p.0 * 3.0, p.2 * 70.0) * 0.5 + noise(p.0 * 9.0 + 4.0, p.2 * 160.0) * 0.5;
                let worn = noise(p.0 * 2.2, p.2 * 2.2);
                let mut found = mat(
                    V(0.030, 0.028, 0.032) * (0.55 + grain * 0.9),
                    0.0,
                    0.20 + 0.22 * worn + 0.12 * grain,
                );
                if gap {
                    found.color = found.color * 0.15;
                    found.rough = 0.9;
                }
                // A cross that says where to stand.
                let (x, z) = (p.0 - 2.62, p.2 + 0.25);
                let (a, b) = (x * 0.80 + z * 0.60, z * 0.80 - x * 0.60);
                let torn = 0.008 * noise(a * 90.0, b * 90.0);
                if a.abs() < 0.03 && b.abs() < 0.2 - torn || b.abs() < 0.03 && a.abs() < 0.2 - torn
                {
                    found = mat(V(0.75, 0.72, 0.62), 0.0, 0.6);
                }
                found
            }
            CURTAIN => mat(V(0.045, 0.05, 0.075), 0.0, 0.95),
            PANEL | PANEL2 => {
                let speck = noise(p.0 * 260.0 + p.2 * 190.0, p.1 * 260.0);
                let q = turn_y(p - CASE, self.case);
                let mut found = mat(
                    V(0.022, 0.020, 0.027) * (0.8 + 0.4 * speck),
                    0.0,
                    0.30 + 0.12 * speck,
                );
                let scratch = noise(q.0 * 14.0 + q.1 * 60.0, q.1 * 9.0 - q.0 * 5.0);
                if scratch > 0.86 {
                    found.rough += 0.2;
                    found.color = found.color * 1.8;
                }
                if m == PANEL
                    && n.dot(turn_y(V(0.0, 0.0, 1.0), (-self.case.0, self.case.1))) > 0.9
                    && q.2 > 0.38
                    && q.1 < 0.35
                {
                    const HEIGHT: f32 = 0.35;
                    let d = word(q.0 / HEIGHT, (q.1 + 0.085) / HEIGHT) * HEIGHT;
                    // Sprayed, so with a rough edge and places without paint.
                    let edge = d + 0.004 * (noise(q.0 * 240.0, q.1 * 240.0) - 0.5);
                    let bare =
                        noise(q.0 * 30.0, q.1 * 30.0) * 0.6 + noise(q.0 * 110.0, q.1 * 110.0) * 0.4;
                    let paint = smooth(0.0015, -0.0015, edge) * smooth(0.80, 0.70, bare);
                    let mist = 0.10 * smooth(0.02, 0.0, d) * speck;
                    found.color = found.color.mix(V(0.86, 0.80, 0.68), paint.max(mist));
                    found.rough += 0.25 * paint;
                }
                found
            }
            METAL => mat(
                V(0.62, 0.63, 0.66),
                1.0,
                0.27 + 0.1 * noise(p.0 * 40.0 + p.2 * 40.0, p.1 * 40.0),
            ),
            CHROME => mat(V(0.80, 0.81, 0.84), 1.0, 0.12),
            FOAM => mat(V(0.060, 0.050, 0.085), 0.0, 0.95),
            RUBBER | DARK => mat(V(0.015, 0.015, 0.018), 0.0, 0.45),
            CAP => mat(V(0.62, 0.63, 0.68), 0.0, 0.16),
            CABLE => mat(V(1.0, 0.36, 0.05), 0.0, 0.38),
            CABLE2 => mat(V(0.05, 0.26, 0.85), 0.0, 0.38),
            GRILL => {
                let weave = ((p.0 * 330.0).sin() * (p.1 * 330.0).sin()).max(0.0);
                mat(V(0.05, 0.048, 0.05) * (0.4 + weave), 0.0, 0.8)
            }
            TOLEX => mat(V(0.02, 0.02, 0.022), 0.0, 0.5),
            TRUSS => mat(V(0.40, 0.41, 0.44), 1.0, 0.35),
            LENS_A => Mat {
                glow: V(0.45, 0.72, 1.0) * 26.0,
                ..mat(V::default(), 0.0, 0.5)
            },
            LENS_B => Mat {
                glow: V(1.0, 0.35, 0.85) * 20.0,
                ..mat(V::default(), 0.0, 0.5)
            },
            _ => {
                let color = COLORS[(m - BAND) as usize % 5];
                Mat {
                    glow: color * 0.50 + V(0.004, 0.004, 0.004),
                    ..mat(color * 0.75, 0.0, 0.18)
                }
            }
        }
    }

    /// How much of a light arrives at a place, without what is in between.
    fn shine(light: &Light, at: V, p: V) -> V {
        let to = p - at;
        let d2 = to.dot(to).max(0.01);
        let cone = smooth(
            light.outer,
            light.inner,
            (to * (1.0 / d2.sqrt())).dot(light.dir),
        );
        light.color * (if light.inner < -1.0 { 1.0 } else { cone } / d2)
    }

    fn lit_by_lights(&self, p: V, n: V, v: V, mat: &Mat, first: bool, rng: &mut Rng) -> V {
        let mut sum = V::default();
        // Later, one of them stands for all.
        let count = self.lights.len();
        let one = (rng.next() * count as f32) as usize;
        for (index, light) in self.lights.iter().enumerate() {
            if !first && index != one {
                continue;
            }
            let weight = if first { 1.0 } else { count as f32 };
            let at = light.at + ball(rng) * light.r;
            let to = at - p;
            let d = to.len();
            let l = to * (1.0 / d);
            let nl = n.dot(l);
            if nl <= 0.0 {
                continue;
            }
            let power = Self::shine(light, at, p) * weight;
            if power.lum() < 1e-5 {
                continue;
            }
            // The notes are lights and stand in the way of themselves.
            let end = if index >= 6 { d - 0.19 } else { d - 0.03 };
            if end > 0.0 && !self.is_free(p + n * 0.002, l, end) {
                continue;
            }
            sum += power * mat.answer(n, v, l) * nl;
        }
        sum
    }

    /// Light on its way through the haze, seen from the side. One place for every light.
    fn haze(&self, from: V, dir: V, end: f32, rng: &mut Rng) -> V {
        let mut sum = V::default();
        for light in self.lights.iter().filter(|light| light.haze > 0.0) {
            // More places near the light.
            let nearest = (light.at - from).dot(dir);
            let gap = (from + dir * nearest - light.at).len().max(0.02);
            let (a, b) = ((-nearest / gap).atan(), ((end - nearest) / gap).atan());
            let t = gap * (a + (b - a) * rng.next()).tan();
            let pdf = gap / ((b - a) * (gap * gap + t * t));
            let p = from + dir * (nearest + t);
            let power = Self::shine(light, light.at, p);
            if power.lum() < 1e-5 {
                continue;
            }
            let to = light.at + ball(rng) * light.r - p;
            let d = to.len();
            let l = to * (1.0 / d);
            // It shines more in the direction it goes.
            let g = 0.45f32;
            let phase = (1.0 - g * g)
                / (4.0 * PI * (1.0 + g * g + 2.0 * g * dir.dot(l)).max(0.05).powf(1.5));
            let clouds = 0.55 + 0.9 * noise(p.0 * 1.7 + p.2, p.1 * 1.9 + 7.0);
            if self.is_free(p, l, d - 0.19f32.min(d * 0.5)) {
                sum += power * (light.haze * phase * clouds / pdf);
            }
        }
        sum
    }

    fn trace(&self, mut from: V, mut dir: V, rng: &mut Rng) -> V {
        let (mut sum, mut left) = (V::default(), V(1.0, 1.0, 1.0));
        for bounce in 0..5 {
            let hit = self.march(from, dir, 16.0);
            let end = hit.map_or(16.0, |hit| hit.0);
            if bounce == 0 {
                sum += self.haze(from, dir, end.min(9.0), rng);
                for (at, r, color) in &self.dust {
                    let to = *at - from;
                    let along = to.dot(dir);
                    if along > 0.0 && along < end && to.dot(to) - along * along < r * r {
                        sum += *color;
                    }
                }
            }
            let Some((t, m)) = hit else {
                sum += left * V(0.010, 0.013, 0.030);
                break;
            };
            let p = from + dir * t;
            let mut n = self.normal(p, t);
            let v = -dir;
            if n.dot(v) < 0.0 {
                n = (n - v * (1.01 * n.dot(v))).unit();
            }
            let mat = self.look(p, n, m);
            if mat.glow != V::default() {
                // Brighter where one looks at it straight, like behind glass.
                let glow = mat.glow * (0.55 + 0.6 * n.dot(v).max(0.0));
                sum += clamp(left * glow, if bounce == 0 { 100.0 } else { 1.2 });
                if mat.color == V::default() {
                    break;
                }
            }
            let direct = left * self.lit_by_lights(p, n, v, &mat, bounce == 0, rng);
            sum += clamp(direct, if bounce == 0 { 40.0 } else { 1.5 });
            if bounce == 4 {
                break;
            }
            let Some((l, weight)) = mat.go_on(n, v, rng) else {
                break;
            };
            left = left * weight;
            let stay = left.0.max(left.1).max(left.2).min(1.0);
            if bounce > 0 {
                if rng.next() > stay {
                    break;
                }
                left = left * (1.0 / stay);
            }
            (from, dir) = (p + n * 0.002, l);
        }
        sum
    }
}

fn clamp(c: V, most: f32) -> V {
    let top = c.0.max(c.1).max(c.2);
    if top > most { c * (most / top) } else { c }
}

fn ball(rng: &mut Rng) -> V {
    let z = rng.next() * 2.0 - 1.0;
    let (a, r) = (rng.next() * 2.0 * PI, (1.0 - z * z).sqrt());
    V(a.cos() * r, a.sin() * r, z)
}

fn around(n: V) -> (V, V) {
    let up = if n.1.abs() < 0.9 {
        V(0.0, 1.0, 0.0)
    } else {
        V(1.0, 0.0, 0.0)
    };
    let a = up.cross(n).unit();
    (a, n.cross(a))
}

struct Mat {
    color: V,
    metal: f32,
    rough: f32,
    glow: V,
}

impl Mat {
    fn f0(&self) -> V {
        V(0.045, 0.045, 0.045).mix(self.color, self.metal)
    }

    fn parts(&self, n: V, v: V, l: V) -> (V, f32) {
        let h = (v + l).unit();
        let (nl, nv, nh, vh) = (
            n.dot(l).max(1e-4),
            n.dot(v).max(1e-3),
            n.dot(h).max(0.0),
            v.dot(h).max(1e-4),
        );
        let a2 = self.rough.powi(4).max(1e-5);
        let d = a2 / (PI * (nh * nh * (a2 - 1.0) + 1.0).powi(2));
        let k = (self.rough + 1.0).powi(2) / 8.0;
        let g = nl / (nl * (1.0 - k) + k) * nv / (nv * (1.0 - k) + k);
        let f0 = self.f0();
        let f = f0 + (V(1.0, 1.0, 1.0) - f0) * (1.0 - vh).powi(5);
        let matte = self.color * (V(1.0, 1.0, 1.0) - f) * ((1.0 - self.metal) / PI);
        (matte + f * (d * g / (4.0 * nl * nv)), d * nh / (4.0 * vh))
    }

    fn answer(&self, n: V, v: V, l: V) -> V {
        self.parts(n, v, l).0
    }

    /// A direction to go on in, and what it counts.
    fn go_on(&self, n: V, v: V, rng: &mut Rng) -> Option<(V, V)> {
        let shiny = self.f0() + (V(1.0, 1.0, 1.0) - self.f0()) * (1.0 - n.dot(v).max(0.0)).powi(5);
        let share = (shiny.lum() / (shiny.lum() + self.color.lum() * (1.0 - self.metal) + 1e-4))
            .clamp(0.15, 1.0);
        let share = if self.metal > 0.5 {
            1.0
        } else {
            share.min(0.85)
        };
        let (a, b) = around(n);
        let (r1, r2) = (rng.next(), rng.next() * 2.0 * PI);
        let l = if rng.next() < share {
            let a2 = self.rough.powi(4).max(1e-5);
            let c = ((1.0 - r1) / (1.0 + (a2 - 1.0) * r1)).sqrt();
            let s = (1.0 - c * c).max(0.0).sqrt();
            let h = a * (r2.cos() * s) + b * (r2.sin() * s) + n * c;
            h * (2.0 * v.dot(h)) - v
        } else {
            a * (r2.cos() * r1.sqrt()) + b * (r2.sin() * r1.sqrt()) + n * (1.0 - r1).sqrt()
        };
        let nl = n.dot(l);
        if nl <= 1e-3 {
            return None;
        }
        let (f, pdf) = self.parts(n, v, l);
        let pdf = share * pdf + (1.0 - share) * nl / PI;
        Some((l, clamp(f * (nl / pdf.max(1e-5)), 8.0)))
    }
}

// ---- The picture ----

fn render(scene: &Scene, w: usize, h: usize, spp: usize) -> Vec<V> {
    let eye = V(1.02, 1.36, 4.05);
    let target = V(0.80, 0.81, 0.0);
    let forward = (target - eye).unit();
    let right = forward.cross(V(0.0, 1.0, 0.0)).unit();
    let up = right.cross(forward);
    let tall = 0.272;
    let focus = 3.72;
    let mut picture = vec![V::default(); w * h];
    let next = AtomicUsize::new(0);
    let rows: Vec<std::sync::Mutex<&mut [V]>> =
        picture.chunks_mut(w).map(std::sync::Mutex::new).collect();
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism()
            .map_or(8, |n| n.get())
            .saturating_sub(2)
            .max(1)
        {
            scope.spawn(|| {
                loop {
                    let y = next.fetch_add(1, Ordering::Relaxed);
                    let Some(row) = rows.get(y) else { break };
                    let mut row = row.lock().unwrap();
                    for x in 0..w {
                        let mut rng = Rng((y * w + x) as u64 * 9781 + 12345);
                        for _ in 0..4 {
                            rng.next();
                        }
                        let mut sum = V::default();
                        let side = (spp as f32).sqrt() as usize;
                        for k in 0..side * side {
                            let sx = (x as f32 + ((k % side) as f32 + rng.next()) / side as f32)
                                / w as f32
                                * 2.0
                                - 1.0;
                            let sy = 1.0
                                - (y as f32 + ((k / side) as f32 + rng.next()) / side as f32)
                                    / h as f32
                                    * 2.0;
                            let dir = forward
                                + right * (sx * tall * w as f32 / h as f32)
                                + up * (sy * tall);
                            // A real lens is only sharp at one distance.
                            let (a, r) = (rng.next() * 2.0 * PI, rng.next().sqrt() * 0.026);
                            let from = eye + right * (a.cos() * r) + up * (a.sin() * r);
                            let dir = (eye + dir * focus - from).unit();
                            sum += clamp(scene.trace(from, dir, &mut rng), 30.0);
                        }
                        row[x] = sum * (1.0 / (side * side) as f32);
                    }
                }
            });
        }
    });
    drop(rows);
    picture
}

/// The size of the game's own pictures there.
const WIDTH: usize = 1210;
const HEIGHT: usize = 491;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let own = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../managed/Patchbay.Game/Pictures"
    );
    let folder = std::path::PathBuf::from(args.first().map_or(own, |folder| folder));
    let width: usize = args.get(1).map_or(WIDTH, |text| text.parse().unwrap());
    let samples: usize = args.get(2).map_or(144, |text| text.parse().unwrap());
    let height = (width * HEIGHT + WIDTH / 2) / WIDTH;
    std::fs::create_dir_all(&folder).unwrap();

    let kind = image::ColorType::Rgba8;
    finish::save(
        &folder.join("mods-icon.png"),
        &icon::draw(128),
        128,
        128,
        kind,
    );
    if samples == 0 {
        return;
    }
    let light = render(&Scene::new(), width, height, samples);
    let light: Vec<[f32; 3]> = light.iter().map(|c| [c.0, c.1, c.2]).collect();
    let picture = finish::develop(&light, width, height);
    let kind = image::ColorType::Rgb8;
    finish::save(
        &folder.join("mods-picture.png"),
        &picture,
        width,
        height,
        kind,
    );
}
