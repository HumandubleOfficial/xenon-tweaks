//! Draws egui's triangles on the processor, with the same maths as egui's GPU renderers.
//! It is its own crate so it can be optimized for speed while the app is optimized for size.
use egui::{
    Color32, ImageData, Pos2, TextureId, TexturesDelta,
    epaint::{ClippedPrimitive, Mesh, Primitive, Vertex},
};
use std::collections::HashMap;

struct Texture {
    size: [usize; 2],
    pixels: Vec<Color32>,
}

/// A picture as rows of `0x00RRGGBB`, the layout Windows takes directly.
#[derive(Default)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    textures: HashMap<TextureId, Texture>,
}

/// Pixel bounds, right and bottom excluded.
#[derive(Clone, Copy)]
struct Clip {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// A value that changes evenly across a triangle.
#[derive(Clone, Copy)]
struct Slope<const N: usize> {
    start: [f32; N],
    dx: [f32; N],
    dy: [f32; N],
}

impl<const N: usize> Slope<N> {
    fn new(p: [Pos2; 3], v: [[f32; N]; 3], area: f32) -> Self {
        let (ax, ay, bx, by) = (p[1].x - p[0].x, p[1].y - p[0].y, p[2].x - p[0].x, p[2].y - p[0].y);
        let mut s = Self { start: [0.0; N], dx: [0.0; N], dy: [0.0; N] };
        for i in 0..N {
            let (a, b) = (v[1][i] - v[0][i], v[2][i] - v[0][i]);
            s.dx[i] = (a * by - b * ay) / area;
            s.dy[i] = (b * ax - a * bx) / area;
            s.start[i] = v[0][i] - p[0].x * s.dx[i] - p[0].y * s.dy[i];
        }
        s
    }

    fn at(&self, x: f32, y: f32) -> [f32; N] {
        std::array::from_fn(|i| self.start[i] + x * self.dx[i] + y * self.dy[i])
    }

    fn step(&self, v: &mut [f32; N]) {
        for i in 0..N {
            v[i] += self.dx[i];
        }
    }
}

fn floats(c: Color32) -> [f32; 4] {
    c.to_array().map(f32::from)
}

fn pack(r: u32, g: u32, b: u32) -> u32 {
    r << 16 | g << 8 | b
}

/// Puts a premultiplied colour over a pixel.
#[inline(always)]
fn blend(under: u32, c: [f32; 4]) -> u32 {
    let keep = 1.0 - c[3] / 255.0;
    let mix = |shift: u32, c: f32| (c + (under >> shift & 255) as f32 * keep + 0.5).clamp(0.0, 255.0) as u32;
    pack(mix(16, c[0]), mix(8, c[1]), mix(0, c[2]))
}

impl Texture {
    #[inline(always)]
    fn texel(&self, x: i32, y: i32) -> [f32; 4] {
        let x = x.clamp(0, self.size[0] as i32 - 1) as usize;
        let y = y.clamp(0, self.size[1] as i32 - 1) as usize;
        floats(self.pixels[y * self.size[0] + x])
    }

    /// Smooth sampling. `uv` is in texels.
    #[inline(always)]
    fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        let (u, v) = (uv[0] - 0.5, uv[1] - 0.5);
        // `floor` is a slow library call on plain x86-64. This is the same for anything above -1.
        let (x, y) = ((u + 1.0) as i32 - 1, (v + 1.0) as i32 - 1);
        let (fx, fy) = (u - x as f32, v - y as f32);
        // Text sits exactly on the pixel grid, so one texel is nearly always enough.
        const NEAR: f32 = 1.0 / 128.0;
        let on_grid = |f: f32| !(NEAR..=1.0 - NEAR).contains(&f);
        if on_grid(fx) && on_grid(fy) {
            return self.texel(x + i32::from(fx > 0.5), y + i32::from(fy > 0.5));
        }
        let (a, b, c, d) = (self.texel(x, y), self.texel(x + 1, y), self.texel(x, y + 1), self.texel(x + 1, y + 1));
        std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    }
}

