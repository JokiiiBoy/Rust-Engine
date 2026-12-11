//! A jungle valley with an overgrown stepped temple: a river through
//! rainforest, buttressed giant trees hung with lianas, palms, tree ferns
//! and elephant ears, and a pyramid of weathered stone blocks swallowed by
//! roots, vines and moss. Everything is generated in code.
//!
//! Run: `cargo run --release --example jungle` (`--fast` for performance
//! mode). Screenshots: `--shot out.png [--view 0-3] [--time 8.5] [--size WxH]`.

use rust_engine::prelude::*;
use rust_engine::sdf::fbm;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

#[path = "common/procgen.rs"]
mod procgen;
use procgen::*;

// ---- The valley ----

const WATER_LEVEL: f32 = 0.0;
/// Size of the terrain (and the water's depth map), centered on the origin.
const TERRAIN_SIZE: f32 = 300.0;
const TERRAIN_TILES: u32 = 10;
/// Center of the temple's base.
const TEMPLE: Vec3 = Vec3::new(0.0, 3.0, 8.0);
/// Height of the plaza the temple stands on.
const PLAZA: f32 = 3.0;

/// Distance from the middle of the clearing, which runs from the temple
/// down toward the river.
fn clearing_dist(x: f32, z: f32) -> f32 {
    Vec2::new(x - TEMPLE.x, (z - TEMPLE.z + 9.0) * 0.85).length()
}

/// The river's center line (z for a given x).
fn river_z(x: f32) -> f32 {
    -34.0 + 9.0 * (x * 0.021).sin() + 5.0 * (x * 0.047 + 1.3).sin()
}

/// The river's half width: wider into a pool below the temple.
fn river_width(x: f32) -> f32 {
    4.5 + 7.0 * (-((x - 6.0) / 22.0).powi(2)).exp() + 1.5 * fbm(Vec3::new(x * 0.05, 0.0, 3.0))
}

fn height(x: f32, z: f32) -> f32 {
    let p = Vec3::new(x, 0.0, z);
    let hills = fbm(p * 0.016) * 8.0 + fbm(p * 0.06 + Vec3::splat(4.0)) * 1.6;
    // Steep jungle mountains around the valley, ridged by erosion.
    let edge_t = smooth(70.0, 135.0, Vec2::new(x * 0.9, z).length());
    let ridges = (1.0 - fbm(p * 0.04 + Vec3::splat(2.0)).abs()).powi(3) * 9.0;
    let mut h = 3.5 + hills + edge_t * (34.0 * (0.65 + 0.35 * fbm(p * 0.025)) + ridges);
    // The plaza: leveled ground around the temple.
    let plaza = 1.0 - smooth(30.0, 46.0, clearing_dist(x, z));
    h = h + (PLAZA - h) * plaza;
    // The river valley, cut into everything.
    let d = (z - river_z(x)).abs();
    let w = river_width(x);
    let bank = smooth(w * 0.55, w + 7.0, d);
    let bed = -1.7 + fbm(p * 0.1) * 0.4 + smooth(0.0, w, d) * 1.2;
    h = bed + (h - bed) * bank;
    // Small lumps and hollows.
    h + fbm(p * 0.22 + Vec3::splat(9.0)) * 0.3 + fbm(p * 0.7) * 0.07
}

/// One terrain tile, ground layers painted into its vertex colors.
fn terrain_tile(tx: u32, tz: u32, cells: u32, skirt: f32) -> Mesh {
    let size = TERRAIN_SIZE / TERRAIN_TILES as f32;
    let mut m = Mesh::heightfield_tile(-TERRAIN_SIZE * 0.5 + tx as f32 * size, -TERRAIN_SIZE * 0.5 + tz as f32 * size, size, cells, skirt, height);
    for v in &mut m.vertices {
        let p = Vec3::from(v.position);
        let steep = 1.0 - v.normal[1];
        // Layers: 0 mud along the river and worn paths, 0.5 leaf litter, 1 mossy rock.
        let mud = (1.0 - smooth(0.4, 1.6, p.y - WATER_LEVEL + fbm(p * 0.3) * 0.4)).max(path_mask(p.x, p.z));
        let rock = smooth(0.3, 0.5, steep + fbm(p * 0.2) * 0.08);
        let mut a = 0.5 * (1.0 - mud);
        a += (1.0 - a) * rock;
        // Patches of greener and drier litter; mossy near the water.
        let patch = fbm(p * 0.05 + Vec3::splat(5.0)) * 0.5 + 0.5;
        let fine = fbm(p * 0.4) * 0.5 + 0.5;
        let mut c = Vec4::ONE.lerp(Vec4::new(0.8, 1.05, 0.7, 1.0), smooth(0.45, 0.75, patch)) * (0.88 + fine * 0.2);
        let wet = 1.0 - smooth(0.0, 0.6, p.y - WATER_LEVEL);
        c = c.lerp(c * Vec4::new(0.55, 0.56, 0.58, 1.0), wet);
        v.color = [c.x, c.y, c.z, a.clamp(0.0, 1.0)];
    }
    m
}

/// The worn path from the river up to the temple stairs (1 on the path).
fn path_mask(x: f32, z: f32) -> f32 {
    let wander = fbm(Vec3::new(z * 0.05, 1.0, 0.0)) * 3.0;
    let across = (x - TEMPLE.x - wander).abs();
    let along = smooth(river_z(x) + 2.0, river_z(x) + 6.0, z) * (1.0 - smooth(TEMPLE.z - 21.0, TEMPLE.z - 17.0, z));
    (1.0 - smooth(1.4, 2.6, across + fbm(Vec3::new(x, 0.0, z) * 0.5) * 0.6)) * along * 0.85
}

/// Water depth below the surface across the terrain (red, 0..1 = 0..3 m,
/// stored as sRGB). The texture wraps: its first half covers 0..+150 m.
fn water_depth_texture(n: usize) -> Vec<u8> {
    let mut px = vec![0u8; n * n * 4];
    let to_world = |i: usize| {
        let u = (i as f32 + 0.5) / n as f32;
        if u < 0.5 { u * TERRAIN_SIZE } else { (u - 1.0) * TERRAIN_SIZE }
    };
    for y in 0..n {
        for x in 0..n {
            let d = ((WATER_LEVEL - height(to_world(x), to_world(y))) / 3.0).clamp(0.0, 1.0);
            let s = if d <= 0.0031308 { d * 12.92 } else { 1.055 * d.powf(1.0 / 2.4) - 0.055 };
            let v = (s * 255.0 + 0.5) as u8;
            px[(y * n + x) * 4..(y * n + x) * 4 + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    px
}

// ---- Ground and material textures ----

/// Wet riverbank mud: dark silt, puddle-dark patches, pebbles.
fn mud_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        let big = pfbm(u, v, 4, 4, 4, 41);
        let grain = pfbm(u, v, 90, 90, 2, 42);
        let mut c = mix3(Vec3::new(0.2, 0.15, 0.1), Vec3::new(0.34, 0.27, 0.19), big) * (0.8 + 0.4 * grain);
        // Darker, wetter hollows.
        c *= 1.0 - smooth(0.55, 0.75, pfbm(u, v, 7, 7, 3, 43)) * 0.35;
        // Pebbles.
        let (f1, _, id) = pworley(u, v, 34, 34, 44);
        if hash(id) < 0.3 {
            let r = 0.15 + hash(id + 1) * 0.2;
            let stone = 1.0 - smooth(r * 0.7, r, f1);
            c = mix3(c, Vec3::new(0.42, 0.4, 0.36) * (0.75 + 0.5 * hash(id + 2)) * (1.1 - f1 / r * 0.4), stone);
        }
        // Thin green algae film here and there.
        mix3(c, Vec3::new(0.2, 0.26, 0.1) * (0.8 + 0.4 * grain), smooth(0.6, 0.8, pfbm(u, v, 5, 5, 4, 45)) * 0.6)
    })
}

/// Rainforest floor: a carpet of fallen leaves in browns and ochres over
/// dark soil, with twigs and a few fresh green leaves and seedlings.
fn litter_texture() -> Vec<u8> {
    let n = MAT_TEX;
    let base = paint(n, |u, v| {
        let big = pfbm(u, v, 5, 5, 4, 51);
        mix3(Vec3::new(0.12, 0.09, 0.06), Vec3::new(0.22, 0.16, 0.1), big) * (0.85 + 0.3 * pfbm(u, v, 60, 60, 2, 52))
    });
    let mut c = Canvas::new(n, Vec3::ZERO);
    c.wrap = true;
    for (i, p) in c.px.iter_mut().enumerate() {
        *p = [base[i * 4] as f32 / 255.0, base[i * 4 + 1] as f32 / 255.0, base[i * 4 + 2] as f32 / 255.0, 1.0];
    }
    let nf = n as f32;
    let browns = [Vec3::new(0.42, 0.28, 0.15), Vec3::new(0.5, 0.36, 0.18), Vec3::new(0.33, 0.22, 0.13), Vec3::new(0.58, 0.44, 0.24), Vec3::new(0.27, 0.19, 0.12), Vec3::new(0.45, 0.34, 0.2)];
    // Twigs under the leaves.
    for b in 0..260u32 {
        let from = Vec2::new(hash(b * 5 + 1), hash(b * 5 + 2)) * nf;
        let a = hash(b * 5 + 3) * TAU;
        let len = 20.0 + hash(b + 5) * 60.0;
        c.stroke(from, from + Vec2::new(a.cos(), a.sin()) * len, 2.2, 1.0, Vec3::new(0.2, 0.14, 0.09), Vec3::new(0.3, 0.22, 0.14));
    }
    for k in 0..5200u32 {
        let at = Vec2::new(hash(k * 7 + 11), hash(k * 7 + 12)) * nf;
        let a = hash(k * 7 + 13) * TAU;
        let len = 14.0 + hash(k * 7 + 14) * 26.0;
        let fresh = hash(k * 7 + 15) < 0.07;
        let col = if fresh { Vec3::new(0.2, 0.32, 0.08) * (0.8 + 0.4 * hash(k + 3)) } else { browns[(hash(k * 7 + 16) * 5.99) as usize] * (0.75 + 0.45 * hash(k + 9)) };
        // Later leaves lie on top: shade the lower ones a little.
        let depth = 0.75 + 0.25 * k as f32 / 5200.0;
        c.leaf(at, Vec2::new(a.cos(), a.sin()), len, len * (0.38 + hash(k + 21) * 0.2), col * depth);
    }
    // Seedlings: tiny green sprigs.
    for s in 0..140u32 {
        let at = Vec2::new(hash(s * 3 + 901), hash(s * 3 + 902)) * nf;
        for l in 0..4u32 {
            let a = (l as f32 + hash(s + l)) / 4.0 * TAU;
            c.leaf(at, Vec2::new(a.cos(), a.sin()), 9.0, 5.0, Vec3::new(0.25, 0.42, 0.1) * (0.85 + 0.3 * hash(s * 9 + l)));
        }
    }
    c.bytes()
}

/// Rock under a thick cushion of moss, the stone showing at the cracks.
fn moss_rock_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        let warp = (pfbm(u, v, 4, 4, 4, 61) - 0.5) * 0.06;
        let (f1, f2, cell) = pworley(u + warp, v - warp, 6, 6, 62);
        let crack = 1.0 - smooth(0.0, 0.06, f2 - f1);
        let grain = pfbm(u, v, 48, 48, 3, 63);
        let rock = Vec3::new(0.34, 0.33, 0.3) * (0.85 + 0.3 * grain) * (0.9 + 0.2 * hash(cell));
        let fuzz = pfbm(u, v, 120, 120, 2, 64);
        let moss = mix3(Vec3::new(0.16, 0.24, 0.06), Vec3::new(0.3, 0.38, 0.1), pfbm(u, v, 8, 8, 3, 65)) * (0.75 + 0.5 * fuzz);
        let cover = smooth(0.32, 0.5, pfbm(u, v, 5, 5, 4, 66) + (1.0 - crack) * 0.1);
        mix3(rock, moss, cover) * (1.0 - crack * 0.65)
    })
}

/// Temple stone: grey volcanic limestone, pitted and stained black by
/// rain, with green algae and pale lichen.
fn temple_stone_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        let big = pfbm(u, v, 4, 4, 5, 71);
        let grain = pfbm(u, v, 70, 70, 2, 72);
        let mut c = mix3(Vec3::new(0.5, 0.49, 0.45), Vec3::new(0.68, 0.66, 0.6), big * 1.3 - 0.15) * (0.88 + 0.24 * grain);
        let pits = smooth(0.74, 0.86, pnoise(u, v, 150, 150, 73));
        c *= 1.0 - pits * 0.5;
        // Black rain streaks running down.
        let streak = pfbm(u, v, 30, 3, 4, 74);
        c *= 1.0 - smooth(0.48, 0.78, streak) * 0.45;
        // Green algae film and lichen rosettes.
        c = mix3(c, Vec3::new(0.3, 0.36, 0.22) * (0.8 + 0.4 * grain), smooth(0.5, 0.75, pfbm(u, v, 6, 6, 4, 75)) * 0.7);
        let (f1, _, id) = pworley(u, v, 11, 11, 76);
        let r = 0.1 + hash(id) * 0.2;
        if hash(id + 3) < 0.35 {
            let spot = 1.0 - smooth(r * 0.6, r, f1 + (pfbm(u, v, 24, 24, 3, 77) - 0.5) * 0.15);
            let col = if hash(id + 5) < 0.6 { Vec3::new(0.66, 0.66, 0.56) } else { Vec3::new(0.6, 0.52, 0.28) };
            c = mix3(c, col * (0.85 + 0.3 * grain), spot * 0.8);
        }
        let (g1, g2, _) = pworley(u, v, 4, 4, 78);
        c * (1.0 - (1.0 - smooth(0.0, 0.02, g2 - g1)) * 0.5)
    })
}

/// Rainforest bark: smooth pale grey with lichen blotches and lenticels.
fn jungle_bark_texture() -> Vec<u8> {
    paint(MAT_TEX, |u, v| {
        let warp = (pfbm(u, v, 3, 8, 3, 81) - 0.5) * 0.05;
        let fibre = pfbm(u + warp, v, 40, 4, 3, 82);
        let big = pfbm(u, v, 4, 4, 4, 83);
        let mut c = mix3(Vec3::new(0.4, 0.36, 0.3), Vec3::new(0.56, 0.52, 0.45), big) * (0.85 + 0.25 * fibre);
        // Lichen: white and green-grey blotches.
        let l1 = smooth(0.55, 0.62, pfbm(u, v, 8, 8, 4, 84));
        c = mix3(c, Vec3::new(0.72, 0.72, 0.66), l1 * 0.75);
        let l2 = smooth(0.58, 0.66, pfbm(u, v, 6, 6, 4, 85));
        c = mix3(c, Vec3::new(0.34, 0.42, 0.22), l2 * 0.8);
        // Lenticels: short horizontal dashes, in patches.
        let dash = smooth(0.82, 0.92, pnoise(u + warp * 2.0, v, 31, 150, 86)) * smooth(0.35, 0.6, pfbm(u, v, 5, 5, 3, 88));
        c *= 1.0 - dash * 0.3;
        // Vertical fissures.
        let (f1, f2, _) = pworley(u + warp * 3.0, v, 9, 2, 87);
        c * (1.0 - (1.0 - smooth(0.0, 0.035, f2 - f1)) * 0.3)
    })
}

// ---- Foliage textures (transparent backgrounds) ----

/// Scale a finished canvas's colors (to tune a whole texture's brightness).
fn lift(mut c: Canvas, k: Vec3) -> Vec<u8> {
    for p in &mut c.px {
        p[0] *= k.x;
        p[1] *= k.y;
        p[2] *= k.z;
    }
    c.bytes()
}

