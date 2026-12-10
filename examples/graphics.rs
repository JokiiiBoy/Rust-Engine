//! Graphics showcase: a lake among hills with stone ruins, a material gallery,
//! pines and lanterns, through a full day and night.
//!
//! Shows cascaded shadows, the physical sky (sunsets, stars and moon),
//! animated water, light shafts, depth of field, bloom, ambient occlusion,
//! ground mist and lamp halos.
//!
//! cargo run --release --example graphics
//!
//! Controls: hold right mouse to look, WASD fly, Space/Q up/down, Shift
//! faster. T pauses the clock, [ and ] scrub the time of day, C toggles the
//! camera tour, 1-8 toggle effects, H hides the panel, Esc quits.
//!
//! Headless screenshots:
//! cargo run --release --example graphics -- --shot out.png [--time 17.5] [--view 0-3] [--size 1600x900]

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
    let edge = smooth(70.0, 120.0, Vec2::new(x, z).length()) * 30.0 * (0.7 + 0.3 * fbm(p * 0.03));
    2.0 + hills + bowl + rise + edge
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

fn terrain_mesh() -> Mesh {
    let mut m = Mesh::heightfield(320.0, 320.0, 220, height);
    for v in &mut m.vertices {
        let y = v.position[1];
        let n = Vec3::from(v.normal);
        let steep = 1.0 - n.y;
        let p = Vec3::from(v.position);
        let var = fbm(p * 0.15) * 0.5 + 0.5;
        let sand = srgb(0.76, 0.69, 0.52);
        let grass = srgb(0.30, 0.42, 0.18).lerp(srgb(0.42, 0.48, 0.2), var);
        let rock = srgb(0.42, 0.40, 0.38).lerp(srgb(0.55, 0.52, 0.48), var);
        let snow = srgb(0.92, 0.93, 0.96);
        let mut c = grass;
        c = c.lerp(sand, 1.0 - smooth(0.3, 1.2, y - WATER_LEVEL));
        c = c.lerp(rock, smooth(0.22, 0.4, steep));
        c = c.lerp(snow, smooth(22.0, 27.0, y + var * 3.0) * (1.0 - smooth(0.45, 0.6, steep)));
        v.color = c.into();
    }
    m
}

fn stone() -> Vec4 {
    srgb(0.62, 0.58, 0.52)
}

/// A weathered column, broken off at `height`.
fn column(height: f32, seed: u32) -> Mesh {
    let mut s = Sculpt::new();
    s.add(Shape::rounded_box(Vec3::new(1.3, 0.35, 1.3), 0.06), stone()).at(Vec3::new(0.0, 0.175, 0.0));
    s.add(Shape::cylinder(height, 0.46, 0.4, 0.04), stone()).at(Vec3::new(0.0, 0.3 + height * 0.5, 0.0)).blend(0.12).noise(0.025, 3.0);
    // A jagged break at the top.
    let tilt = Quat::from_rotation_x(0.35 + hash(seed) * 0.3) * Quat::from_rotation_z(hash(seed + 1) * 0.5 - 0.25);
    s.subtract(Shape::rounded_box(Vec3::new(2.0, 1.0, 2.0), 0.0)).at(Vec3::new(0.0, 0.3 + height + 0.35, 0.0)).rotated(tilt).noise(0.06, 2.5);
    // Flutes running up the shaft.
    for k in 0..10 {
        let a = k as f32 / 10.0 * std::f32::consts::TAU;
        s.subtract(Shape::capsule(Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, height, 0.0), 0.06, 0.05)).at(Vec3::new(a.cos() * 0.47, 0.0, a.sin() * 0.47)).blend(0.03);
    }
    s.mesh(0.06)
}

