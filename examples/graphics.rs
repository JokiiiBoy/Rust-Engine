//! Graphics showcase: a lake among hills with stone ruins, a material gallery,
//! branching trees, rocks, logs, ferns, a jetty and lanterns, through a full
//! day and night. Every model and texture is generated in code.
//!
//! Shows cascaded shadows, the physical sky (sunsets, clouds, stars and
//! moon), aerial perspective, animated water with reflections, cut-out
//! foliage lit through from behind, wind, light shafts, depth of field,
//! bloom, ambient occlusion, ground mist and lamp halos.
//!
//! cargo run --release --example graphics
//!
//! Controls: hold right mouse to look, WASD fly, Space/Q up/down, Shift
//! faster. T pauses the clock, [ and ] scrub the time of day, C toggles the
//! camera tour, 1-0 toggle effects, H hides the panel, F11 or Alt+Enter
//! toggles fullscreen (or start with --fullscreen), L toggles performance
//! mode (or start with --fast), Esc quits.
//!
//! Headless screenshots:
//! cargo run --release --example graphics -- --shot out.png [--time 17.5] [--view 0-3] [--size 1600x900] [--cam x,y,z,tx,ty,tz] [--bench 20]

use rust_engine::prelude::*;
use rust_engine::sdf::fbm;

const WATER_LEVEL: f32 = 0.0;

/// Terrain height: rolling hills around a lake, a rise for the ruins.
fn height(x: f32, z: f32) -> f32 {
    let p = Vec3::new(x, 0.0, z);
    let hills = fbm(p * 0.018) * 9.0 + fbm(p * 0.07 + Vec3::splat(4.0)) * 1.6;
    // The lake: a broad bowl off-center.
    let lake = Vec2::new(x + 4.0, z + 14.0).length();
    let bowl = -7.0 * (1.0 - smooth(18.0, 42.0, lake));
    // The ruins' headland.
    let rise = 4.5 * (1.0 - smooth(6.0, 20.0, Vec2::new(x - 24.0, z - 6.0).length()));
    // Mountains toward the far edges.
    let edge_t = smooth(70.0, 120.0, Vec2::new(x, z).length());
    // Ridged, eroded-looking slopes on the mountains.
    let ridges = (1.0 - fbm(p * 0.045 + Vec3::splat(2.0)).abs()).powi(3) * 7.0;
    let edge = edge_t * (30.0 * (0.7 + 0.3 * fbm(p * 0.03)) + ridges);
    // Small lumps and hollows, so the ground isn't perfectly smooth.
    let lumps = fbm(p * 0.22 + Vec3::splat(9.0)) * 0.35 + fbm(p * 0.6) * 0.08;
    2.0 + hills + bowl + rise + edge + lumps
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(i: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Dry, flat ground near the lake for the material gallery.
fn gallery_spot() -> Vec3 {
    let mut best = (f32::MAX, Vec3::ZERO);
    for i in 0..60 {
        for j in 0..60 {
            let (x, z) = (-50.0 + i as f32, -10.0 + j as f32);
            let y = height(x, z);
            let flat = (height(x + 5.0, z) - height(x - 5.0, z)).abs() + (height(x, z + 3.0) - height(x, z - 3.0)).abs();
            if !(1.2..4.0).contains(&y) {
                continue;
            }
            let score = flat * 4.0 + Vec2::new(x + 22.0, z - 10.0).length() * 0.05;
            if score < best.0 {
                best = (score, Vec3::new(x, y, z));
            }
        }
    }
    best.1
}

/// The terrain: a fine heightfield whose vertex colors tint the ground
/// textures, and whose vertex alpha picks the texture layer: 0 sand, 0.5
/// meadow soil, 1 rock.
/// Size of the terrain (and the water's depth map), centered on the origin.
const TERRAIN_SIZE: f32 = 320.0;
/// Terrain tiles per side; each has two coarser LOD versions.
const TERRAIN_TILES: u32 = 8;

/// One terrain tile (`cells` quads a side, with a skirt) with the ground
/// layers and tints painted into its vertex colors.
fn terrain_tile(tx: u32, tz: u32, cells: u32, skirt: f32) -> Mesh {
    let size = TERRAIN_SIZE / TERRAIN_TILES as f32;
    let mut m = Mesh::heightfield_tile(-TERRAIN_SIZE * 0.5 + tx as f32 * size, -TERRAIN_SIZE * 0.5 + tz as f32 * size, size, cells, skirt, height);
    paint_terrain(&mut m);
    m
}

/// Water depth below the surface across the terrain, for the water's
/// shallows and foam (red, linear 0..1 = 0..4 m, stored as sRGB).
fn water_depth_texture(n: usize) -> Vec<u8> {
    let mut px = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            // The texture wraps: its first half covers 0..+160 m, the second -160..0.
            let to_world = |i: usize| {
                let u = (i as f32 + 0.5) / n as f32;
                if u < 0.5 { u * TERRAIN_SIZE } else { (u - 1.0) * TERRAIN_SIZE }
            };
            let d = ((WATER_LEVEL - height(to_world(x), to_world(y))) / 4.0).clamp(0.0, 1.0);
            let srgb = if d <= 0.0031308 { d * 12.92 } else { 1.055 * d.powf(1.0 / 2.4) - 0.055 };
            let v = (srgb * 255.0 + 0.5) as u8;
            px[(y * n + x) * 4..(y * n + x) * 4 + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    px
}

fn paint_terrain(m: &mut Mesh) {
    for v in &mut m.vertices {
        let y = v.position[1];
        let n = Vec3::from(v.normal);
        let steep = 1.0 - n.y;
        let p = Vec3::from(v.position);
        // Meadow tint relative to the soil texture's own green.
        let tint = Vec4::ONE.lerp(meadow_color(p.x, p.z) / srgb(0.3, 0.42, 0.16), 0.55);
        let sand = 1.0 - smooth(0.3, 1.1, y - WATER_LEVEL + fbm(p * 0.3) * 0.25);
        let rock = smooth(0.27, 0.45, steep + fbm(p * 0.2) * 0.06).max(smooth(23.0, 31.0, y + fbm(p * 0.08) * 4.0) * 0.9);
        let mut a = 0.5 * (1.0 - sand);
        a += (1.0 - a) * rock;
        let mut c = tint.lerp(Vec4::ONE, sand.max(rock));
        // Wet ground along the waterline: darker and a little cooler.
        let wet = 1.0 - smooth(0.05, 0.45, y - WATER_LEVEL);
        c = c.lerp(c * Vec4::new(0.55, 0.57, 0.62, 1.0), wet);
        v.color = [c.x, c.y, c.z, a.clamp(0.0, 1.0)];
    }
}

/// Meadow color at (x, z): lush, dry and dark patches at two scales.
fn meadow_color(x: f32, z: f32) -> Vec4 {
    let p = Vec3::new(x, 0.0, z);
    let broad = fbm(p * 0.025 + Vec3::splat(7.0)) * 0.5 + 0.5;
    let patch = fbm(p * 0.11 + Vec3::splat(3.0)) * 0.5 + 0.5;
    let fine = fbm(p * 0.6) * 0.5 + 0.5;
    let lush = srgb(0.27, 0.4, 0.14);
    let dry = srgb(0.5, 0.49, 0.25);
    let dark = srgb(0.19, 0.3, 0.1);
    lush.lerp(dry, smooth(0.45, 0.75, broad) * 0.8).lerp(dark, smooth(0.5, 0.8, patch) * 0.6) * (0.92 + fine * 0.16)
}

/// Stone vertex color: near white, the stone texture brings the color.
fn stone() -> Vec4 {
    srgb(0.95, 0.93, 0.9)
}

/// A weathered column, broken off at `height`.
fn column(height: f32, seed: u32) -> Sculpt {
    let mut s = Sculpt::new();
    s.add(Shape::rounded_box(Vec3::new(1.3, 0.35, 1.3), 0.06), stone()).at(Vec3::new(0.0, 0.175, 0.0));
    s.add(Shape::cylinder(height, 0.46, 0.4, 0.04), stone()).at(Vec3::new(0.0, 0.3 + height * 0.5, 0.0)).blend(0.12).noise(0.025, 3.0);
    // A jagged break at the top.
    let tilt = Quat::from_rotation_x(0.35 + hash(seed) * 0.3) * Quat::from_rotation_z(hash(seed + 1) * 0.5 - 0.25);
    s.subtract(Shape::rounded_box(Vec3::new(2.0, 1.0, 2.0), 0.0)).at(Vec3::new(0.0, 0.3 + height + 0.35, 0.0)).rotated(tilt).noise(0.06, 2.5);
    // Joints between the stacked drums, worn back a little.
    let mut y = 0.3 + 0.8 + hash(seed + 5) * 0.4;
    while y < height {
        s.subtract(Shape::torus(0.52, 0.05)).at(Vec3::new(0.0, y, 0.0)).blend(0.03).noise(0.02, 6.0);
        y += 0.85 + hash((y * 10.0) as u32 + seed) * 0.4;
    }
    // Moss creeping up from the ground, darker on the shady side.
    s.paint(Shape::ellipsoid(Vec3::new(0.95, 0.75, 0.95)), srgb(0.45, 0.52, 0.32)).at(Vec3::new(0.15, 0.1, -0.2)).noise(0.25, 2.5);
    // Flutes running up the shaft.
    for k in 0..10 {
        let a = k as f32 / 10.0 * std::f32::consts::TAU;
        s.subtract(Shape::capsule(Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, height, 0.0), 0.06, 0.05)).at(Vec3::new(a.cos() * 0.47, 0.0, a.sin() * 0.47)).blend(0.03);
    }
    s
}

/// A round arch: two piers and a half ring, with a keystone.
fn arch() -> Sculpt {
    let mut s = Sculpt::new();
    for x in [-2.2f32, 2.2] {
        s.add(Shape::rounded_box(Vec3::new(0.9, 4.0, 1.0), 0.06), stone()).at(Vec3::new(x, 2.0, 0.0)).noise(0.03, 2.0);
    }
    s.add(Shape::torus(2.2, 0.48), stone()).rotated(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)).scaled(Vec3::new(1.0, 1.0, 1.05)).at(Vec3::new(0.0, 4.0, 0.0)).blend(0.2).noise(0.03, 2.0);
    s.subtract(Shape::rounded_box(Vec3::new(8.0, 4.0, 3.0), 0.0)).at(Vec3::new(0.0, 2.0, 0.0)).blend(0.0);
    s.add(Shape::rounded_box(Vec3::new(0.7, 4.0, 1.0), 0.06), stone()).at(Vec3::new(-2.2, 2.0, 0.0));
    s.add(Shape::rounded_box(Vec3::new(0.7, 4.0, 1.0), 0.06), stone()).at(Vec3::new(2.2, 2.0, 0.0));
    s.add(Shape::rounded_box(Vec3::new(0.7, 0.9, 1.1), 0.08), srgb(0.85, 0.82, 0.78)).at(Vec3::new(0.0, 6.55, 0.0)).blend(0.05);
    // Joints between the blocks of the piers.
    for x in [-2.2f32, 2.2] {
        for k in 1..5 {
            s.subtract(Shape::rounded_box(Vec3::new(1.2, 0.05, 1.3), 0.02)).at(Vec3::new(x, k as f32 * 0.82, 0.0)).noise(0.015, 5.0);
        }
    }
    for x in [-2.2f32, 2.2] {
        s.paint(Shape::ellipsoid(Vec3::new(1.0, 0.8, 1.0)), srgb(0.45, 0.52, 0.32)).at(Vec3::new(x, 0.0, 0.0)).noise(0.25, 2.5);
    }
    s
}

/// A tiny RGBA painter for procedural foliage textures: soft-edged strokes
/// and leaves composited over a transparent background. Transparent pixels
/// keep a foliage color, so mip maps don't darken the cut-out edges.
struct Canvas {
    n: usize,
    px: Vec<[f32; 4]>,
    /// Strokes crossing an edge continue on the other side (tileable).
    wrap: bool,
}

impl Canvas {
    fn new(n: usize, bleed: Vec3) -> Self {
        Self { n, px: vec![[bleed.x, bleed.y, bleed.z, 0.0]; n * n], wrap: false }
    }

    fn put(&mut self, x: i32, y: i32, cover: f32, color: Vec3) {
        let (x, y) = if self.wrap { (x.rem_euclid(self.n as i32), y.rem_euclid(self.n as i32)) } else { (x, y) };
        if x < 0 || y < 0 || x >= self.n as i32 || y >= self.n as i32 || cover <= 0.0 {
            return;
        }
        let p = &mut self.px[y as usize * self.n + x as usize];
        let c = if p[3] <= 0.0 { color } else { Vec3::new(p[0], p[1], p[2]).lerp(color, cover) };
        *p = [c.x, c.y, c.z, p[3] + cover * (1.0 - p[3])];
    }

    /// A tapering stroke from `a` (radius r0, color c0) to `b` (r1, c1).
    fn stroke(&mut self, a: Vec2, b: Vec2, r0: f32, r1: f32, c0: Vec3, c1: Vec3) {
        let r = r0.max(r1) + 1.0;
        let (lo, hi) = (a.min(b) - Vec2::splat(r), a.max(b) + Vec2::splat(r));
        let ab = b - a;
        let len2 = ab.length_squared().max(1e-6);
        for y in lo.y.floor() as i32..=hi.y.ceil() as i32 {
            for x in lo.x.floor() as i32..=hi.x.ceil() as i32 {
                let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let t = ((q - a).dot(ab) / len2).clamp(0.0, 1.0);
                let d = (q - a - ab * t).length();
                let rad = r0 + (r1 - r0) * t;
                self.put(x, y, (rad - d + 0.5).clamp(0.0, 1.0), c0.lerp(c1, t));
            }
        }
    }

    /// A pointed leaf from `base` along `dir`, with a lighter midrib and a
    /// darker, folded half.
    fn leaf(&mut self, base: Vec2, dir: Vec2, len: f32, width: f32, color: Vec3) {
        let side = Vec2::new(-dir.y, dir.x);
        let r = len.max(width);
        let (lo, hi) = (base - Vec2::splat(r), base + Vec2::splat(r));
        for y in lo.y.floor() as i32..=hi.y.ceil() as i32 {
            for x in lo.x.floor() as i32..=hi.x.ceil() as i32 {
                let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - base;
                let u = q.dot(dir) / len;
                let v = q.dot(side);
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let half = width * 0.5 * (std::f32::consts::PI * u.powf(0.75)).sin().max(0.0);
                let cover = (half - v.abs() + 0.5).clamp(0.0, 1.0);
                let mut c = color * (0.78 + 0.32 * u) * if v > 0.0 { 1.06 } else { 0.86 };
                if v.abs() < 0.9 {
                    c *= 1.18;
                }
                self.put(x, y, cover, c);
            }
        }
    }

    fn bytes(&self) -> Vec<u8> {
        self.px
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], p[3]].map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
            .collect()
    }
}