/// Rainforest canopy: sprays of big glossy leaves with drip tips.
fn canopy_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX as f32;
    let mut c = Canvas::new(FOLIAGE_TEX, Vec3::new(0.16, 0.3, 0.08));
    let twig = Vec3::new(0.3, 0.26, 0.17);
    // Glossy dark, mid, young bright and the odd old yellowing leaf.
    let greens = [Vec3::new(0.11, 0.26, 0.05), Vec3::new(0.16, 0.33, 0.07), Vec3::new(0.21, 0.38, 0.08), Vec3::new(0.32, 0.47, 0.12), Vec3::new(0.42, 0.42, 0.12)];
    let weights = [0.25, 0.3, 0.25, 0.14, 0.06];
    let pick = |h: f32| {
        let mut acc = 0.0;
        for (i, w) in weights.iter().enumerate() {
            acc += w;
            if h < acc {
                return greens[i];
            }
        }
        greens[0]
    };
    let mut k = 0u32;
    // Five twigs fanning up from the bottom, each with alternate leaves
    // spaced so they barely overlap: crowns show gaps and single leaves.
    for t in 0..5u32 {
        let a = -2.78 + t as f32 * 0.53 + (hash(t + 700) - 0.5) * 0.2;
        let start = Vec2::new(n * 0.5, n * 0.97);
        let end = (start + Vec2::new(a.cos(), a.sin()) * n * (0.5 + hash(t + 710) * 0.2)).clamp(Vec2::splat(n * 0.1), Vec2::splat(n * 0.9));
        c.stroke(start, end, 2.6, 1.0, twig, twig * 1.2);
        let dir = (end - start).normalize();
        for i in 1..=5 {
            let f = i as f32 / 5.0;
            let at = start.lerp(end, 0.15 + 0.85 * f);
            let sgn = if (i + t) % 2 == 0 { 1.0f32 } else { -1.0 };
            k += 1;
            let ang = sgn * (0.75 + hash(k + 30) * 0.35);
            let d = Vec2::new(dir.x * ang.cos() - dir.y * ang.sin(), dir.x * ang.sin() + dir.y * ang.cos());
            let len = n * (0.12 + hash(k) * 0.05) * (0.8 + 0.2 * f);
            // A short stalk, then the leaf.
            let stalk = at + d * n * 0.012;
            c.stroke(at, stalk, 1.2, 1.0, twig, twig);
            c.leaf(stalk, d, len, len * (0.36 + hash(k + 40) * 0.1), pick(hash(k + 7)) * (0.9 + 0.2 * hash(k + 8)));
        }
        k += 1;
        c.leaf(end, dir, n * 0.15, n * 0.055, pick(hash(k + 3)));
    }
    lift(c, Vec3::new(1.45, 1.4, 1.25))
}

/// A palm frond, base at the bottom: a rachis up the middle and long,
/// narrow leaflets drooping to both sides.
fn frond_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX as f32;
    let mut c = Canvas::new(FOLIAGE_TEX, Vec3::new(0.2, 0.32, 0.08));
    let stem = Vec3::new(0.42, 0.44, 0.2);
    let base = Vec2::new(n * 0.5, n * 0.995);
    let tip = Vec2::new(n * 0.5, n * 0.01);
    let leaflets = 34;
    for i in 0..leaflets {
        let f = i as f32 / leaflets as f32;
        let at = base.lerp(tip, 0.12 + f * 0.86);
        // Longest in the middle of the frond.
        let len = n * 0.5 * (PI * (0.15 + f * 0.85)).sin().powf(0.6) * (0.9 + hash(i + 300) * 0.15) + 8.0;
        for sgn in [-1.0f32, 1.0] {
            let k = i * 2 + (sgn > 0.0) as u32;
            // Toward the tip of the frond, and the odd one torn short.
            let d = Vec2::new(sgn * 0.8, -0.6 - hash(k + 310) * 0.2).normalize();
            let torn = if hash(k + 320) < 0.08 { 0.5 } else { 1.0 };
            let g = Vec3::new(0.2, 0.36, 0.08).lerp(Vec3::new(0.34, 0.44, 0.12), hash(k + 330)) * (0.85 + 0.25 * f);
            c.leaf(at, d, len * torn, n * 0.032, g);
        }
    }
    c.stroke(base, tip, 4.0, 1.2, stem, stem * 1.15);
    lift(c, Vec3::new(1.35, 1.3, 1.15))
}

/// A huge heart-shaped leaf (stalk at the bottom), with a pale midrib and
/// curving side veins.
fn elephant_ear_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX;
    let nf = n as f32;
    let mut c = Canvas::new(n, Vec3::new(0.14, 0.3, 0.06));
    for y in 0..n {
        for x in 0..n {
            // Leaf space: base at v = 0 (bottom of the texture), tip at v = 1.
            let u = (x as f32 + 0.5) / nf * 2.0 - 1.0;
            let v = 1.0 - (y as f32 + 0.5) / nf;
            // A heart: two lobes at the base, a point at the tip.
            let half = if v < 0.25 { 0.55 + 0.4 * (v / 0.25).sqrt() * (1.0 - (v / 0.25 - 0.6).powi(2) * 0.6) } else { 0.95 * (1.0 - ((v - 0.25) / 0.75).powf(1.4)) };
            let notch = if v < 0.18 { (0.18 - v) * 1.4 } else { 0.0 };
            let inside = half - u.abs();
            if inside <= 0.0 || u.abs() < notch {
                continue;
            }
            let cover = (inside * nf * 0.5).clamp(0.0, 1.0);
            let base = Vec3::new(0.13, 0.3, 0.05).lerp(Vec3::new(0.2, 0.38, 0.08), v);
            let mut col = base * (0.85 + 0.3 * pfbm(u * 0.5 + 0.5, v, 6, 6, 3, 91));
            // Midrib and side veins sweeping up and out.
            let mid = 1.0 - smooth(0.0, 0.025, u.abs());
            let vein_phase = (v - u.abs() * 0.55) * 11.0;
            let vein = (1.0 - smooth(0.0, 0.1, (vein_phase - vein_phase.round()).abs())) * smooth(0.04, 0.15, u.abs());
            col = col.lerp(Vec3::new(0.45, 0.55, 0.25), mid.max(vein * 0.5));
            // Darker, slightly browned edge.
            col = col.lerp(Vec3::new(0.25, 0.25, 0.08), (1.0 - smooth(0.0, 0.06, inside)) * 0.5);
            c.put(x as i32, y as i32, cover, col);
        }
    }
    lift(c, Vec3::new(1.4, 1.35, 1.2))
}

/// Hanging vines: thin wandering strands with small heart-shaped leaves.
fn vine_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX as f32;
    let mut c = Canvas::new(FOLIAGE_TEX, Vec3::new(0.16, 0.28, 0.07));
    for s in 0..5u32 {
        let x0 = n * (0.15 + s as f32 * 0.17 + (hash(s + 500) - 0.5) * 0.08);
        let mut prev = Vec2::new(x0, 0.0);
        let length = n * (0.6 + hash(s + 510) * 0.4);
        let steps = 24;
        for i in 1..=steps {
            let f = i as f32 / steps as f32;
            let p = Vec2::new(x0 + (f * 9.0 + s as f32).sin() * n * 0.025, length * f);
            c.stroke(prev, p, 1.6, 1.3, Vec3::new(0.25, 0.27, 0.12), Vec3::new(0.25, 0.27, 0.12));
            // Leaves alternating along the strand.
            let k = s * 100 + i;
            let sgn = if i % 2 == 0 { 1.0 } else { -1.0 };
            let d = Vec2::new(sgn * 0.8, 0.6).normalize();
            let size = n * (0.035 + hash(k) * 0.02) * (1.2 - f * 0.4);
            let g = Vec3::new(0.15, 0.3, 0.06).lerp(Vec3::new(0.3, 0.42, 0.1), hash(k + 7));
            c.leaf(p, d, size * 1.6, size * 1.3, g);
            prev = p;
        }
    }
    lift(c, Vec3::new(1.3, 1.3, 1.15))
}

/// Broad jungle grass: wide arching blades.
fn jungle_grass_texture() -> Vec<u8> {
    let n = FOLIAGE_TEX as f32;
    let mut c = Canvas::new(FOLIAGE_TEX, Vec3::new(0.2, 0.34, 0.08));
    for b in 0..70u32 {
        let off = (hash(b + 600) + hash(b + 601)) / 2.0 - 0.5;
        let x = n * (0.5 + off * 0.7);
        let h = n * (0.45 + 0.5 * hash(b + 610));
        let lean = off * n * 1.1 + (hash(b + 620) - 0.5) * n * 0.25;
        let base = Vec3::new(0.1, 0.18, 0.04);
        let top = Vec3::new(0.26, 0.42, 0.1).lerp(Vec3::new(0.4, 0.5, 0.16), hash(b + 640));
        let w = 4.0 + hash(b + 650) * 3.5;
        let mut prev = Vec2::new(x, n);
        for s in 1..=7 {
            let f = s as f32 / 7.0;
            let p = Vec2::new(x + lean * f * f, n - h * f + (lean.abs() / n) * n * 0.3 * f * f);
            let f0 = (s - 1) as f32 / 7.0;
            c.stroke(prev, p, w * (1.0 - f0 * 0.8), w * (1.0 - f * 0.8), base.lerp(top, f0), base.lerp(top, f));
            prev = p;
        }
    }
    lift(c, Vec3::new(1.3, 1.3, 1.1))
}

// ---- Geometry helpers ----