/// A round arch: two piers and a half ring, with a keystone.
fn arch() -> Mesh {
    let mut s = Sculpt::new();
    for x in [-2.2f32, 2.2] {
        s.add(Shape::rounded_box(Vec3::new(0.9, 4.0, 1.0), 0.06), stone()).at(Vec3::new(x, 2.0, 0.0)).noise(0.03, 2.0);
    }
    s.add(Shape::torus(2.2, 0.48), stone()).rotated(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)).scaled(Vec3::new(1.0, 1.0, 1.05)).at(Vec3::new(0.0, 4.0, 0.0)).blend(0.2).noise(0.03, 2.0);
    s.subtract(Shape::rounded_box(Vec3::new(8.0, 4.0, 3.0), 0.0)).at(Vec3::new(0.0, 2.0, 0.0)).blend(0.0);
    s.add(Shape::rounded_box(Vec3::new(0.7, 4.0, 1.0), 0.06), stone()).at(Vec3::new(-2.2, 2.0, 0.0));
    s.add(Shape::rounded_box(Vec3::new(0.7, 4.0, 1.0), 0.06), stone()).at(Vec3::new(2.2, 2.0, 0.0));
    s.add(Shape::rounded_box(Vec3::new(0.7, 0.9, 1.1), 0.08), srgb(0.55, 0.5, 0.44)).at(Vec3::new(0.0, 6.55, 0.0)).blend(0.05);
    s.mesh(0.07)
}

fn boulder(seed: u32) -> Mesh {
    let mut s = Sculpt::new();
    s.add(Shape::ellipsoid(Vec3::new(1.3, 0.8, 1.0)), srgb(0.48, 0.46, 0.43)).noise(0.22, 1.3);
    s.add(Shape::ellipsoid(Vec3::new(0.8, 0.6, 0.7)), srgb(0.5, 0.48, 0.44)).at(Vec3::new(0.7 * (hash(seed) - 0.5), 0.4, 0.5)).blend(0.4).noise(0.15, 2.0);
    // Moss on top.
    s.paint(Shape::ellipsoid(Vec3::new(1.4, 0.4, 1.1)), srgb(0.28, 0.4, 0.17)).at(Vec3::new(0.0, 0.75, 0.0)).noise(0.2, 2.5);
    s.mesh(0.08)
}