const FOLIAGE_TEX: usize = 512;

/// Twigs with clusters of leaves (sRGB), filling a square card.
fn leaf_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX as f32;
    let mut c = Canvas::new(FOLIAGE_TEX, Vec3::new(0.25, 0.4, 0.1));
    let twig = Vec3::new(0.3, 0.24, 0.17);
    let greens = [Vec3::new(0.27, 0.42, 0.1), Vec3::new(0.2, 0.34, 0.08), Vec3::new(0.34, 0.48, 0.13), Vec3::new(0.24, 0.39, 0.12), Vec3::new(0.42, 0.5, 0.15)];
    let mut k = 0u32;
    for t in 0..5u32 {
        let a = -2.6 + t as f32 * 0.55 + (hash(t + 900) - 0.5) * 0.3;
        let start = Vec2::new(n * 0.5, n * 0.98);
        let end = start + Vec2::new(a.cos(), a.sin()) * n * (0.5 + hash(t + 910) * 0.25);
        let end = end.clamp(Vec2::splat(n * 0.08), Vec2::splat(n * 0.92));
        c.stroke(start, end, 3.0, 1.2, twig, twig * 1.2);
        let dir = (end - start).normalize();
        let steps = 9;
        for i in 1..=steps {
            let f = i as f32 / steps as f32;
            let at = start.lerp(end, f);
            for sgn in [-1.0f32, 1.0] {
                k += 1;
                let ang = sgn * (0.75 + hash(k + 20) * 0.5);
                let d = Vec2::new(dir.x * ang.cos() - dir.y * ang.sin(), dir.x * ang.sin() + dir.y * ang.cos());
                let len = n * (0.1 + hash(k) * 0.05) * (0.7 + 0.3 * f);
                c.leaf(at, d, len, len * 0.46, greens[(hash(k + 7) * 4.99) as usize]);
            }
        }
        // A leaf at the tip.
        k += 1;
        c.leaf(end, dir, n * 0.13, n * 0.06, greens[(hash(k + 3) * 4.99) as usize]);
    }
    c.bytes()
}

/// A pine bough: a twig along the card (left to right) with side shoots,
/// all bristling with needles.
fn needle_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX as f32;
    let mut c = Canvas::new(FOLIAGE_TEX, Vec3::new(0.2, 0.33, 0.13));
    let twig = Vec3::new(0.28, 0.2, 0.13);
    let dark = Vec3::new(0.15, 0.27, 0.11);
    let tip = Vec3::new(0.3, 0.45, 0.17);
    let mut k = 0u32;
    let needles = |c: &mut Canvas, a: Vec2, b: Vec2, scale: f32, k: &mut u32| {
        let len = (b - a).length();
        let dir = (b - a) / len;
        let mut s = 0.0;
        while s < len {
            let at = a + dir * s;
            for sgn in [-1.0f32, 1.0] {
                *k += 1;
                let ang = sgn * (0.75 + hash(*k) * 0.35);
                let d = Vec2::new(dir.x * ang.cos() - dir.y * ang.sin(), dir.x * ang.sin() + dir.y * ang.cos());
                let l = n * (0.05 + hash(*k + 3) * 0.025) * scale * (1.0 - 0.45 * s / len);
                c.stroke(at, at + d * l, 1.2, 0.5, dark, tip.lerp(dark, hash(*k + 5) * 0.5));
            }
            s += 3.0;
        }
    };
    let start = Vec2::new(n * 0.02, n * 0.5);
    let end = Vec2::new(n * 0.97, n * 0.5 + (hash(1) - 0.5) * n * 0.05);
    let main = (end - start).normalize();
    for i in 0..7u32 {
        let f = 0.18 + i as f32 * 0.11;
        let at = start.lerp(end, f);
        let sgn = if i % 2 == 0 { 1.0 } else { -1.0 };
        let ang: f32 = sgn * 0.6;
        let d = Vec2::new(main.x * ang.cos() - main.y * ang.sin(), main.x * ang.sin() + main.y * ang.cos());
        let shoot = at + d * n * (0.3 - f * 0.18);
        c.stroke(at, shoot, 1.6, 0.8, twig, twig);
        needles(&mut c, at, shoot, 0.85, &mut k);
    }
    c.stroke(start, end, 3.0, 1.2, twig, twig);
    needles(&mut c, start, end, 1.0, &mut k);
    c.bytes()
}

/// A tuft of grass blades fanning out from the bottom middle, tallest in
/// the center, some dry.
fn grass_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX as f32;
    let mut c = Canvas::new(FOLIAGE_TEX, Vec3::new(0.3, 0.42, 0.14));
    for b in 0..120u32 {
        // Roots bunched toward the middle.
        let off = (hash(b + 400) + hash(b + 401) + hash(b + 402)) / 3.0 - 0.5;
        let x = n * (0.5 + off * 0.8);
        let center = 1.0 - (off.abs() * 2.0).min(1.0);
        let h = n * (0.25 + 0.7 * hash(b + 410)) * (0.45 + 0.55 * center);
        let lean = off * n * 0.9 + (hash(b + 420) - 0.5) * n * 0.2;
        let dry = hash(b + 430) < 0.12;
        let base = if dry { Vec3::new(0.42, 0.4, 0.22) } else { Vec3::new(0.14, 0.23, 0.06) };
        let top = if dry { Vec3::new(0.68, 0.62, 0.38) } else { Vec3::new(0.36, 0.5, 0.15).lerp(Vec3::new(0.48, 0.55, 0.19), hash(b + 440)) };
        let w = 2.5 + hash(b + 450) * 2.5;
        let segs = 6;
        let mut prev = Vec2::new(x, n);
        for s in 1..=segs {
            let f = s as f32 / segs as f32;
            let p = Vec2::new(x + lean * f * f, n - h * f);
            let f0 = (s - 1) as f32 / segs as f32;
            c.stroke(prev, p, w * (1.0 - f0 * 0.85), w * (1.0 - f * 0.85), base.lerp(top, f0), base.lerp(top, f));
            prev = p;
        }
    }
    c.bytes()
}

/// A flat card both ways round: `right` runs along the texture's u (left to
/// right), `up` against v (bottom to top). Colors at the left and right edge.
fn card(m: &mut Mesh, center: Vec3, right: Vec3, up: Vec3, normal: Vec3, left_color: Vec4, right_color: Vec4) {
    let i = m.vertices.len() as u32;
    let n = normal.normalize_or(Vec3::Y);
    m.vertices.push(Vertex::new(center - right + up, n, Vec2::new(0.0, 0.0)).with_color(left_color));
    m.vertices.push(Vertex::new(center + right + up, n, Vec2::new(1.0, 0.0)).with_color(right_color));
    m.vertices.push(Vertex::new(center - right - up, n, Vec2::new(0.0, 1.0)).with_color(left_color));
    m.vertices.push(Vertex::new(center + right - up, n, Vec2::new(1.0, 1.0)).with_color(right_color));
    m.indices.extend_from_slice(&[i, i + 2, i + 1, i + 1, i + 2, i + 3]);
    m.indices.extend_from_slice(&[i, i + 1, i + 2, i + 1, i + 3, i + 2]);
}

/// A random direction on the unit sphere.
fn sphere_dir(seed: u32) -> Vec3 {
    let z = hash(seed) * 2.0 - 1.0;
    let a = hash(seed + 1) * std::f32::consts::TAU;
    let r = (1.0 - z * z).max(0.0).sqrt();
    Vec3::new(r * a.cos(), z, r * a.sin())
}

/// A pine: the trunk (sculpted), and whorls of needle boughs on cards
/// (drawn with the needle texture). Returns (trunk, boughs).
/// `lod` 0 = full detail, 1 = middle distance, 2 = far away / far shadows.
fn pine(seed: u32, lod: u32) -> (Mesh, Mesh) {
    let mut s = Sculpt::new();
    let bark = srgb(0.9, 0.88, 0.86);
    let h = 8.0 + hash(seed) * 4.0;
    s.add(Shape::capsule(Vec3::new(0.0, -0.3, 0.0), Vec3::new(0.0, h, 0.0), 0.3, 0.05), bark).noise(0.03, 5.0);
    // Root flare.
    for r in 0..4u32 {
        let a = (r as f32 + hash(seed * 7 + r) * 0.7) / 4.0 * std::f32::consts::TAU;
        s.add(Shape::capsule(Vec3::new(0.0, 0.6, 0.0), Vec3::new(a.cos(), -0.3, a.sin()) * 0.75, 0.16, 0.05), bark).blend(0.25).noise(0.02, 6.0);
    }
    // Dead branch stubs on the bare lower trunk.
    for b in 0..if lod > 0 { 0 } else { 7u32 } {
        let y = 0.9 + hash(seed * 13 + b) * 1.2;
        let a = hash(seed * 17 + b) * std::f32::consts::TAU;
        let d = Vec3::new(a.cos(), -0.15, a.sin());
        s.add(Shape::capsule(Vec3::new(0.0, y, 0.0), Vec3::new(0.0, y, 0.0) + d * (0.4 + hash(seed + b) * 0.5), 0.06, 0.035), srgb(0.6, 0.58, 0.55)).blend(0.04);
    }
    let trunk = s.mesh([0.085, 0.2, 0.4][lod.min(2) as usize]);

    let mut m = Mesh::default();
    let whorls = 14;
    let mut k = seed * 1000;
    for w in 0..whorls {
        let f = w as f32 / (whorls - 1) as f32;
        let y = 1.8 + f * (h - 2.2);
        let len = 0.5 + 2.9 * (1.0 - f).powf(1.1) * (0.85 + hash(k) * 0.3);
        let count = 6 + (hash(k + 1) * 3.0) as u32;
        let shade = 0.75 + 0.25 * f;
        for b in 0..count {
            k += 7;
            // Far away, every other bough (drawn wider) is enough.
            if lod == 2 && b % 2 == 1 {
                continue;
            }
            let a = (b as f32 + hash(k) * 0.6) / count as f32 * std::f32::consts::TAU + w as f32 * 0.9;
            let droop = 0.25 + 0.35 * (1.0 - f) + hash(k + 2) * 0.15;
            let d = Vec3::new(a.cos(), -droop, a.sin()).normalize();
            let root = Vec3::new(0.0, y + hash(k + 3) * 0.3, 0.0);
            let side = d.cross(Vec3::Y).normalize();
            let normal = d + Vec3::Y * 0.7;
            let inner = (Vec4::splat(0.55) * shade).with_w(1.0);
            let outer = (Vec4::ONE * (shade * 1.05)).with_w(1.0);
            // A flat bough and two tilted ones around it for volume (far
            // away, two crossed ones a little wider).
            let tilts: &[f32] = if lod > 0 { &[0.55, -0.55] } else { &[0.0, 0.9, -0.9] };
            for &tilt in tilts {
                let up = Quat::from_axis_angle(d, tilt) * side * len * [0.36, 0.42, 0.55][lod.min(2) as usize];
                card(&mut m, root + d * len * 0.5, d * len * 0.5, up, normal, inner, outer);
            }
        }
    }
    // The leader at the top.
    for r in [Vec3::X, Vec3::Z] {
        card(&mut m, Vec3::new(0.0, h + 0.2, 0.0), Vec3::Y * 0.75, r * 0.3, Vec3::Y, Vec4::ONE, Vec4::ONE);
    }
    (trunk, m)
}

/// Grass tuft cards: three crossed, slightly leaning cards with the grass
/// texture, darker at the roots.
fn grass_tuft(seed: u32, width: f32, height: f32) -> Mesh {
    let mut m = Mesh::default();
    for c in 0..3u32 {
        let a = c as f32 / 3.0 * std::f32::consts::PI + hash(seed + c) * 0.6;
        let right = Vec3::new(a.cos(), 0.0, a.sin()) * width * 0.5;
        let lean = Vec3::new(-a.sin(), 0.0, a.cos()) * (hash(seed + c + 10) - 0.5) * 0.25;
        let up = (Vec3::Y + lean) * height * 0.5;
        let i = m.vertices.len();
        card(&mut m, up, right, up, Vec3::Y, Vec4::ONE, Vec4::ONE);
        // Roots in the shade of the tuft.
        for v in &mut m.vertices[i..] {
            let f = (v.position[1] / height).clamp(0.0, 1.0);
            let ao = 0.45 + 0.55 * f.sqrt();
            v.color = [ao, ao, ao, 1.0];
            // Normals lean outward a little toward the tips.
            let out = Vec3::new(v.position[0], 0.0, v.position[2]) * 0.6 * f;
            v.normal = (Vec3::Y * 2.0 + out).normalize().into();
        }
    }
    m
}

