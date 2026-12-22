//! A box, in the style of the game's own icons: one colour, with gaps where the edges are.

type P = (f32, f32);

/// The corners of a box seen from above, in a square from -1 to 1. `y` goes down.
const TOP: P = (0.0, -0.94);
const LEFT: P = (-0.84, -0.47);
const RIGHT: P = (0.84, -0.47);
const MIDDLE: P = (0.0, 0.0);
const LOW_LEFT: P = (-0.84, 0.47);
const LOW_RIGHT: P = (0.84, 0.47);
const BOTTOM: P = (0.0, 0.94);

fn between(a: P, b: P, t: f32) -> P {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn to_line(p: P, a: P, b: P) -> f32 {
    let (x, y, dx, dy) = (p.0 - a.0, p.1 - a.1, b.0 - a.0, b.1 - a.1);
    let t = ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((x - dx * t).powi(2) + (y - dy * t).powi(2)).sqrt()
}

fn is_in(p: P) -> bool {
    const ROUND: f32 = 0.06;
    const GAP: f32 = 0.055;
    let outline = [TOP, RIGHT, LOW_RIGHT, BOTTOM, LOW_LEFT, LEFT];
    let side = |i: usize| (outline[i], outline[(i + 1) % 6]);
    let is_inside = (0..6).map(side).all(|(a, b)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        dx * (p.1 - a.1) - dy * (p.0 - a.0) > 0.0
    });
    if !is_inside && (0..6).map(side).all(|(a, b)| to_line(p, a, b) > ROUND) {
        return false;
    }
    // The three edges in front go through the outline.
    if [LEFT, RIGHT, BOTTOM]
        .iter()
        .any(|end| to_line(p, MIDDLE, between(MIDDLE, *end, 1.2)) < GAP)
    {
        return false;
    }
    // The tape goes over the lid. Its place is empty, so that it can be seen in one colour.
    let (front, back) = (between(LEFT, MIDDLE, 0.5), between(TOP, RIGHT, 0.5));
    to_line(p, front, between(front, back, 1.3)) > 0.075
        || p.1 > MIDDLE.1.min(-0.47 + 0.56 * (p.0 + 0.84))
}

/// Red, green, blue and opacity of every pixel.
pub fn draw(size: usize) -> Vec<u8> {
    const FINE: usize = 8;
    let place = |i: usize, k: usize| {
        (((i * FINE + k) as f32 + 0.5) / (size * FINE) as f32 * 2.0 - 1.0) * 1.03
    };
    let mut pixels = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let fine = 0..FINE * FINE;
            let hits = fine
                .filter(|k| is_in((place(x, k % FINE), place(y, k / FINE))))
                .count();
            pixels.extend([238, 238, 238, (hits * 255 / (FINE * FINE)) as u8]);
        }
    }
    pixels
}
