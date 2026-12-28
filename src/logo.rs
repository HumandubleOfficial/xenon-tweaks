//! The mark: an X of four blades around a xenon spark. The exe icon is made from the same shape.
use crate::theme;
use egui::{Color32, Pos2, Shape, emath::Rot2, vec2};
use std::f32::consts::{FRAC_PI_2, PI};

/// One blade of a mark with radius 1, top left. The others are mirrored.
const BLADE: [[f32; 2]; 5] = [[-1.0, -1.0], [-0.46, -1.0], [-0.12, -0.534], [-0.21, -0.21], [-0.358, -0.12]];
/// Which way each blade is mirrored, clockwise from the top left.
const PLACES: [[f32; 2]; 4] = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];
const RAY: f32 = 0.62;
const RAY_WIDTH: f32 = 0.12;

pub struct Pose {
    /// 0 is scattered, 1 is complete.
    pub build: f32,
    /// Quarter turns. The mark looks the same after each whole one.
    pub turn: f32,
    /// Where the light is while work runs, 0 to 1 around the mark.
    pub chase: Option<f32>,
    /// Extra size of the spark, 0 to 1.
    pub flash: f32,
}

impl Pose {
    pub const STILL: Self = Self { build: 1.0, turn: 0.0, chase: None, flash: 0.0 };
}

/// `tones` are the two shades of the blades.
pub fn shapes(center: Pos2, radius: f32, tones: [Color32; 2], spark: Color32, pose: &Pose) -> Vec<Shape> {
    let mut out = Vec::with_capacity(6);
    let polygon = |points: Vec<Pos2>, color| Shape::convex_polygon(points, color, egui::Stroke::NONE);
    for (i, [mx, my]) in PLACES.into_iter().enumerate() {
        // Blades fly in one after another.
        let near = theme::ease((pose.build * 1.6 - i as f32 * 0.2).clamp(0.0, 1.0));
        let spin = Rot2::from_angle(pose.turn * FRAC_PI_2 - (1.0 - near) * 1.2);
        let away = vec2(-mx, -my) * (1.0 - near) * 1.1;
        let mut points: Vec<Pos2> = BLADE.iter().map(|[x, y]| center + spin * (vec2(x * mx, y * my) + away) * radius).collect();
        if mx * my < 0.0 {
            // Mirroring turns the outline around, and egui smooths edges by its direction.
            points.reverse();
        }
        let mut color = tones[i % 2];
        if let Some(at) = pose.chase {
            let gap = (at * 4.0 - i as f32).rem_euclid(4.0);
            color = color.lerp_to_gamma(spark, 0.75 * (1.0 - gap.min(4.0 - gap)).max(0.0));
        }
        out.push(polygon(points, color.gamma_multiply(near)));
    }
    let grown = theme::snap((pose.build - 0.6) / 0.4) * (1.0 + 0.45 * pose.flash);
    if grown > 0.0 {
        for side in [0.0, FRAC_PI_2] {
            let spin = Rot2::from_angle(side + pose.turn * FRAC_PI_2);
            let ray = [[0.0, -RAY], [RAY_WIDTH, 0.0], [0.0, RAY], [-RAY_WIDTH, 0.0]];
            out.push(polygon(ray.iter().map(|[x, y]| center + spin * vec2(*x, *y) * radius * grown).collect(), spark));
        }
    }
    out
}