/// A clump of grass blades, each bent and tapering, drawn from both sides.
fn grass_clump(seed: u32, blades: u32, height: f32, base: Vec4, tip: Vec4) -> Mesh {
    let mut m = Mesh::default();
    for b in 0..blades {
        let a = hash(seed * 31 + b) * std::f32::consts::TAU;
        let lean = 0.15 + hash(seed * 17 + b) * 0.35;
        let h = height * (0.6 + hash(seed * 13 + b) * 0.6);
        let w = 0.035 + hash(seed * 7 + b) * 0.02;
        let root = Vec3::new(a.cos(), 0.0, a.sin()) * hash(seed * 5 + b) * 0.12;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let side = Vec3::new(-a.sin(), 0.0, a.cos());
        let segs = 3;
        let start = m.vertices.len() as u32;
        for k in 0..=segs {
            let f = k as f32 / segs as f32;
            let p = root + Vec3::Y * h * f + out * lean * h * f * f;
            let half = w * (1.0 - f * 0.92);
            let n = (Vec3::Y * 2.5 + out * 0.3).normalize();
            let c = base.lerp(tip, f);
            m.vertices.push(Vertex::new(p - side * half, n, Vec2::new(0.0, f)).with_color(c));
            m.vertices.push(Vertex::new(p + side * half, n, Vec2::new(1.0, f)).with_color(c));
        }
        for k in 0..segs {
            let i = start + k * 2;
            // Both windings, so the blade shows from either side.
            m.indices.extend_from_slice(&[i, i + 2, i + 1, i + 1, i + 2, i + 3]);
            m.indices.extend_from_slice(&[i, i + 1, i + 2, i + 1, i + 3, i + 2]);
        }
    }
    m
}

/// Grass with a few flowers on stems.
fn flower_clump(seed: u32, petal: Vec4) -> Mesh {
    let mut m = grass_clump(seed, 5, 0.35, srgb(0.14, 0.24, 0.08), srgb(0.4, 0.52, 0.2));
    let head = Mesh::sphere(8, 6);
    for k in 0..4 {
        let a = hash(seed * 3 + k) * std::f32::consts::TAU;
        let r = 0.05 + hash(seed * 9 + k) * 0.12;
        let h = 0.3 + hash(seed * 11 + k) * 0.25;
        let at = Vec3::new(a.cos() * r, h, a.sin() * r);
        m.add_box(at * Vec3::new(1.0, 0.5, 1.0), Vec3::new(0.012, h, 0.012), Quat::IDENTITY, srgb(0.2, 0.35, 0.12));
        m.append(&head, Mat4::from_scale_rotation_translation(Vec3::new(0.07, 0.04, 0.07), Quat::IDENTITY, at), petal);
        m.append(&head, Mat4::from_scale_rotation_translation(Vec3::splat(0.03), Quat::IDENTITY, at + Vec3::Y * 0.015), srgb(0.95, 0.8, 0.2));
    }
    m
}

// ---- Tileable procedural material textures ----

/// Size of the ground, rock, stone and bark textures.
const MAT_TEX: usize = 1024;

/// A lattice value that repeats every (px, py) cells.
fn lattice(ix: i32, iy: i32, px: i32, py: i32, seed: u32) -> f32 {
    let (x, y) = (ix.rem_euclid(px) as u32, iy.rem_euclid(py) as u32);
    hash(x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791))
}

/// Smooth value noise over (u, v) in 0..1, repeating, with (px, py) cells.
fn pnoise(u: f32, v: f32, px: i32, py: i32, seed: u32) -> f32 {
    let (x, y) = (u * px as f32, v * py as f32);
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = lattice(ix, iy, px, py, seed);
    let b = lattice(ix + 1, iy, px, py, seed);
    let c = lattice(ix, iy + 1, px, py, seed);
    let d = lattice(ix + 1, iy + 1, px, py, seed);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

/// Tileable fractal noise (0..1), starting at (px, py) cells.
fn pfbm(u: f32, v: f32, px: i32, py: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut norm) = (0.0, 0.5, 0.0);
    for o in 0..octaves {
        sum += pnoise(u, v, px << o, py << o, seed + o * 101) * amp;
        norm += amp;
        amp *= 0.5;
    }
    sum / norm
}

/// Tileable cellular noise: distances to the nearest and second-nearest
/// feature points (in cells) and the nearest cell's id.
fn pworley(u: f32, v: f32, px: i32, py: i32, seed: u32) -> (f32, f32, u32) {
    let (x, y) = (u * px as f32, v * py as f32);
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (mut f1, mut f2, mut id) = (9.0f32, 9.0f32, 0u32);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (ix + dx, iy + dy);
            let fx = cx as f32 + lattice(cx, cy, px, py, seed);
            let fy = cy as f32 + lattice(cx, cy, px, py, seed + 7);
            let d = ((fx - x).powi(2) + (fy - y).powi(2)).sqrt();
            if d < f1 {
                f2 = f1;
                f1 = d;
                id = (cx.rem_euclid(px) * 977 + cy.rem_euclid(py)) as u32 + seed;
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    (f1, f2, id)
}

/// Fill an n x n sRGB texture from `f(u, v)` on all cores.
fn paint(n: usize, f: impl Fn(f32, f32) -> Vec3 + Sync) -> Vec<u8> {
    let mut px = vec![0u8; n * n * 4];
    let threads = std::thread::available_parallelism().map_or(4, |t| t.get());
    let rows = n.div_ceil(threads);
    std::thread::scope(|scope| {
        for (chunk, out) in px.chunks_mut(rows * n * 4).enumerate() {
            let f = &f;
            scope.spawn(move || {
                for (i, p) in out.chunks_mut(4).enumerate() {
                    let (x, y) = (i % n, chunk * rows + i / n);
                    let c = f((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32);
                    p.copy_from_slice(&[c.x, c.y, c.z, 1.0].map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8));
                }
            });
        }
    });
    px
}

fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a.lerp(b, t.clamp(0.0, 1.0))
}

/// Weathered rock: mottled grey-brown, a web of dark cracks, lichen.
fn rock_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        let warp = (pfbm(u, v, 4, 4, 4, 1) - 0.5) * 0.06;
        let (f1, f2, cell) = pworley(u + warp, v - warp, 7, 7, 2);
        let crack = 1.0 - smooth(0.0, 0.05, f2 - f1);
        let (g1, g2, _) = pworley(u - warp, v + warp, 19, 19, 3);
        let fine_crack = 1.0 - smooth(0.0, 0.06, g2 - g1);
        let big = pfbm(u, v, 3, 3, 5, 3);
        let grain = pfbm(u, v, 48, 48, 3, 4);
        let mut c = mix3(Vec3::new(0.36, 0.35, 0.33), Vec3::new(0.58, 0.55, 0.5), big * 1.3 - 0.15) * (0.82 + 0.36 * grain);
        c = mix3(c, c * Vec3::new(1.1, 0.97, 0.82), pfbm(u, v, 2, 2, 3, 5) * 1.4 - 0.4);
        // Facets: cells a little lighter or darker.
        c *= 0.9 + 0.2 * hash(cell) - 0.05 * f1;
        let lichen = smooth(0.6, 0.68, pfbm(u, v, 6, 6, 4, 6));
        c = mix3(c, Vec3::new(0.6, 0.62, 0.47) * (0.85 + 0.3 * grain), lichen * 0.8);
        let rust = smooth(0.7, 0.74, pfbm(u, v, 10, 10, 3, 7));
        c = mix3(c, Vec3::new(0.72, 0.5, 0.26), rust * 0.6);
        c * (1.0 - crack * 0.7) * (1.0 - fine_crack * 0.3)
    })
}

/// Cut limestone, weathered: pores, rain streaks of grime, moss and lichen
/// spots, a few fine cracks.
fn stone_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        let big = pfbm(u, v, 4, 4, 5, 11);
        let grain = pfbm(u, v, 64, 64, 2, 12);
        let mut c = mix3(Vec3::new(0.6, 0.56, 0.49), Vec3::new(0.8, 0.76, 0.68), big * 1.3 - 0.15) * (0.9 + 0.2 * grain);
        // Pores.
        let pits = smooth(0.78, 0.88, pnoise(u, v, 160, 160, 13));
        c *= 1.0 - pits * 0.45;
        // Grime streaks running down (texture v = down the wall).
        let streak = pfbm(u, v, 28, 2, 4, 14);
        c *= 1.0 - smooth(0.5, 0.8, streak) * 0.3;
        // Lichen and moss spots.
        let (f1, _, id) = pworley(u, v, 9, 9, 15);
        let r = 0.12 + hash(id) * 0.22;
        if hash(id + 3) < 0.3 {
            let spot = 1.0 - smooth(r * 0.7, r, f1 + (pfbm(u, v, 24, 24, 3, 16) - 0.5) * 0.2);
            let col = if hash(id + 5) < 0.5 { Vec3::new(0.58, 0.6, 0.5) } else { Vec3::new(0.3, 0.34, 0.2) };
            c = mix3(c, col * (0.85 + 0.3 * grain), spot * 0.85);
        }
        let (g1, g2, _) = pworley(u, v, 3, 3, 17);
        c *= 1.0 - (1.0 - smooth(0.0, 0.025, g2 - g1)) * 0.45;
        c
    })
}

/// Pine bark: tall plates split by dark fissures, flaky on top.
fn bark_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        let warp = (pfbm(u, v, 3, 6, 3, 21) - 0.5) * 0.08;
        let (f1, f2, id) = pworley(u + warp, v, 7, 3, 22);
        let fissure = 1.0 - smooth(0.0, 0.16, f2 - f1);
        let flakes = pfbm(u, v, 24, 10, 4, 23);
        let fibre = pnoise(u, v, 96, 12, 24);
        let plate = Vec3::new(0.46, 0.33, 0.24).lerp(Vec3::new(0.56, 0.42, 0.3), hash(id)) * (0.78 + 0.35 * flakes) * (0.92 + 0.12 * fibre);
        let lift = 1.0 - smooth(0.0, 0.5, f1) * 0.15;
        mix3(plate * lift, Vec3::new(0.1, 0.075, 0.06), fissure)
    })
}

/// Meadow floor: dark soil under a mat of tiny grass blades, dead stalks
/// and pebbles.
fn soil_texture() -> Vec<u8> {
    let n = MAT_TEX;
    let base = paint(n, |u, v| {
        let big = pfbm(u, v, 4, 4, 4, 31);
        let grain = pfbm(u, v, 80, 80, 2, 32);
        let mut c = mix3(Vec3::new(0.26, 0.2, 0.14), Vec3::new(0.4, 0.33, 0.24), big) * (0.75 + 0.5 * grain);
        // A low green undergrowth over most of the soil.
        c = mix3(c, Vec3::new(0.2, 0.3, 0.1) * (0.7 + 0.6 * grain), smooth(0.3, 0.55, pfbm(u, v, 6, 6, 4, 35)) * 0.85);
        let (f1, _, id) = pworley(u, v, 40, 40, 33);
        if hash(id) < 0.35 {
            let r = 0.18 + hash(id + 1) * 0.2;
            let stone = 1.0 - smooth(r * 0.75, r, f1);
            c = mix3(c, Vec3::new(0.5, 0.47, 0.42) * (0.8 + 0.4 * hash(id + 2)) * (1.1 - f1 / r * 0.4), stone);
        }
        c
    });
    let mut canvas = Canvas::new(n, Vec3::ZERO);
    canvas.wrap = true;
    for (i, p) in canvas.px.iter_mut().enumerate() {
        *p = [base[i * 4] as f32 / 255.0, base[i * 4 + 1] as f32 / 255.0, base[i * 4 + 2] as f32 / 255.0, 1.0];
    }
    let nf = n as f32;
    for b in 0..16000u32 {
        let x = hash(b * 3 + 1) * nf;
        let y = hash(b * 3 + 2) * nf;
        // Thinner where the soil shows through in patches.
        if pfbm(x / nf, y / nf, 5, 5, 3, 34) < 0.32 && hash(b + 77) < 0.6 {
            continue;
        }
        let a = hash(b * 3 + 3) * std::f32::consts::TAU;
        let len = 8.0 + hash(b + 9) * 22.0;
        let dry = hash(b + 13) < 0.15;
        let tone = hash(b + 17);
        let (c0, c1) = if dry {
            (Vec3::new(0.42, 0.36, 0.22), Vec3::new(0.66, 0.6, 0.4))
        } else {
            (Vec3::new(0.16, 0.25, 0.07).lerp(Vec3::new(0.22, 0.3, 0.09), tone), Vec3::new(0.36, 0.48, 0.15).lerp(Vec3::new(0.5, 0.55, 0.2), tone))
        };
        let from = Vec2::new(x, y);
        canvas.stroke(from, from + Vec2::new(a.cos(), a.sin()) * len, 1.6 + hash(b + 21), 0.5, c0, c1);
    }
    canvas.bytes()
}

/// Beach sand: fine grains, wind ripples, scattered small stones.
fn sand_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        let big = pfbm(u, v, 3, 3, 4, 41);
        let grain = pnoise(u, v, 256, 256, 42) * 0.6 + pnoise(u, v, 512, 512, 43) * 0.4;
        let wobble = pfbm(u, v, 3, 3, 3, 44);
        let ripple = (std::f32::consts::TAU * (v * 14.0 + u * 2.0 + wobble * 1.6)).sin();
        let mut c = mix3(Vec3::new(0.66, 0.59, 0.45), Vec3::new(0.78, 0.71, 0.56), big) * (0.88 + 0.24 * grain) * (1.0 + ripple * 0.05);
        let (f1, _, id) = pworley(u, v, 48, 48, 45);
        if hash(id) < 0.12 {
            let r = 0.12 + hash(id + 1) * 0.15;
            c = mix3(c, Vec3::new(0.42, 0.4, 0.37) * (0.8 + 0.5 * hash(id + 2)), 1.0 - smooth(r * 0.7, r, f1));
        }
        c
    })
}

fn lantern() -> Mesh {
    let mut m = Mesh::default();
    let post = Mesh::cylinder(8);
    let iron = srgb(0.08, 0.08, 0.09);
    m.append(&post, Mat4::from_scale_rotation_translation(Vec3::new(0.12, 2.2, 0.12), Quat::IDENTITY, Vec3::new(0.0, 1.1, 0.0)), iron);
    m.add_box(Vec3::new(0.0, 2.25, 0.0), Vec3::new(0.38, 0.06, 0.38), Quat::IDENTITY, iron);
    m.add_box(Vec3::new(0.0, 2.75, 0.0), Vec3::new(0.42, 0.08, 0.42), Quat::IDENTITY, iron);
    let roof = Mesh::frustum(4, 0.34, 0.02);
    m.append(&roof, Mat4::from_scale_rotation_translation(Vec3::new(1.0, 0.3, 1.0), Quat::from_rotation_y(0.785), Vec3::new(0.0, 2.94, 0.0)), iron);
    m
}