impl Raster {
    /// Takes over new and changed textures. Call before `draw`.
    pub fn update_textures(&mut self, delta: &mut TexturesDelta) {
        for (id, changes) in delta.set.drain() {
            for change in changes {
                let ImageData::Color(image) = &change.image;
                match (change.pos, self.textures.get_mut(&id)) {
                    (Some([x, y]), Some(texture)) => {
                        let wide = image.resolution()[0];
                        for (row, line) in image.pixels().chunks_exact(wide).enumerate() {
                            let start = (y + row) * texture.size[0] + x;
                            texture.pixels[start..start + wide].copy_from_slice(line);
                        }
                    }
                    _ => {
                        self.textures.insert(id, Texture { size: image.resolution(), pixels: image.pixels().to_vec() });
                    }
                }
            }
        }
    }

    /// Drops textures egui no longer needs. Call after `draw`.
    pub fn free_textures(&mut self, delta: &mut TexturesDelta) {
        for id in delta.free.drain() {
            self.textures.remove(&id);
        }
    }

    pub fn draw(&mut self, size: [usize; 2], scale: f32, background: Color32, shapes: &[ClippedPrimitive]) {
        [self.width, self.height] = size;
        self.pixels.clear();
        self.pixels.resize(size[0] * size[1], pack(background.r().into(), background.g().into(), background.b().into()));
        for shape in shapes {
            // Nothing in this app uses GPU callbacks.
            let Primitive::Mesh(mesh) = &shape.primitive else { continue };
            let edge = |v: f32, max: usize| (v * scale).round().clamp(0.0, max as f32) as i32;
            let r = shape.clip_rect;
            let clip = Clip {
                left: edge(r.min.x, size[0]), top: edge(r.min.y, size[1]), right: edge(r.max.x, size[0]), bottom: edge(r.max.y, size[1]),
            };
            if clip.left < clip.right && clip.top < clip.bottom {
                self.mesh(mesh, scale, clip);
            }
        }
    }

    fn mesh(&mut self, mesh: &Mesh, scale: f32, clip: Clip) {
        let Some(texture) = self.textures.get(&mesh.texture_id) else { return };
        for t in mesh.indices.chunks_exact(3) {
            let corners = [t[0], t[1], t[2]].map(|i| &mesh.vertices[i as usize]);
            triangle(&mut self.pixels, self.width, texture, corners, scale, clip);
        }
    }

    /// The picture as RGBA bytes, for tests and screenshots.
    pub fn rgba(&self) -> Vec<u8> {
        self.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect()
    }
}