/// A tube along `pts` (center, radius) with `sides` faces around and smooth
/// normals; `color(t, normal)` gives the vertex color along it (t 0..1).
fn tube(m: &mut Mesh, pts: &[(Vec3, f32)], sides: u32, color: impl Fn(f32, Vec3) -> Vec4) {
    if pts.len() < 2 {
        return;
    }
    let base = m.vertices.len() as u32;
    let n = pts.len();
    let mut normal = (pts[1].0 - pts[0].0).normalize_or(Vec3::Y).any_orthonormal_vector();
    let mut along = 0.0;
    for i in 0..n {
        let t = if i == 0 {
            pts[1].0 - pts[0].0
        } else if i == n - 1 {
            pts[i].0 - pts[i - 1].0
        } else {
            pts[i + 1].0 - pts[i - 1].0
        }
        .normalize_or(Vec3::Y);
        // Carry the frame along the curve, so the tube doesn't twist.
        normal = (normal - t * normal.dot(t)).normalize_or(t.any_orthonormal_vector());
        let bin = t.cross(normal);
        if i > 0 {
            along += (pts[i].0 - pts[i - 1].0).length();
        }
        let f = i as f32 / (n - 1) as f32;
        for s in 0..=sides {
            let a = s as f32 / sides as f32 * TAU;
            let dir = normal * a.cos() + bin * a.sin();
            m.vertices.push(Vertex::new(pts[i].0 + dir * pts[i].1, dir, Vec2::new(s as f32 / sides as f32, along)).with_color(color(f, dir)));
        }
    }
    let w = sides + 1;
    for i in 0..n as u32 - 1 {
        for s in 0..sides {
            let a = base + i * w + s;
            let (b, c, d) = (a + 1, a + w + 1, a + w);
            m.indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
}

/// A frond, leaf or blade strip from `base` heading out along `out`: it
/// rises by `rise` and droops by `droop` (fractions of `len`), and its
/// edges fold down by `fold`. The texture's stem runs from v = 1 at the
/// base to v = 0 at the tip.
#[allow(clippy::too_many_arguments)]
fn frond(m: &mut Mesh, base: Vec3, out: Vec3, len: f32, rise: f32, droop: f32, width: f32, fold: f32, segs: u32, color: Vec4) {
    let side = Vec3::new(-out.z, 0.0, out.x).normalize_or(Vec3::X);
    let point = |t: f32| base + out * len * t * (1.0 - 0.12 * t) + Vec3::Y * len * (rise * t - droop * t * t);
    let i0 = m.vertices.len() as u32;
    for s in 0..=segs {
        let t = s as f32 / segs as f32;
        let p = point(t);
        let tangent = (point((t + 0.01).min(1.0)) - point((t - 0.01).max(0.0))).normalize_or(out);
        let up = side.cross(tangent).normalize_or(Vec3::Y);
        let up = if up.y < 0.0 { -up } else { up };
        let w = width * (1.0 - 0.35 * t);
        let ao = 0.55 + 0.45 * t.sqrt();
        let col = (color * ao).with_w(1.0);
        let edge = (col * 0.92).with_w(1.0);
        m.vertices.push(Vertex::new(p - side * w - up * fold * w, (up - side * 0.5).normalize(), Vec2::new(0.0, 1.0 - t)).with_color(edge));
        m.vertices.push(Vertex::new(p + up * fold * w * 0.15, up, Vec2::new(0.5, 1.0 - t)).with_color(col));
        m.vertices.push(Vertex::new(p + side * w - up * fold * w, (up + side * 0.5).normalize(), Vec2::new(1.0, 1.0 - t)).with_color(edge));
    }
    for s in 0..segs {
        for c in 0..2 {
            let a = i0 + s * 3 + c;
            let (b, cc, d) = (a + 1, a + 4, a + 3);
            m.indices.extend_from_slice(&[a, d, b, b, d, cc]);
            m.indices.extend_from_slice(&[a, b, d, b, cc, d]);
        }
    }
}

/// A limb that forks into smaller limbs; leafy tips go to `tips` as
/// (from, to, length). `spread` > 0 makes crowns flatter and wider.
#[allow(clippy::too_many_arguments)]
fn limb(s: &mut Sculpt, tips: &mut Vec<(Vec3, Vec3, f32)>, start: Vec3, dir: Vec3, len: f32, radius: f32, depth: u32, seed: u32, bark: Vec4, spread: f32) {
    let mid = start + dir * len * 0.5;
    let d2 = (deflect(dir, 0.25, seed) + Vec3::Y * (0.12 - spread * 0.1)).normalize();
    let end = mid + d2 * len * 0.5;
    let r_end = radius * 0.66;
    let r_mid = (radius + r_end) * 0.5;
    s.add(Shape::capsule(start, mid, radius, r_mid), bark).blend(radius * 0.5).noise(radius * 0.12, 2.5 / radius.max(0.1));
    s.add(Shape::capsule(mid, end, r_mid, r_end), bark).blend(radius * 0.3);
    if depth == 0 || r_end < 0.06 {
        tips.push((mid, end, len));
        return;
    }
    let kids = 2 + u32::from(hash(seed + 3) < 0.55);
    for c in 0..kids {
        let k = seed.wrapping_mul(7).wrapping_add(c * 13 + 1);
        let at = if c == 0 { end } else { mid.lerp(end, 0.3 + hash(k) * 0.7) };
        let sp = if c == 0 { 0.3 + hash(k + 1) * 0.3 } else { 0.7 + hash(k + 1) * 0.5 };
        let mut nd = deflect(d2, sp, k + 2);
        // Flatten toward the horizontal for umbrella crowns.
        nd.y *= 1.0 - spread * 0.5;
        let nd = (nd.normalize() + Vec3::Y * 0.12).normalize();
        let r = r_end * if c == 0 { 0.8 } else { 0.62 };
        limb(s, tips, at, nd, len * (0.62 + hash(k + 4) * 0.2), r, depth - 1, k.wrapping_mul(3).wrapping_add(5), bark, spread);
    }
    if depth <= 1 {
        tips.push((start, mid, len * 0.6));
    }
}

/// A hanging liana from `top` down to the ground near `bottom`, sagging and
/// swaying a little, as tube points.
fn liana(top: Vec3, bottom: Vec3, seed: u32, radius: f32) -> Vec<(Vec3, f32)> {
    let side = deflect(Vec3::X, hash(seed) * TAU, seed + 1) * Vec3::new(1.0, 0.0, 1.0);
    let segs = 14;
    (0..=segs)
        .map(|i| {
            let t = i as f32 / segs as f32;
            let sag = (t * PI).sin() * (0.6 + hash(seed + 2) * 1.2);
            let p = top.lerp(bottom, t) + side * sag + Vec3::new((t * 9.0 + seed as f32).sin(), 0.0, (t * 7.0 + seed as f32).cos()) * 0.12;
            (p, radius * (1.0 - 0.3 * t))
        })
        .collect()
}

// ---- Trees and plants ----

/// A rainforest tree: a tall straight trunk on plank buttresses (emergent)
/// or a smaller understory tree, a wide crown of leaf sprays, and lianas
/// hanging from the limbs. Returns (wood, leaves); `lod` 0..2.
fn rainforest_tree(seed: u32, lod: u32, emergent: bool) -> (Mesh, Mesh) {
    let lod = lod.min(2) as usize;
    let mut s = Sculpt::new();
    let bark = srgb(0.85, 0.85, 0.82);
    let h = if emergent { 17.0 + hash(seed) * 7.0 } else { 7.0 + hash(seed) * 4.0 };
    let r0 = if emergent { 0.55 + hash(seed + 1) * 0.15 } else { 0.24 + hash(seed + 1) * 0.08 };
    // The trunk: a few segments, wandering slightly.
    let mut p = Vec3::new(0.0, -0.4, 0.0);
    let mut trunk = vec![p];
    let segs = 5;
    for i in 0..segs {
        let f = (i + 1) as f32 / segs as f32;
        let next = Vec3::new((hash(seed * 3 + i) - 0.5) * 0.5 * f, h * f, (hash(seed * 5 + i) - 0.5) * 0.5 * f);
        let (ra, rb) = (r0 * (1.0 - 0.4 * (f - 1.0 / segs as f32)), r0 * (1.0 - 0.4 * f));
        s.add(Shape::capsule(p, next, ra, rb), bark).blend(0.2).noise(r0 * 0.05, 3.0);
        p = next;
        trunk.push(p);
    }
    let top = p;
    if emergent {
        // Plank buttresses: thin webbed fins running out from the trunk.
        let fins = 4 + (hash(seed + 7) * 3.0) as u32;
        for f in 0..fins {
            let a = (f as f32 + hash(seed * 11 + f) * 0.5) / fins as f32 * TAU;
            let out = Vec3::new(a.cos(), 0.0, a.sin());
            let side = Vec3::new(-a.sin(), 0.0, a.cos());
            let reach = 1.6 + hash(seed * 13 + f) * 1.4;
            let tall = 1.8 + hash(seed * 17 + f) * 1.6;
            let wiggle = (hash(seed * 19 + f) - 0.5) * 0.8;
            for j in 0..5 {
                let t = j as f32 / 4.0;
                let from = Vec3::new(0.0, 0.3 + tall * (1.0 - t), 0.0) + out * r0 * 0.6;
                let to = out * (r0 + reach * (0.25 + 0.75 * t)) + side * wiggle * t * t - Vec3::Y * 0.25;
                s.add(Shape::capsule(from, to, 0.11, 0.07), bark).blend(0.22).noise(0.015, 5.0);
            }
        }
    } else {
        for r in 0..4u32 {
            let a = (r as f32 + hash(seed * 3 + r) * 0.6) / 4.0 * TAU;
            let out = Vec3::new(a.cos(), 0.0, a.sin());
            s.add(Shape::capsule(Vec3::new(0.0, 0.5, 0.0), out * (0.6 + hash(seed + r) * 0.3) - Vec3::Y * 0.2, 0.13, 0.05), bark).blend(0.2);
        }
    }
    // The crown: a few big limbs fanning out from the top of the trunk.
    let mut tips = Vec::new();
    let limbs = 4 + (hash(seed + 21) * 2.0) as u32;
    let spread = if emergent { 0.8 } else { 0.35 };
    for l in 0..limbs {
        let a = (l as f32 + hash(seed * 23 + l) * 0.6) / limbs as f32 * TAU;
        let dir = Vec3::new(a.cos() * 0.8, if emergent { 0.55 } else { 0.8 }, a.sin() * 0.8).normalize();
        let start = top - Vec3::Y * (hash(seed * 29 + l) * h * 0.12);
        limb(&mut s, &mut tips, start, dir, h * if emergent { 0.28 } else { 0.36 }, r0 * 0.5, 3, seed * 131 + l * 17, bark, spread);
    }
    let mut wood = s.mesh(if emergent { [0.13, 0.3, 0.6] } else { [0.1, 0.24, 0.5] }[lod]);
    // Climbers: two or three vines winding loosely up the trunk, hugging it.
    let trunk_at = |y: f32| -> (Vec3, f32) {
        let i = trunk.iter().position(|p| p.y >= y).unwrap_or(trunk.len() - 1).max(1);
        let (a, b) = (trunk[i - 1], trunk[i]);
        let f = ((y - a.y) / (b.y - a.y).max(1e-3)).clamp(0.0, 1.0);
        (a.lerp(b, f), r0 * (1.0 - 0.4 * (y / h).clamp(0.0, 1.0)))
    };
    let climbers: Vec<Vec<(Vec3, f32)>> = if emergent && lod < 2 {
        (0..2 + (hash(seed + 50) * 2.0) as u32)
            .map(|c| {
                let a0 = hash(seed * 3 + c + 52) * TAU;
                let turns = 0.4 + hash(seed + c + 51) * 0.6;
                let top = h * (0.45 + hash(seed + c + 53) * 0.4);
                (0..=30)
                    .map(|i| {
                        let t = i as f32 / 30.0;
                        let y = t * top - 0.2;
                        let a = a0 + t * turns * TAU + (t * 17.0 + c as f32).sin() * 0.15;
                        let (center, r) = trunk_at(y);
                        let r = r + 0.05;
                        (center + Vec3::new(a.cos() * r, 0.0, a.sin() * r), 0.045)
                    })
                    .collect()
            })
            .collect()
    } else {
        Vec::new()
    };
    // Lianas and a climber spiralling up the trunk (not on the far version).
    if lod < 2 {
        let sides = [6, 4][lod];
        let vine = |_t: f32, n: Vec3| (srgb(0.55, 0.5, 0.42) * (0.75 + 0.25 * n.y)).with_w(1.0);
        let hanging = if emergent { 3 } else { 1 };
        for v in 0..hanging {
            let tip = tips[(hash(seed * 37 + v) * tips.len() as f32) as usize % tips.len()].0;
            let ground = Vec3::new(tip.x * 0.6, -0.2, tip.z * 0.6) + deflect(Vec3::X, 1.0, seed + v) * 0.8;
            tube(&mut wood, &liana(tip, ground, seed * 41 + v, 0.045), sides, vine);
        }
        for v in &climbers {
            tube(&mut wood, v, sides.min(5), vine);
        }
    }

    // Leaves: flattened sprays around each tip, layered like umbrellas.
    let center = tips.iter().map(|t| t.1).sum::<Vec3>() / tips.len().max(1) as f32;
    let reach = tips.iter().map(|t| (t.1 - center).length()).fold(1.0, f32::max) + 1.5;
    let mut m = Mesh::default();
    let mut k = seed * 7919;
    for (from, to, len) in &tips {
        let size = (0.9 + len * 0.15).min(1.8);
        let cards = ((11.0 + len * 4.0).min(24.0) as u32) / [1, 3, 9][lod];
        let grow_card = [1.0, 1.7, 2.8][lod];
        for _ in 0..cards.max(1) {
            k += 5;
            let t = hash(k + 1).sqrt();
            let dir = sphere_dir(k) * Vec3::new(1.0, 0.7, 1.0);
            let p = from.lerp(*to, 0.2 + 0.8 * t) + dir * size * (0.3 + 0.7 * hash(k + 2).sqrt()) + Vec3::Y * 0.2;
            // Sprays leaning every way, more of them lying flat.
            let q = Quat::from_rotation_y(hash(k + 4) * TAU) * Quat::from_rotation_x(-FRAC_PI_2 * hash(k + 5).sqrt() * 0.85);
            let card_size = (0.7 + hash(k + 6) * 0.35) * grow_card;
            let out = p - center;
            let normal = out.normalize_or(Vec3::Y) * 0.6 + Vec3::Y;
            let depth = (out.length() / reach).clamp(0.0, 1.0);
            let ao = (0.4 + 0.6 * smooth(0.1, 0.9, depth)) * (0.62 + 0.38 * smooth(-3.0, 1.5, out.y));
            let tint = 0.85 + hash(k + 8) * 0.3;
            let col = (Vec4::new(1.0 - hash(k + 9) * 0.1, 1.0, 0.9, 1.0) * ao * tint).with_w(1.0);
            card(&mut m, p, q * Vec3::X * card_size, q * Vec3::Y * card_size, normal, col, col);
        }
    }
    // Small leaf sprays along the climbers, facing out from the trunk.
    for v in &climbers {
        for (i, (p, _)) in v.iter().enumerate().skip(2).step_by(2) {
            k += 3;
            let (center, _) = trunk_at(p.y);
            let out = (*p - center).with_y(0.0).normalize_or(Vec3::X);
            let side = Vec3::new(-out.z, 0.0, out.x);
            let size = 0.32 + hash(k) * 0.12 + i as f32 * 0.002;
            let q = Quat::from_axis_angle(out, (hash(k + 1) - 0.5) * 1.2);
            let col = (Vec4::ONE * (0.6 + hash(k + 2) * 0.3)).with_w(1.0);
            card(&mut m, *p + out * size * 0.6, q * side * size, q * Vec3::Y * size, out + Vec3::Y * 0.3, col, col);
        }
    }
    (wood, m)
}

/// A palm: a curved, ringed trunk and a crown of arching fronds, a few dead
/// ones hanging below. Returns (trunk, fronds).
fn palm(seed: u32, lod: u32) -> (Mesh, Mesh) {
    let lod = lod.min(2) as usize;
    let h = 7.0 + hash(seed) * 6.0;
    let lean_dir = deflect(Vec3::X, hash(seed + 1) * TAU, seed + 2) * Vec3::new(1.0, 0.0, 1.0);
    let lean = 0.8 + hash(seed + 3) * 2.2;
    let segs = [56, 20, 8][lod];
    let at = |t: f32| lean_dir.normalize_or(Vec3::X) * lean * t.powf(1.8) + Vec3::Y * (h * t - 0.3);
    let pts: Vec<(Vec3, f32)> = (0..=segs)
        .map(|i| {
            let t = i as f32 / segs as f32;
            // Rings: a bulge at each old leaf scar (only up close).
            let ring = if lod == 0 { 1.0 + 0.05 * ((t * h / 0.32) * TAU).cos() } else { 1.0 };
            (at(t), (0.24 - 0.08 * t + 0.1 * (1.0 - smooth(0.0, 0.08, t))) * ring)
        })
        .collect();
    let mut trunk = Mesh::default();
    tube(&mut trunk, &pts, [10, 7, 5][lod], |t, n| {
        let ring = if lod == 0 { 0.85 + 0.15 * ((t * h / 0.32) * TAU).cos() } else { 1.0 };
        (srgb(0.62, 0.56, 0.48) * ring * (0.8 + 0.2 * n.y.max(0.0)) * (0.75 + 0.25 * t)).with_w(1.0)
    });
    let crown = at(1.0);
    let mut m = Mesh::default();
    let fronds = [16, 10, 6][lod];
    for f in 0..fronds {
        let k = seed * 97 + f * 7;
        let a = (f as f32 + hash(k) * 0.5) / fronds as f32 * TAU;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let len = 3.4 + hash(k + 1) * 1.6;
        let rise = 0.35 + hash(k + 2) * 0.5;
        let col = Vec4::new(1.0, 1.0 - hash(k + 3) * 0.1, 0.9, 1.0) * (0.9 + hash(k + 4) * 0.2);
        frond(&mut m, crown, out, len, rise, 0.9 + hash(k + 5) * 0.4, 0.75 * if lod == 2 { 1.3 } else { 1.0 }, 0.45, [7, 4, 3][lod], col.with_w(1.0));
    }
    if lod < 2 {
        // Dead fronds hanging down the trunk, brown and dry.
        for f in 0..3u32 {
            let k = seed * 31 + f * 3;
            let a = hash(k) * TAU;
            frond(&mut m, crown - Vec3::Y * 0.3, Vec3::new(a.cos(), 0.0, a.sin()), 2.6, -0.2, 0.9, 0.5, 0.6, 3, srgb(2.0, 1.4, 0.8));
        }
    }
    (trunk, m)
}

/// A tree fern: a slim, shaggy trunk and a crown of big arching fronds.
fn tree_fern(seed: u32) -> (Mesh, Mesh) {
    let h = 1.8 + hash(seed) * 2.4;
    let bend = deflect(Vec3::Y, 0.15, seed + 1) * h;
    let pts: Vec<(Vec3, f32)> = (0..=10)
        .map(|i| {
            let t = i as f32 / 10.0;
            (Vec3::new(bend.x * t * t, h * t - 0.2, bend.z * t * t), 0.16 - 0.04 * t + 0.03 * (t * 31.0).sin().abs())
        })
        .collect();
    let mut trunk = Mesh::default();
    tube(&mut trunk, &pts, 7, |t, _| (srgb(0.4, 0.32, 0.24) * (0.7 + 0.3 * t)).with_w(1.0));
    let top = pts.last().unwrap().0;
    let mut m = Mesh::default();
    let n = 9 + (hash(seed + 2) * 4.0) as u32;
    for f in 0..n {
        let a = (f as f32 + hash(seed * 7 + f) * 0.5) / n as f32 * TAU;
        let len = 1.8 + hash(seed * 11 + f) * 0.9;
        frond(&mut m, top, Vec3::new(a.cos(), 0.0, a.sin()), len, 0.55 + hash(seed * 13 + f) * 0.3, 0.75, 0.42, 0.2, 5, Vec4::ONE);
    }
    (trunk, m)
}

/// A ground fern: fronds arching from one point at the ground.
fn fern_clump(seed: u32) -> Mesh {
    let mut m = Mesh::default();
    let n = 7 + (hash(seed) * 4.0) as u32;
    for f in 0..n {
        let a = (f as f32 + hash(seed * 7 + f) * 0.6) / n as f32 * TAU;
        let len = 0.9 + hash(seed * 11 + f) * 0.6;
        frond(&mut m, Vec3::ZERO, Vec3::new(a.cos(), 0.0, a.sin()), len, 0.9 + hash(seed * 13 + f) * 0.4, 0.8, 0.28, 0.15, 4, Vec4::ONE);
    }
    m
}

/// Elephant ears: big heart-shaped leaves on long stalks. Returns (stalks, leaves).
fn elephant_ear(seed: u32) -> (Mesh, Mesh) {
    let mut stalks = Mesh::default();
    let mut leaves = Mesh::default();
    let n = 4 + (hash(seed) * 4.0) as u32;
    for l in 0..n {
        let k = seed * 19 + l * 5;
        let a = (l as f32 + hash(k) * 0.6) / n as f32 * TAU;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let tall = 0.8 + hash(k + 1) * 0.9;
        let top = out * (0.25 + hash(k + 2) * 0.35) + Vec3::Y * tall;
        let pts: Vec<(Vec3, f32)> = (0..=4).map(|i| (Vec3::ZERO.lerp(top, i as f32 / 4.0) + out * (i as f32 / 4.0 * PI).sin() * 0.08, 0.035)).collect();
        tube(&mut stalks, &pts, 5, |_, _| srgb(0.5, 0.6, 0.35));
        // The leaf hangs from the stalk tip, angled out and down.
        let size = 0.6 + hash(k + 3) * 0.5;
        frond(&mut leaves, top, out, size * 1.4, 0.25, 0.65, size * 0.55, 0.15, 3, Vec4::ONE * (0.9 + hash(k + 4) * 0.2));
    }
    (stalks, leaves)
}

/// A dense shrub: leaf cards in a dome.
fn shrub(seed: u32, low: bool) -> Mesh {
    let r = Vec3::new(1.0 + hash(seed) * 0.6, 0.7 + hash(seed + 1) * 0.4, 1.0 + hash(seed + 2) * 0.6);
    let center = Vec3::Y * r.y * 0.6;
    let mut m = Mesh::default();
    for c in (0..60u32).step_by(if low { 3 } else { 1 }) {
        let k = seed * 3331 + c * 5;
        let d = sphere_dir(k);
        let dir = Vec3::new(d.x, d.y.abs() * 0.8 + 0.1, d.z);
        let p = center + dir * r * (0.4 + 0.6 * hash(k + 2).sqrt()) - Vec3::Y * 0.15;
        let q = Quat::from_axis_angle(sphere_dir(k + 3), hash(k + 4) * TAU);
        let size = (0.5 + hash(k + 6) * 0.25) * if low { 1.6 } else { 1.0 };
        let out = p - center;
        let ao = (0.35 + 0.65 * smooth(0.2, 1.0, out.length() / r.max_element())) * (0.65 + 0.35 * smooth(-0.6, 0.8, out.y));
        let col = (Vec4::ONE * ao * (0.9 + hash(k + 8) * 0.2)).with_w(1.0);
        card(&mut m, p, q * Vec3::X * size, q * Vec3::Y * size, out.normalize_or(Vec3::Y) + Vec3::Y * 0.5, col, col);
    }
    m
}

/// Three crossed cards of grass.
fn grass_tuft(seed: u32, width: f32, height: f32) -> Mesh {
    let mut m = Mesh::default();
    for c in 0..3u32 {
        let a = c as f32 / 3.0 * PI + hash(seed + c) * 0.6;
        let right = Vec3::new(a.cos(), 0.0, a.sin()) * width * 0.5;
        let up = Vec3::Y * height * 0.5;
        let i = m.vertices.len();
        card(&mut m, up, right, up, Vec3::Y, Vec4::ONE, Vec4::ONE);
        for v in &mut m.vertices[i..] {
            let f = (v.position[1] / height).clamp(0.0, 1.0);
            let ao = 0.4 + 0.6 * f.sqrt();
            v.color = [ao, ao, ao, 1.0];
            let out = Vec3::new(v.position[0], 0.0, v.position[2]) * 0.6 * f;
            v.normal = (Vec3::Y * 2.0 + out).normalize().into();
        }
    }
    m
}

/// A curtain of hanging vine cards, `width` wide and `drop` long.
fn vine_curtain(m: &mut Mesh, top: Vec3, along: Vec3, out: Vec3, width: f32, drop: f32, seed: u32) {
    let n = (width / 0.7).ceil().max(1.0) as u32;
    for i in 0..n {
        let k = seed * 13 + i;
        let len = drop * (0.5 + hash(k) * 0.6);
        let c = top + along * ((i as f32 + 0.5) / n as f32 - 0.5) * width + out * (0.06 + hash(k + 1) * 0.1);
        let col = (Vec4::ONE * (0.85 + hash(k + 2) * 0.3)).with_w(1.0);
        // The texture hangs from its top edge.
        card(m, c - Vec3::Y * len * 0.5, along * 0.45, Vec3::Y * len * 0.5, out + Vec3::Y * 0.3, col, col);
    }
}

// ---- The temple ----

/// Tier half widths, bottom to top, and the height of each tier.
const TIERS: [f32; 5] = [13.0, 10.6, 8.4, 6.4, 4.6];
const TIER_H: f32 = 2.4;
/// Half width of the stair up the front (-z) face.
const STAIR_W: f32 = 2.6;
const STAIR_RISE: f32 = 0.3;
const STAIR_RUN: f32 = 0.32;

fn temple_base() -> f32 {
    TEMPLE.y - 0.2
}

/// The top surface of the temple at (x, z), or None off the temple.
fn temple_top(x: f32, z: f32) -> Option<f32> {
    let r = (x - TEMPLE.x).abs().max((z - TEMPLE.z).abs());
    TIERS.iter().enumerate().rev().find(|(_, hw)| r < **hw).map(|(k, _)| temple_base() + (k + 1) as f32 * TIER_H)
}

/// Stone blocks, each in two versions: rounded with chipped edges up close,
/// a plain box farther away.
#[derive(Default)]
struct Masonry {
    full: Mesh,
    low: Mesh,
}

impl Masonry {
    fn block(&mut self, center: Vec3, size: Vec3, rot: Quat, color: Vec4, round: f32) {
        self.block_hiding(center, size, rot, color, round, &[Vec3::NEG_Y]);
    }

    /// A block whose faces toward `hidden` (world directions, e.g. down onto
    /// the course below or back into the core) are left out.
    fn block_hiding(&mut self, center: Vec3, size: Vec3, rot: Quat, color: Vec4, round: f32, hidden: &[Vec3]) {
        let keep = |m: Mesh| -> Mesh {
            let mut out = Mesh { vertices: m.vertices, indices: Vec::with_capacity(m.indices.len()) };
            for tri in m.indices.chunks_exact(3) {
                let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(out.vertices[tri[i] as usize].position));
                let n = rot * (b - a).cross(c - a).normalize_or(Vec3::Y);
                if !hidden.iter().any(|h| n.dot(*h) > 0.8) {
                    out.indices.extend_from_slice(tri);
                }
            }
            out
        };
        self.full.append(&keep(Mesh::rounded_box(size, round, 1)), Mat4::from_rotation_translation(rot, center), color);
        let mut cube = Mesh::default();
        cube.add_box(Vec3::ZERO, size, Quat::IDENTITY, Vec4::ONE);
        self.low.append(&keep(cube), Mat4::from_rotation_translation(rot, center), color);
    }

    /// Moss and grime in the vertex colors: moss on top faces and in damp
    /// patches, dark staining low down, drips under ledges.
    fn weather(&mut self) {
        for m in [&mut self.full, &mut self.low] {
            for v in &mut m.vertices {
                let p = Vec3::from(v.position);
                let n = Vec3::from(v.normal);
                let patch = fbm(p * 0.35 + Vec3::splat(3.0)) * 0.5 + 0.5;
                let fine = fbm(p * 2.1) * 0.5 + 0.5;
                let up = smooth(0.55, 0.9, n.y);
                let damp = 1.0 - smooth(0.0, 4.0, p.y - temple_base());
                let moss = (up * smooth(0.22, 0.45, patch + fine * 0.2) + damp * smooth(0.4, 0.65, patch) * 0.8 + smooth(0.6, 0.75, patch) * 0.6).min(1.0);
                let c = Vec4::from(v.color);
                let moss_col = Vec4::new(0.52, 0.78, 0.24, 1.0) * (0.75 + 0.4 * fine);
                let mut out = c.lerp(c * moss_col, moss);
                out *= 1.0 - damp * 0.25;
                v.color = out.with_w(1.0).into();
            }
        }
    }
}

/// Jitter, tint and the odd collapse for one block of the temple. Returns
/// None when the block has fallen out.
fn weathered(seed: u32, center: Vec3, collapse: f32) -> Option<(Vec3, Quat, Vec4, f32)> {
    if hash(seed) < 0.015 + collapse * 0.85 {
        return None;
    }
    let slump = collapse * 0.25;
    let off = Vec3::new(hash(seed + 1) - 0.5, (hash(seed + 2) - 0.5) * 0.3 - slump, hash(seed + 3) - 0.5) * 0.05;
    let rot = Quat::from_rotation_y((hash(seed + 4) - 0.5) * 0.03) * Quat::from_rotation_x((hash(seed + 5) - 0.5) * (0.025 + slump)) * Quat::from_rotation_z((hash(seed + 6) - 0.5) * (0.025 + slump));
    // Stones from different beds of the quarry: grey, warm ochre, cool
    // blue-grey, and the odd dark or algae-stained one.
    let tone = 0.8 + hash(seed + 7) * 0.28;
    let kind = hash(seed + 8);
    let hue = if kind < 0.5 {
        Vec3::new(1.0, 1.0, 0.98)
    } else if kind < 0.72 {
        Vec3::new(1.08, 1.0, 0.84)
    } else if kind < 0.86 {
        Vec3::new(0.92, 0.97, 1.04)
    } else if kind < 0.94 {
        Vec3::new(0.72, 0.72, 0.7)
    } else {
        Vec3::new(0.86, 0.98, 0.78)
    };
    let color = (hue * tone).extend(1.0);
    let round = 0.04 + hash(seed + 9) * 0.07;
    Some((center + off, rot, color, round))
}

/// The parts of the span lo..hi outside the `holes` (sorted, disjoint),
/// leaving out slivers too thin to be a stone.
fn cut(lo: f32, hi: f32, holes: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut a = lo;
    for (h0, h1) in holes {
        if *h1 <= a || *h0 >= hi {
            continue;
        }
        if *h0 > a {
            out.push((a, *h0));
        }
        a = a.max(*h1);
    }
    if hi > a {
        out.push((a, hi));
    }
    out.retain(|(a, b)| b - a > 0.12);
    out
}

/// How collapsed the temple is at a spot: a slumped corner on the right
/// front and a breach at the back left.
fn collapse_at(p: Vec3) -> f32 {
    let a = 1.0 - smooth(2.5, 6.0, (p - (TEMPLE + Vec3::new(10.5, 2.5, -10.0))).length());
    let b = 1.0 - smooth(2.0, 5.0, (p - (TEMPLE + Vec3::new(-8.0, 5.5, 8.5))).length());
    a.max(b)
}

/// The stepped temple: five tiers of block masonry with cornices, paved
/// terraces, a broad stair up the front with balustrades, and a shrine on
/// top with a corbelled roof and a pierced roof comb. One Masonry per tier
/// (and for the stair and shrine) so each switches detail on its own.
fn temple() -> Vec<Masonry> {
    let mut parts = Vec::new();
    let mut seed = 1000u32;
    let base = temple_base();
    let stair_front = TEMPLE.z - TIERS[4] - (TIER_H * 5.0 / STAIR_RISE) * STAIR_RUN;
    for (k, hw) in TIERS.iter().enumerate() {
        let mut m = Masonry::default();
        let y0 = base + k as f32 * TIER_H;
        let next = TIERS.get(k + 1).copied().unwrap_or(0.0);
        // A hidden core, dark where it shows through gaps.
        m.low.add_box(TEMPLE + Vec3::new(0.0, y0 + TIER_H * 0.5 - TEMPLE.y - 0.1, 0.0), Vec3::new(hw * 2.0 - 1.2, TIER_H - 0.2, hw * 2.0 - 1.2), Quat::IDENTITY, srgb(0.35, 0.34, 0.31));
        m.full.add_box(TEMPLE + Vec3::new(0.0, y0 + TIER_H * 0.5 - TEMPLE.y - 0.1, 0.0), Vec3::new(hw * 2.0 - 1.2, TIER_H - 0.2, hw * 2.0 - 1.2), Quat::IDENTITY, srgb(0.35, 0.34, 0.31));
        // Facade courses: a plinth course, three courses, and a cornice that
        // juts out a little.
        let courses = [(0.0, 0.5, 0.05), (0.5, 0.55, 0.0), (1.05, 0.55, 0.0), (1.6, 0.5, 0.0), (2.1, 0.3, 0.14)];
        for (ci, (cy, ch, jut)) in courses.iter().enumerate() {
            let depth = 0.75;
            for side in 0..4 {
                // Sides: 0 front (-z), 1 right (+x), 2 back (+z), 3 left (-x).
                let (along, out) = match side {
                    0 => (Vec3::X, Vec3::NEG_Z),
                    1 => (Vec3::Z, Vec3::X),
                    2 => (Vec3::NEG_X, Vec3::Z),
                    _ => (Vec3::NEG_Z, Vec3::NEG_X),
                };
                // Alternate which sides run through the corners, course by course.
                let through = (side + ci) % 2 == 0;
                let half = hw + jut - if through { 0.0 } else { depth };
                let mut t = -half;
                while t < half - 0.05 {
                    seed += 1;
                    let len = (0.9 + hash(seed + 500) * 0.8).min(half - t);
                    let mid = t + len * 0.5;
                    t += len + 0.025;
                    let center = TEMPLE + along * mid + out * (hw + jut - depth * 0.5) + Vec3::Y * (y0 - TEMPLE.y + cy + ch * 0.5);
                    // The stair covers the middle of the front.
                    if side == 0 && mid.abs() < STAIR_W + 0.9 + len * 0.5 {
                        continue;
                    }
                    let collapse = collapse_at(center);
                    let Some((c, rot, col, round)) = weathered(seed, center, collapse) else {
                        // Behind a fallen block: rough rubble fill, set back and askew.
                        if collapse > 0.25 && hash(seed + 31) < 0.8 {
                            let back = collapse * (0.4 + hash(seed + 32) * 0.5);
                            let tumble = Quat::from_rotation_y((hash(seed + 33) - 0.5) * 0.5) * Quat::from_rotation_x((hash(seed + 34) - 0.5) * 0.4);
                            let size = along.abs() * len * (0.6 + hash(seed + 35) * 0.3) + Vec3::Y * ch * 0.9 + out.abs() * depth;
                            let tone = 0.7 + hash(seed + 36) * 0.2;
                            m.block(center - out * back - Vec3::Y * collapse * 0.15, size, tumble, Vec4::new(tone, tone, tone * 0.97, 1.0), 0.08);
                        }
                        continue;
                    };
                    let size = along.abs() * (len - 0.02) + Vec3::Y * (ch - 0.025) + out.abs() * depth;
                    // The top course's top shows; the others are covered by the next course.
                    let top_shows = ci + 1 == courses.len() || collapse_at(center) > 0.02;
                    let hidden: &[Vec3] = if top_shows { &[Vec3::NEG_Y, out] } else { &[Vec3::NEG_Y, Vec3::Y, out] };
                    let hidden: Vec<Vec3> = hidden.iter().map(|h| if *h == out { -out } else { *h }).collect();
                    m.block_hiding(c, size, rot, col, round.min(ch * 0.4), &hidden);
                }
            }
        }
        // Paving on the terrace in front of the next tier (or the summit).
        let inner = (next - 0.4).max(0.0);
        let ytop = y0 + TIER_H + 0.05;
        let step = 1.1;
        let mut gx = -hw + 0.05;
        while gx < *hw - 0.05 {
            let mut gz = -hw + 0.05;
            let w = (step * (0.8 + hash(seed + 7) * 0.4)).min(hw - gx);
            while gz < *hw - 0.05 {
                seed += 1;
                let d = (step * (0.7 + hash(seed + 900) * 0.5)).min(hw - gz);
                let c = Vec3::new(gx + w * 0.5, 0.0, gz + d * 0.5);
                gz += d + 0.03;
                if c.x.abs().max(c.z.abs()) < inner || (c.z < -hw + 1.2 && c.x.abs() < STAIR_W + 0.5) {
                    continue;
                }
                let center = TEMPLE + c + Vec3::Y * (ytop - TEMPLE.y - 0.12);
                let Some((p, rot, col, round)) = weathered(seed, center, collapse_at(center) * 1.1) else { continue };
                m.block(p, Vec3::new(w - 0.03, 0.24, d - 0.03), rot, col, round.min(0.08));
            }
            gx += w + 0.03;
        }
        m.weather();
        parts.push(m);
    }

    // The stair: long steps of two or three stones, a sloped core, and
    // balustrades of tilted blocks on both sides.
    let mut st = Masonry::default();
    let steps = (TIER_H * 5.0 / STAIR_RISE).round() as u32;
    let top_y = base + TIER_H * 5.0;
    for i in 0..steps {
        let y = base + (i + 1) as f32 * STAIR_RISE;
        let z = stair_front + i as f32 * STAIR_RUN;
        let mut x = -STAIR_W;
        let pieces = 2 + (hash(i + 77) * 2.0) as u32;
        for p in 0..pieces {
            seed += 1;
            let len = if p + 1 == pieces { STAIR_W - x } else { STAIR_W * 2.0 / pieces as f32 * (0.8 + hash(seed) * 0.4) };
            let center = TEMPLE * Vec3::new(1.0, 0.0, 0.0) + Vec3::new(x + len * 0.5, y - STAIR_RISE, z + STAIR_RUN * 1.2);
            x += len + 0.02;
            // A few broken steps; worn hollows down the middle are in the jitter.
            let broken = if (8..11).contains(&i) && p == pieces - 1 { 0.9 } else { 0.0 };
            let Some((c, rot, col, round)) = weathered(seed, center, broken) else { continue };
            st.block(c, Vec3::new(len - 0.02, STAIR_RISE * 2.0, STAIR_RUN * 2.4), rot, col, round.min(0.1));
        }
    }
    // The core under the steps, a prism the steps sit on.
    let core = |m: &mut Mesh| {
        let (z0, z1) = (stair_front + 0.3, TEMPLE.z - TIERS[4]);
        let (y0, y1) = (base, top_y - 0.5);
        let (xa, xb) = (-STAIR_W - 0.9, STAIR_W + 0.9);
        let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        m.push_polygon(&[p(xa, y0, z0), p(xa, y0, z1), p(xa, y1, z1)]);
        m.push_polygon(&[p(xb, y0, z0), p(xb, y1, z1), p(xb, y0, z1)]);
        m.push_polygon(&[p(xa, y0, z0), p(xa, y1, z1), p(xb, y1, z1), p(xb, y0, z0)]);
        let n = m.vertices.len();
        for v in &mut m.vertices[n - 10..] {
            v.color = srgb(0.4, 0.39, 0.36).into();
        }
    };
    core(&mut st.full);
    core(&mut st.low);
    // The stair's side walls, in courses, from its sloping front back to
    // the tier faces (the balustrades cover their stepped tops).
    for sx in [-1.0f32, 1.0] {
        let mut y = base;
        while y < top_y - 0.3 {
            let ch = 0.5;
            let z_front = stair_front + (y + ch - base) / STAIR_RISE * STAIR_RUN + 0.2;
            let tier = (((y - base) / TIER_H) as usize).min(4);
            let z_back = TEMPLE.z - TIERS[tier] + 0.3;
            let mut z = z_front;
            while z < z_back - 0.1 {
                seed += 1;
                let len = (0.8 + hash(seed) * 0.7).min(z_back - z);
                let center = Vec3::new(TEMPLE.x + sx * (STAIR_W + 0.6), y + ch * 0.5, z + len * 0.5);
                z += len + 0.025;
                let Some((c, rot, col, round)) = weathered(seed, center, 0.0) else { continue };
                let out = Vec3::X * sx;
                st.block_hiding(c, Vec3::new(0.75, ch - 0.025, len - 0.02), rot, col, round.min(0.1), &[Vec3::NEG_Y, -out]);
            }
            y += ch;
        }
    }
    let slope = (STAIR_RISE / STAIR_RUN).atan();
    for sx in [-1.0f32, 1.0] {
        let segs = 14;
        let run = TIERS[4] + (TIER_H * 5.0 / STAIR_RISE) * STAIR_RUN - TIERS[4];
        let len = (run / segs as f32) / slope.cos();
        for j in 0..segs {
            seed += 1;
            let f = (j as f32 + 0.5) / segs as f32;
            let center = Vec3::new(TEMPLE.x + sx * (STAIR_W + 0.45), base + f * TIER_H * 5.0 + 0.25, stair_front + f * run);
            let fallen = if sx > 0.0 && (3..6).contains(&j) { 0.9 } else { 0.0 };
            let Some((c, rot, col, round)) = weathered(seed, center, fallen) else { continue };
            st.block(c, Vec3::new(0.86, 0.7, len + 0.05), rot * Quat::from_rotation_x(-slope), col, round.min(0.1));
        }
    }
    st.weather();
    parts.push(st);

    // The shrine on the summit.
    let mut sh = Masonry::default();
    let floor = top_y + 0.05;
    let (hx, hz) = (3.6, 3.1);
    let course = 0.45;
    let wall = 0.8;
    for c in 0..8 {
        let y = floor + c as f32 * course;
        for side in 0..4 {
            let (along, out, half_len, dist) = match side {
                0 => (Vec3::X, Vec3::NEG_Z, hx, hz),
                1 => (Vec3::Z, Vec3::X, hz, hx),
                2 => (Vec3::NEG_X, Vec3::Z, hx, hz),
                _ => (Vec3::NEG_Z, Vec3::NEG_X, hz, hx),
            };
            let through = (side + c) % 2 == 0;
            let half = half_len - if through { 0.0 } else { wall };
            let mut t = -half;
            while t < half - 0.05 {
                seed += 1;
                let len = (0.7 + hash(seed + 200) * 0.6).min(half - t);
                let (lo, hi) = (t, t + len);
                t += len + 0.02;
                // The doorway in front (between its jambs, up to the
                // lintel), small windows in the sides.
                let holes: &[(f32, f32)] = match side {
                    0 if c < 5 => &[(-1.3, 1.3)],
                    1 | 3 if (2..4).contains(&c) => &[(-0.3, 0.3)],
                    _ => &[],
                };
                for (a, b) in cut(lo, hi, holes) {
                    seed += 1;
                    let center = TEMPLE * Vec3::new(1.0, 0.0, 1.0) + along * ((a + b) * 0.5) + out * (dist - wall * 0.5) + Vec3::Y * (y + course * 0.5);
                    let Some((p, rot, col, round)) = weathered(seed, center, 0.0) else { continue };
                    // All faces kept: the shrine has no core behind its walls.
                    sh.block_hiding(p, along.abs() * (b - a - 0.02) + Vec3::Y * course + out.abs() * wall, rot, col, round.min(0.08), &[]);
                }
            }
        }
    }
    // The door: tall jamb stones, a threshold and a heavy lintel.
    let front = TEMPLE * Vec3::new(1.0, 0.0, 1.0) - Vec3::Z * (hz - wall * 0.5);
    for sx in [-1.0f32, 1.0] {
        sh.block(front + Vec3::new(sx * 1.07, floor + 5.0 * course * 0.5, -0.03), Vec3::new(0.44, 5.0 * course - 0.02, wall + 0.06), Quat::from_rotation_y(sx * 0.01), srgb(0.88, 0.87, 0.83), 0.05);
    }
    sh.block(front + Vec3::new(0.0, floor + 0.05, -0.1), Vec3::new(1.7, 0.14, wall + 0.25), Quat::IDENTITY, srgb(0.8, 0.78, 0.74), 0.04);
    sh.block(front + Vec3::Y * (floor + 5.0 * course + 0.2), Vec3::new(3.2, 0.42, wall + 0.14), Quat::from_rotation_z(0.012), srgb(0.9, 0.88, 0.84), 0.06);
    // Corbelled roof: courses stepping in, then a capstone.
    let roof_y = floor + 8.0 * course;
    for c in 0..4 {
        let inset = c as f32 * 0.38 - 0.15;
        let y = roof_y + c as f32 * 0.4;
        seed += 1;
        for side in 0..4 {
            let (along, out, half_len, dist) = match side {
                0 => (Vec3::X, Vec3::NEG_Z, hx - inset, hz - inset),
                1 => (Vec3::Z, Vec3::X, hz - inset, hx - inset),
                2 => (Vec3::NEG_X, Vec3::Z, hx - inset, hz - inset),
                _ => (Vec3::NEG_Z, Vec3::NEG_X, hz - inset, hx - inset),
            };
            let mut t = -half_len;
            while t < half_len - 0.05 {
                seed += 1;
                let len = (0.8 + hash(seed) * 0.6).min(half_len - t);
                let center = TEMPLE * Vec3::new(1.0, 0.0, 1.0) + along * (t + len * 0.5) + out * (dist - 0.45) + Vec3::Y * (y + 0.2);
                t += len + 0.02;
                let Some((p, rot, col, round)) = weathered(seed, center, 0.0) else { continue };
                sh.block_hiding(p, along.abs() * (len - 0.02) + Vec3::Y * 0.4 + out.abs() * 0.9, rot, col, round.min(0.08), &[]);
            }
        }
    }
    let cap_y = roof_y + 4.0 * 0.4;
    sh.block(TEMPLE * Vec3::new(1.0, 0.0, 1.0) + Vec3::Y * (cap_y + 0.15), Vec3::new((hx - 1.5) * 2.0, 0.32, (hz - 1.5) * 2.0), Quat::IDENTITY, srgb(0.9, 0.9, 0.86), 0.08);
    // Roof comb: a thin pierced wall along the ridge.
    for c in 0..6 {
        let y = cap_y + 0.3 + c as f32 * 0.4;
        let half = 2.6 - c as f32 * 0.25;
        let mut t = -half;
        while t < half - 0.05 {
            seed += 1;
            let len = (0.55 + hash(seed) * 0.3).min(half - t);
            let (lo, hi) = (t, t + len);
            t += len + 0.02;
            // Three square openings through the comb.
            let holes: &[(f32, f32)] = if (1..4).contains(&c) { &[(-1.65, -1.05), (-0.3, 0.3), (1.05, 1.65)] } else { &[] };
            for (a, b) in cut(lo, hi, holes) {
                seed += 1;
                let mid = (a + b) * 0.5;
                let center = TEMPLE * Vec3::new(1.0, 0.0, 1.0) + Vec3::new(mid, y + 0.2, 0.0);
                let Some((p, rot, col, round)) = weathered(seed, center, if c == 5 && mid > 0.5 { 0.9 } else { 0.0 }) else { continue };
                sh.block_hiding(p, Vec3::new(b - a - 0.02, 0.4, 0.5), rot, col, round.min(0.08), &[]);
            }
        }
    }
    // The dark chamber inside: no sun reaches it and little sky, so its
    // walls are near black seen through the doorway.
    {
        let c = TEMPLE * Vec3::new(1.0, 0.0, 1.0) + Vec3::Y * (floor + 4.0 * course);
        let size = Vec3::new((hx - wall) * 2.0 - 0.2, 8.0 * course - 0.1, (hz - wall) * 2.0 - 0.2);
        let mut room = Mesh::default();
        room.add_box(Vec3::ZERO, size, Quat::IDENTITY, Vec4::ONE);
        // Turn the box inside out so its walls face the doorway.
        for tri in room.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        for v in &mut room.vertices {
            v.normal = (-Vec3::from(v.normal)).into();
        }
        sh.full.append(&room, Mat4::from_translation(c), srgb(0.1, 0.095, 0.09));
        sh.low.append(&room, Mat4::from_translation(c), srgb(0.1, 0.095, 0.09));
    }
    // The shrine floor, and an altar inside.
    sh.block(TEMPLE * Vec3::new(1.0, 0.0, 1.0) + Vec3::Y * floor, Vec3::new(hx * 2.0 - 0.2, 0.12, hz * 2.0 - 0.2), Quat::IDENTITY, srgb(0.7, 0.68, 0.64), 0.03);
    sh.block(TEMPLE * Vec3::new(1.0, 0.0, 1.0) + Vec3::new(0.0, floor + 0.45, 0.8), Vec3::new(1.6, 0.8, 0.9), Quat::from_rotation_y(0.04), srgb(0.85, 0.83, 0.8), 0.08);
    sh.weather();
    parts.push(sh);
    parts
}

/// The path of a root growing from `start` across the temple: along the
/// terraces, over each edge and down the face below, then out over the
/// ground. Tube points with a tapering radius.
fn temple_root(start: Vec3, dir: Vec2, r0: f32, seed: u32) -> Vec<(Vec3, f32)> {
    let mut pts = Vec::new();
    let mut p = Vec2::new(start.x, start.z);
    let mut d = dir.normalize();
    let mut traveled = 0.0;
    let mut on_ground = 0.0;
    let surface = |p: Vec2| temple_top(p.x, p.y).unwrap_or_else(|| height(p.x, p.y));
    let mut y = surface(p);
    let budget = 26.0 + hash(seed) * 10.0;
    while traveled < budget && on_ground < 2.5 + hash(seed + 1) * 3.0 {
        // Tapering, with knobs and swellings along the way.
        let knob = 1.0 + 0.16 * (traveled * 2.3 + seed as f32).sin() + 0.1 * (traveled * 5.7 + seed as f32 * 1.3).sin();
        let r = (r0 * (1.0 - traveled / budget * 0.8)).max(0.04) * knob;
        pts.push((Vec3::new(p.x, y + r * 0.6, p.y), r));
        // Wander.
        let turn = (fbm(Vec3::new(traveled * 0.4, seed as f32 * 3.1, 0.0))) * 0.5;
        d = Vec2::new(d.x * turn.cos() - d.y * turn.sin(), d.x * turn.sin() + d.y * turn.cos()).normalize();
        let next = p + d * 0.35;
        let ny = surface(next);
        if ny < y - 0.4 {
            // Over the edge: bend out, then hug the face down to the next level.
            let edge = p + d * 0.25;
            pts.push((Vec3::new(edge.x, y + r * 0.3, edge.y), r));
            let face = edge + d * (r * 0.7 + 0.08);
            let mut fy = y - r;
            // Creep sideways along the face as it goes down.
            let side = Vec2::new(-d.y, d.x);
            let drift = (hash(seed + (traveled * 10.0) as u32) - 0.5) * 0.5;
            let mut lateral = 0.0;
            while fy > ny + r {
                lateral += drift * 0.4 + (fy * 1.7 + seed as f32).sin() * 0.06;
                let at = face + side * lateral;
                pts.push((Vec3::new(at.x, fy, at.y), r));
                fy -= 0.4;
                traveled += 0.4;
            }
            p = face + side * lateral + d * (r * 0.8);
            y = surface(p);
        } else {
            p = next;
            y = y + (ny - y).clamp(-0.4, 0.4);
            traveled += 0.35;
        }
        if temple_top(p.x, p.y).is_none() {
            on_ground += 0.35;
        }
    }
    pts
}

/// The strangler fig on the temple's upper tier: a fused, buttressed trunk
/// and roots pouring over the terraces. Returns (wood, leaves).
fn strangler_fig(at: Vec3, lod: u32) -> (Mesh, Mesh) {
    let mut s = Sculpt::new();
    let bark = srgb(0.8, 0.78, 0.72);
    // Trunk: several stems twisted together.
    let h = 9.0;
    for st in 0..4u32 {
        let a = st as f32 / 4.0 * TAU;
        let pts: Vec<Vec3> = (0..=4).map(|i| {
            let t = i as f32 / 4.0;
            let aa = a + t * 1.6;
            Vec3::new(aa.cos() * 0.35 * (1.0 - t * 0.5), h * t - 0.3, aa.sin() * 0.35 * (1.0 - t * 0.5))
        }).collect();
        for w in pts.windows(2) {
            s.add(Shape::capsule(w[0], w[1], 0.26, 0.2), bark).blend(0.3).noise(0.03, 3.0);
        }
    }
    let mut tips = Vec::new();
    for l in 0..5u32 {
        let a = (l as f32 + hash(l + 900) * 0.5) / 5.0 * TAU;
        let dir = Vec3::new(a.cos() * 0.8, 0.6, a.sin() * 0.8).normalize();
        limb(&mut s, &mut tips, Vec3::new(0.0, h - 0.5, 0.0), dir, 4.5, 0.32, 3, 7700 + l * 31, bark, 0.7);
    }
    let mut wood = s.mesh([0.11, 0.24, 0.5][lod.min(2) as usize]);
    // Roots, in world space relative to the trunk's base.
    let sides = [5, 4, 3][lod.min(2) as usize];
    let root_col = |t: f32, n: Vec3| (srgb(0.75, 0.72, 0.66) * (0.7 + 0.3 * n.y.max(0.0)) * (1.0 - 0.25 * t)).lerp(srgb(0.45, 0.6, 0.25), smooth(0.6, 1.0, n.y) * 0.5).with_w(1.0);
    let count = [22, 12, 6][lod.min(2) as usize];
    for r in 0..count {
        let a = (r as f32 + hash(r + 500) * 0.7) / count as f32 * TAU;
        let dir = Vec2::new(a.cos(), a.sin());
        let start = at + Vec3::new(dir.x * 0.4, 0.0, dir.y * 0.4);
        let pts = temple_root(start, dir, 0.09 + hash(r + 510).powi(2) * 0.16, r * 7 + 3);
        let local: Vec<(Vec3, f32)> = pts.iter().map(|(p, rad)| (*p - at, *rad)).collect();
        tube(&mut wood, &local, sides, root_col);
    }
    // Aerial roots dropping straight from the limbs.
    if lod < 2 {
        for v in 0..6u32 {
            let tip = tips[(hash(v + 600) * tips.len() as f32) as usize % tips.len()].0;
            let w = at + tip;
            let ground = temple_top(w.x, w.z).unwrap_or_else(|| height(w.x, w.z)) - at.y;
            tube(&mut wood, &liana(tip, Vec3::new(tip.x, ground, tip.z), v + 610, 0.05), sides.min(5), root_col);
        }
    }
    let center = tips.iter().map(|t| t.1).sum::<Vec3>() / tips.len().max(1) as f32;
    let mut m = Mesh::default();
    let mut k = 4242u32;
    let lod = lod.min(2) as usize;
    for (from, to, len) in &tips {
        let cards = ((16.0 + len * 5.0) as u32) / [1, 3, 9][lod];
        for _ in 0..cards.max(1) {
            k += 5;
            let t = hash(k + 1).sqrt();
            let p = from.lerp(*to, 0.2 + 0.8 * t) + sphere_dir(k) * Vec3::new(1.0, 0.5, 1.0) * 1.2;
            let q = Quat::from_rotation_y(hash(k + 4) * TAU) * Quat::from_rotation_x(-FRAC_PI_2 * hash(k + 5).sqrt() * 0.85);
            let size = (0.75 + hash(k + 6) * 0.3) * [1.0, 1.7, 2.8][lod];
            let out = p - center;
            let ao = (0.5 + 0.5 * smooth(0.0, 4.0, out.length())) * (0.7 + 0.3 * smooth(-2.0, 1.5, out.y));
            let col = (Vec4::ONE * ao * (0.9 + hash(k + 8) * 0.2)).with_w(1.0);
            card(&mut m, p, q * Vec3::X * size, q * Vec3::Y * size, out.normalize_or(Vec3::Y) * 0.6 + Vec3::Y, col, col);
        }
    }
    (wood, m)
}

/// A carved stela: a tall slab with a framed panel of glyph blocks and
/// rings in low relief, its top broken off at an angle.
fn stela(seed: u32) -> Sculpt {
    let mut s = Sculpt::new();
    let c = srgb(0.93, 0.92, 0.88);
    let h = 2.6 + hash(seed) * 0.8;
    s.add(Shape::rounded_box(Vec3::new(1.1, h, 0.45), 0.06), c).at(Vec3::new(0.0, h * 0.5 - 0.3, 0.0)).noise(0.012, 6.0);
    // Recessed panel with raised glyphs left inside.
    s.subtract(Shape::rounded_box(Vec3::new(0.86, h - 0.9, 0.12), 0.02)).at(Vec3::new(0.0, h * 0.5 - 0.15, -0.24));
    let rows = ((h - 1.0) / 0.3) as u32;
    for r in 0..rows {
        for col in 0..2u32 {
            let k = seed * 31 + r * 2 + col;
            let p = Vec3::new(-0.2 + col as f32 * 0.4, 0.5 + r as f32 * 0.3, -0.19);
            if hash(k) < 0.5 {
                s.add(Shape::rounded_box(Vec3::new(0.3, 0.22, 0.08), 0.03), c).at(p).blend(0.01);
                s.subtract(Shape::rounded_box(Vec3::new(0.16, 0.05, 0.1), 0.01)).at(p + Vec3::new(0.0, (hash(k + 1) - 0.5) * 0.08, -0.04));
            } else {
                s.add(Shape::torus(0.09, 0.025), c).at(p).rotated(Quat::from_rotation_x(FRAC_PI_2)).blend(0.01);
            }
        }
    }
    // Broken top.
    let tilt = Quat::from_rotation_z(0.25 + hash(seed + 5) * 0.3);
    s.subtract(Shape::rounded_box(Vec3::new(3.0, 1.0, 2.0), 0.0)).at(Vec3::new(0.0, h - 0.1, 0.0)).rotated(tilt).noise(0.04, 4.0);
    s
}

/// A fallen block or column piece for the rubble around the temple.
fn rubble_block(seed: u32) -> Mesh {
    let mut s = Sculpt::new();
    let size = Vec3::new(0.9 + hash(seed) * 0.7, 0.5 + hash(seed + 1) * 0.2, 0.7 + hash(seed + 2) * 0.2);
    s.add(Shape::rounded_box(size, 0.08), Vec4::ONE).noise(0.03, 3.0);
    // Chipped corners.
    for c in 0..2u32 {
        let d = sphere_dir(seed * 7 + c) * size * 0.5;
        s.subtract(Shape::sphere(0.18 + hash(seed + c + 9) * 0.15)).at(d).noise(0.04, 5.0);
    }
    s.paint(Shape::rounded_box(Vec3::new(size.x * 1.2, 0.2, size.z * 1.2), 0.1), srgb(0.5, 0.66, 0.28)).at(Vec3::Y * size.y * 0.5).blend(0.1).noise(0.1, 4.0);
    s.mesh(0.05)
}

/// A mossy boulder.
fn boulder(seed: u32, cell: f32) -> Mesh {
    let mut s = Sculpt::new();
    let r = Vec3::new(1.2 + hash(seed) * 0.6, 0.8 + hash(seed + 1) * 0.4, 1.0 + hash(seed + 2) * 0.4);
    s.add(Shape::ellipsoid(r), Vec4::ONE).noise(0.14, 1.3);
    for f in 0..3u32 {
        let n = (sphere_dir(seed * 17 + f) * Vec3::new(1.0, 0.5, 1.0) + Vec3::Y * 0.4).normalize();
        let depth = (r * n).length() * (0.72 + hash(seed * 5 + f) * 0.18);
        s.subtract(Shape::rounded_box(Vec3::new(6.0, 2.0, 6.0), 0.0)).at(n * (depth + 1.0)).rotated(Quat::from_rotation_arc(Vec3::Y, n)).blend(0.08).noise(0.03, 3.0);
    }
    s.paint(Shape::ellipsoid(Vec3::new(r.x * 1.3, r.y * 0.7, r.z * 1.3)), srgb(0.42, 0.58, 0.22)).at(Vec3::new(0.0, r.y * 0.8, 0.0)).blend(0.2).noise(0.3, 2.0);
    s.mesh(cell)
}

/// A lily pad (radius 1, notched, edges turned up a little) appended at
/// `at` with `radius` and `yaw`.
fn lily_pad(m: &mut Mesh, at: Vec3, radius: f32, yaw: f32, color: Vec4) {
    let segs = 18;
    let notch = 0.32;
    let base = m.vertices.len() as u32;
    m.vertices.push(Vertex::new(at, Vec3::Y, Vec2::splat(0.5)).with_color((color * 0.9).with_w(1.0)));
    for i in 0..=segs {
        let a = yaw + notch + (TAU - notch * 2.0) * i as f32 / segs as f32;
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let lift = 0.04 * radius * (1.0 + (a * 5.0).sin() * 0.5);
        let p = at + dir * radius + Vec3::Y * lift;
        // Veins radiate from the middle: a little darker at the rim.
        m.vertices.push(Vertex::new(p, (Vec3::Y * 3.0 - dir).normalize(), Vec2::ZERO).with_color((color * (0.8 + 0.15 * ((i * 7) % 3) as f32 * 0.5)).with_w(1.0)));
    }
    for i in 0..segs {
        // Seen from above: counter-clockwise is center, next, this one.
        m.indices.extend_from_slice(&[base, base + 2 + i, base + 1 + i]);
    }
}

/// A water lily flower: two rings of pointed petals around a yellow heart.
fn lily_flower(pink: bool, cell: f32) -> Mesh {
    let mut s = Sculpt::new();
    let petal = if pink { srgb(0.95, 0.6, 0.72) } else { srgb(0.97, 0.95, 0.92) };
    for ring in 0..2u32 {
        let n = 8;
        for i in 0..n {
            let a = (i as f32 + ring as f32 * 0.5) / n as f32 * TAU;
            let out = Vec3::new(a.cos(), 0.0, a.sin());
            let tilt = if ring == 0 { 0.45 } else { 0.9 };
            let tip = out * (0.12 - ring as f32 * 0.03) + Vec3::Y * (0.05 + 0.1 * tilt);
            s.add(Shape::capsule(Vec3::Y * 0.02, tip, 0.02, 0.008), petal).blend(0.01);
        }
    }
    s.add(Shape::sphere(0.03), srgb(0.95, 0.75, 0.15)).at(Vec3::Y * 0.06).blend(0.01);
    s.mesh(cell)
}

/// A fallen trunk, broken at both ends, cushioned with moss along the
/// top and grown with bracket fungi. Lies along x.
fn fallen_log(seed: u32) -> Sculpt {
    let mut s = Sculpt::new();
    let len = 5.0 + hash(seed) * 4.0;
    let r = 0.32 + hash(seed + 1) * 0.2;
    let bark = srgb(0.72, 0.7, 0.66);
    let a = Vec3::new(-len * 0.5, 0.0, 0.0);
    let b = Vec3::new(len * 0.5, (hash(seed + 2) - 0.5) * 0.2, (hash(seed + 3) - 0.5) * 0.5);
    s.add(Shape::capsule(a, b, r, r * 0.8), bark).noise(r * 0.08, 2.5);
    // A snapped-off branch stub or two.
    for k in 0..2u32 {
        let at = a.lerp(b, 0.3 + hash(seed * 5 + k) * 0.5);
        let d = deflect(Vec3::Y, 1.0, seed * 7 + k);
        s.add(Shape::capsule(at, at + d * (0.4 + hash(seed + k + 9) * 0.5), r * 0.35, r * 0.2), bark).blend(0.1);
    }
    // Ragged broken ends.
    for (end, dir) in [(a, Vec3::NEG_X), (b, Vec3::X)] {
        s.subtract(Shape::rounded_box(Vec3::new(0.6, 2.0, 2.0), 0.0)).at(end + dir * 0.32).rotated(Quat::from_rotation_y((hash(seed + 20) - 0.5) * 0.6)).noise(0.08, 5.0);
    }
    // Moss along the top, and bracket fungi on the sides.
    s.paint(Shape::capsule(a + Vec3::Y * r, b + Vec3::Y * r, r * 0.9, r * 0.8), srgb(0.42, 0.62, 0.2)).blend(0.15).noise(0.12, 3.0);
    for f in 0..3 + (hash(seed + 30) * 4.0) as u32 {
        let k = seed * 31 + f;
        let at = a.lerp(b, 0.15 + hash(k) * 0.7);
        let side = if hash(k + 1) < 0.5 { 1.0 } else { -1.0 };
        let c = if hash(k + 2) < 0.6 { srgb(0.85, 0.78, 0.6) } else { srgb(0.85, 0.5, 0.2) };
        let size = 0.12 + hash(k + 3) * 0.12;
        s.add(Shape::ellipsoid(Vec3::new(size, size * 0.25, size * 0.8)), c).at(at + Vec3::new(0.0, (hash(k + 4) - 0.3) * r, side * r * 0.95)).blend(0.03);
    }
    s
}

// ---- Building the scene ----

/// Each tree's own shade of green: yellow-greens, blue-greens, dark
/// glossy crowns and the occasional one flushing with young leaves.
fn crown_tint(mut m: Material, seed: u32) -> Material {
    const TINTS: [Vec3; 6] = [
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(1.12, 1.08, 0.78),
        Vec3::new(0.84, 0.95, 1.02),
        Vec3::new(0.8, 0.85, 0.8),
        Vec3::new(1.05, 1.02, 0.9),
        Vec3::new(1.25, 1.05, 0.7),
    ];
    let t = TINTS[(hash(seed * 7 + 3) * 5.0 + if hash(seed + 11) < 0.07 { 1.0 } else { 0.0 }) as usize % 6];
    let shade = 0.92 + hash(seed * 5 + 1) * 0.16;
    m.base_color = (t * shade).extend(1.0);
    m
}

struct Firefly {
    entity: Entity,
    base: Vec3,
    phase: f32,
}

struct Scene {
    water: Entity,
    fireflies: Vec<Firefly>,
    braziers: Vec<(Entity, Entity, f32)>,
}

fn build(renderer: &mut Renderer, world: &mut World) -> Scene {
    let tex = |renderer: &mut Renderer, px: Vec<u8>, n: usize| renderer.add_texture(&px, n as u32, n as u32);
    // Ground layers, in this order: mud, leaf litter, mossy rock.
    let mud = tex(renderer, mud_texture(), MAT_TEX);
    tex(renderer, litter_texture(), MAT_TEX);
    let moss_rock = tex(renderer, moss_rock_texture(), MAT_TEX);
    let stone_tex = tex(renderer, temple_stone_texture(), MAT_TEX);
    let bark_tex = tex(renderer, jungle_bark_texture(), MAT_TEX);
    let canopy_tex = tex(renderer, canopy_texture(), FOLIAGE_TEX);
    let frond_tex = tex(renderer, frond_texture(), FOLIAGE_TEX);
    let fern_tex = tex(renderer, fern_texture(), FOLIAGE_TEX);
    let ear_tex = tex(renderer, elephant_ear_texture(), FOLIAGE_TEX);
    let vine_tex = tex(renderer, vine_texture(), FOLIAGE_TEX);
    let grass_tex = tex(renderer, jungle_grass_texture(), FOLIAGE_TEX);

    let ground_mat = match mud {
        Some(t) => Material::layered(t, 3.0).with_texture_bump(0.015),
        None => Material::color(0.3, 0.25, 0.15),
    };
    for tz in 0..TERRAIN_TILES {
        for tx in 0..TERRAIN_TILES {
            let full = renderer.add_mesh(&terrain_tile(tx, tz, 48, 0.6));
            let mid = renderer.add_mesh(&terrain_tile(tx, tz, 18, 1.5));
            let far = renderer.add_mesh(&terrain_tile(tx, tz, 7, 4.0));
            renderer.set_lod(full, Some(mid), 70.0);
            renderer.set_lod(mid, Some(far), 150.0);
            world.spawn((Transform::default(), MeshRenderer::new(full, ground_mat)));
        }
    }
    let textured = |t: Option<TextureHandle>, tile: f32, bump: f32, rough: f32| {
        let m = Material::color(1.0, 1.0, 1.0).with_roughness(rough);
        match t {
            Some(t) => m.with_triplanar_texture(t, tile).with_texture_bump(bump),
            None => m,
        }
    };
    let stone = textured(stone_tex, 2.2, 0.016, 0.88);
    let bark = textured(bark_tex, 1.6, 0.02, 0.9);
    let foliage = |t: Option<TextureHandle>, translucency: f32, wind: f32| {
        let mut m = Material::color(1.0, 1.0, 1.0).with_roughness(0.65).with_translucency(translucency).with_wind(wind);
        if let Some(t) = t {
            m = m.with_texture(t).with_cutout(0.5);
        }
        m
    };

    // The river.
    let plane = renderer.add_mesh(&Mesh::plane(1.0));
    let water_mat = match tex(renderer, water_depth_texture(MAT_TEX), MAT_TEX) {
        Some(t) => Material::water(0.05, 0.11, 0.07).with_water_depth(t, TERRAIN_SIZE, 3.0),
        None => Material::water(0.05, 0.11, 0.07),
    };
    let water = world.spawn((
        Transform::from_translation(Vec3::new(0.0, WATER_LEVEL, 0.0)).with_scale(Vec3::new(TERRAIN_SIZE, 1.0, TERRAIN_SIZE)),
        MeshRenderer::new(plane, water_mat).without_shadows(),
    ));

    // The temple, part by part, each with a plain-box version for distance.
    for part in temple() {
        let full = renderer.add_mesh(&part.full);
        let low = renderer.add_mesh(&part.low);
        renderer.set_lod(full, Some(low), 45.0);
        world.spawn((Transform::default(), MeshRenderer::new(full, stone)));
    }
    // The strangler fig on the right front of the fourth tier.
    let fig_at = TEMPLE + Vec3::new(TIERS[3] - 1.3, 0.0, -(TIERS[3] - 1.4));
    let fig_at = Vec3::new(fig_at.x, temple_top(fig_at.x, fig_at.z).unwrap_or(TEMPLE.y), fig_at.z);
    {
        let levels: Vec<(Mesh, Mesh)> = (0..3).map(|l| strangler_fig(fig_at, l)).collect();
        let wood = lod_chain(renderer, &[&levels[0].0, &levels[1].0, &levels[2].0], &[40.0, 90.0]);
        let leaves = lod_chain(renderer, &[&levels[0].1, &levels[1].1, &levels[2].1], &[45.0, 100.0]);
        world.spawn((Transform::from_translation(fig_at), MeshRenderer::new(wood, bark)));
        world.spawn((Transform::from_translation(fig_at), MeshRenderer::new(leaves, foliage(canopy_tex, 0.7, 0.04))));
    }
    // Roots from the jungle behind, creeping over the back and left side.
    {
        let mut roots = Mesh::default();
        for r in 0..9u32 {
            let a = 1.2 + r as f32 * 0.25 + hash(r + 40) * 0.2;
            let start = TEMPLE + Vec3::new(-TIERS[r as usize % 3 + 1] + 0.8, 0.0, TIERS[r as usize % 3 + 1] - 0.8);
            let start = Vec3::new(start.x + (hash(r) - 0.5) * 3.0, 0.0, start.z);
            let start = start.with_y(temple_top(start.x, start.z).unwrap_or(TEMPLE.y));
            let pts = temple_root(start, Vec2::new(-a.cos(), a.sin()), 0.12 + hash(r + 50) * 0.1, r * 11 + 70);
            tube(&mut roots, &pts, 6, |t, n| (srgb(0.72, 0.68, 0.6) * (0.7 + 0.3 * n.y.max(0.0)) * (1.0 - 0.2 * t)).with_w(1.0));
        }
        let h = renderer.add_mesh(&roots);
        world.spawn((Transform::default(), MeshRenderer::new(h, bark).with_cull_distance(160.0)));
    }
    // Vine curtains down the tier faces, and moss tufts on the terraces.
    {
        let mut vines = Mesh::default();
        let mut k = 0u32;
        for (t, hw) in TIERS.iter().enumerate() {
            let y = temple_base() + (t + 1) as f32 * TIER_H + 0.1;
            for side in 0..4 {
                let (along, out) = match side {
                    0 => (Vec3::X, Vec3::NEG_Z),
                    1 => (Vec3::Z, Vec3::X),
                    2 => (Vec3::NEG_X, Vec3::Z),
                    _ => (Vec3::NEG_Z, Vec3::NEG_X),
                };
                let n = (hw * 0.9) as u32;
                for i in 0..n {
                    k += 1;
                    if hash(k + 3000) > 0.45 {
                        continue;
                    }
                    let f = (i as f32 + hash(k) * 0.8) / n as f32 * 2.0 - 1.0;
                    let pos = along * f * (hw - 0.6);
                    if side == 0 && pos.x.abs() < STAIR_W + 1.2 {
                        continue;
                    }
                    let top = TEMPLE * Vec3::new(1.0, 0.0, 1.0) + pos + out * (hw + 0.16) + Vec3::Y * y;
                    if collapse_at(top) > 0.5 {
                        continue;
                    }
                    vine_curtain(&mut vines, top, along, out, 1.0 + hash(k + 1) * 1.8, TIER_H * (0.6 + hash(k + 2) * 0.6), k);
                }
            }
        }
        // Built in world space, so no wind: it sways by height above the origin.
        let h = renderer.add_mesh(&vines);
        world.spawn((Transform::default(), MeshRenderer::new(h, foliage(vine_tex, 0.6, 0.0)).with_cull_distance(120.0)));
    }

    // Rubble and stelae around the base.
    let rubble: Vec<MeshHandle> = (0..4).map(|i| {
        let full = rubble_block(i + 1);
        let mut low = Mesh::default();
        let (lo, hi) = full.bounds();
        low.add_box((lo + hi) * 0.5, hi - lo, Quat::IDENTITY, srgb(0.85, 0.9, 0.8));
        mesh_lod(renderer, &full, &low, 30.0)
    }).collect();
    let place_rubble = |world: &mut World, center: Vec3, spread: f32, count: u32, seed: u32| {
        for i in 0..count {
            let k = seed + i * 7;
            let off = Vec2::new(hash(k) - 0.5, hash(k + 1) - 0.5) * spread;
            let (x, z) = (center.x + off.x, center.z + off.y);
            if temple_top(x, z).is_some() {
                continue;
            }
            let y = height(x, z);
            let rot = Quat::from_rotation_y(hash(k + 2) * TAU) * Quat::from_rotation_x((hash(k + 3) - 0.5) * 0.8) * Quat::from_rotation_z((hash(k + 4) - 0.5) * 0.8);
            world.spawn((Transform::from_translation(Vec3::new(x, y + 0.05, z)).with_rotation(rot), MeshRenderer::new(rubble[(k % 4) as usize], stone)));
        }
    };
    place_rubble(world, TEMPLE + Vec3::new(13.5, 0.0, -11.5), 9.0, 30, 100);
    place_rubble(world, TEMPLE + Vec3::new(-11.0, 0.0, 15.0), 8.0, 24, 300);
    place_rubble(world, TEMPLE + Vec3::new(0.0, 0.0, -26.0), 30.0, 26, 500);
    let stelae: Vec<MeshHandle> = (0..3).map(|i| sculpt_lod(renderer, &stela(i + 1), 0.025, 0.08, 30.0)).collect();
    let stair_front = TEMPLE.z - TIERS[4] - (TIER_H * 5.0 / STAIR_RISE) * STAIR_RUN;
    for (i, (x, dz, lean)) in [(-5.5f32, -3.0f32, 0.0f32), (5.8, -3.5, 0.12), (-9.0, -9.0, -0.08), (9.5, -12.0, 0.25)].iter().enumerate() {
        let (px, pz) = (TEMPLE.x + x, stair_front + dz);
        let rot = Quat::from_rotation_y(0.05 * i as f32) * Quat::from_rotation_z(*lean);
        world.spawn((Transform::from_translation(Vec3::new(px, height(px, pz), pz)).with_rotation(rot), MeshRenderer::new(stelae[i % 3], stone)));
    }
    // A paved causeway from the river to the stair, mostly overgrown.
    {
        let mut slabs = Masonry::default();
        let mut z = river_z(TEMPLE.x) + 3.0;
        let mut k = 7000u32;
        while z < stair_front - 0.3 {
            let mut x = -2.0;
            let d = 0.8 + hash(k) * 0.5;
            while x < 2.0 {
                k += 1;
                let w = (0.8 + hash(k + 1) * 0.6).min(2.0 - x);
                let (cx, cz) = (TEMPLE.x + x + w * 0.5, z + d * 0.5);
                x += w + 0.04;
                if hash(k + 2) < 0.3 {
                    continue;
                }
                let y = height(cx, cz);
                if y < WATER_LEVEL + 0.2 {
                    continue;
                }
                let Some((p, rot, col, round)) = weathered(k, Vec3::new(cx, y - 0.04, cz), 0.0) else { continue };
                slabs.block(p, Vec3::new(w - 0.04, 0.2, d - 0.04), rot * Quat::from_rotation_x((hash(k + 3) - 0.5) * 0.08), col, round.min(0.08));
            }
            z += d + 0.04;
        }
        slabs.weather();
        let full = renderer.add_mesh(&slabs.full);
        let low = renderer.add_mesh(&slabs.low);
        renderer.set_lod(full, Some(low), 40.0);
        world.spawn((Transform::default(), MeshRenderer::new(full, stone)));
    }

    // Braziers flanking the shrine door, lit at night.
    let glow = renderer.add_mesh(&Mesh::sphere(12, 8));
    let bowl = {
        let mut s = Sculpt::new();
        s.add(Shape::cylinder(0.5, 0.18, 0.32, 0.05), srgb(0.6, 0.55, 0.5)).at(Vec3::Y * 0.25);
        s.subtract(Shape::cylinder(0.3, 0.12, 0.26, 0.04)).at(Vec3::Y * 0.5);
        s.add(Shape::cylinder(0.25, 0.22, 0.14, 0.03), srgb(0.6, 0.55, 0.5));
        renderer.add_mesh(&s.mesh(0.025))
    };
    let mut braziers = Vec::new();
    let top_y = temple_base() + TIER_H * 5.0 + 0.05;
    for (i, x) in [-1.5f32, 1.5].iter().enumerate() {
        let p = Vec3::new(TEMPLE.x + x, top_y + 0.12, TEMPLE.z - 3.1 - 0.9);
        world.spawn((Transform::from_translation(p), MeshRenderer::new(bowl, stone)));
        let g = world.spawn((Transform::from_translation(p + Vec3::Y * 0.55).with_uniform_scale(0.22), MeshRenderer::new(glow, Material::color(1.0, 0.55, 0.2).with_emissive(0.0)).without_shadows()));
        let l = world.spawn((Transform::from_translation(p + Vec3::Y * 0.9), PointLight { color: Vec3::new(1.0, 0.55, 0.25), intensity: 0.0, range: 12.0 }));
        braziers.push((l, g, i as f32 * 3.7));
    }

    // ---- The jungle ----
    let emergents: Vec<(MeshHandle, MeshHandle)> = (0..4)
        .map(|i| {
            let lv: Vec<(Mesh, Mesh)> = (0..3).map(|l| rainforest_tree(i * 5 + 3, l, true)).collect();
            (lod_chain(renderer, &[&lv[0].0, &lv[1].0, &lv[2].0], &[32.0, 85.0]), lod_chain(renderer, &[&lv[0].1, &lv[1].1, &lv[2].1], &[40.0, 100.0]))
        })
        .collect();
    let understory: Vec<(MeshHandle, MeshHandle)> = (0..4)
        .map(|i| {
            let lv: Vec<(Mesh, Mesh)> = (0..3).map(|l| rainforest_tree(i * 7 + 40, l, false)).collect();
            (lod_chain(renderer, &[&lv[0].0, &lv[1].0, &lv[2].0], &[22.0, 60.0]), lod_chain(renderer, &[&lv[0].1, &lv[1].1, &lv[2].1], &[30.0, 75.0]))
        })
        .collect();
    let palms: Vec<(MeshHandle, MeshHandle)> = (0..4)
        .map(|i| {
            let lv: Vec<(Mesh, Mesh)> = (0..3).map(|l| palm(i * 3 + 11, l)).collect();
            (lod_chain(renderer, &[&lv[0].0, &lv[1].0, &lv[2].0], &[30.0, 80.0]), lod_chain(renderer, &[&lv[0].1, &lv[1].1, &lv[2].1], &[35.0, 90.0]))
        })
        .collect();
    let ferns: Vec<(MeshHandle, MeshHandle)> = (0..3)
        .map(|i| {
            let (t, f) = tree_fern(i + 21);
            (renderer.add_mesh(&t), renderer.add_mesh(&f))
        })
        .collect();
    let ears: Vec<(MeshHandle, MeshHandle)> = (0..3)
        .map(|i| {
            let (s, l) = elephant_ear(i + 31);
            (renderer.add_mesh(&s), renderer.add_mesh(&l))
        })
        .collect();
    let fern_clumps: Vec<MeshHandle> = (0..3).map(|i| renderer.add_mesh(&fern_clump(i + 26))).collect();
    let shrubs: Vec<MeshHandle> = (0..3).map(|i| mesh_lod(renderer, &shrub(i + 51, false), &shrub(i + 51, true), 35.0)).collect();
    let boulders: Vec<MeshHandle> = (0..3).map(|i| mesh_lod(renderer, &boulder(i + 61, 0.09), &boulder(i + 61, 0.3), 35.0)).collect();
    let tufts: Vec<MeshHandle> = (0..3).map(|i| renderer.add_mesh(&grass_tuft(i * 31 + 5, 1.0 + hash(i) * 0.4, 0.7 + hash(i + 9) * 0.35))).collect();

    let leaf_mat = foliage(canopy_tex, 0.75, 0.04);
    let frond_mat = foliage(frond_tex, 0.7, 0.3);
    let fern_mat = foliage(fern_tex, 0.65, 0.35).with_roughness(0.8);
    let ear_mat = foliage(ear_tex, 0.6, 0.25).with_roughness(0.5);
    let shrub_mat = foliage(canopy_tex, 0.7, 0.12);
    let grass_mat = foliage(grass_tex, 0.5, 0.8).with_roughness(0.85);
    let stalk_mat = Material::color(1.0, 1.0, 1.0).with_roughness(0.7).with_wind(0.25);
    let rock_mat = textured(moss_rock, 2.4, 0.02, 0.9);

    let clear_of_temple = |x: f32, z: f32, margin: f32| (x - TEMPLE.x).abs().max((z - TEMPLE.z).abs()) > TIERS[0] + margin;
    let in_clearing = |x: f32, z: f32| clearing_dist(x, z) < 30.0;
    let mut trees = 0;
    for i in 0..16000u32 {
        if trees > 1100 {
            break;
        }
        let x = (hash(i * 2 + 5) - 0.5) * (TERRAIN_SIZE - 20.0);
        let z = (hash(i * 2 + 6) - 0.5) * (TERRAIN_SIZE - 20.0);
        let y = height(x, z);
        if y < WATER_LEVEL + 0.5 || !clear_of_temple(x, z, 3.0) || path_mask(x, z) > 0.3 {
            continue;
        }
        let slope = (height(x + 1.0, z) - height(x - 1.0, z)).abs() + (height(x, z + 1.0) - height(x, z - 1.0)).abs();
        if slope > 4.5 {
            continue;
        }
        let near_river = (z - river_z(x)).abs() < river_width(x) + 9.0;
        let clearing = in_clearing(x, z);
        // A few palms and small trees at the clearing's edge, none in the middle.
        if clearing && (hash(i + 77) < 0.85 || clearing_dist(x, z) < 24.0) {
            continue;
        }
        trees += 1;
        let rot = Quat::from_rotation_y(hash(i + 3) * TAU);
        let pick = hash(i + 31);
        let at = Vec3::new(x, y - 0.15, z);
        if (near_river || clearing) && pick < 0.45 {
            let (t, f) = palms[(i % 4) as usize];
            let tr = Transform::from_translation(at).with_rotation(rot).with_uniform_scale(0.85 + hash(i + 8) * 0.35);
            world.spawn((tr, MeshRenderer::new(t, bark.with_wind(0.05))));
            world.spawn((tr, MeshRenderer::new(f, frond_mat)));
        } else if pick < 0.24 && !clearing {
            let (w, l) = emergents[(i % 4) as usize];
            let tr = Transform::from_translation(at).with_rotation(rot).with_uniform_scale(0.85 + hash(i + 8) * 0.3);
            world.spawn((tr, MeshRenderer::new(w, bark.with_wind(0.015))));
            world.spawn((tr, MeshRenderer::new(l, crown_tint(leaf_mat, i))));
        } else if pick < 0.7 {
            let (w, l) = understory[(i % 4) as usize];
            let tr = Transform::from_translation(at).with_rotation(rot).with_uniform_scale(0.8 + hash(i + 8) * 0.5);
            world.spawn((tr, MeshRenderer::new(w, bark.with_wind(0.03))));
            world.spawn((tr, MeshRenderer::new(l, crown_tint(leaf_mat.with_wind(0.06), i))));
        } else if pick < 0.85 {
            let (t, f) = palms[(i % 4) as usize];
            let tr = Transform::from_translation(at).with_rotation(rot).with_uniform_scale(0.7 + hash(i + 8) * 0.4);
            world.spawn((tr, MeshRenderer::new(t, bark.with_wind(0.05))));
            world.spawn((tr, MeshRenderer::new(f, frond_mat)));
        } else {
            let b = boulders[(i % 3) as usize];
            world.spawn((Transform::from_translation(Vec3::new(x, y - 0.4, z)).with_rotation(rot).with_uniform_scale(0.8 + hash(i + 8) * 0.8), MeshRenderer::new(b, rock_mat)));
        }
    }

    // Undergrowth: tree ferns, elephant ears, shrubs; grass in the clearing
    // and along the river.
    let (mut n_plants, mut n_grass) = (0, 0);
    for i in 0..90000u32 {
        let x = (hash(i * 3 + 101) - 0.5) * 220.0;
        let z = (hash(i * 3 + 102) - 0.5) * 220.0;
        let y = height(x, z);
        if y < WATER_LEVEL + 0.2 || !clear_of_temple(x, z, 0.5) {
            continue;
        }
        let slope = (height(x + 0.5, z) - height(x - 0.5, z)).abs() + (height(x, z + 0.5) - height(x, z - 0.5)).abs();
        if slope > 1.2 {
            continue;
        }
        let d_center = clearing_dist(x, z);
        let rot = Quat::from_rotation_y(hash(i * 3 + 103) * TAU);
        let s = 0.75 + hash(i + 104) * 0.6;
        let near = (1.6 - Vec2::new(x, z + 10.0).length() / 80.0).clamp(0.25, 1.0);
        let on_path = path_mask(x, z);
        let t = Transform::from_translation(Vec3::new(x, y - 0.05, z)).with_rotation(rot).with_uniform_scale(s);
        if d_center > 27.0 && on_path < 0.2 && n_plants < 5200 && hash(i + 105) < near * 0.5 {
            n_plants += 1;
            let p = hash(i + 106);
            if p < 0.15 {
                world.spawn((t, MeshRenderer::new(fern_clumps[(i % 3) as usize], fern_mat).without_shadows().with_cull_distance(55.0)));
            } else if p < 0.32 {
                let (tr, f) = ferns[(i % 3) as usize];
                world.spawn((t, MeshRenderer::new(tr, bark).without_shadows().with_cull_distance(70.0)));
                world.spawn((t, MeshRenderer::new(f, fern_mat).with_cull_distance(80.0)));
            } else if p < 0.5 {
                let (st, l) = ears[(i % 3) as usize];
                world.spawn((t, MeshRenderer::new(st, stalk_mat).without_shadows().with_cull_distance(50.0)));
                world.spawn((t, MeshRenderer::new(l, ear_mat).without_shadows().with_cull_distance(60.0)));
            } else {
                world.spawn((t.with_uniform_scale(s * 1.2), MeshRenderer::new(shrubs[(i % 3) as usize], shrub_mat).without_shadows().with_cull_distance(90.0)));
            }
        } else if (d_center < 32.0 || (z - river_z(x)).abs() < river_width(x) + 4.0) && on_path < 0.4 && n_grass < 16000 && hash(i + 107) < near {
            // Thin grass where people once walked, thicker at the edges.
            if d_center < 24.0 && hash(i + 108) > 0.3 + smooth(14.0, 26.0, d_center) * 0.6 {
                continue;
            }
            n_grass += 1;
            world.spawn((t, MeshRenderer::new(tufts[(i % 3) as usize], grass_mat).without_shadows().with_cull_distance(60.0)));
        }
    }
    // Ferns and grass clinging to the temple terraces.
    for i in 0..1600u32 {
        let x = TEMPLE.x + (hash(i * 3 + 401) - 0.5) * TIERS[0] * 2.0;
        let z = TEMPLE.z + (hash(i * 3 + 402) - 0.5) * TIERS[0] * 2.0;
        let Some(y) = temple_top(x, z) else { continue };
        let r = (x - TEMPLE.x).abs().max((z - TEMPLE.z).abs());
        // Only near the outer edge of each terrace, and not on the stair.
        let tier = TIERS.iter().rposition(|hw| r < *hw).unwrap_or(0);
        if TIERS[tier] - r > 1.3 || (z < TEMPLE.z - TIERS[tier] + 1.5 && (x - TEMPLE.x).abs() < STAIR_W + 1.0) || hash(i + 403) < 0.4 {
            continue;
        }
        let rot = Quat::from_rotation_y(hash(i + 404) * TAU);
        let t = Transform::from_translation(Vec3::new(x, y, z)).with_rotation(rot).with_uniform_scale(0.5 + hash(i + 405) * 0.4);
        if hash(i + 406) < 0.3 {
            world.spawn((t, MeshRenderer::new(fern_clumps[(i % 3) as usize], fern_mat).without_shadows().with_cull_distance(70.0)));
        } else {
            world.spawn((t, MeshRenderer::new(tufts[(i % 3) as usize], grass_mat).without_shadows().with_cull_distance(60.0)));
        }
    }

    // Lily pads and flowers in the still water at the edges of the pool.
    {
        let mut pads = Mesh::default();
        let flowers = [true, false].map(|pink| mesh_lod(renderer, &lily_flower(pink, 0.016), &lily_flower(pink, 0.035), 15.0));
        let mut clusters = 0;
        for c in 0..4000u32 {
            if clusters >= 34 {
                break;
            }
            let x = (hash(c * 3 + 7001) - 0.5) * 140.0;
            let z = river_z(x) + (hash(c * 3 + 7002) - 0.5) * river_width(x) * 2.2;
            let depth = WATER_LEVEL - height(x, z);
            // Shallow, quiet water near the banks, mostly in the pool.
            let pool = (-((x - 6.0) / 30.0).powi(2)).exp();
            if !(0.2..1.3).contains(&depth) || hash(c + 7003) > 0.25 + pool {
                continue;
            }
            clusters += 1;
            let count = 6 + (hash(c + 7004) * 16.0) as u32;
            for i in 0..count {
                let k = c * 53 + i * 7;
                let off = Vec2::new(hash(k) - 0.5, hash(k + 1) - 0.5) * (1.0 + count as f32 * 0.18);
                let (px, pz) = (x + off.x, z + off.y);
                if WATER_LEVEL - height(px, pz) < 0.12 {
                    continue;
                }
                let g = srgb(0.22, 0.4, 0.1).lerp(srgb(0.35, 0.45, 0.12), hash(k + 2)) * (0.85 + hash(k + 3) * 0.3);
                let g = if hash(k + 4) < 0.1 { srgb(0.45, 0.3, 0.15) } else { g };
                lily_pad(&mut pads, Vec3::new(px, WATER_LEVEL + 0.02, pz), 0.22 + hash(k + 5) * 0.3, hash(k + 6) * TAU, g);
                if hash(k + 8) < 0.08 {
                    let f = flowers[(hash(k + 9) * 1.99) as usize];
                    let t = Transform::from_translation(Vec3::new(px + 0.1, WATER_LEVEL + 0.03, pz)).with_uniform_scale(0.9 + hash(k + 10) * 0.5);
                    world.spawn((t, MeshRenderer::new(f, Material::color(1.0, 1.0, 1.0).with_roughness(0.6).with_translucency(0.5)).without_shadows().with_cull_distance(60.0)));
                }
            }
        }
        let h = renderer.add_mesh(&pads);
        world.spawn((Transform::default(), MeshRenderer::new(h, Material::color(1.0, 1.0, 1.0).with_roughness(0.35)).without_shadows().with_cull_distance(110.0)));
    }
    // Boulders in the shallows and along the banks.
    let mut n_rocks = 0;
    for i in 0..6000u32 {
        if n_rocks >= 45 {
            break;
        }
        let x = (hash(i * 3 + 8101) - 0.5) * 200.0;
        let z = river_z(x) + (hash(i * 3 + 8102) - 0.5) * (river_width(x) * 2.0 + 6.0);
        let y = height(x, z);
        if !(-0.9..0.4).contains(&y) || hash(i + 8103) < 0.5 {
            continue;
        }
        n_rocks += 1;
        let rot = Quat::from_rotation_y(hash(i + 8104) * TAU) * Quat::from_rotation_x((hash(i + 8105) - 0.5) * 0.4);
        let sc = 0.4 + hash(i + 8106).powi(2) * 1.0;
        world.spawn((Transform::from_translation(Vec3::new(x, y - 0.35 * sc, z)).with_rotation(rot).with_uniform_scale(sc), MeshRenderer::new(boulders[(i % 3) as usize], rock_mat)));
    }
    // Fallen trunks on the forest floor, laid along the ground's slope.
    {
        let logs: Vec<MeshHandle> = (0..4).map(|i| sculpt_lod(renderer, &fallen_log(i + 91), 0.06, 0.18, 30.0)).collect();
        let mut placed = 0;
        for i in 0..3000u32 {
            if placed >= 40 {
                break;
            }
            let x = (hash(i * 3 + 9101) - 0.5) * 200.0;
            let z = (hash(i * 3 + 9102) - 0.5) * 200.0;
            let yaw = hash(i + 9103) * TAU;
            let along = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
            let (a, b) = (Vec3::new(x, 0.0, z) - along * 3.5, Vec3::new(x, 0.0, z) + along * 3.5);
            let (ha, hb, hc) = (height(a.x, a.z), height(b.x, b.z), height(x, z));
            if ha.min(hb) < WATER_LEVEL + 0.6 || (ha - hb).abs() > 1.6 || in_clearing(x, z) || !clear_of_temple(x, z, 6.0) || path_mask(x, z) > 0.1 {
                continue;
            }
            placed += 1;
            let tilt = ((hb - ha) / 7.0).atan();
            let rot = Quat::from_rotation_y(yaw) * Quat::from_rotation_z(tilt);
            let y = (ha + hb + hc) / 3.0 + 0.1;
            world.spawn((Transform::from_translation(Vec3::new(x, y, z)).with_rotation(rot), MeshRenderer::new(logs[(i % 4) as usize], bark)));
        }
    }

    // Fireflies over the river and the plaza at dusk and night.
    let mut fireflies = Vec::new();
    for k in 0..14u32 {
        let x = TEMPLE.x + (hash(k + 70) - 0.5) * 50.0;
        let z = river_z(x) + (hash(k + 80) - 0.2) * 28.0;
        let base = Vec3::new(x, height(x, z).max(WATER_LEVEL) + 1.0 + hash(k + 85), z);
        let e = world.spawn((
            Transform::from_translation(base).with_uniform_scale(0.06),
            MeshRenderer::new(glow, Material::color(0.75, 1.0, 0.4).with_emissive(0.0)).without_shadows(),
            PointLight { color: Vec3::new(0.7, 1.0, 0.4), intensity: 0.0, range: 4.0 },
        ));
        fireflies.push(Firefly { entity: e, base, phase: hash(k + 90) * 6.0 });
    }

    Scene { water, fireflies, braziers }
}

// ---- Lighting, effects and the app ----

fn darkness(lighting: &Lighting) -> f32 {
    let sun_y = lighting.physical_sky.map_or(0.5, |p| p.sun.y);
    smooth(0.12, -0.1, sun_y)
}

fn animate(world: &mut World, scene: &Scene, t: f32, night: f32) {
    for f in &scene.fireflies {
        let p = f.base + Vec3::new((t * 0.31 + f.phase).sin() * 2.5, (t * 1.3 + f.phase).sin() * 0.4, (t * 0.23 + f.phase * 1.7).cos() * 2.5);
        let blink = smooth(0.3, 0.9, (t * 1.7 + f.phase * 3.0).sin());
        if let Ok(mut tr) = world.get::<&mut Transform>(f.entity) {
            tr.translation = p;
        }
        if let Ok(mut l) = world.get::<&mut PointLight>(f.entity) {
            l.intensity = 1.5 * night * blink;
        }
        if let Ok(mut r) = world.get::<&mut MeshRenderer>(f.entity) {
            r.material.emissive = 14.0 * night * blink;
            r.visible = night > 0.05;
        }
    }
    for (light, glow, phase) in &scene.braziers {
        let flicker = 0.85 + 0.1 * (t * 9.1 + phase).sin() + 0.05 * (t * 17.3 + phase * 2.0).sin();
        if let Ok(mut l) = world.get::<&mut PointLight>(*light) {
            l.intensity = 24.0 * night * flicker;
        }
        if let Ok(mut r) = world.get::<&mut MeshRenderer>(*glow) {
            r.material.emissive = 0.1 + 7.0 * night * flicker;
            r.visible = night > 0.02;
        }
    }
}

#[derive(Clone, Copy)]
struct Effects {
    cascades: bool,
    shafts: bool,
    dof: bool,
    ao: bool,
    bloom: bool,
    waves: bool,
    mist: bool,
    reflections: bool,
    clouds: bool,
    /// Performance mode: two shadow cascades, no ambient occlusion, water
    /// reflections or light shafts, and LOD and cull distances at 60%.
    fast: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Self { cascades: true, shafts: true, dof: false, ao: true, bloom: true, waves: true, mist: true, reflections: true, clouds: true, fast: false }
    }
}