struct Lamp {
    entity: Entity,
    glass: Entity,
    phase: f32,
}

struct Orb {
    entity: Entity,
    base: Vec3,
    phase: f32,
}

struct Scene {
    lamps: Vec<Lamp>,
    orbs: Vec<Orb>,
    water: Entity,
}

/// Upload a sculpt as a fine mesh, with a coarse one drawn beyond `far` meters.
fn sculpt_lod(renderer: &mut Renderer, s: &Sculpt, fine: f32, coarse: f32, far: f32) -> MeshHandle {
    let full = renderer.add_mesh(&s.mesh(fine));
    let low = renderer.add_mesh(&s.mesh(coarse));
    renderer.set_lod(full, Some(low), far);
    full
}

/// Upload a chain of ever simpler meshes, switching at each distance.
fn lod_chain(renderer: &mut Renderer, meshes: &[&Mesh], distances: &[f32]) -> MeshHandle {
    let handles: Vec<MeshHandle> = meshes.iter().map(|m| renderer.add_mesh(m)).collect();
    for (k, d) in distances.iter().enumerate() {
        renderer.set_lod(handles[k], Some(handles[k + 1]), *d);
    }
    handles[0]
}

/// Upload a mesh with a simpler stand-in beyond `far` meters.
fn mesh_lod(renderer: &mut Renderer, full: &Mesh, low: &Mesh, far: f32) -> MeshHandle {
    let a = renderer.add_mesh(full);
    let b = renderer.add_mesh(low);
    renderer.set_lod(a, Some(b), far);
    a
}

