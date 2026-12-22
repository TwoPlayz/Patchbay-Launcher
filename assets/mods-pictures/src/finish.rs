//! From the light to a picture: less noise, glow, colours and the dark edge.

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ColorType, ImageEncoder};
use std::path::Path;

type C = [f32; 3];

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn blur(p: &[C], w: usize, h: usize, sigma: f32) -> Vec<C> {
    let n = (sigma * 2.6).ceil() as isize;
    let k: Vec<f32> = (-n..=n)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let all: f32 = k.iter().sum();
    let pass = |p: &[C], dx: isize, dy: isize| -> Vec<C> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let mut s = [0.0; 3];
                for (j, k) in (-n..=n).zip(&k) {
                    let q = (y + dy * j).clamp(0, h as isize - 1) as usize * w
                        + (x + dx * j).clamp(0, w as isize - 1) as usize;
                    for c in 0..3 {
                        s[c] += p[q][c] * k / all;
                    }
                }
                s
            })
            .collect()
    };
    pass(&pass(p, 1, 0), 0, 1)
}

/// Takes places that look alike together (non-local means), on a scale where dark and bright count the same.
fn calm(p: &[C], w: usize, h: usize, strength: f32) -> Vec<C> {
    let q: Vec<C> = p
        .iter()
        .map(|c| c.map(|v| (1.0 + v.max(0.0) * 24.0).ln()))
        .collect();
    let mut out = vec![[0.0; 3]; w * h];
    let at = |x: isize, y: isize| {
        y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize
    };
    let rows: Vec<_> = out.chunks_mut(w).enumerate().collect();
    let rows = std::sync::Mutex::new(rows.into_iter());
    std::thread::scope(|s| {
        for _ in 0..14 {
            s.spawn(|| {
                loop {
                    let Some((y, row)) = rows.lock().unwrap().next() else {
                        break;
                    };
                    for x in 0..w {
                        let (x, y) = (x as isize, y as isize);
                        let (mut sum, mut all) = ([0.0; 3], 0.0);
                        for j in -5..=5isize {
                            for i in -5..=5isize {
                                let mut d = 0.0;
                                for b in -1..=1isize {
                                    for a in -1..=1isize {
                                        let (m, n) =
                                            (q[at(x + a, y + b)], q[at(x + i + a, y + j + b)]);
                                        for c in 0..3 {
                                            d += (m[c] - n[c]).powi(2);
                                        }
                                    }
                                }
                                let k = (-(d / 27.0) / (strength * strength)).exp();
                                let v = q[at(x + i, y + j)];
                                for c in 0..3 {
                                    sum[c] += v[c] * k;
                                }
                                all += k;
                            }
                        }
                        row[x as usize] = sum.map(|v| (((v / all).exp() - 1.0) / 24.0).max(0.0));
                    }
                }
            });
        }
    });
    out
}

fn film(x: f32) -> f32 {
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

pub fn develop(light: &[C], w: usize, h: usize) -> Vec<u8> {
    let mut p = calm(light, w, h, 0.10);
    let unit = w as f32 / 1210.0;
    let too_bright = |c: &C| {
        let l = c[0].max(c[1]).max(c[2]);
        let k = ((l - 0.7).max(0.0) / l.max(1e-6)).min(1.0);
        c.map(|v| (v * k).min(12.0))
    };
    let bright: Vec<C> = p.iter().map(too_bright).collect();
    for (sigma, k) in [(3.0, 0.10), (10.0, 0.055), (34.0, 0.035)] {
        for (p, b) in p.iter_mut().zip(&blur(&bright, w, h, sigma * unit)) {
            for c in 0..3 {
                p[c] += b[c] * k;
            }
        }
    }
    let pixel = |i: usize| -> [u8; 3] {
        let (x, y) = ((i % w) as f32 / unit, (i / w) as f32 / unit);
        let c = p[i].map(|v| film(v * 1.7).powf(1.0 / 2.2));
        let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        // The other pictures of the menu fade to black at all edges.
        let side = |d: f32, far: f32| smooth(-0.12 * far, far, d);
        let fade = side(x, 95.0) * side(1210.0 - x, 95.0) * side(y, 70.0) * side(491.0 - y, 70.0);
        let edge = (x.min(1210.0 - x).min(y).min(491.0 - y) / 6.0).clamp(0.0, 1.0);
        let tint = [0.004, 0.004, 0.010];
        std::array::from_fn(|k| {
            let color = (l + (c[k] - l) * 1.10) * 0.985 + tint[k];
            (color.clamp(0.0, 1.0) * fade * edge * 255.0 + 0.5) as u8
        })
    };
    (0..w * h).flat_map(pixel).collect()
}

pub fn save(path: &Path, bytes: &[u8], w: usize, h: usize, kind: ColorType) {
    let mut file = Vec::new();
    let (small, filter) = (CompressionType::Best, FilterType::Adaptive);
    let encoder = PngEncoder::new_with_quality(&mut file, small, filter);
    encoder
        .write_image(bytes, w as u32, h as u32, kind.into())
        .unwrap();
    std::fs::write(path, file).unwrap();
}