fn apply(fx: &Effects, hours: f32, lighting: &mut Lighting, post: &mut PostSettings, world: &mut World, scene: &Scene) {
    let mut l = Lighting { shadow_extent: 120.0, ..Default::default() };
    l.set_time_of_day(hours);
    l.shadow_cascades = if !fx.cascades { 1 } else if fx.fast { 2 } else { 4 };
    if !fx.cascades {
        l.shadow_extent = 45.0;
    }
    let night = darkness(&l);
    // Morning mist that burns off toward midday, and returns at dusk.
    let morning = 1.0 - smooth(8.5, 11.5, hours) * smooth(20.0, 18.0, hours);
    if let Some(sky) = l.physical_sky.as_mut() {
        sky.clouds = if fx.clouds { 0.5 } else { 0.0 };
        sky.aerial = if fx.mist { 0.0014 + 0.0008 * morning } else { 0.0 };
    }
    if fx.mist {
        l.fog_density = 0.0016 + 0.0016 * morning + 0.003 * night;
        l.mist_density = 0.006 + 0.014 * morning + 0.04 * night;
        l.mist_height = 2.5 + 2.5 * morning;
        l.mist_base = WATER_LEVEL;
        l.light_scatter = 0.014 * night;
    }
    *lighting = l;
    *post = PostSettings {
        bloom: if fx.bloom { 0.5 } else { 0.0 },
        bloom_threshold: 0.8,
        bloom_radius: 0.02,
        ao: if fx.ao && !fx.fast { 0.85 } else { 0.0 },
        ao_radius: 0.9,
        ao_distance: 60.0,
        sun_shafts: if fx.shafts && !fx.fast { 1.25 } else { 0.0 },
        reflections: if fx.reflections && !fx.fast { 0.9 } else { 0.0 },
        dof: if fx.dof { 0.007 } else { 0.0 },
        dof_focus: 0.0,
        dof_range: 18.0,
        vignette: 0.24,
        contrast: 1.06,
        saturation: 1.12,
        ..Default::default()
    };
    if let Ok(mut r) = world.get::<&mut MeshRenderer>(scene.water) {
        r.material.detail_strength = if fx.waves { 1.0 } else { 0.0 };
    }
}

