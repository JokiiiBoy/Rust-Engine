//! Interactive demo.
//!
//! Controls: hold right mouse + move to look, WASD to fly, Space/E up,
//! Q/Ctrl down, Shift to sprint, scroll for speed.
//! Left click shoots a ball, F drops a crate where you look, R resets,
//! P pauses physics, L toggles shadows, Esc quits.

mod common;
use common::*;
use rust_engine::prelude::*;

struct Demo {
    meshes: Option<Meshes>,
    fly: FlyCamera,
    rng: Rng,
}

impl Demo {
    fn reset(&mut self, ctx: &mut Context) {
        ctx.world.clear();
        build_scene(&mut ctx.world, self.meshes.as_ref().unwrap(), 7);
    }
}

impl Game for Demo {
    fn init(&mut self, ctx: &mut Context) {
        self.meshes = Some(load_meshes(&mut ctx.renderer));
        self.reset(ctx);
        ctx.camera.position = Vec3::new(12.0, 8.0, 19.0);
        ctx.camera.look_at(Vec3::new(0.0, 1.0, 0.0));
    }

    fn update(&mut self, ctx: &mut Context) {
        let dt = ctx.time.delta();
        let looking = self.fly.update(&mut ctx.camera, &ctx.input, dt);
        ctx.set_cursor_grabbed(looking);
        animate_lights(&mut ctx.world, ctx.time.elapsed());

        let m = self.meshes.as_ref().unwrap();
        let input = &ctx.input;

        if input.key_pressed(KeyCode::KeyP) {
            ctx.physics.enabled = !ctx.physics.enabled;
        }
        if input.key_pressed(KeyCode::KeyL) {
            ctx.lighting.shadows = !ctx.lighting.shadows;
        }
        if input.mouse_pressed(MouseButton::Left) {
            let dir = ctx.camera.forward();
            ctx.world.spawn((
                Transform::from_translation(ctx.camera.position + dir).with_uniform_scale(0.6),
                MeshRenderer::new(m.sphere, hsv(self.rng.next(), 0.8, 1.0).with_roughness(0.3)),
                Collider::sphere(),
                RigidBody::dynamic(3.0).with_velocity(dir * 25.0).with_restitution(0.4),
            ));
        }
        if input.key_pressed(KeyCode::KeyF) {
            let hit = ctx.physics.raycast(&ctx.world, ctx.camera.position, ctx.camera.forward(), 100.0);
            if let Some(hit) = hit {
                ctx.world.spawn((
                    Transform::from_translation(hit.point + Vec3::Y * 4.0),
                    MeshRenderer::new(m.cube, Material::color(0.72, 0.48, 0.26).with_roughness(0.8)),
                    Collider::cube(),
                    RigidBody::dynamic(1.0),
                ));
            }
        }
        let (reset, quit) = (input.key_pressed(KeyCode::KeyR), input.key_pressed(KeyCode::Escape));
        if reset {
            self.reset(ctx);
        }
        if quit {
            ctx.exit();
        }

        // Clean up anything that fell off the world.
        let fallen: Vec<Entity> = ctx
            .world
            .query::<&Transform>()
            .iter()
            .filter(|(_, t)| t.translation.y < -50.0)
            .map(|(e, _)| e)
            .collect();
        for e in fallen {
            let _ = ctx.world.despawn(e);
        }
    }
}

fn main() -> anyhow::Result<()> {
    let config = EngineConfig { title: "Rust Engine Demo".into(), ..Default::default() };
    rust_engine::run(config, Demo { meshes: None, fly: FlyCamera::default(), rng: Rng(12345) })
}