fn build(renderer: &mut Renderer, world: &mut World) -> Scene {
    // Ground layers, in order: sand, meadow soil, rock.
    let sand_tex = renderer.add_texture(&sand_texture(), MAT_TEX as u32, MAT_TEX as u32);
    renderer.add_texture(&soil_texture(), MAT_TEX as u32, MAT_TEX as u32);
    let rock_tex = renderer.add_texture(&rock_texture(), MAT_TEX as u32, MAT_TEX as u32);
    let stone_tex = renderer.add_texture(&stone_texture(), MAT_TEX as u32, MAT_TEX as u32);
    let bark_tex = renderer.add_texture(&bark_texture(), MAT_TEX as u32, MAT_TEX as u32);
    let plank_tex = renderer.add_texture(&plank_texture(), MAT_TEX as u32, MAT_TEX as u32);
    let ground_mat = match sand_tex {
        Some(t) => Material::layered(t, 3.0).with_texture_bump(0.012),
        None => Material::color(0.4, 0.5, 0.3),
    };
    // The terrain in tiles, each with two coarser versions for distance
    // (0.8 m, 2 m and 5 m between vertices), so far ground and the far
    // shadow cascades cost little, and tiles out of view aren't drawn.
    for tz in 0..TERRAIN_TILES {
        for tx in 0..TERRAIN_TILES {
            let full = renderer.add_mesh(&terrain_tile(tx, tz, 50, 0.6));
            let mid = renderer.add_mesh(&terrain_tile(tx, tz, 20, 1.5));
            let far = renderer.add_mesh(&terrain_tile(tx, tz, 8, 4.0));
            renderer.set_lod(full, Some(mid), 75.0);
            renderer.set_lod(mid, Some(far), 160.0);
            world.spawn((Transform::default(), MeshRenderer::new(full, ground_mat)));
        }
    }
    // Textured, bumpy stone for the ruins and rock for boulders (mesh space).
    let textured = |tex: Option<TextureHandle>, tile: f32, bump: f32, rough: f32| {
        let m = Material::color(1.0, 1.0, 1.0).with_roughness(rough);
        match tex {
            Some(t) => m.with_triplanar_texture(t, tile).with_texture_bump(bump),
            None => m,
        }
    };
    let stone_mat = textured(stone_tex, 1.6, 0.012, 0.85);
    let rock_mat = textured(rock_tex, 2.2, 0.02, 0.9);

    let plane = renderer.add_mesh(&Mesh::plane(1.0));
    let water_mat = match renderer.add_texture(&water_depth_texture(MAT_TEX), MAT_TEX as u32, MAT_TEX as u32) {
        Some(t) => Material::water(0.04, 0.16, 0.2).with_water_depth(t, TERRAIN_SIZE, 4.0),
        None => Material::water(0.04, 0.16, 0.2),
    };
    let water = world.spawn((
        Transform::from_translation(Vec3::new(0.0, WATER_LEVEL, 0.0)).with_scale(Vec3::new(320.0, 1.0, 320.0)),
        MeshRenderer::new(plane, water_mat).without_shadows(),
    ));

    // The ruins on the headland.
    let ruin_center = Vec3::new(24.0, 0.0, 6.0);
    let ground = |x: f32, z: f32| Vec3::new(x, height(x, z) - 0.15, z);
    let arch_mesh = sculpt_lod(renderer, &arch(), 0.075, 0.17, 35.0);
    let at = ruin_center + Vec3::new(0.0, 0.0, -5.0);
    world.spawn((Transform::from_translation(ground(at.x, at.z)).with_rotation(Quat::from_rotation_y(0.35)), MeshRenderer::new(arch_mesh, stone_mat)));
    let columns: Vec<MeshHandle> = (0..4).map(|i| sculpt_lod(renderer, &column(2.5 + i as f32 * 1.3, i), 0.065, 0.15, 35.0)).collect();
    for k in 0..9 {
        let a = k as f32 / 9.0 * std::f32::consts::TAU + 0.2;
        let p = ruin_center + Vec3::new(a.cos() * 7.5, 0.0, a.sin() * 7.5);
        let mesh = columns[(k * 7 + 3) % columns.len()];
        world.spawn((Transform::from_translation(ground(p.x, p.z)).with_rotation(Quat::from_rotation_y(hash(k as u32) * 6.0)), MeshRenderer::new(mesh, stone_mat)));
    }
    // Fallen drums lying in the grass.
    let drums: Vec<MeshHandle> = (0..2).map(|i| renderer.add_mesh(&fallen_drum(i))).collect();
    for (k, (dx, dz, yaw)) in [(3.0f32, 3.5f32, 0.4f32), (-4.6, 1.8, 2.1), (1.2, -8.6, 1.0)].iter().enumerate() {
        let p = ruin_center + Vec3::new(*dx, 0.0, *dz);
        let rot = Quat::from_rotation_y(*yaw) * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        world.spawn((Transform::from_translation(ground(p.x, p.z) + Vec3::Y * 0.5).with_rotation(rot), MeshRenderer::new(drums[k % 2], stone_mat)));
    }
    // Stretches of the old wall around the ring of columns, and the floor.
    for (k, (a, len, h)) in [(0.35f32, 6.5f32, 3.2f32), (1.35, 4.5, 2.2), (5.4, 3.5, 1.5)].iter().enumerate() {
        let wall = sculpt_lod(renderer, &ruined_wall(k as u32 + 3, *len, *h), 0.065, 0.16, 35.0);
        let p = ruin_center + Vec3::new(a.cos() * 9.6, 0.0, a.sin() * 9.6);
        let rot = Quat::from_rotation_y(-a - std::f32::consts::FRAC_PI_2);
        world.spawn((Transform::from_translation(ground(p.x, p.z) + Vec3::Y * 0.05).with_rotation(rot), MeshRenderer::new(wall, stone_mat)));
    }
    let floor = renderer.add_mesh(&flagstones(ruin_center, 6.6));
    world.spawn((Transform::default(), MeshRenderer::new(floor, stone_mat.with_roughness(0.8))));

    // The material gallery: roughness left to right, three materials.
    let sphere = mesh_lod(renderer, &Mesh::sphere(48, 32), &Mesh::sphere(16, 10), 30.0);
    let plinth = renderer.add_mesh(&Mesh::beveled_box(Vec3::new(11.0, 1.2, 5.0), 0.08));
    let gallery = gallery_spot();
    let gy = gallery.y;
    world.spawn((Transform::from_translation(Vec3::new(gallery.x, gy + 0.2, gallery.z)), MeshRenderer::new(plinth, stone_mat.with_roughness(0.6))));
    let rows = [Material::color(0.8, 0.1, 0.08), Material::color(1.0, 0.78, 0.34).with_metallic(1.0), Material::color(0.9, 0.9, 0.92).with_metallic(1.0)];
    for (r, mat) in rows.iter().enumerate() {
        for i in 0..6 {
            let rough = 0.05 + i as f32 / 5.0 * 0.9;
            let p = Vec3::new(gallery.x - 4.2 + i as f32 * 1.68, gy + 1.3, gallery.z - 1.5 + r as f32 * 1.5);
            world.spawn((Transform::from_translation(p).with_uniform_scale(1.2), MeshRenderer::new(sphere, mat.with_roughness(rough))));
        }
    }

    // A golden ring floating over a stone base by the water.
    let torus = {
        let mut s = Sculpt::new();
        s.add(Shape::torus(1.6, 0.22), Vec4::ONE);
        renderer.add_mesh(&s.mesh(0.04))
    };
    let monolith = {
        let mut s = Sculpt::new();
        s.add(Shape::rounded_box(Vec3::new(1.4, 5.0, 0.9), 0.25), srgb(0.2, 0.2, 0.22)).at(Vec3::new(0.0, 2.5, 0.0)).noise(0.04, 1.5);
        s.subtract(Shape::rounded_box(Vec3::new(2.0, 0.08, 2.0), 0.0)).at(Vec3::new(0.0, 3.6, 0.0)).blend(0.02);
        renderer.add_mesh(&s.mesh(0.05))
    };
    let mono_at = Vec3::new(4.0, 0.0, 12.0);
    world.spawn((Transform::from_translation(ground(mono_at.x, mono_at.z)), MeshRenderer::new(monolith, Material::color(1.0, 1.0, 1.0).with_roughness(0.35).with_detail(Detail::Hammered, 0.3, 2.0))));
    world.spawn((
        Transform::from_translation(ground(mono_at.x, mono_at.z) + Vec3::Y * 3.6).with_rotation(Quat::from_rotation_x(1.2)),
        MeshRenderer::new(torus, Material::color(1.0, 0.75, 0.3).with_metallic(1.0).with_roughness(0.18)),
    ));

    // Pines, broadleaf trees and boulders.
    let needles = renderer.add_texture(&needle_texture(), FOLIAGE_TEX as u32, FOLIAGE_TEX as u32);
    let leaves = renderer.add_texture(&leaf_texture(), FOLIAGE_TEX as u32, FOLIAGE_TEX as u32);
    let grass_tex = renderer.add_texture(&grass_texture(), FOLIAGE_TEX as u32, FOLIAGE_TEX as u32);
    let foliage = |tex: Option<TextureHandle>, translucency: f32, wind: f32| {
        let mut m = Material::color(1.0, 1.0, 1.0).with_roughness(0.8).with_translucency(translucency).with_wind(wind);
        if let Some(t) = tex {
            m = m.with_texture(t).with_cutout(0.5);
        }
        m
    };
    let pines: Vec<(MeshHandle, MeshHandle)> = (0..4)
        .map(|i| {
            let levels: Vec<(Mesh, Mesh)> = (0..3).map(|l| pine(i + 1, l)).collect();
            (lod_chain(renderer, &[&levels[0].0, &levels[1].0, &levels[2].0], &[30.0, 70.0]), lod_chain(renderer, &[&levels[0].1, &levels[1].1, &levels[2].1], &[45.0, 90.0]))
        })
        .collect();
    let leafy: Vec<(MeshHandle, MeshHandle)> = (0..4)
        .map(|i| {
            let levels: Vec<(Mesh, Mesh)> = (0..3).map(|l| broadleaf(i + 7, l)).collect();
            (lod_chain(renderer, &[&levels[0].0, &levels[1].0, &levels[2].0], &[30.0, 70.0]), lod_chain(renderer, &[&levels[0].1, &levels[1].1, &levels[2].1], &[45.0, 90.0]))
        })
        .collect();
    let pebbles: Vec<MeshHandle> = (0..5).map(|i| renderer.add_mesh(&rock(i + 1, 0.3))).collect();
    let boulders: Vec<MeshHandle> = (0..5)
        .map(|i| {
            let full = renderer.add_mesh(&rock(i + 1, 0.085));
            renderer.set_lod(full, Some(pebbles[i as usize]), 30.0);
            full
        })
        .collect();
    let outcrops: Vec<MeshHandle> = (0..3).map(|i| sculpt_lod(renderer, &outcrop(i + 1), 0.1, 0.3, 50.0)).collect();
    let logs: Vec<MeshHandle> = (0..2).map(|i| sculpt_lod(renderer, &log(i + 1), 0.05, 0.15, 30.0)).collect();
    let stumps: Vec<MeshHandle> = (0..2).map(|i| sculpt_lod(renderer, &stump(i + 1), 0.035, 0.12, 25.0)).collect();
    let mut woods_spots = Vec::new();
    let bark = textured(bark_tex, 1.1, 0.035, 0.92);
    let mut placed = 0;
    for i in 0..4000u32 {
        if placed > 420 {
            break;
        }
        let x = (hash(i * 2) - 0.5) * 260.0;
        let z = (hash(i * 2 + 1) - 0.5) * 260.0;
        let y = height(x, z);
        let near_ruins = Vec2::new(x - ruin_center.x, z - ruin_center.z).length() < 12.0;
        let near_gallery = Vec2::new(x - gallery.x, z - gallery.z - 4.0).length() < 14.0;
        let near_mono = Vec2::new(x - mono_at.x, z - mono_at.z).length() < 5.0;
        if !(WATER_LEVEL + 1.0..=26.0).contains(&y) || near_ruins || near_gallery || near_mono {
            continue;
        }
        let slope = (height(x + 1.0, z) - height(x - 1.0, z)).abs() + (height(x, z + 1.0) - height(x, z - 1.0)).abs();
        if slope > 1.8 {
            // Rock breaks through on the steep slopes.
            if slope > 2.2 && hash(i + 777) < 0.35 {
                let rot = Quat::from_rotation_y(hash(i) * 6.3);
                let s = 0.8 + hash(i + 5) * 0.7;
                world.spawn((Transform::from_translation(Vec3::new(x, y - 1.9 * s, z)).with_rotation(rot).with_uniform_scale(s), MeshRenderer::new(outcrops[(i % 3) as usize], rock_mat)));
            }
            continue;
        }
        // Woods in clumps: thin out where a broad noise says meadow.
        let woods = fbm(Vec3::new(x, 0.0, z) * 0.03 + Vec3::splat(11.0)) * 0.5 + 0.5;
        if hash(i + 4242) > smooth(0.35, 0.6, woods) * 0.9 + 0.1 {
            continue;
        }
        placed += 1;
        woods_spots.push(Vec3::new(x, y, z));
        let s = 0.75 + hash(i + 999) * 0.6;
        let pick = hash(i + 31);
        let rot = Quat::from_rotation_y(hash(i) * 6.3);
        let at = Vec3::new(x, y - 0.1, z);
        if pick < 0.6 || y > 13.0 {
            let (trunk, boughs) = pines[(i % 4) as usize];
            let t = Transform::from_translation(at).with_rotation(rot).with_uniform_scale(s);
            world.spawn((t, MeshRenderer::new(trunk, bark.with_wind(0.03))));
            world.spawn((t, MeshRenderer::new(boughs, foliage(needles, 0.35, 0.03))));
        } else if pick < 0.88 {
            let (wood, crown) = leafy[(i % 4) as usize];
            let t = Transform::from_translation(at).with_rotation(rot).with_uniform_scale(s);
            world.spawn((t, MeshRenderer::new(wood, bark.with_wind(0.05))));
            world.spawn((t, MeshRenderer::new(crown, foliage(leaves, 0.8, 0.05))));
        } else if pick < 0.94 {
            let b = boulders[(i % 5) as usize];
            world.spawn((Transform::from_translation(Vec3::new(x, y - 0.35, z)).with_rotation(rot).with_uniform_scale(s * 1.1), MeshRenderer::new(b, rock_mat)));
        } else if pick < 0.97 {
            // Logs are built upright: lay them down along the slope.
            let lay = rot * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
            world.spawn((Transform::from_translation(Vec3::new(x, y + 0.12, z)).with_rotation(lay), MeshRenderer::new(logs[(i % 2) as usize], bark)));
        } else {
            world.spawn((Transform::from_translation(Vec3::new(x, y - 0.05, z)).with_rotation(rot), MeshRenderer::new(stumps[(i % 2) as usize], bark)));
        }
    }

    // Undergrowth in and around the woods: ferns and bushes.
    let fern_tex = renderer.add_texture(&fern_texture(), FOLIAGE_TEX as u32, FOLIAGE_TEX as u32);
    let ferns: Vec<MeshHandle> = (0..3).map(|i| renderer.add_mesh(&fern(i + 3))).collect();
    let bushes: Vec<(MeshHandle, MeshHandle)> = (0..3)
        .map(|i| {
            let (st, lv) = bush(i + 5, false);
            let (lst, llv) = bush(i + 5, true);
            (mesh_lod(renderer, &st, &lst, 30.0), mesh_lod(renderer, &lv, &llv, 40.0))
        })
        .collect();
    let fern_mat = foliage(fern_tex, 0.6, 0.4).with_roughness(0.9);
    for (j, spot) in woods_spots.iter().enumerate() {
        for c in 0..3u32 {
            let k = j as u32 * 17 + c * 5 + 9000;
            let off = Vec2::new(hash(k) - 0.5, hash(k + 1) - 0.5) * 7.0;
            let (x, z) = (spot.x + off.x, spot.z + off.y);
            let y = height(x, z);
            if y < WATER_LEVEL + 0.8 || Vec2::new(x - ruin_center.x, z - ruin_center.z).length() < 11.0 {
                continue;
            }
            let rot = Quat::from_rotation_y(hash(k + 2) * 6.3);
            let sc = 0.7 + hash(k + 3) * 0.6;
            let t = Transform::from_translation(Vec3::new(x, y - 0.05, z)).with_rotation(rot).with_uniform_scale(sc);
            if hash(k + 4) < 0.7 {
                world.spawn((t, MeshRenderer::new(ferns[(k % 3) as usize], fern_mat).without_shadows().with_cull_distance(60.0)));
            } else {
                let (st, lv) = bushes[(k % 3) as usize];
                world.spawn((t, MeshRenderer::new(st, bark).with_cull_distance(110.0)));
                world.spawn((t, MeshRenderer::new(lv, foliage(leaves, 0.7, 0.15)).with_cull_distance(110.0)));
            }
        }
    }

    // A jetty out into the lake, where the shore faces the ruins.
    let deck = match plank_tex {
        Some(t) => Material::color(1.0, 1.0, 1.0).with_roughness(0.85).with_triplanar_texture(t, 2.0).with_texture_bump(0.006),
        None => Material::color(0.5, 0.42, 0.33).with_roughness(0.85),
    };
    let lake = Vec3::new(-4.0, 0.0, -14.0);
    if let Some(shore) = (0..120).map(|a| a as f32 / 120.0 * std::f32::consts::TAU + 2.2).find_map(|a| {
        // March out from the middle of the lake to the shore; take a gently
        // sloping one with deep enough water in front.
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let r = (4..60).map(|r| r as f32).find(|r| {
            let p = lake + dir * *r;
            height(p.x, p.z) > WATER_LEVEL + 0.3
        })?;
        let land = lake + dir * (r + 1.0);
        let deep = lake + dir * (r - 7.0);
        let back = lake + dir * (r + 5.0);
        (height(back.x, back.z) < WATER_LEVEL + 2.5 && height(deep.x, deep.z) < WATER_LEVEL - 0.5).then_some((land, dir))
    }) {
        let (land, dir) = shore;
        let jetty_mesh = renderer.add_mesh(&jetty(8.0));
        let yaw = Quat::from_rotation_arc(Vec3::Z, -dir);
        world.spawn((Transform::from_translation(Vec3::new(land.x, WATER_LEVEL - 0.15, land.z) - dir * 0.5).with_rotation(yaw), MeshRenderer::new(jetty_mesh, deck)));
    }

    // Pebbles and stones along the shore.
    for i in 0..30000u32 {
        let x = (hash(i * 5 + 3) - 0.5) * 150.0;
        let z = (hash(i * 5 + 4) - 0.5) * 150.0;
        let y = height(x, z);
        if !(WATER_LEVEL - 0.3..WATER_LEVEL + 0.5).contains(&y) || hash(i + 61) < 0.88 {
            continue;
        }
        let rot = Quat::from_rotation_y(hash(i) * 6.3) * Quat::from_rotation_x(hash(i + 1) * 0.5) * Quat::from_rotation_z(hash(i + 2) * 0.5);
        let sc = 0.08 + hash(i + 3).powi(3) * 0.3;
        world.spawn((Transform::from_translation(Vec3::new(x, y - sc * 0.3, z)).with_rotation(rot).with_uniform_scale(sc), MeshRenderer::new(pebbles[(i % 5) as usize], rock_mat).without_shadows().with_cull_distance(45.0)));
    }

    // Meadows: grass tufts tinted like the ground they grow in, wild
    // flowers, and reeds along the shore.
    let tufts: Vec<MeshHandle> = (0..4).map(|i| renderer.add_mesh(&grass_tuft(i * 31 + 5, 0.9 + hash(i) * 0.3, 0.5 + hash(i + 9) * 0.25))).collect();
    let flowers: Vec<MeshHandle> = [srgb(0.95, 0.95, 0.9), srgb(0.6, 0.35, 0.85), srgb(0.95, 0.75, 0.15), srgb(0.85, 0.25, 0.3)]
        .iter()
        .enumerate()
        .map(|(i, c)| renderer.add_mesh(&flower_clump(i as u32 + 60, *c)))
        .collect();
    let reeds: Vec<MeshHandle> = (0..2).map(|i| renderer.add_mesh(&grass_clump(i + 80, 12, 1.6, srgb(0.2, 0.25, 0.1), srgb(0.62, 0.58, 0.34)))).collect();
    let plant = Material::color(1.0, 1.0, 1.0).with_roughness(1.0).with_translucency(0.5);
    let grass_mat = foliage(grass_tex, 0.4, 1.0).with_roughness(1.0);
    let (mut n_grass, mut n_reeds) = (0, 0);
    for i in 0..160000u32 {
        let x = (hash(i * 3 + 7) - 0.5) * 170.0;
        let z = (hash(i * 3 + 8) - 0.5) * 170.0;
        let y = height(x, z);
        let slope = (height(x + 0.5, z) - height(x - 0.5, z)).abs() + (height(x, z + 0.5) - height(x, z - 0.5)).abs();
        let rot = Quat::from_rotation_y(hash(i * 3 + 9) * 6.3);
        let scale = 0.75 + hash(i + 77) * 0.6;
        let near_gallery = Vec2::new(x - gallery.x, z - gallery.z).length() < 7.0;
        if (WATER_LEVEL - 0.25..WATER_LEVEL + 0.45).contains(&y) && slope < 0.9 && n_reeds < 900 && hash(i + 5) < 0.5 {
            n_reeds += 1;
            world.spawn((Transform::from_translation(Vec3::new(x, y - 0.05, z)).with_rotation(rot).with_uniform_scale(scale), MeshRenderer::new(reeds[(i % 2) as usize], plant.with_wind(0.5)).without_shadows().with_cull_distance(90.0)));
        } else if (WATER_LEVEL + 0.6..18.0).contains(&y) && !near_gallery && n_grass < 42000 {
            // Denser near the lake and ruins, where the camera usually is;
            // thinning out (not stopping) on steeper ground and up high.
            let d = Vec2::new(x + 4.0, z + 6.0).length();
            let keep = (1.5 - d / 70.0).clamp(0.3, 1.0) * smooth(1.0, 0.45, slope) * smooth(18.0, 13.0, y) * smooth(0.6, 1.1, y - WATER_LEVEL);
            // Only a little grass between the ruin's flagstones.
            let on_floor = Vec2::new(x - ruin_center.x, z - ruin_center.z).length() < 6.2;
            if hash(i + 11) > keep * if on_floor { 0.2 } else { 1.0 } {
                continue;
            }
            n_grass += 1;
            let t = Transform::from_translation(Vec3::new(x, y - 0.04, z)).with_rotation(rot).with_uniform_scale(scale);
            if hash(i + 19) < 0.05 {
                world.spawn((t, MeshRenderer::new(flowers[(i % 4) as usize], plant.with_wind(1.2)).without_shadows().with_cull_distance(45.0)));
            } else {
                // Tint toward the meadow underneath (the texture is already green).
                let ground = meadow_color(x, z) / srgb(0.27, 0.4, 0.14);
                let tint = (Vec4::ONE.lerp(ground, 0.8) * 0.72).with_w(1.0);
                let mut m = grass_mat;
                m.base_color = tint;
                world.spawn((t, MeshRenderer::new(tufts[(i % 4) as usize], m).without_shadows().with_cull_distance(75.0)));
            }
        }
    }

    // Lanterns along the shore, lit at dusk.
    let lantern_mesh = renderer.add_mesh(&lantern());
    let glass = renderer.add_mesh(&Mesh::sphere(16, 12));
    let mut lamps = Vec::new();
    for k in 0..9 {
        let a = -0.4 + k as f32 * 0.33;
        let mut p = Vec3::new(-4.0 + a.cos() * 27.0, 0.0, -14.0 + a.sin() * 27.0);
        p.y = height(p.x, p.z);
        if p.y < WATER_LEVEL + 0.3 {
            continue;
        }
        world.spawn((Transform::from_translation(p), MeshRenderer::new(lantern_mesh, Material::color(1.0, 1.0, 1.0).with_roughness(0.5).with_metallic(0.6))));
        let g = world.spawn((Transform::from_translation(p + Vec3::Y * 2.5).with_uniform_scale(0.3), MeshRenderer::new(glass, Material::color(1.0, 0.7, 0.35).with_emissive(0.0)).without_shadows()));
        let e = world.spawn((Transform::from_translation(p + Vec3::Y * 2.5), PointLight { color: Vec3::new(1.0, 0.62, 0.3), intensity: 0.0, range: 11.0 }));
        lamps.push(Lamp { entity: e, glass: g, phase: hash(k + 50) * 10.0 });
    }

    // Will-o'-wisps drifting over the water at night.
    let mut orbs = Vec::new();
    for k in 0..5u32 {
        let base = Vec3::new(-4.0 + (hash(k + 70) - 0.5) * 36.0, 1.4, -14.0 + (hash(k + 80) - 0.5) * 30.0);
        let e = world.spawn((
            Transform::from_translation(base).with_uniform_scale(0.18),
            MeshRenderer::new(glass, Material::color(0.5, 0.85, 1.0).with_emissive(0.0)).without_shadows(),
            PointLight { color: Vec3::new(0.4, 0.75, 1.0), intensity: 0.0, range: 8.0 },
        ));
        orbs.push(Orb { entity: e, base, phase: hash(k + 90) * 6.0 });
    }

    Scene { lamps, orbs, water }
}

/// How dark it is: 0 by day, 1 at night.
fn darkness(lighting: &Lighting) -> f32 {
    let sun_y = lighting.physical_sky.map_or(0.5, |p| p.sun.y);
    smooth(0.12, -0.1, sun_y)
}

