//! The mark of Patchbay: two jacks joined by a cable. Drawn by code, so that window, taskbar and
//! tabs always show the same thing. `assets/logo.svg` has the same geometry.

use crate::theme;
use eframe::egui::epaint::CubicBezierShape;
use eframe::egui::{Color32, CornerRadius, Painter, Pos2, Rect, pos2, vec2};

/// In a square of 64 units.
const TILE_CORNER: f32 = 15.0;
const JACKS: [Pos2; 2] = [pos2(20.0, 20.0), pos2(44.0, 44.0)];
const CABLE: [Pos2; 4] = [JACKS[0], pos2(20.0, 54.0), pos2(44.0, 10.0), JACKS[1]];
const CABLE_WIDTH: f32 = 5.0;
/// Middle of the ring.
const JACK_RADIUS: f32 = 9.5;
const JACK_WIDTH: f32 = 3.5;
const PLUG_RADIUS: f32 = 4.6;

const TILE: Color32 = theme::RAISED;
const RING: Color32 = theme::TEXT;
const WIRE: Color32 = theme::ACCENT;

pub fn paint(painter: &Painter, rect: Rect) {
    let scale = rect.width() / 64.0;
    let at = |point: Pos2| rect.min + vec2(point.x, point.y) * scale;
    painter.rect_filled(rect, CornerRadius::same((TILE_CORNER * scale) as u8), TILE);
    for jack in JACKS {
        painter.circle_stroke(
            at(jack),
            JACK_RADIUS * scale,
            theme::stroke(JACK_WIDTH * scale, RING),
        );
    }
    painter.add(CubicBezierShape::from_points_stroke(
        CABLE.map(at),
        false,
        Color32::TRANSPARENT,
        theme::stroke(CABLE_WIDTH * scale, WIRE),
    ));
    for jack in JACKS {
        painter.circle_filled(at(jack), PLUG_RADIUS * scale, WIRE);
    }
}

/// The mark as an image for Windows: rows of RGBA, not premultiplied.
pub fn pixels(size: u32) -> Vec<u8> {
    let pixel = 64.0 / size as f32;
    // A pixel is covered as far as the edge is away from its middle.
    let cover = |distance: f32| (0.5 - distance / pixel).clamp(0.0, 1.0);
    let cable: Vec<Pos2> = (0..=64).map(|step| bezier(step as f32 / 64.0)).collect();
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let point = pos2((x as f32 + 0.5) * pixel, (y as f32 + 0.5) * pixel);
            let mut color = TILE;
            let mut blend = |over: Color32, amount: f32| color = color.lerp_to_gamma(over, amount);
            let jack = JACKS
                .iter()
                .map(|jack| jack.distance(point))
                .fold(f32::MAX, f32::min);
            blend(RING, cover((jack - JACK_RADIUS).abs() - JACK_WIDTH / 2.0));
            let wire = cable
                .windows(2)
                .map(|ends| to_line(point, ends[0], ends[1]));
            blend(
                WIRE,
                cover(wire.fold(f32::MAX, f32::min) - CABLE_WIDTH / 2.0),
            );
            blend(WIRE, cover(jack - PLUG_RADIUS));
            let tile = cover(to_rounded_square(point));
            pixels.extend([
                color.r(),
                color.g(),
                color.b(),
                (tile * 255.0).round() as u8,
            ]);
        }
    }
    pixels
}

fn bezier(t: f32) -> Pos2 {
    let s = 1.0 - t;
    let [a, b, c, d] = CABLE.map(Pos2::to_vec2);
    (a * s * s * s + b * 3.0 * s * s * t + c * 3.0 * s * t * t + d * t * t * t).to_pos2()
}

fn to_line(point: Pos2, from: Pos2, to: Pos2) -> f32 {
    let line = to - from;
    let along = ((point - from).dot(line) / line.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (from + line * along).distance(point)
}

/// Distance to the tile's edge, negative inside.
fn to_rounded_square(point: Pos2) -> f32 {
    let corner = 32.0 - TILE_CORNER;
    let offset = (point - pos2(32.0, 32.0)).abs() - vec2(corner, corner);
    offset.max(vec2(0.0, 0.0)).length() + offset.max_elem().min(0.0) - TILE_CORNER
}

/// A Windows icon with the usual sizes, each stored as PNG.
pub fn icon_file() -> Vec<u8> {
    const SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 256];
    let images = SIZES.map(png);
    let mut file = vec![0, 0, 1, 0];
    file.extend((SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * SIZES.len();
    for (size, image) in SIZES.iter().zip(&images) {
        // 256 is written as 0.
        file.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        file.extend((image.len() as u32).to_le_bytes());
        file.extend((offset as u32).to_le_bytes());
        offset += image.len();
    }
    file.extend(images.concat());
    file
}

pub fn png(size: u32) -> Vec<u8> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&pixels(size), size, size, image::ExtendedColorType::Rgba8)
        .expect("the image has the size it claims");
    png
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// `assets/` is made from this code: `PATCHBAY_WRITE_ASSETS=1 cargo test -p patchbay-launcher`.
    #[test]
    fn the_icon_of_the_program_is_the_current_mark() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/patchbay.ico");
        if std::env::var_os("PATCHBAY_WRITE_ASSETS").is_some() {
            std::fs::write(&path, icon_file()).unwrap();
        }
        assert!(
            std::fs::read(&path).unwrap() == icon_file(),
            "write the assets again"
        );
    }

    #[test]
    fn the_mark_has_clear_corners_and_a_wire() {
        let pixels = pixels(64);
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..][..4];
        assert_eq!(at(0, 0)[3], 0);
        assert_eq!(at(32, 2)[3], 255);
        let wire = [WIRE.r(), WIRE.g(), WIRE.b(), 255];
        assert_eq!(at(32, 32), wire, "the cable crosses the middle");
        assert_eq!(at(20, 20), wire, "a plug is in the jack");
    }
}
