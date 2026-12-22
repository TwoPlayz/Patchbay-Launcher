//! Simple patterns as icons for the invented mods.

use crate::theme;
use eframe::egui::Color32;
use std::f32::consts::TAU;

const SIZE: u32 = 256;

/// A PNG of the size icons have. Every number gives another picture.
pub fn icon(number: usize) -> Vec<u8> {
    use image::ImageEncoder;
    let front = theme::CABLES[number % theme::CABLES.len()];
    let back = Color32::from_rgb(0x20, 0x26, 0x33).lerp_to_gamma(front, 0.12);
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 3) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            // From -1 to 1.
            let place = |at: u32| (at as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
            let amount = pattern(number % 7, place(x), place(y));
            let color = back.lerp_to_gamma(front, amount.clamp(0.0, 1.0));
            pixels.extend([color.r(), color.g(), color.b()]);
        }
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&pixels, SIZE, SIZE, image::ExtendedColorType::Rgb8)
        .expect("the image has the size it claims");
    png
}

fn pattern(kind: usize, x: f32, y: f32) -> f32 {
    let radius = x.hypot(y);
    // 1 inside, 0 outside, soft over about two pixels.
    let edge = |distance: f32| 0.5 - distance * 60.0;
    match kind {
        // Rings of a speaker.
        0 => edge(((radius * 6.0).fract() - 0.5).abs() / 6.0 - 0.045).min(edge(radius - 0.84)),
        // Level meter.
        1 => {
            let column = ((x + 1.0) * 3.5).floor();
            let height = [0.3, 0.7, 0.5, 0.9, 0.6, 0.8, 0.4][column.clamp(0.0, 6.0) as usize];
            let middle = (column + 0.5) / 3.5 - 1.0;
            edge(((x - middle).abs() - 0.09).max(y.abs() - height * 0.8))
        }
        // A wave.
        2 => edge((y - 0.45 * (x * TAU * 0.75).sin()).abs() - 0.13),
        // Strings.
        3 => edge(((y * 3.0 + 0.5).rem_euclid(1.0) - 0.5).abs() / 3.0 - 0.03 - (x + 1.0) * 0.02),
        // A star.
        4 => {
            let turn = (y.atan2(x) / TAU * 5.0 + 1.25).rem_euclid(1.0) - 0.5;
            edge(radius - (0.32 + 0.9 * (0.5 - turn.abs())))
        }
        // Two notes.
        5 => {
            let head = |cx: f32, cy: f32| ((x - cx) / 1.2).hypot(y - cy) - 0.2;
            let stem = |cx: f32| ((x - cx).abs() - 0.04).max((y + 0.05).abs() - 0.5);
            let bar = ((x - 0.12).abs() - 0.44).max((y + 0.48).abs() - 0.1);
            edge(
                head(-0.5, 0.42)
                    .min(head(0.34, 0.42))
                    .min(stem(-0.28))
                    .min(stem(0.55))
                    .min(bar),
            )
        }
        // A plectrum.
        _ => {
            let width = 0.72 * (1.0 - ((y + 0.35) / 1.15).clamp(0.0, 1.0).powi(2)).sqrt();
            edge((x.abs() - width).max(-0.62 - y).max(y - 0.8))
        }
    }
}