fn animate(world: &mut World, scene: &Scene, t: f32, night: f32) {
    for l in &scene.lamps {
        let flicker = 0.9 + 0.06 * (t * 7.3 + l.phase).sin() + 0.04 * (t * 13.1 + l.phase * 2.0).sin();
        if let Ok(mut light) = world.get::<&mut PointLight>(l.entity) {
            light.intensity = 22.0 * night * flicker;
        }
        if let Ok(mut r) = world.get::<&mut MeshRenderer>(l.glass) {
            r.material.emissive = 0.2 + 5.0 * night * flicker;
        }
    }
    for o in &scene.orbs {
        let p = o.base + Vec3::new((t * 0.21 + o.phase).sin() * 4.0, (t * 0.9 + o.phase).sin() * 0.35, (t * 0.17 + o.phase * 1.3).cos() * 4.0);
        if let Ok(mut tr) = world.get::<&mut Transform>(o.entity) {
            tr.translation = p;
        }
        if let Ok(mut light) = world.get::<&mut PointLight>(o.entity) {
            light.intensity = 5.0 * night;
        }
        if let Ok(mut r) = world.get::<&mut MeshRenderer>(o.entity) {
            r.material.emissive = 8.0 * night;
            r.visible = night > 0.05;
        }
    }
}

#[derive(Clone, Copy)]
struct Effects {
    cascades: bool,
    physical_sky: bool,
    shafts: bool,
    dof: bool,
    ao: bool,
    bloom: bool,
    waves: bool,
    mist: bool,
    reflections: bool,
    clouds: bool,
    /// Performance mode: two shadow cascades, no ambient occlusion, water
    /// reflections or light shafts.
    fast: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Self { cascades: true, physical_sky: true, shafts: true, dof: false, ao: true, bloom: true, waves: true, mist: true, reflections: true, clouds: true, fast: false }
    }
}

fn apply(fx: &Effects, hours: f32, lighting: &mut Lighting, post: &mut PostSettings, world: &mut World, scene: &Scene) {
    let mut l = Lighting { shadow_extent: 110.0, ..Default::default() };
    l.set_time_of_day(hours);
    l.shadow_cascades = if !fx.cascades { 1 } else if fx.fast { 2 } else { 4 };
    if !fx.cascades {
        l.shadow_extent = 40.0;
    }
    let night = darkness(&l);
    if let Some(sky) = l.physical_sky.as_mut() {
        sky.clouds = if fx.clouds { 0.42 } else { 0.0 };
        sky.aerial = if fx.mist { 0.0016 } else { 0.0 };
    }
    if !fx.physical_sky {
        l.physical_sky = None;
    }
    if fx.mist {
        l.fog_density = 0.0022 + 0.003 * night;
        l.mist_density = 0.006 + 0.05 * night;
        l.mist_height = 1.6;
        l.mist_base = WATER_LEVEL;
        l.light_scatter = 0.022 * night;
    }
    *lighting = l;
    *post = PostSettings {
        bloom: if fx.bloom { 0.55 } else { 0.0 },
        bloom_threshold: 0.78,
        bloom_radius: 0.02,
        ao: if fx.ao && !fx.fast { 0.75 } else { 0.0 },
        ao_radius: 0.8,
        ao_distance: 60.0,
        sun_shafts: if fx.shafts && !fx.fast { 1.0 } else { 0.0 },
        reflections: if fx.reflections && !fx.fast { 0.9 } else { 0.0 },
        dof: if fx.dof { 0.007 } else { 0.0 },
        dof_focus: 0.0,
        dof_range: 14.0,
        vignette: 0.22,
        contrast: 1.05,
        saturation: 1.05,
        ..Default::default()
    };
    if let Ok(mut r) = world.get::<&mut MeshRenderer>(scene.water) {
        r.material.detail_strength = if fx.waves { 1.0 } else { 0.0 };
    }
}

/// Camera presets: (position, look-at).
const VIEWS: [(Vec3, Vec3); 4] = [
    (Vec3::new(52.0, 15.0, -30.0), Vec3::new(-20.0, 3.0, -2.0)),
    (Vec3::new(14.0, 6.5, 20.0), Vec3::new(25.0, 4.5, 0.0)),
    (Vec3::new(-20.0, 3.4, 22.5), Vec3::new(-20.0, 2.2, 13.5)),
    (Vec3::new(-14.0, 3.0, 8.0), Vec3::new(4.0, 2.0, -26.0)),
];

fn view_at(i: usize) -> (Vec3, Vec3) {
    if i == 2 {
        // In front of the material gallery.
        let g = gallery_spot();
        return (g + Vec3::new(0.5, 2.4, 8.5), g + Vec3::new(0.0, 1.1, 0.0));
    }
    VIEWS[i]
}

/// A slow loop around the lake for the camera tour.
fn tour(t: f32) -> (Vec3, Vec3) {
    let a = t * 0.035;
    let pos = Vec3::new(-4.0 + a.cos() * 46.0, 0.0, -10.0 + a.sin() * 40.0);
    let pos = Vec3::new(pos.x, height(pos.x, pos.z).max(WATER_LEVEL) + 7.0 + (t * 0.05).sin() * 3.0, pos.z);
    let look = Vec3::new(-4.0 + (a + 0.9).cos() * 12.0, 3.0, -10.0 + (a + 0.9).sin() * 10.0);
    (pos, look)
}

struct Demo {
    scene: Option<Scene>,
    fly: FlyCamera,
    fx: Effects,
    hours: f32,
    paused: bool,
    touring: bool,
    tour_time: f32,
    show_panel: bool,
    fps: f32,
}

impl Game for Demo {
    fn init(&mut self, ctx: &mut Context) {
        self.scene = Some(build(&mut ctx.renderer, &mut ctx.world));
        ctx.camera.far = 900.0;
        ctx.camera.fov_y = 55f32.to_radians();
    }

    fn update(&mut self, ctx: &mut Context) {
        let dt = ctx.time.delta();
        if ctx.input.key_pressed(KeyCode::Escape) {
            ctx.exit();
        }
        let input = &ctx.input;
        if input.key_pressed(KeyCode::KeyT) {
            self.paused = !self.paused;
        }
        if input.key_pressed(KeyCode::KeyC) {
            self.touring = !self.touring;
        }
        if input.key_pressed(KeyCode::KeyH) {
            self.show_panel = !self.show_panel;
        }
        let toggles: [(KeyCode, &mut bool); 11] = [
            (KeyCode::KeyL, &mut self.fx.fast),
            (KeyCode::Digit1, &mut self.fx.cascades),
            (KeyCode::Digit2, &mut self.fx.physical_sky),
            (KeyCode::Digit3, &mut self.fx.shafts),
            (KeyCode::Digit4, &mut self.fx.dof),
            (KeyCode::Digit5, &mut self.fx.ao),
            (KeyCode::Digit6, &mut self.fx.bloom),
            (KeyCode::Digit7, &mut self.fx.waves),
            (KeyCode::Digit8, &mut self.fx.mist),
            (KeyCode::Digit9, &mut self.fx.reflections),
            (KeyCode::Digit0, &mut self.fx.clouds),
        ];
        for (key, flag) in toggles {
            if input.key_pressed(key) {
                *flag = !*flag;
            }
        }
        let scrub = (input.key_down(KeyCode::BracketRight) as i32 - input.key_down(KeyCode::BracketLeft) as i32) as f32;
        self.hours = (self.hours + scrub * dt * 3.0 + if self.paused { 0.0 } else { dt * 0.12 }).rem_euclid(24.0);

        // Any look or move takes over from the tour.
        let moving = input.mouse_down(MouseButton::Right) || [KeyCode::KeyW, KeyCode::KeyA, KeyCode::KeyS, KeyCode::KeyD].iter().any(|k| input.key_down(*k));
        if moving {
            self.touring = false;
        }
        if self.touring {
            self.tour_time += dt;
            let (pos, look) = tour(self.tour_time);
            ctx.camera.position = pos;
            ctx.camera.look_at(look);
        } else {
            let looking = self.fly.update(&mut ctx.camera, &ctx.input, dt);
            ctx.set_cursor_grabbed(looking);
        }

        let scene = self.scene.as_ref().unwrap();
        apply(&self.fx, self.hours, &mut ctx.lighting, &mut ctx.renderer.post, &mut ctx.world, scene);
        animate(&mut ctx.world, scene, ctx.time.elapsed(), darkness(&ctx.lighting));

        self.fps = self.fps * 0.95 + (1.0 / dt.max(1e-4)) * 0.05;
        if self.show_panel {
            draw_panel(&mut ctx.ui, self);
        }
    }
}

fn draw_panel(ui: &mut Ui, d: &Demo) {
    let (x, y) = (16.0, 16.0);
    ui.rect(x, y, 350.0, 328.0, [0.02, 0.03, 0.05, 0.62]);
    ui.rect(x, y, 3.0, 328.0, [1.0, 0.72, 0.35, 1.0]);
    let h = d.hours.floor();
    let m = ((d.hours - h) * 60.0).floor();
    ui.text_shadow(x + 14.0, y + 12.0, 16.0, [1.0, 0.92, 0.8, 1.0], "LAKESIDE RUINS");
    ui.text(x + 14.0, y + 36.0, 12.0, [0.75, 0.8, 0.9, 1.0], &format!("{:02}:{:02}{}   {:.0} fps", h as u32, m as u32, if d.paused { "  paused" } else { "" }, d.fps));
    let items = [
        ("1", "Cascaded shadows", d.fx.cascades),
        ("2", "Physical sky", d.fx.physical_sky),
        ("3", "Light shafts", d.fx.shafts),
        ("4", "Depth of field", d.fx.dof),
        ("5", "Ambient occlusion", d.fx.ao),
        ("6", "Bloom", d.fx.bloom),
        ("7", "Water waves", d.fx.waves),
        ("8", "Fog and mist", d.fx.mist),
        ("9", "Water reflections", d.fx.reflections),
        ("0", "Clouds", d.fx.clouds),
        ("L", "Performance mode", d.fx.fast),
    ];
    for (i, (key, name, on)) in items.iter().enumerate() {
        let ty = y + 62.0 + i as f32 * 20.0;
        let c = if *on { [0.55, 0.95, 0.6, 1.0] } else { [0.55, 0.55, 0.6, 1.0] };
        ui.text(x + 14.0, ty, 12.0, [1.0, 0.78, 0.45, 1.0], key);
        ui.text(x + 34.0, ty, 12.0, [0.9, 0.9, 0.92, 1.0], name);
        ui.text(x + 290.0, ty, 12.0, c, if *on { "ON" } else { "off" });
    }
    let help = if d.touring { "C: fly yourself  [ ]: time  T: pause" } else { "RMB look, WASD fly  C: tour  [ ]: time" };
    ui.text(x + 14.0, y + 292.0, 10.0, [0.6, 0.65, 0.75, 1.0], help);
    ui.text(x + 14.0, y + 308.0, 10.0, [0.6, 0.65, 0.75, 1.0], "H: hide panel   F11: fullscreen   Esc: quit");
}

fn config() -> RendererConfig {
    RendererConfig { shadow_cascades: 4, shadow_map_size: 2048, texture_size: 1024, max_textures: 16, ..Default::default() }
}

fn screenshot(args: &[String]) -> anyhow::Result<()> {
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let out = arg("--shot").unwrap_or_else(|| "graphics.png".into());
    let hours: f32 = arg("--time").and_then(|s| s.parse().ok()).unwrap_or(17.6);
    let view: usize = arg("--view").and_then(|s| s.parse().ok()).unwrap_or(0).min(VIEWS.len() - 1);
    let (w, h) = arg("--size").and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).unwrap_or((1600u32, 900u32));
    let mut fx = Effects { dof: args.iter().any(|a| a == "--dof"), fast: args.iter().any(|a| a == "--fast"), ..Default::default() };
    // --off 39: switch effects off by their key number.
    for c in arg("--off").unwrap_or_default().chars() {
        let flag = match c {
            '1' => &mut fx.cascades,
            '2' => &mut fx.physical_sky,
            '3' => &mut fx.shafts,
            '4' => &mut fx.dof,
            '5' => &mut fx.ao,
            '6' => &mut fx.bloom,
            '7' => &mut fx.waves,
            '8' => &mut fx.mist,
            '9' => &mut fx.reflections,
            '0' => &mut fx.clouds,
            _ => continue,
        };
        *flag = false;
    }

    let mut renderer = Renderer::new_headless_with_config(w, h, config())?;
    let mut world = World::new();
    let scene = build(&mut renderer, &mut world);
    let mut lighting = Lighting::default();
    let mut post = PostSettings::default();
    apply(&fx, hours, &mut lighting, &mut post, &mut world, &scene);
    renderer.post = post;
    animate(&mut world, &scene, 3.0, darkness(&lighting));
    let mut camera = Camera { far: 900.0, fov_y: 55f32.to_radians(), ..Default::default() };
    let (mut pos, mut look) = view_at(view);
    // --cam x,y,z,tx,ty,tz: any camera position and look-at point.
    if let Some(v) = arg("--cam").map(|c| c.split(',').filter_map(|n| n.parse::<f32>().ok()).collect::<Vec<_>>()) {
        if v.len() == 6 {
            (pos, look) = (Vec3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5]));
        }
    }
    camera.position = pos;
    camera.look_at(look);
    // --bench N: render N more frames and report the average frame time
    // (including reading the image back, so only good for comparisons).
    if let Some(n) = arg("--bench").and_then(|n| n.parse::<u32>().ok()) {
        renderer.render_to_image(&world, &camera, &lighting);
        let start = std::time::Instant::now();
        for _ in 0..n.max(1) {
            renderer.render_to_image(&world, &camera, &lighting);
        }
        println!("bench: {:.1} ms per frame over {n} frames", start.elapsed().as_secs_f64() * 1000.0 / n.max(1) as f64);
    }
    let start = std::time::Instant::now();
    let image = renderer.render_to_image(&world, &camera, &lighting);
    let s = renderer.stats();
    println!("{} instances ({} in shadows), {} draw calls, {} triangles in {:?}", s.instances, s.shadow_instances, s.draw_calls, s.triangles, start.elapsed());
    image.save(&out)?;
    println!("saved {out}");
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--shot") {
        return screenshot(&args);
    }
    let fullscreen = std::env::args().any(|a| a == "--fullscreen");
    let config = EngineConfig { title: "Rust Engine - Graphics".into(), width: 1600, height: 900, fullscreen, renderer: config(), ..Default::default() };
    rust_engine::run(
        config,
        Demo { scene: None, fly: FlyCamera { speed: 10.0, ..Default::default() }, fx: Effects { fast: std::env::args().any(|a| a == "--fast"), ..Default::default() }, hours: 16.8, paused: false, touring: true, tour_time: 0.0, show_panel: true, fps: 60.0 },
    )
}