/// A pulse that starts and ends at nothing.
pub fn pulse(t: f32) -> f32 {
    if (0.0..1.0).contains(&t) { (t * PI).sin() } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2};

    #[test]
    fn blades_are_convex_and_do_not_touch() {
        for blade in shapes(Pos2::ZERO, 1.0, [Color32::RED; 2], Color32::WHITE, &Pose::STILL) {
            let Shape::Path(path) = blade else { panic!("not a polygon") };
            let n = path.points.len();
            for i in 0..n {
                let (a, b, c) = (path.points[i], path.points[(i + 1) % n], path.points[(i + 2) % n]);
                let (u, v) = (b - a, c - b);
                assert!(u.x * v.y - u.y * v.x > 0.0, "corner {i} of {:?}", path.points);
            }
        }
        assert!(BLADE.iter().all(|[x, y]| *x < 0.0 && *y < 0.0));
    }

    /// The icon on `behind`, drawn large and averaged down.
    fn picture(size: usize, behind: Color32) -> Vec<[f32; 3]> {
        const FINE: usize = 8;
        let ctx = egui::Context::default();
        theme::install(&ctx, false);
        let side = (size * FINE) as f32;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(side, side));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            let p = ui.ctx().layer_painter(egui::LayerId::background());
            p.rect_filled(rect, 0.0, behind);
            // Small icons use the whole square.
            let edge = if size < 40 { 0.0 } else { side * 0.03 };
            p.rect_filled(rect.shrink(edge), side * 0.22, Color32::from_rgb(0x17, 0x13, 0x15));
            let radius = side * if size < 40 { 0.36 } else { 0.31 };
            let tones = [Color32::from_rgb(0xF2, 0x2B, 0x4C), Color32::from_rgb(0xA8, 0x10, 0x2D)];
            // Smaller than this, the word would be a smudge.
            let word = size >= 64;
            let (radius, up) = if word { (side * 0.25, side * 0.11) } else { (radius, 0.0) };
            p.extend(shapes(pos2(side / 2.0, side / 2.0 - up), radius, tones, Color32::WHITE, &Pose::STILL));
            if word {
                p.text(pos2(side / 2.0, side * 0.79), egui::Align2::CENTER_CENTER, "TWEAKS", theme::figure(side * 0.21), Color32::WHITE);
            }
        });
        let mut raster = raster::Raster::default();
        raster.update_textures(&mut out.textures_delta);
        let meshes = ctx.tessellate(out.shapes, 1.0);
        raster.draw([size * FINE; 2], 1.0, behind, &meshes);
        raster.free_textures(&mut out.textures_delta);
        let mut small = vec![[0.0; 3]; size * size];
        for (i, pixel) in raster.pixels.iter().enumerate() {
            let (x, y) = (i % (size * FINE) / FINE, i / (size * FINE) / FINE);
            for (c, shift) in [16, 8, 0].into_iter().enumerate() {
                small[y * size + x][c] += (pixel >> shift & 255) as f32 / (FINE * FINE) as f32;
            }
        }
        small
    }

    /// Writes assets/icon.png and assets/icon.ico. Run it after changing the shape.
    #[test]
    #[ignore]
    fn make_icon() {
        let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/");
        let sizes = [16usize, 20, 24, 32, 48, 64, 256];
        let mut images = Vec::new();
        for size in sizes {
            // What shows through differs between the two, and that difference is the transparency.
            let (black, white) = (picture(size, Color32::BLACK), picture(size, Color32::WHITE));
            let rgba: Vec<u8> = black.iter().zip(&white).flat_map(|(b, w)| {
                let alpha = (1.0 - (w[1] - b[1]) / 255.0).clamp(0.0, 1.0);
                let ink = |c: usize| if alpha > 0.0 { (b[c] / alpha).round().min(255.0) as u8 } else { 0 };
                [ink(0), ink(1), ink(2), (alpha * 255.0).round() as u8]
            }).collect();
            let mut png = std::io::Cursor::new(Vec::new());
            let image = image::RgbaImage::from_raw(size as u32, size as u32, rgba).unwrap();
            image.write_to(&mut png, image::ImageFormat::Png).unwrap();
            images.push(png.into_inner());
        }
        std::fs::write(format!("{assets}icon.png"), images.last().unwrap()).unwrap();
        let mut ico: Vec<u8> = [0u16, 1, sizes.len() as u16].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut at = 6 + 16 * sizes.len();
        for (size, png) in sizes.iter().zip(&images) {
            // 256 is written as 0.
            ico.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
            ico.extend((png.len() as u32).to_le_bytes());
            ico.extend((at as u32).to_le_bytes());
            at += png.len();
        }
        ico.extend(images.concat());
        std::fs::write(format!("{assets}icon.ico"), ico).unwrap();
    }
}