/// Camera presets: (position, look-at).
fn view_at(i: usize) -> (Vec3, Vec3) {
    let stair_front = TEMPLE.z - TIERS[4] - (TIER_H * 5.0 / STAIR_RISE) * STAIR_RUN;
    match i {
        // Across the river: the temple rising out of the jungle.
        0 => (Vec3::new(-22.0, 3.2, river_z(-22.0) - 1.0), TEMPLE + Vec3::new(0.0, 6.0, 0.0)),
        // On the plaza at the foot of the stair, looking up.
        1 => (Vec3::new(TEMPLE.x - 7.0, PLAZA + 1.7, stair_front - 9.0), TEMPLE + Vec3::new(2.0, 9.0, -4.0)),
        // From the summit over the canopy.
        2 => (TEMPLE + Vec3::new(1.5, TIER_H * 5.0 + 1.7, -5.6), Vec3::new(-30.0, 6.0, -70.0)),
        // In the forest, by the strangler fig's corner.
        _ => (TEMPLE + Vec3::new(21.0, 1.8, -22.0), TEMPLE + Vec3::new(6.0, 7.0, -6.0)),
    }
}

/// A slow orbit around the temple for the camera tour.
fn tour(t: f32) -> (Vec3, Vec3) {
    let a = -FRAC_PI_2 + (t * 0.03).sin() * 1.1;
    let r = 34.0 + (t * 0.05).sin() * 8.0;
    let pos = Vec3::new(TEMPLE.x + a.cos() * r, 0.0, TEMPLE.z + a.sin() * r);
    let pos = pos.with_y(height(pos.x, pos.z).max(WATER_LEVEL) + 6.0 + (t * 0.07).sin() * 4.0);
    (pos, TEMPLE + Vec3::new(0.0, 6.0, 0.0))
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
        let toggles: [(KeyCode, &mut bool); 10] = [
            (KeyCode::KeyL, &mut self.fx.fast),
            (KeyCode::Digit1, &mut self.fx.cascades),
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
        self.hours = (self.hours + scrub * dt * 3.0 + if self.paused { 0.0 } else { dt * 0.1 }).rem_euclid(24.0);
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
        ctx.renderer.detail_distance = if self.fx.fast { 0.6 } else { 1.0 };
        animate(&mut ctx.world, scene, ctx.time.elapsed(), darkness(&ctx.lighting));
        self.fps = self.fps * 0.95 + (1.0 / dt.max(1e-4)) * 0.05;
        if self.show_panel {
            draw_panel(&mut ctx.ui, self);
        }
    }
}