// ---- Procedural props: branching trees, rocks, ruins, logs, ferns, a dock ----

/// `d` turned away from itself by `angle`, around a random perpendicular axis.
fn deflect(d: Vec3, angle: f32, seed: u32) -> Vec3 {
    let axis = Quat::from_axis_angle(d, hash(seed) * std::f32::consts::TAU) * d.any_orthonormal_vector();
    Quat::from_axis_angle(axis, angle) * d
}

/// One limb of a tree, in two slightly bent segments, forking into smaller
/// limbs until they get thin; the twigs that carry leaves (from, to, length)
/// go to `tips`.
#[allow(clippy::too_many_arguments)]
fn grow(s: &mut Sculpt, tips: &mut Vec<(Vec3, Vec3, f32)>, start: Vec3, dir: Vec3, len: f32, radius: f32, depth: u32, seed: u32, bark: Vec4) {
    let mid = start + dir * len * 0.5;
    // Limbs curve upward toward the light as they grow.
    let d2 = (deflect(dir, 0.22, seed) + Vec3::Y * 0.18).normalize();
    let end = mid + d2 * len * 0.5;
    let r_end = radius * 0.68;
    let r_mid = (radius + r_end) * 0.5;
    s.add(Shape::capsule(start, mid, radius, r_mid), bark).blend(radius * 0.5).noise(radius * 0.1, 3.0 / radius.max(0.1));
    s.add(Shape::capsule(mid, end, r_mid, r_end), bark).blend(radius * 0.3);
    if depth == 0 || r_end < 0.045 {
        tips.push((mid, end, len));
        return;
    }
    let kids = 2 + u32::from(hash(seed + 3) < 0.5);
    for c in 0..kids {
        let k = seed.wrapping_mul(7).wrapping_add(c * 13 + 1);
        let at = if c == 0 { end } else { mid.lerp(end, 0.25 + hash(k) * 0.75) };
        let spread = if c == 0 { 0.25 + hash(k + 1) * 0.3 } else { 0.6 + hash(k + 1) * 0.5 };
        let nd = (deflect(d2, spread, k + 2) + Vec3::Y * 0.2).normalize();
        let r = r_end * if c == 0 { 0.82 } else { 0.62 };
        grow(s, tips, at, nd, len * (0.6 + hash(k + 4) * 0.2), r, depth - 1, k.wrapping_mul(3).wrapping_add(5), bark);
    }
    // The odd leafy twig along the limb itself, so crowns aren't hollow.
    if depth <= 2 {
        tips.push((start, mid, len * 0.6));
    }
}

/// A broadleaf tree that branches like a real one: a flared trunk forks
/// into limbs, those into smaller limbs, with clusters of leaf cards at
/// every tip. Returns (wood, leaves).
fn broadleaf(seed: u32, lod: u32) -> (Mesh, Mesh) {
    let mut s = Sculpt::new();
    let bark = srgb(0.8, 0.82, 0.8);
    let h = 2.6 + hash(seed) * 1.6;
    // Root flare.
    for r in 0..5u32 {
        let a = (r as f32 + hash(seed * 3 + r) * 0.6) / 5.0 * std::f32::consts::TAU;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        s.add(Shape::capsule(Vec3::new(0.0, 0.7, 0.0), out * (0.8 + hash(seed + r) * 0.4) - Vec3::Y * 0.25, 0.2, 0.07), bark).blend(0.3).noise(0.02, 6.0);
    }
    let mut tips = Vec::new();
    let lean = deflect(Vec3::Y, 0.06 + hash(seed + 9) * 0.08, seed + 10);
    grow(&mut s, &mut tips, Vec3::new(0.0, -0.3, 0.0), lean, h, 0.36, 4, seed * 101 + 17, bark);
    let wood = s.mesh([0.08, 0.18, 0.35][lod.min(2) as usize]);

    let center = tips.iter().map(|t| t.1).sum::<Vec3>() / tips.len().max(1) as f32;
    let reach = tips.iter().map(|t| (t.1 - center).length()).fold(1.0, f32::max) + 1.0;
    let mut m = Mesh::default();
    let mut k = seed * 7919;
    for (from, to, len) in &tips {
        // Leaves all along the twig, thickest toward its end: crowns read as
        // layered sprays instead of separate balls.
        let size = (0.55 + len * 0.2).min(1.1);
        let cards = (20.0 + len * 8.0).min(36.0) as u32;
        let cards = cards / [1, 3, 8][lod.min(2) as usize];
        let grow_card = [1.0, 1.7, 2.6][lod.min(2) as usize];
        for _ in 0..cards {
            k += 5;
            let t = hash(k + 1).sqrt();
            let p = from.lerp(*to, 0.15 + 0.85 * t) + sphere_dir(k) * size * (0.25 + 0.75 * hash(k + 2).sqrt()) * (0.5 + 0.5 * t);
            let q = Quat::from_axis_angle(sphere_dir(k + 3), hash(k + 4) * std::f32::consts::TAU);
            let card_size = (0.4 + hash(k + 6) * 0.22) * grow_card;
            let out = p - center;
            let normal = out.normalize_or(Vec3::Y) + Vec3::Y * 0.45;
            let depth = (out.length() / reach).clamp(0.0, 1.0);
            let ao = (0.3 + 0.7 * smooth(0.15, 0.9, depth)) * (0.7 + 0.3 * smooth(-2.0, 1.5, out.y));
            let tint = 0.88 + hash(k + 8) * 0.24;
            let col = (Vec4::new(1.0, 1.0 - hash(k + 9) * 0.08, 0.95, 1.0) * ao * tint).with_w(1.0);
            card(&mut m, p, q * Vec3::X * card_size, q * Vec3::Y * card_size, normal, col, col);
        }
    }
    (wood, m)
}

/// A rock with flat fractured faces, bedding layers and moss on top,
/// meshed with voxels of `cell` meters (coarse ones for pebbles).
fn rock(seed: u32, cell: f32) -> Mesh {
    let mut s = Sculpt::new();
    let r = Vec3::new(1.2 + hash(seed) * 0.5, 0.7 + hash(seed + 1) * 0.4, 0.9 + hash(seed + 2) * 0.4);
    s.add(Shape::ellipsoid(r), Vec4::ONE).noise(0.12, 1.4);
    s.add(Shape::ellipsoid(r * 0.7), srgb(0.93, 0.93, 0.92)).at(Vec3::new(r.x * 0.5 * (hash(seed + 3) - 0.5), r.y * 0.35, r.z * 0.4)).blend(0.35).noise(0.1, 2.0);
    // Fracture planes: big boxes cutting flat faces off the sides and top.
    for f in 0..4u32 {
        let n = (sphere_dir(seed * 17 + f) * Vec3::new(1.0, 0.6, 1.0) + Vec3::Y * 0.3).normalize();
        // Cut 70-90% of the way out to the surface in that direction.
        let depth = (r * n).length() * (0.7 + hash(seed * 5 + f) * 0.2);
        let rot = Quat::from_rotation_arc(Vec3::Y, n);
        s.subtract(Shape::rounded_box(Vec3::new(6.0, 2.0, 6.0), 0.0)).at(n * (depth + 1.0)).rotated(rot).blend(0.06).noise(0.03, 3.0);
    }
    // Bedding: thin grooves along the layers, slightly tilted.
    let tilt = Quat::from_rotation_z(hash(seed + 7) * 0.4 - 0.2);
    let mut y = -r.y + 0.25;
    while y < r.y {
        s.subtract(Shape::rounded_box(Vec3::new(5.0, 0.035, 5.0), 0.0)).at(Vec3::new(0.0, y, 0.0)).rotated(tilt).blend(0.04).noise(0.03, 4.0);
        y += 0.22 + hash((y * 50.0) as u32 + seed) * 0.2;
    }
    s.paint(Shape::ellipsoid(Vec3::new(r.x * 1.2, r.y * 0.5, r.z * 1.2)), srgb(0.45, 0.58, 0.3)).at(Vec3::new(0.0, r.y * 0.95, 0.0)).blend(0.15).noise(0.25, 2.5);
    s.mesh(cell)
}

/// A rock outcrop: a few big fractured blocks leaning together.
fn outcrop(seed: u32) -> Sculpt {
    let mut s = Sculpt::new();
    for b in 0..6u32 {
        let k = seed * 31 + b * 7;
        let size = Vec3::new(0.7 + hash(k) * 0.9, 0.6 + hash(k + 1) * 0.9, 0.6 + hash(k + 2) * 0.8);
        let at = Vec3::new((hash(k + 3) - 0.5) * 2.6, size.y * 0.4, (hash(k + 4) - 0.5) * 2.2);
        let rot = Quat::from_rotation_y(hash(k + 5) * 6.0) * Quat::from_rotation_x((hash(k + 6) - 0.5) * 0.5);
        s.add(Shape::ellipsoid(size), Vec4::splat(0.9 + hash(k + 8) * 0.1).with_w(1.0)).at(at).rotated(rot).blend(0.45).noise(0.16, 1.3);
    }
    // Fracture faces through the whole group.
    for f in 0..5u32 {
        let n = (sphere_dir(seed * 19 + f) * Vec3::new(1.0, 0.5, 1.0) + Vec3::Y * 0.2).normalize();
        let rot = Quat::from_rotation_arc(Vec3::Y, n);
        s.subtract(Shape::rounded_box(Vec3::new(12.0, 4.0, 12.0), 0.0)).at(n * (1.6 + hash(seed * 3 + f) * 0.8 + 2.0) + Vec3::Y * 0.8).rotated(rot).blend(0.08).noise(0.05, 2.0);
    }
    s.paint(Shape::ellipsoid(Vec3::new(3.0, 0.9, 3.0)), srgb(0.48, 0.58, 0.32)).at(Vec3::new(0.0, 2.6, 0.0)).blend(0.3).noise(0.4, 1.5);
    s.paint(Shape::ellipsoid(Vec3::new(3.5, 0.6, 3.0)), srgb(0.5, 0.52, 0.36)).at(Vec3::new(0.0, -0.3, 0.0)).blend(0.3).noise(0.3, 2.0);
    s
}

/// A broken wall of dressed stone blocks in staggered courses; the top
/// crumbles away unevenly and a few blocks are missing or out of line.
fn ruined_wall(seed: u32, length: f32, height: f32) -> Sculpt {
    let mut s = Sculpt::new();
    let course = 0.42;
    let mut row = 0;
    let mut y = 0.0;
    while y < height {
        let mut x = -length * 0.5 - if row % 2 == 1 { 0.35 } else { 0.0 };
        while x < length * 0.5 {
            let k = seed * 1000 + row * 97 + ((x + 50.0) * 10.0) as u32;
            let w = 0.6 + hash(k) * 0.35;
            let cx = (x + w * 0.5).clamp(-length * 0.5 + w * 0.5, length * 0.5 - w * 0.5);
            // How high the wall still stands here.
            let f = (cx / length + 0.5).clamp(0.0, 1.0);
            let top = height * (0.35 + 0.65 * (1.0 - (f * 2.0 - 1.0 - (hash(seed) - 0.5)).abs()).powf(0.7)) + (hash(k + 1) - 0.5) * 0.5;
            let lost = y > 0.5 && hash(k + 2) < 0.06;
            if y + course <= top && !lost {
                let shade = 0.88 + hash(k + 3) * 0.14;
                let push = (hash(k + 4) - 0.5) * 0.08 * (y / height);
                let rot = Quat::from_rotation_y((hash(k + 5) - 0.5) * 0.06) * Quat::from_rotation_z((hash(k + 6) - 0.5) * 0.03);
                s.add(Shape::rounded_box(Vec3::new(w - 0.05, course - 0.05, 0.62 + hash(k + 7) * 0.06), 0.05), (stone() * shade).with_w(1.0))
                    .at(Vec3::new(cx, y + course * 0.5, push))
                    .rotated(rot)
                    .noise(0.018, 5.0);
            }
            x += w;
        }
        y += course;
        row += 1;
    }
    // A footing course, moss along the foot and grime under the top.
    s.add(Shape::rounded_box(Vec3::new(length + 0.3, 0.35, 0.85), 0.06), (stone() * 0.9).with_w(1.0)).at(Vec3::new(0.0, -0.1, 0.0)).noise(0.03, 3.0);
    s.paint(Shape::rounded_box(Vec3::new(length + 1.0, 0.9, 1.4), 0.3), srgb(0.42, 0.5, 0.3)).at(Vec3::new(0.0, -0.1, 0.0)).blend(0.25).noise(0.35, 2.0);
    s
}

/// A fallen column drum: fluted, chipped, with moss on its upper side.
fn fallen_drum(seed: u32) -> Mesh {
    let mut s = Sculpt::new();
    s.add(Shape::cylinder(1.1, 0.46, 0.45, 0.05), stone()).noise(0.02, 3.0);
    for k in 0..10 {
        let a = k as f32 / 10.0 * std::f32::consts::TAU;
        s.subtract(Shape::capsule(Vec3::new(0.0, -0.7, 0.0), Vec3::new(0.0, 0.7, 0.0), 0.06, 0.06)).at(Vec3::new(a.cos() * 0.47, 0.0, a.sin() * 0.47)).blend(0.03);
    }
    // A chunk broken off one rim.
    s.subtract(Shape::ellipsoid(Vec3::new(0.35, 0.3, 0.3))).at(Vec3::new(0.4, 0.55, 0.1 * (hash(seed) - 0.5))).noise(0.05, 3.0);
    s.paint(Shape::ellipsoid(Vec3::new(0.7, 0.7, 0.4)), srgb(0.45, 0.55, 0.3)).at(Vec3::new(0.0, 0.0, 0.5)).blend(0.2).noise(0.2, 3.0);
    s.mesh(0.045)
}