fn pine() -> Mesh {
    let mut m = Mesh::default();
    let trunk = Mesh::cylinder(10);
    m.append(&trunk, Mat4::from_scale_rotation_translation(Vec3::new(0.32, 2.4, 0.32), Quat::IDENTITY, Vec3::new(0.0, 1.2, 0.0)), srgb(0.32, 0.22, 0.14));
    for (i, (y, r, h)) in [(1.6f32, 2.0f32, 2.6f32), (3.0, 1.6, 2.4), (4.3, 1.15, 2.1), (5.4, 0.7, 1.7)].iter().enumerate() {
        let cone = Mesh::frustum(14, 1.0, 0.04);
        let shade = 0.85 + 0.05 * i as f32;
        m.append(&cone, Mat4::from_scale_rotation_translation(Vec3::new(*r, *h, *r), Quat::from_rotation_y(i as f32), Vec3::new(0.0, *y + h * 0.5, 0.0)), srgb(0.13 * shade, 0.28 * shade, 0.16 * shade));
    }
    m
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

fn build(renderer: &mut Renderer, world: &mut World) -> Scene {
    let terrain = renderer.add_mesh(&terrain_mesh());
    world.spawn((Transform::default(), MeshRenderer::new(terrain, Material::color(1.0, 1.0, 1.0).with_roughness(0.9).with_detail(Detail::Noise, 0.35, 1.6))));

    let plane = renderer.add_mesh(&Mesh::plane(1.0));
    let water = world.spawn((
        Transform::from_translation(Vec3::new(0.0, WATER_LEVEL, 0.0)).with_scale(Vec3::new(320.0, 1.0, 320.0)),
        MeshRenderer::new(plane, Material::water(0.04, 0.16, 0.2)).without_shadows(),
    ));

    // The ruins on the headland.
    let ruin_center = Vec3::new(24.0, 0.0, 6.0);
    let ground = |x: f32, z: f32| Vec3::new(x, height(x, z) - 0.15, z);
    let arch_mesh = renderer.add_mesh(&arch());
    let at = ruin_center + Vec3::new(0.0, 0.0, -5.0);
    world.spawn((Transform::from_translation(ground(at.x, at.z)).with_rotation(Quat::from_rotation_y(0.35)), MeshRenderer::new(arch_mesh, Material::color(1.0, 1.0, 1.0).with_roughness(0.85).with_detail(Detail::Noise, 0.5, 3.0))));
    let columns: Vec<MeshHandle> = (0..4).map(|i| renderer.add_mesh(&column(2.5 + i as f32 * 1.3, i))).collect();
    for k in 0..9 {
        let a = k as f32 / 9.0 * std::f32::consts::TAU + 0.2;
        let p = ruin_center + Vec3::new(a.cos() * 7.5, 0.0, a.sin() * 7.5);
        let mesh = columns[(k * 7 + 3) % columns.len()];
        world.spawn((Transform::from_translation(ground(p.x, p.z)).with_rotation(Quat::from_rotation_y(hash(k as u32) * 6.0)), MeshRenderer::new(mesh, Material::color(1.0, 1.0, 1.0).with_roughness(0.85).with_detail(Detail::Noise, 0.45, 3.0))));
    }
    // A fallen drum lying in the grass.
    let drum = renderer.add_mesh(&Mesh::cylinder(24));
    let p = ruin_center + Vec3::new(3.0, 0.0, 3.5);
    world.spawn((Transform::from_translation(ground(p.x, p.z) + Vec3::Y * 0.55).with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2) * Quat::from_rotation_x(0.4)).with_scale(Vec3::new(0.9, 1.6, 0.9)), MeshRenderer::new(drum, Material::color(0.62, 0.58, 0.52).with_roughness(0.85).with_detail(Detail::Noise, 0.5, 3.0))));

    // The material gallery: roughness left to right, three materials.
    let sphere = renderer.add_mesh(&Mesh::sphere(48, 32));
    let plinth = renderer.add_mesh(&Mesh::beveled_box(Vec3::new(11.0, 1.2, 5.0), 0.08));
    let gallery = gallery_spot();
    let gy = gallery.y;
    world.spawn((Transform::from_translation(Vec3::new(gallery.x, gy + 0.2, gallery.z)), MeshRenderer::new(plinth, Material::color(0.85, 0.83, 0.8).with_roughness(0.6).with_detail(Detail::Noise, 0.3, 2.0))));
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

    // Pines and boulders.
    let pine_mesh = renderer.add_mesh(&pine());
    let boulders: Vec<MeshHandle> = (0..3).map(|i| renderer.add_mesh(&boulder(i))).collect();
    let mut placed = 0;
    for i in 0..1600u32 {
        if placed > 170 {
            break;
        }
        let x = (hash(i * 2) - 0.5) * 190.0;
        let z = (hash(i * 2 + 1) - 0.5) * 190.0;
        let y = height(x, z);
        let near_ruins = Vec2::new(x - ruin_center.x, z - ruin_center.z).length() < 12.0;
        let near_gallery = Vec2::new(x - gallery.x, z - gallery.z).length() < 9.0;
        let near_mono = Vec2::new(x - mono_at.x, z - mono_at.z).length() < 5.0;
        if !(WATER_LEVEL + 1.0..=20.0).contains(&y) || near_ruins || near_gallery || near_mono {
            continue;
        }
        let slope = (height(x + 1.0, z) - height(x - 1.0, z)).abs() + (height(x, z + 1.0) - height(x, z - 1.0)).abs();
        if slope > 1.6 {
            continue;
        }
        placed += 1;
        let s = 0.7 + hash(i + 999) * 0.7;
        if hash(i + 31) < 0.82 {
            world.spawn((Transform::from_translation(Vec3::new(x, y - 0.1, z)).with_rotation(Quat::from_rotation_y(hash(i) * 6.3)).with_uniform_scale(s), MeshRenderer::new(pine_mesh, Material::color(1.0, 1.0, 1.0).with_roughness(0.8).with_detail(Detail::Fur, 0.4, 4.0))));
        } else {
            let b = boulders[(i % 3) as usize];
            world.spawn((Transform::from_translation(Vec3::new(x, y - 0.3, z)).with_rotation(Quat::from_rotation_y(hash(i) * 6.3)).with_uniform_scale(s * 1.3), MeshRenderer::new(b, Material::color(1.0, 1.0, 1.0).with_roughness(0.9).with_detail(Detail::Noise, 0.6, 2.5))));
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
}

impl Default for Effects {
    fn default() -> Self {
        Self { cascades: true, physical_sky: true, shafts: true, dof: false, ao: true, bloom: true, waves: true, mist: true }
    }
}

fn apply(fx: &Effects, hours: f32, lighting: &mut Lighting, post: &mut PostSettings, world: &mut World, scene: &Scene) {
    let mut l = Lighting { shadow_extent: 110.0, ..Default::default() };
    l.set_time_of_day(hours);
    l.shadow_cascades = if fx.cascades { 4 } else { 1 };
    if !fx.cascades {
        l.shadow_extent = 40.0;
    }
    let night = darkness(&l);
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
        ao: if fx.ao { 0.75 } else { 0.0 },
        ao_radius: 0.8,
        ao_distance: 60.0,
        sun_shafts: if fx.shafts { 1.0 } else { 0.0 },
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
        let toggles: [(KeyCode, &mut bool); 8] = [
            (KeyCode::Digit1, &mut self.fx.cascades),
            (KeyCode::Digit2, &mut self.fx.physical_sky),
            (KeyCode::Digit3, &mut self.fx.shafts),
            (KeyCode::Digit4, &mut self.fx.dof),
            (KeyCode::Digit5, &mut self.fx.ao),
            (KeyCode::Digit6, &mut self.fx.bloom),
            (KeyCode::Digit7, &mut self.fx.waves),
            (KeyCode::Digit8, &mut self.fx.mist),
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
    ui.rect(x, y, 350.0, 268.0, [0.02, 0.03, 0.05, 0.62]);
    ui.rect(x, y, 3.0, 268.0, [1.0, 0.72, 0.35, 1.0]);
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
    ];
    for (i, (key, name, on)) in items.iter().enumerate() {
        let ty = y + 62.0 + i as f32 * 20.0;
        let c = if *on { [0.55, 0.95, 0.6, 1.0] } else { [0.55, 0.55, 0.6, 1.0] };
        ui.text(x + 14.0, ty, 12.0, [1.0, 0.78, 0.45, 1.0], key);
        ui.text(x + 34.0, ty, 12.0, [0.9, 0.9, 0.92, 1.0], name);
        ui.text(x + 290.0, ty, 12.0, c, if *on { "ON" } else { "off" });
    }
    let help = if d.touring { "C: fly yourself  [ ]: time  T: pause" } else { "RMB look, WASD fly  C: tour  [ ]: time" };
    ui.text(x + 14.0, y + 232.0, 10.0, [0.6, 0.65, 0.75, 1.0], help);
    ui.text(x + 14.0, y + 248.0, 10.0, [0.6, 0.65, 0.75, 1.0], "H: hide panel   Esc: quit");
}

fn config() -> RendererConfig {
    RendererConfig { shadow_cascades: 4, shadow_map_size: 2048, texture_size: 256, ..Default::default() }
}

fn screenshot(args: &[String]) -> anyhow::Result<()> {
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let out = arg("--shot").unwrap_or_else(|| "graphics.png".into());
    let hours: f32 = arg("--time").and_then(|s| s.parse().ok()).unwrap_or(17.6);
    let view: usize = arg("--view").and_then(|s| s.parse().ok()).unwrap_or(0).min(VIEWS.len() - 1);
    let (w, h) = arg("--size").and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).unwrap_or((1600u32, 900u32));
    let fx = Effects { dof: args.iter().any(|a| a == "--dof"), ..Default::default() };

    let mut renderer = Renderer::new_headless_with_config(w, h, config())?;
    let mut world = World::new();
    let scene = build(&mut renderer, &mut world);
    let mut lighting = Lighting::default();
    let mut post = PostSettings::default();
    apply(&fx, hours, &mut lighting, &mut post, &mut world, &scene);
    renderer.post = post;
    animate(&mut world, &scene, 3.0, darkness(&lighting));
    let mut camera = Camera { far: 900.0, fov_y: 55f32.to_radians(), ..Default::default() };
    let (pos, look) = view_at(view);
    camera.position = pos;
    camera.look_at(look);
    let start = std::time::Instant::now();
    let image = renderer.render_to_image(&world, &camera, &lighting);
    let s = renderer.stats();
    println!("{} instances, {} draw calls, {} triangles in {:?}", s.instances, s.draw_calls, s.triangles, start.elapsed());
    image.save(&out)?;
    println!("saved {out}");
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--shot") {
        return screenshot(&args);
    }
    let config = EngineConfig { title: "Rust Engine - Graphics".into(), width: 1600, height: 900, renderer: config(), ..Default::default() };
    rust_engine::run(
        config,
        Demo { scene: None, fly: FlyCamera { speed: 10.0, ..Default::default() }, fx: Effects::default(), hours: 16.8, paused: false, touring: true, tour_time: 0.0, show_panel: true, fps: 60.0 },
    )
}