fn draw_panel(ui: &mut Ui, d: &Demo) {
    let (x, y) = (16.0, 16.0);
    ui.rect(x, y, 350.0, 308.0, [0.02, 0.04, 0.03, 0.62]);
    ui.rect(x, y, 3.0, 308.0, [0.55, 0.85, 0.35, 1.0]);
    let h = d.hours.floor();
    let m = ((d.hours - h) * 60.0).floor();
    ui.text_shadow(x + 14.0, y + 12.0, 16.0, [0.9, 1.0, 0.82, 1.0], "JUNGLE TEMPLE");
    ui.text(x + 14.0, y + 36.0, 12.0, [0.75, 0.85, 0.8, 1.0], &format!("{:02}:{:02}{}   {:.0} fps", h as u32, m as u32, if d.paused { "  paused" } else { "" }, d.fps));
    let items = [
        ("1", "Cascaded shadows", d.fx.cascades),
        ("3", "Light shafts", d.fx.shafts),
        ("4", "Depth of field", d.fx.dof),
        ("5", "Ambient occlusion", d.fx.ao),
        ("6", "Bloom", d.fx.bloom),
        ("7", "Water waves", d.fx.waves),
        ("8", "Haze and mist", d.fx.mist),
        ("9", "Water reflections", d.fx.reflections),
        ("0", "Clouds", d.fx.clouds),
        ("L", "Performance mode", d.fx.fast),
    ];
    for (i, (key, name, on)) in items.iter().enumerate() {
        let ty = y + 62.0 + i as f32 * 20.0;
        let c = if *on { [0.55, 0.95, 0.6, 1.0] } else { [0.55, 0.55, 0.6, 1.0] };
        ui.text(x + 14.0, ty, 12.0, [0.75, 0.95, 0.5, 1.0], key);
        ui.text(x + 34.0, ty, 12.0, [0.9, 0.92, 0.9, 1.0], name);
        ui.text(x + 290.0, ty, 12.0, c, if *on { "ON" } else { "off" });
    }
    let help = if d.touring { "C: fly yourself  [ ]: time  T: pause" } else { "RMB look, WASD fly  C: tour  [ ]: time" };
    ui.text(x + 14.0, y + 272.0, 10.0, [0.6, 0.7, 0.65, 1.0], help);
    ui.text(x + 14.0, y + 288.0, 10.0, [0.6, 0.7, 0.65, 1.0], "H: hide panel   F11: fullscreen   Esc: quit");
}