fn triangle(pixels: &mut [u32], width: usize, texture: &Texture, v: [&Vertex; 3], scale: f32, clip: Clip) {
    let p = v.map(|v| Pos2::new(v.pos.x * scale, v.pos.y * scale));
    let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
    if area.abs() < 1e-6 || !area.is_finite() {
        return;
    }
    let mut order = p;
    order.sort_by(|a, b| a.y.total_cmp(&b.y));
    let [top, middle, bottom] = order;
    // A pixel belongs to the triangle that covers its centre. Neighbours share the same edge maths, so no gaps or overlaps.
    // Rounds up. `ceil` is a slow library call on plain x86-64.
    let first = |v: f32| {
        let whole = (v - 0.5) as i32;
        whole.saturating_add(i32::from((whole as f32) < v - 0.5))
    };
    let (first_row, end_row) = (first(top.y).max(clip.top), first(bottom.y).min(clip.bottom));
    let sides = p.map(|p| p.x);
    let (min, max) = (sides[0].min(sides[1]).min(sides[2]), sides[0].max(sides[1]).max(sides[2]));
    // Soft edges are made of many slivers that cover no pixel centre at all.
    if first_row >= end_row || first(min).max(clip.left) >= first(max).min(clip.right) {
        return;
    }
    let lean = |a: Pos2, b: Pos2| (b.x - a.x) / (b.y - a.y);
    let (long_lean, upper_lean, lower_lean) = (lean(top, bottom), lean(top, middle), lean(middle, bottom));
    let edge = |a: Pos2, lean: f32, y: f32| a.x + (y - a.y) * lean;

    let same_color = v[0].color == v[1].color && v[1].color == v[2].color;
    let same_uv = v[0].uv == v[1].uv && v[1].uv == v[2].uv;
    let texels = [texture.size[0] as f32, texture.size[1] as f32];
    let uvs = v.map(|v| [v.uv.x * texels[0], v.uv.y * texels[1]]);
    let flat_texel = if same_uv { texture.sample(uvs[0]).map(|t| t / 255.0) } else { [0.0; 4] };
    let flat_color = floats(v[0].color);
    let flat = Slope { start: flat_color, dx: [0.0; 4], dy: [0.0; 4] };
    let color = if same_color { flat } else { Slope::new(p, v.map(|v| floats(v.color)), area) };
    let uv = if same_uv { Slope { start: uvs[0], dx: [0.0; 2], dy: [0.0; 2] } } else { Slope::new(p, uvs, area) };

    for y in first_row..end_row {
        let row = y as f32 + 0.5;
        let long = edge(top, long_lean, row);
        let short = if row < middle.y { edge(top, upper_lean, row) } else { edge(middle, lower_lean, row) };
        let left = first(long.min(short)).max(clip.left);
        let right = first(long.max(short)).min(clip.right);
        if left >= right {
            continue;
        }
        let line = &mut pixels[y as usize * width..][left as usize..right as usize];
        let x = left as f32 + 0.5;
        match (same_color, same_uv) {
            (true, true) => {
                let c: [f32; 4] = std::array::from_fn(|i| flat_color[i] * flat_texel[i]);
                if c[3] >= 254.5 {
                    line.fill(blend(0, c));
                } else if c.iter().any(|v| *v > 0.0) {
                    line.iter_mut().for_each(|p| *p = blend(*p, c));
                }
            }
            (false, true) => {
                let mut c = color.at(x, row);
                for pixel in line {
                    *pixel = blend(*pixel, std::array::from_fn(|i| c[i] * flat_texel[i]));
                    color.step(&mut c);
                }
            }
            _ => {
                let (mut c, mut at) = (color.at(x, row), uv.at(x, row));
                for pixel in line {
                    let t = texture.sample(at);
                    if t[3] > 0.0 {
                        *pixel = blend(*pixel, std::array::from_fn(|i| c[i] * t[i] / 255.0));
                    }
                    color.step(&mut c);
                    uv.step(&mut at);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2};

    fn picture(mesh: Mesh, clip: Rect) -> Raster {
        let mut r = Raster::default();
        r.textures.insert(mesh.texture_id, Texture { size: [1, 1], pixels: vec![Color32::WHITE] });
        r.draw([10, 10], 1.0, Color32::BLACK, &[ClippedPrimitive { clip_rect: clip, primitive: Primitive::Mesh(mesh) }]);
        r
    }

    fn quad(rect: Rect, color: Color32) -> Mesh {
        let mut mesh = Mesh::default();
        mesh.add_colored_rect(rect, color);
        mesh
    }

    #[test]
    fn a_see_through_square_covers_each_pixel_once() {
        // The two halves meet on the diagonal. A gap or an overlap there would show as another shade.
        let r = picture(quad(Rect::from_min_max(pos2(2.0, 2.0), pos2(8.0, 8.0)), Color32::from_white_alpha(100)), Rect::EVERYTHING);
        for y in 0..10 {
            for x in 0..10 {
                let inside = (2..8).contains(&x) && (2..8).contains(&y);
                assert_eq!(r.pixels[y * 10 + x], if inside { 0x64_6464 } else { 0 }, "{x} {y}");
            }
        }
    }

    #[test]
    fn nothing_is_drawn_outside_the_clip_or_the_picture() {
        let huge = Rect::from_min_max(pos2(-500.0, -500.0), pos2(500.0, 500.0));
        let r = picture(quad(huge, Color32::WHITE), Rect::from_min_max(pos2(3.0, 4.0), pos2(5.0, 900.0)));
        assert_eq!(r.pixels.iter().filter(|p| **p == 0xFF_FFFF).count(), 2 * 6);
        let broken = Rect::from_min_max(pos2(f32::NAN, 0.0), pos2(4.0, f32::INFINITY));
        picture(quad(broken, Color32::WHITE), Rect::EVERYTHING);
    }
}