/// Flagstones for the ruin's floor: irregular slabs, some sunk or tilted,
/// with grass taking the gaps and missing patches. Positions are absolute
/// (the slabs follow the ground).
fn flagstones(center: Vec3, radius: f32) -> Mesh {
    let mut m = Mesh::default();
    let cell = 0.95;
    let n = (radius / cell) as i32 + 1;
    for j in -n..=n {
        for i in -n..=n {
            let k = ((i + 100) * 1000 + j + 100) as u32;
            let p = Vec2::new(i as f32 * cell + (hash(k) - 0.5) * 0.12 + if j % 2 == 0 { 0.0 } else { cell * 0.5 }, j as f32 * cell * 0.8);
            let d = p.length();
            let worn = fbm(Vec3::new(p.x, 0.0, p.y) * 0.25 + Vec3::splat(4.0)) * 0.5 + 0.5;
            if d > radius - 0.4 + (hash(k + 1) - 0.5) * 1.5 || hash(k + 2) < 0.12 || worn < 0.32 {
                continue;
            }
            let (x, z) = (center.x + p.x, center.z + p.y);
            let size = Vec3::new(cell - 0.08 - hash(k + 3) * 0.12, 0.16, cell * 0.8 - 0.08 - hash(k + 4) * 0.1);
            let slope_x = height(x + 0.4, z) - height(x - 0.4, z);
            let slope_z = height(x, z + 0.4) - height(x, z - 0.4);
            let rot = Quat::from_rotation_z(-slope_x * 1.2 + (hash(k + 5) - 0.5) * 0.06) * Quat::from_rotation_x(slope_z * 1.2 + (hash(k + 6) - 0.5) * 0.06) * Quat::from_rotation_y((hash(k + 7) - 0.5) * 0.08);
            let shade = 0.82 + hash(k + 8) * 0.18;
            let col = (stone() * shade).with_w(1.0);
            let y = height(x, z) - 0.02 - hash(k + 9) * 0.05;
            m.append(&Mesh::rounded_box(size, 0.04, 1), Mat4::from_rotation_translation(rot, Vec3::new(x, y, z)), col);
        }
    }
    m
}

/// A fallen log with broken ends, a branch stub and moss on top, built
/// upright (so the bark texture runs along it) and laid down at spawn.
fn log(seed: u32) -> Sculpt {
    let mut s = Sculpt::new();
    let bark = srgb(0.75, 0.75, 0.72);
    let len = 3.5 + hash(seed) * 2.5;
    s.add(Shape::capsule(Vec3::new(0.0, -len * 0.5, 0.0), Vec3::new(0.0, len * 0.5, 0.0), 0.34, 0.27), bark).noise(0.025, 4.0);
    s.add(Shape::capsule(Vec3::new(0.0, len * 0.1, 0.0), Vec3::new(0.7, len * 0.1 + 0.6, 0.2), 0.1, 0.06), bark).blend(0.12);
    // Broken ends, showing paler wood.
    let wood = srgb(0.95, 0.8, 0.6);
    s.subtract(Shape::rounded_box(Vec3::new(2.0, 1.0, 2.0), 0.0)).at(Vec3::new(0.0, len * 0.5 + 0.3, 0.0)).rotated(Quat::from_rotation_x(0.5)).noise(0.08, 4.0).color(wood);
    s.subtract(Shape::rounded_box(Vec3::new(2.0, 1.0, 2.0), 0.0)).at(Vec3::new(0.0, -len * 0.5 - 0.35, 0.0)).rotated(Quat::from_rotation_z(0.3)).noise(0.06, 5.0).color(wood);
    s.paint(Shape::capsule(Vec3::new(-0.3, -len * 0.4, 0.0), Vec3::new(-0.3, len * 0.3, 0.0), 0.3, 0.25), srgb(0.42, 0.55, 0.28)).blend(0.12).noise(0.15, 3.0);
    s
}

/// A sawn stump with its roots spreading into the ground.
fn stump(seed: u32) -> Sculpt {
    let mut s = Sculpt::new();
    let bark = srgb(0.78, 0.78, 0.75);
    let h = 0.5 + hash(seed) * 0.4;
    s.add(Shape::cylinder(h + 0.3, 0.42, 0.36, 0.04), bark).at(Vec3::new(0.0, (h - 0.3) * 0.5, 0.0)).noise(0.025, 5.0);
    for r in 0..5u32 {
        let a = (r as f32 + hash(seed + r) * 0.5) / 5.0 * std::f32::consts::TAU;
        s.add(Shape::capsule(Vec3::new(0.0, h * 0.4, 0.0), Vec3::new(a.cos(), -0.2, a.sin()) * 0.85, 0.16, 0.05), bark).blend(0.18).noise(0.02, 6.0);
    }
    // The cut face: pale wood, a little weathered.
    s.subtract(Shape::rounded_box(Vec3::new(2.0, 1.0, 2.0), 0.0)).at(Vec3::new(0.0, h + 0.5, 0.0)).rotated(Quat::from_rotation_x(0.12)).noise(0.01, 8.0).color(srgb(0.85, 0.72, 0.52));
    s
}

/// A fern frond (sRGB, transparent background): a stem up the card with
/// leaflets in pairs, shrinking toward the tip.
fn fern_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX as f32;
    let mut c = Canvas::new(FOLIAGE_TEX, Vec3::new(0.22, 0.38, 0.1));
    let stem = Vec3::new(0.25, 0.35, 0.12);
    let base = Vec2::new(n * 0.5, n * 0.99);
    let tip = Vec2::new(n * 0.5, n * 0.03);
    c.stroke(base, tip, 3.5, 1.0, stem, stem * 1.2);
    let pairs = 22;
    for i in 0..pairs {
        let f = i as f32 / pairs as f32;
        let at = base.lerp(tip, 0.06 + f * 0.92);
        let len = n * 0.42 * (1.0 - f).powf(0.8) * (0.9 + hash(i + 400) * 0.15) + 6.0;
        for sgn in [-1.0f32, 1.0] {
            let d = Vec2::new(sgn * 0.93, -0.36).normalize();
            let side = Vec2::new(-d.y, d.x);
            // Each leaflet is a row of small lobes along its own midrib.
            let lobes = (len / 7.0) as u32 + 2;
            for l in 0..lobes {
                let t = l as f32 / lobes as f32;
                let p = at + d * len * t;
                let size = (1.0 - t * 0.85) * n * 0.022 + 2.0;
                let g = Vec3::new(0.24, 0.42, 0.1) * (0.85 + 0.3 * hash(i * 31 + l + (sgn > 0.0) as u32 * 7)) * (0.9 + 0.2 * f);
                c.leaf(p, (d * 0.3 + side * 1.0).normalize(), size * 1.3, size, g);
                c.leaf(p, (d * 0.3 - side * 1.0).normalize(), size * 1.3, size, g * 0.9);
            }
            c.stroke(at, at + d * len, 1.4, 0.5, stem, stem);
        }
    }
    c.bytes()
}

/// A fern: fronds arching out from the middle, two cards each (one for the
/// rising part and one for the drooping end).
fn fern(seed: u32) -> Mesh {
    let mut m = Mesh::default();
    let fronds = 7 + (hash(seed) * 4.0) as u32;
    for f in 0..fronds {
        let a = (f as f32 + hash(seed * 3 + f) * 0.6) / fronds as f32 * std::f32::consts::TAU;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let side = Vec3::new(-a.sin(), 0.0, a.cos());
        let len = 0.8 + hash(seed * 7 + f) * 0.5;
        let rise = 0.55 + hash(seed * 11 + f) * 0.35;
        let i = m.vertices.len() as u32;
        // A curved strip: the frond rises, then arches over.
        let segs = 4;
        for s in 0..=segs {
            let t = s as f32 / segs as f32;
            let p = out * len * t + Vec3::Y * len * rise * (t * 2.0 - t * t * 1.5);
            let w = 0.28 * len * (1.0 - t * 0.6);
            let n = (Vec3::Y * 1.5 + out * (t - 0.3)).normalize();
            let ao = 0.55 + 0.45 * t;
            let col = Vec4::new(ao, ao, ao, 1.0);
            // The texture's stem runs bottom (v = 1) to top (v = 0).
            m.vertices.push(Vertex::new(p - side * w, n, Vec2::new(0.0, 1.0 - t)).with_color(col));
            m.vertices.push(Vertex::new(p + side * w, n, Vec2::new(1.0, 1.0 - t)).with_color(col));
        }
        for s in 0..segs {
            let b = i + s * 2;
            m.indices.extend_from_slice(&[b, b + 2, b + 1, b + 1, b + 2, b + 3]);
            m.indices.extend_from_slice(&[b, b + 1, b + 2, b + 1, b + 3, b + 2]);
        }
    }
    m
}

/// A low bush: leaf cards in a squat dome around a few stems. Returns
/// (stems, leaves).
fn bush(seed: u32, lod: bool) -> (Mesh, Mesh) {
    let mut s = Sculpt::new();
    let bark = srgb(0.7, 0.7, 0.68);
    let mut ends = Vec::new();
    for b in 0..4u32 {
        let d = (deflect(Vec3::Y, 0.5 + hash(seed + b) * 0.4, seed * 13 + b)).normalize();
        let e = d * (0.8 + hash(seed * 5 + b) * 0.4);
        s.add(Shape::capsule(Vec3::new(0.0, -0.1, 0.0), e, 0.07, 0.04), bark).blend(0.05);
        ends.push(e);
    }
    let stems = s.mesh(if lod { 0.1 } else { 0.035 });
    let r = Vec3::new(1.1 + hash(seed) * 0.4, 0.8 + hash(seed + 1) * 0.3, 1.0 + hash(seed + 2) * 0.4);
    let center = Vec3::Y * r.y * 0.65;
    let mut m = Mesh::default();
    let step = if lod { 3 } else { 1 };
    for c in (0..90u32).step_by(step) {
        let k = seed * 3331 + c * 5;
        let dir = sphere_dir(k);
        let dir = Vec3::new(dir.x, dir.y.abs() * 0.8 + 0.1, dir.z);
        let p = center + dir * r * (0.45 + 0.6 * hash(k + 2).sqrt()) - Vec3::Y * 0.15;
        let q = Quat::from_axis_angle(sphere_dir(k + 3), hash(k + 4) * std::f32::consts::TAU);
        let size = (0.42 + hash(k + 6) * 0.2) * if lod { 1.6 } else { 1.0 };
        let out = p - center;
        let ao = (0.35 + 0.65 * smooth(0.2, 1.0, out.length() / r.max_element())) * (0.7 + 0.3 * smooth(-0.6, 0.8, out.y));
        let col = (Vec4::ONE * ao * (0.9 + hash(k + 8) * 0.2)).with_w(1.0);
        card(&mut m, p, q * Vec3::X * size, q * Vec3::Y * size, out.normalize_or(Vec3::Y) + Vec3::Y * 0.5, col, col);
    }
    (stems, m)
}

/// Weathered planks: grey-brown wood grain with knots, along u.
fn plank_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        // Eight boards across the texture, each its own shade.
        let board = (v * 8.0).floor();
        let fv = v * 8.0 - board;
        let id = board as u32;
        let warp = (pfbm(u, v, 3, 8, 3, 41) - 0.5) * 0.4;
        let grain = pnoise(u, fv + warp * 0.1 + id as f32 * 0.37, 4, 1, 42 + id);
        let rings = ((fv * 18.0 + warp * 6.0 + grain * 4.0) * std::f32::consts::PI).sin() * 0.5 + 0.5;
        let fibre = pnoise(u, v, 6, 512, 43);
        let base = Vec3::new(0.45, 0.38, 0.3).lerp(Vec3::new(0.55, 0.5, 0.44), hash(id + 7));
        let mut c = base * (0.85 + 0.2 * rings) * (0.9 + 0.15 * fibre);
        // Knots.
        let (f1, _, kid) = pworley(u, v, 5, 8, 44 + id);
        if hash(kid) < 0.18 {
            c *= 0.6 + 0.4 * smooth(0.04, 0.12, f1);
        }
        // Grey weathering and dark gaps between the boards.
        c = mix3(c, Vec3::splat(0.5), pfbm(u, v, 4, 4, 3, 45) * 0.6);
        c * (1.0 - (1.0 - smooth(0.0, 0.05, fv.min(1.0 - fv))) * 0.75)
    })
}

/// A small wooden jetty along +z from the origin: posts, two stringers and
/// a deck of slightly uneven planks.
fn jetty(length: f32) -> Mesh {
    let mut m = Mesh::default();
    let wood = Vec4::ONE;
    let post = Mesh::cylinder(10);
    let mut z = 0.0;
    while z <= length {
        for x in [-0.95f32, 0.95] {
            m.append(&post, Mat4::from_scale_rotation_translation(Vec3::new(0.2, 3.0, 0.2), Quat::from_rotation_z((hash((z * 10.0) as u32 + (x > 0.0) as u32) - 0.5) * 0.05), Vec3::new(x, -0.6, z)), srgb(0.7, 0.68, 0.64));
        }
        z += 2.0;
    }
    for x in [-0.8f32, 0.8] {
        m.add_box(Vec3::new(x, 0.75, length * 0.5), Vec3::new(0.14, 0.2, length + 0.2), Quat::IDENTITY, srgb(0.75, 0.72, 0.68));
    }
    let mut z = 0.15;
    let mut k = 0u32;
    while z < length {
        k += 1;
        let w = 0.24 + hash(k) * 0.04;
        let rot = Quat::from_rotation_y((hash(k + 1) - 0.5) * 0.03) * Quat::from_rotation_z((hash(k + 2) - 0.5) * 0.02);
        let shade = 0.85 + hash(k + 3) * 0.2;
        m.append(&Mesh::rounded_box(Vec3::new(2.3 + (hash(k + 4) - 0.5) * 0.15, 0.06, w), 0.015, 1), Mat4::from_rotation_translation(rot, Vec3::new((hash(k + 5) - 0.5) * 0.06, 0.88, z)), (wood * shade).with_w(1.0));
        z += w + 0.025;
    }
    m
}