fn config() -> RendererConfig {
    RendererConfig { shadow_cascades: 4, shadow_map_size: 2048, texture_size: 1024, max_textures: 16, ..Default::default() }
}

fn screenshot(args: &[String]) -> anyhow::Result<()> {
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let out = arg("--shot").unwrap_or_else(|| "jungle.png".into());
    let hours: f32 = arg("--time").and_then(|s| s.parse().ok()).unwrap_or(9.2);
    let view: usize = arg("--view").and_then(|s| s.parse().ok()).unwrap_or(0).min(3);
    let (w, h) = arg("--size").and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).unwrap_or((1600u32, 900u32));
    let mut fx = Effects { dof: args.iter().any(|a| a == "--dof"), fast: args.iter().any(|a| a == "--fast"), ..Default::default() };
    for c in arg("--off").unwrap_or_default().chars() {
        let flag = match c {
            '1' => &mut fx.cascades,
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
    let started = std::time::Instant::now();
    let mut renderer = Renderer::new_headless_with_config(w, h, config())?;
    let mut world = World::new();
    let scene = build(&mut renderer, &mut world);
    println!("built the scene in {:?}", started.elapsed());
    let mut lighting = Lighting::default();
    let mut post = PostSettings::default();
    apply(&fx, hours, &mut lighting, &mut post, &mut world, &scene);
    renderer.post = post;
    renderer.detail_distance = if fx.fast { 0.6 } else { 1.0 };
    animate(&mut world, &scene, 3.0, darkness(&lighting));
    let mut camera = Camera { far: 900.0, fov_y: 55f32.to_radians(), ..Default::default() };
    let (mut pos, mut look) = view_at(view);
    if let Some(v) = arg("--cam").map(|c| c.split(',').filter_map(|n| n.parse::<f32>().ok()).collect::<Vec<_>>()) {
        if v.len() == 6 {
            (pos, look) = (Vec3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5]));
        }
    }
    camera.position = pos;
    camera.look_at(look);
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
    let fullscreen = args.iter().any(|a| a == "--fullscreen");
    let config = EngineConfig { title: "Rust Engine - Jungle Temple".into(), width: 1600, height: 900, fullscreen, renderer: config(), ..Default::default() };
    rust_engine::run(
        config,
        Demo { scene: None, fly: FlyCamera { speed: 10.0, ..Default::default() }, fx: Effects { fast: args.iter().any(|a| a == "--fast"), ..Default::default() }, hours: 9.2, paused: false, touring: true, tour_time: 0.0, show_panel: true, fps: 60.0 },
    )
}

