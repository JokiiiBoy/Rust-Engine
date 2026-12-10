//! Procedural generation helpers shared by the `graphics` and `jungle`
//! examples: hashing and tileable noise, a small painter for foliage
//! textures, generic material textures, and LOD upload helpers.
#![allow(dead_code)]

use rust_engine::prelude::*;

pub fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn hash(i: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// A tiny RGBA painter for procedural foliage textures: soft-edged strokes
/// and leaves composited over a transparent background. Transparent pixels
/// keep a foliage color, so mip maps don't darken the cut-out edges.
pub struct Canvas {
    pub n: usize,
    pub px: Vec<[f32; 4]>,
    /// Strokes crossing an edge continue on the other side (tileable).
    pub wrap: bool,
}

impl Canvas {
    pub fn new(n: usize, bleed: Vec3) -> Self {
        Self { n, px: vec![[bleed.x, bleed.y, bleed.z, 0.0]; n * n], wrap: false }
    }

    pub fn put(&mut self, x: i32, y: i32, cover: f32, color: Vec3) {
        let (x, y) = if self.wrap { (x.rem_euclid(self.n as i32), y.rem_euclid(self.n as i32)) } else { (x, y) };
        if x < 0 || y < 0 || x >= self.n as i32 || y >= self.n as i32 || cover <= 0.0 {
            return;
        }
        let p = &mut self.px[y as usize * self.n + x as usize];
        let c = if p[3] <= 0.0 { color } else { Vec3::new(p[0], p[1], p[2]).lerp(color, cover) };
        *p = [c.x, c.y, c.z, p[3] + cover * (1.0 - p[3])];
    }

    /// A tapering stroke from `a` (radius r0, color c0) to `b` (r1, c1).
    pub fn stroke(&mut self, a: Vec2, b: Vec2, r0: f32, r1: f32, c0: Vec3, c1: Vec3) {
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
    pub fn leaf(&mut self, base: Vec2, dir: Vec2, len: f32, width: f32, color: Vec3) {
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

    pub fn bytes(&self) -> Vec<u8> {
        self.px
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], p[3]].map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
            .collect()
    }
}

pub const FOLIAGE_TEX: usize = 512;

/// A flat card both ways round: `right` runs along the texture's u (left to
/// right), `up` against v (bottom to top). Colors at the left and right edge.
pub fn card(m: &mut Mesh, center: Vec3, right: Vec3, up: Vec3, normal: Vec3, left_color: Vec4, right_color: Vec4) {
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
pub fn sphere_dir(seed: u32) -> Vec3 {
    let z = hash(seed) * 2.0 - 1.0;
    let a = hash(seed + 1) * std::f32::consts::TAU;
    let r = (1.0 - z * z).max(0.0).sqrt();
    Vec3::new(r * a.cos(), z, r * a.sin())
}

/// Size of the ground, rock, stone and bark textures.
pub const MAT_TEX: usize = 1024;

/// A lattice value that repeats every (px, py) cells.
pub fn lattice(ix: i32, iy: i32, px: i32, py: i32, seed: u32) -> f32 {
    let (x, y) = (ix.rem_euclid(px) as u32, iy.rem_euclid(py) as u32);
    hash(x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791))
}

/// Smooth value noise over (u, v) in 0..1, repeating, with (px, py) cells.
pub fn pnoise(u: f32, v: f32, px: i32, py: i32, seed: u32) -> f32 {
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
pub fn pfbm(u: f32, v: f32, px: i32, py: i32, octaves: u32, seed: u32) -> f32 {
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
pub fn pworley(u: f32, v: f32, px: i32, py: i32, seed: u32) -> (f32, f32, u32) {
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
pub fn paint(n: usize, f: impl Fn(f32, f32) -> Vec3 + Sync) -> Vec<u8> {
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

pub fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a.lerp(b, t.clamp(0.0, 1.0))
}

/// Weathered rock: mottled grey-brown, a web of dark cracks, lichen.
pub fn rock_texture() -> Vec<u8> {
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
pub fn stone_texture() -> Vec<u8> {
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
pub fn bark_texture() -> Vec<u8> {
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

/// Upload a sculpt as a fine mesh, with a coarse one drawn beyond `far` meters.
pub fn sculpt_lod(renderer: &mut Renderer, s: &Sculpt, fine: f32, coarse: f32, far: f32) -> MeshHandle {
    let full = renderer.add_mesh(&s.mesh(fine));
    let low = renderer.add_mesh(&s.mesh(coarse));
    renderer.set_lod(full, Some(low), far);
    full
}

/// Upload a chain of ever simpler meshes, switching at each distance.
pub fn lod_chain(renderer: &mut Renderer, meshes: &[&Mesh], distances: &[f32]) -> MeshHandle {
    let handles: Vec<MeshHandle> = meshes.iter().map(|m| renderer.add_mesh(m)).collect();
    for (k, d) in distances.iter().enumerate() {
        renderer.set_lod(handles[k], Some(handles[k + 1]), *d);
    }
    handles[0]
}

/// Upload a mesh with a simpler stand-in beyond `far` meters.
pub fn mesh_lod(renderer: &mut Renderer, full: &Mesh, low: &Mesh, far: f32) -> MeshHandle {
    let a = renderer.add_mesh(full);
    let b = renderer.add_mesh(low);
    renderer.set_lod(a, Some(b), far);
    a
}

/// `d` turned away from itself by `angle`, around a random perpendicular axis.
pub fn deflect(d: Vec3, angle: f32, seed: u32) -> Vec3 {
    let axis = Quat::from_axis_angle(d, hash(seed) * std::f32::consts::TAU) * d.any_orthonormal_vector();
    Quat::from_axis_angle(axis, angle) * d
}

/// A fern frond (sRGB, transparent background): a stem up the card with
/// leaflets in pairs, shrinking toward the tip.
pub fn fern_texture() -> Vec<u8> {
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
