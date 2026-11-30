//! Scene shared by the `demo` and `screenshot` examples.
#![allow(dead_code)]

use rust_engine::prelude::*;

pub struct Meshes {
    pub cube: MeshHandle,
    pub sphere: MeshHandle,
    pub cylinder: MeshHandle,
}

pub struct OrbitingLight {
    pub radius: f32,
    pub speed: f32,
    pub phase: f32,
    pub height: f32,
}

pub fn load_meshes(renderer: &mut Renderer) -> Meshes {
    Meshes {
        cube: renderer.add_mesh(&Mesh::cube()),
        sphere: renderer.add_mesh(&Mesh::sphere(32, 16)),
        cylinder: renderer.add_mesh(&Mesh::cylinder(24)),
    }
}

/// Small deterministic RNG so examples don't need a dependency.
pub struct Rng(pub u32);
impl Rng {
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32) / (u32::MAX as f32)
    }
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }
}

pub fn hsv(h: f32, s: f32, v: f32) -> Material {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Material::color(r, g, b)
}

pub fn build_scene(world: &mut World, m: &Meshes, seed: u32) {
    let mut rng = Rng(seed.max(1));

    // Floor
    world.spawn((
        Transform::from_xyz(0.0, -0.5, 0.0).with_scale(Vec3::new(60.0, 1.0, 60.0)),
        MeshRenderer::new(m.cube, Material::color(0.55, 0.57, 0.6).with_roughness(0.9)),
        Collider::cube(),
    ));

    // Ring of pillars
    for i in 0..10 {
        let a = i as f32 / 10.0 * std::f32::consts::TAU;
        let pos = Vec3::new(a.cos() * 14.0, 3.0, a.sin() * 14.0);
        world.spawn((
            Transform::from_translation(pos).with_scale(Vec3::new(1.2, 6.0, 1.2)),
            MeshRenderer::new(m.cylinder, Material::color(0.85, 0.82, 0.75).with_roughness(0.7)),
            Collider::Box { half_extents: Vec3::new(0.5, 0.5, 0.5) },
        ));
    }

    // A pyramid of crates
    let crate_mat = Material::color(0.72, 0.48, 0.26).with_roughness(0.8);
    for layer in 0..5 {
        let n = 5 - layer;
        for x in 0..n {
            for z in 0..n {
                let offset = (n as f32 - 1.0) * 0.5;
                world.spawn((
                    Transform::from_xyz(x as f32 - offset - 4.0, 0.5 + layer as f32, z as f32 - offset),
                    MeshRenderer::new(m.cube, Material { base_color: (crate_mat.base_color.truncate() * rng.range(0.6, 1.15)).extend(1.0), ..crate_mat }),
                    Collider::cube(),
                    RigidBody::dynamic(1.0).with_friction(0.7),
                ));
            }
        }
    }

    // Shiny metal spheres
    for i in 0..5 {
        let mat = Material::color(0.95, 0.8, 0.45).with_metallic(1.0).with_roughness(0.15 + i as f32 * 0.15);
        world.spawn((
            Transform::from_xyz(3.0 + i as f32 * 1.4, 0.6, 3.0).with_uniform_scale(1.2),
            MeshRenderer::new(m.sphere, mat),
            Collider::sphere(),
            RigidBody::dynamic(2.0),
        ));
    }

    // Colorful bouncy balls dropped from above
    for _ in 0..40 {
        let pos = Vec3::new(rng.range(-6.0, 10.0), rng.range(4.0, 14.0), rng.range(-6.0, 6.0));
        world.spawn((
            Transform::from_translation(pos).with_uniform_scale(rng.range(0.4, 0.8)),
            MeshRenderer::new(m.sphere, hsv(rng.next(), 0.75, 0.95).with_roughness(0.35)),
            Collider::sphere(),
            RigidBody::dynamic(0.5).with_restitution(0.6),
        ));
    }

    // Orbiting point lights with glowing bulbs
    let colors = [Vec3::new(1.0, 0.3, 0.2), Vec3::new(0.2, 0.6, 1.0), Vec3::new(0.3, 1.0, 0.4), Vec3::new(1.0, 0.8, 0.2)];
    for (i, color) in colors.iter().enumerate() {
        world.spawn((
            Transform::from_xyz(0.0, 2.0, 0.0).with_uniform_scale(0.25),
            PointLight { color: *color, intensity: 40.0, range: 14.0 },
            MeshRenderer::new(m.sphere, Material { base_color: color.extend(1.0), ..Material::default() }.unlit()),
            OrbitingLight { radius: 9.0, speed: 0.4 + i as f32 * 0.1, phase: i as f32 * 1.57, height: 1.5 + i as f32 * 0.5 },
        ));
    }
}

pub fn animate_lights(world: &mut World, t: f32) {
    for (_, (tr, o)) in world.query_mut::<(&mut Transform, &OrbitingLight)>() {
        let a = o.phase + t * o.speed;
        tr.translation = Vec3::new(a.cos() * o.radius, o.height, a.sin() * o.radius);
    }
}
